//! Physical frames, page tables, and a first-fit kernel heap.
use crate::sync::Global;
use core::alloc::{GlobalAlloc, Layout};
use core::arch::asm;

pub const PAGE: u64 = 4096;
pub const P: u64 = 1;
pub const W: u64 = 2;
pub const U: u64 = 4;
const HUGE: u64 = 0x80;
pub const NX: u64 = 1 << 63;
const ADDR: u64 = 0x000f_ffff_ffff_f000;
const FRAMES: usize = 262_144; // 1 GiB

pub const USER_BASE: u64 = 0x4000_0000;
pub const USER_END: u64 = 0x8000_0000;

extern "C" {
    static __text_start: u8;
    static __text_end: u8;
    static __rodata_end: u8;
    static __kernel_end: u8;
}

struct Frames {
    used: [u64; FRAMES / 64],
    free: usize,
}
static PMM: Global<Frames> = Global::new(Frames { used: [!0; FRAMES / 64], free: 0 });
static KERNEL_PD: Global<u64> = Global::new(0);
static KERNEL_PML4: Global<u64> = Global::new(0);

pub fn free_frames() -> usize {
    unsafe { PMM.get().free }
}

pub fn alloc_frame() -> Option<u64> {
    let m = unsafe { PMM.get() };
    let (i, w) = m.used.iter_mut().enumerate().find(|(_, w)| **w != !0)?;
    let bit = w.trailing_ones() as usize;
    *w |= 1 << bit;
    m.free -= 1;
    let pa = ((i * 64 + bit) as u64) * PAGE;
    unsafe { core::ptr::write_bytes(pa as *mut u8, 0, PAGE as usize) };
    Some(pa)
}

pub fn free_frame(pa: u64) {
    let m = unsafe { PMM.get() };
    let n = (pa / PAGE) as usize;
    assert!(m.used[n / 64] & 1 << (n % 64) != 0, "double free of frame {pa:#x}");
    m.used[n / 64] &= !(1 << (n % 64));
    m.free += 1;
}

#[repr(C)]
struct StartInfo {
    magic: u32,
    version: u32,
    _a: [u64; 4],
    memmap: u64,
    entries: u32,
}
#[repr(C)]
struct MapEntry {
    addr: u64,
    size: u64,
    kind: u32,
    _r: u32,
}

/// Mark usable RAM above the kernel image as free, using the firmware memory map.
pub unsafe fn init_frames(start_info: u64) {
    let si = &*(start_info as *const StartInfo);
    assert!(si.magic == 0x336ec578 && si.version >= 1, "no PVH memory map");
    let floor = &__kernel_end as *const u8 as u64;
    assert!(floor <= 0x40_0000, "kernel image exceeds 4 MiB");
    let map = core::slice::from_raw_parts(si.memmap as *const MapEntry, si.entries as usize);
    // Keep boot data (start info, memory map) out of the pool.
    let end_of_boot = [start_info + 56, si.memmap + 24 * si.entries as u64];
    for e in map.iter().filter(|e| e.kind == 1) {
        let mut a = (e.addr.max(floor) + PAGE - 1) & !(PAGE - 1);
        while a + PAGE <= (e.addr + e.size).min(FRAMES as u64 * PAGE) {
            if !end_of_boot.iter().any(|&b| a < b && b <= a + PAGE) {
                let n = (a / PAGE) as usize;
                let m = PMM.get();
                m.used[n / 64] &= !(1 << (n % 64));
                m.free += 1;
            }
            a += PAGE;
        }
    }
}

unsafe fn table<'a>(pa: u64) -> &'a mut [u64; 512] {
    &mut *(pa as *mut [u64; 512])
}

/// Kernel identity map with W^X: code RX, constants R, everything else RW+NX.
pub unsafe fn init_paging() {
    let (ts, te, re) = (
        &__text_start as *const u8 as u64,
        &__text_end as *const u8 as u64,
        &__rodata_end as *const u8 as u64,
    );
    let pml4 = alloc_frame().unwrap();
    let pdpt = alloc_frame().unwrap();
    let pd = alloc_frame().unwrap();
    for i in 0..512u64 {
        table(pd)[i as usize] = if i < 2 {
            let pt = alloc_frame().unwrap();
            for j in 0..512u64 {
                let a = i * 0x20_0000 + j * PAGE;
                let flags = if a >= ts && a < te {
                    P
                } else if a >= te && a < re {
                    P | NX
                } else {
                    P | W | NX
                };
                // Page 0 stays unmapped to catch null dereferences.
                table(pt)[j as usize] = if a == 0 { 0 } else { a | flags };
            }
            pt | P | W
        } else {
            i * 0x20_0000 | P | W | HUGE | NX
        };
    }
    table(pdpt)[0] = pd | P | W;
    // U on the top level is required for user pages; supervisor pages stay protected below.
    table(pml4)[0] = pdpt | P | W | U;
    *KERNEL_PD.get() = pd;
    *KERNEL_PML4.get() = pml4;
    switch(pml4);
}

pub fn kernel_space() -> u64 {
    unsafe { *KERNEL_PML4.get() }
}

pub unsafe fn switch(pml4: u64) {
    asm!("mov cr3, {}", in(reg) pml4);
}

/// A process address space. Kernel mappings are shared; user mappings live in PDPT[1].
pub struct Space {
    pub pml4: u64,
}

