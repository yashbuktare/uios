//! GDT, TSS, IDT, legacy PIC and PIT.
use crate::io::outb;
use crate::sync::Global;
use core::arch::asm;
use core::mem::size_of;

pub const KCODE: u64 = 0x08;
pub const UCODE: u64 = 0x18 | 3;
pub const UDATA: u64 = 0x20 | 3;

#[repr(C, packed)]
struct Tss {
    r0: u32,
    rsp: [u64; 3],
    r1: u64,
    ist: [u64; 7],
    r2: u64,
    r3: u16,
    iomap: u16,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Gate {
    lo: u16,
    sel: u16,
    ist: u8,
    attr: u8,
    mid: u16,
    hi: u32,
    zero: u32,
}
#[repr(C, packed)]
struct Ptr {
    limit: u16,
    base: u64,
}
#[repr(align(16))]
struct Stack([u8; 16384]);

static TSS: Global<Tss> = Global::new(Tss { r0: 0, rsp: [0; 3], r1: 0, ist: [0; 7], r2: 0, r3: 0, iomap: 104 });
static GDT: Global<[u64; 7]> = Global::new([0; 7]);
static IDT: Global<[Gate; 256]> =
    Global::new([Gate { lo: 0, sel: 0, ist: 0, attr: 0, mid: 0, hi: 0, zero: 0 }; 256]);
static DF_STACK: Global<Stack> = Global::new(Stack([0; 16384]));

extern "C" {
    static stub_table: [u64; 49];
}

/// Stack used when a trap arrives from user mode.
pub unsafe fn set_kernel_stack(top: u64) {
    TSS.get().rsp[0] = top;
}

/// Stop the kernel from executing (SMEP) or accessing (SMAP) user pages.
/// The kernel reaches user memory only through the identity map after a checked walk.
unsafe fn protect_user_pages() {
    let ebx = core::arch::x86_64::__cpuid_count(7, 0).ebx;
    let mut cr4: u64;
    asm!("mov {}, cr4", out(reg) cr4);
    if ebx & (1 << 7) != 0 {
        cr4 |= 1 << 20;
    }
    if ebx & (1 << 20) != 0 {
        cr4 |= 1 << 21;
    }
    asm!("mov cr4, {}", in(reg) cr4);
}

pub unsafe fn init() {
    protect_user_pages();
    let tss = TSS.get();
    tss.ist[0] = DF_STACK.get().0.as_ptr() as u64 + 16384;
    let base = tss as *mut Tss as u64;
    let limit = size_of::<Tss>() as u64 - 1;
    let gdt = GDT.get();
    *gdt = [
        0,
        0x00AF9A000000FFFF, // kernel code
        0x00CF92000000FFFF, // kernel data
        0x00AFFA000000FFFF, // user code
        0x00CFF2000000FFFF, // user data
        limit | (base & 0xff_ffff) << 16 | 0x89 << 40 | (base >> 24 & 0xff) << 56,
        base >> 32,
    ];
    let p = Ptr { limit: 55, base: gdt.as_ptr() as u64 };
    asm!("lgdt [{}]", in(reg) &p);
    // Reload CS with a far return, then data segments and the task register.
    asm!("push 0x08", "lea {t}, [rip + 2f]", "push {t}", "retfq", "2:",
         "mov ds, {d:x}", "mov es, {d:x}", "mov ss, {d:x}", "ltr {s:x}",
         t = out(reg) _, d = in(reg) 0x10u16, s = in(reg) 0x28u16);

    let idt = IDT.get();
    for (i, &h) in stub_table.iter().enumerate() {
        let v = if i == 48 { 0x80 } else { i };
        idt[v] = Gate {
            lo: h as u16,
            sel: KCODE as u16,
            ist: if v == 8 { 1 } else { 0 },
            attr: if v == 0x80 { 0xee } else { 0x8e }, // only 0x80 is callable from ring 3
            mid: (h >> 16) as u16,
            hi: (h >> 32) as u32,
            zero: 0,
        };
    }
    let p = Ptr { limit: (size_of::<[Gate; 256]>() - 1) as u16, base: idt.as_ptr() as u64 };
    asm!("lidt [{}]", in(reg) &p);

    // Remap PIC to vectors 32..48 and unmask only the timer.
    for (port, v) in [(0x20, 0x11), (0xa0, 0x11), (0x21, 32), (0xa1, 40), (0x21, 4), (0xa1, 2),
                      (0x21, 1), (0xa1, 1), (0x21, 0xfe), (0xa1, 0xff)] {
        outb(port, v);
    }
    let div: u16 = (1_193_182u32 / 1000) as u16; // 1 kHz
    outb(0x43, 0x36);
    outb(0x40, div as u8);
    outb(0x40, (div >> 8) as u8);
}