impl Space {
    pub fn new() -> Option<Self> {
        let pml4 = alloc_frame()?;
        let Some(pdpt) = alloc_frame() else {
            free_frame(pml4);
            return None;
        };
        unsafe {
            table(pdpt)[0] = *KERNEL_PD.get() | P | W;
            table(pml4)[0] = pdpt | P | W | U;
        }
        Some(Self { pml4 })
    }

    /// Map a fresh zeroed frame at a user address and return its physical address.
    pub fn map(&mut self, va: u64, flags: u64) -> Option<u64> {
        assert!((USER_BASE..USER_END).contains(&va) && va % PAGE == 0);
        assert!(flags & W == 0 || flags & NX != 0, "W^X violation");
        let mut t = self.pml4;
        for shift in [39, 30, 21] {
            let e = unsafe { &mut table(t)[(va >> shift & 511) as usize] };
            if *e & P == 0 {
                *e = alloc_frame()? | P | W | U;
            }
            t = *e & ADDR;
        }
        let e = unsafe { &mut table(t)[(va >> 12 & 511) as usize] };
        assert!(*e & P == 0, "page mapped twice");
        let pa = alloc_frame()?;
        *e = pa | flags | P | U;
        Some(pa)
    }

    fn translate(&self, va: u64, write: bool) -> Option<u64> {
        if !(USER_BASE..USER_END).contains(&va) {
            return None;
        }
        let mut t = self.pml4;
        for shift in [39, 30, 21, 12] {
            let e = unsafe { table(t)[(va >> shift & 511) as usize] };
            if e & P == 0 || e & U == 0 || (write && e & W == 0) {
                return None;
            }
            t = e & ADDR;
        }
        Some(t + (va & 0xfff))
    }

    /// Checked copy from (`to_user == false`) or to user memory. All or nothing.
    pub fn copy(&self, va: u64, buf: *mut u8, len: usize, to_user: bool) -> bool {
        let Some(end) = va.checked_add(len as u64) else { return false };
        let mut a = va;
        while a < end {
            if self.translate(a, to_user).is_none() {
                return false;
            }
            a = (a & !0xfff) + PAGE;
        }
        for i in 0..len {
            let pa = self.translate(va + i as u64, to_user).unwrap() as *mut u8;
            unsafe {
                if to_user {
                    *pa = *buf.add(i);
                } else {
                    *buf.add(i) = *pa;
                }
            }
        }
        true
    }

    /// Free every user page and table. Must not be the active address space.
    pub fn destroy(self) {
        unsafe fn walk(t: u64, level: u32) {
            if level > 0 {
                for &e in table(t).iter().filter(|&&e| e & P != 0) {
                    walk(e & ADDR, level - 1);
                }
            }
            free_frame(t);
        }
        unsafe {
            let pdpt = table(self.pml4)[0] & ADDR;
            for i in 1..512 {
                let e = table(pdpt)[i];
                if e & P != 0 {
                    walk(e & ADDR, 2);
                }
            }
            free_frame(pdpt);
            free_frame(self.pml4);
        }
    }
}

// ---- kernel heap: address-ordered first-fit free list with coalescing ----
const HEAP_SIZE: usize = 1 << 20;
const UNIT: usize = 16;

#[repr(align(16))]
struct Arena([u8; HEAP_SIZE]);
static ARENA: Global<Arena> = Global::new(Arena([0; HEAP_SIZE]));

struct Block {
    size: usize,
    next: *mut Block,
}
struct Heap {
    head: Global<*mut Block>,
}
#[global_allocator]
static HEAP: Heap = Heap { head: Global::new(core::ptr::null_mut()) };

pub unsafe fn init_heap() {
    let b = ARENA.get().0.as_mut_ptr() as *mut Block;
    b.write(Block { size: HEAP_SIZE, next: core::ptr::null_mut() });
    *HEAP.head.get() = b;
}

fn round(n: usize) -> usize {
    (n.max(UNIT) + UNIT - 1) & !(UNIT - 1)
}

unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if l.align() > UNIT {
            return core::ptr::null_mut();
        }
        let need = round(l.size());
        let mut link = self.head.get() as *mut *mut Block;
        while !(*link).is_null() {
            let b = *link;
            let (size, next) = ((*b).size, (*b).next);
            if size >= need {
                if size > need {
                    let rest = (b as *mut u8).add(need) as *mut Block;
                    rest.write(Block { size: size - need, next });
                    *link = rest;
                } else {
                    *link = next;
                }
                return b as *mut u8;
            }
            link = &mut (*b).next;
        }
        core::ptr::null_mut()
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let b = p as *mut Block;
        let mut size = round(l.size());
        let head = self.head.get() as *mut *mut Block;
        let mut link = head;
        let mut prev: *mut Block = core::ptr::null_mut();
        while !(*link).is_null() && (*link) < b {
            prev = *link;
            link = &mut (*prev).next;
        }
        let mut next = *link;
        if !next.is_null() && p.add(size) == next as *mut u8 {
            size += (*next).size;
            next = (*next).next;
        }
        if !prev.is_null() && (prev as *mut u8).add((*prev).size) == p {
            (*prev).size += size;
            (*prev).next = next;
        } else {
            b.write(Block { size, next });
            *link = b;
        }
    }
}
