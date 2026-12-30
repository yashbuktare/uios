#![no_std]
#![no_main]
extern crate alloc;

#[macro_use]
mod io;
mod cpu;
mod mm;
mod object;
mod sync;
mod task;

use abi::*;
use alloc::{boxed::Box, vec, vec::Vec};
use object::*;
use task::{Frame, Sched};

core::arch::global_asm!(include_str!("boot.s"), options(att_syntax));
core::arch::global_asm!(include_str!("trap.s"), options(att_syntax));

static USER_IMAGE: &[u8] = include_bytes!(env!("UIOS_USER_BIN"));

extern "C" {
    fn probe_write(addr: u64) -> u32;
    static probe_insn: u8;
    static probe_fixup: u8;
    static __text_start: u8;
}

static BREAKPOINTS: sync::Global<u32> = sync::Global::new(0);
static FRAMES_BEFORE: sync::Global<usize> = sync::Global::new(0);

#[no_mangle]
extern "C" fn trap_handler(f: *mut Frame) -> *mut Frame {
    unsafe {
        let r = &mut *f;
        let cr2: u64;
        core::arch::asm!("mov {}, cr2", out(reg) cr2);
        let user = r.cs & 3 == 3;
        match r.vector {
            32 => {
                io::outb(0x20, 0x20);
                task::on_tick(f)
            }
            33..=47 => f, // spurious or masked IRQ
            0x80 if user => task::on_syscall(f),
            3 if !user => {
                *BREAKPOINTS.get() += 1;
                f
            }
            14 if !user && r.rip == &probe_insn as *const u8 as u64 => {
                r.rip = &probe_fixup as *const u8 as u64;
                f
            }
            v if user && v != 2 && v != 8 && v != 18 => task::on_user_fault(r, cr2),
            v => panic!("kernel exception {v} error {:#x} rip {:#x} cr2 {cr2:#x}", r.error, r.rip),
        }
    }
}

fn check(ok: bool, what: &str) {
    if !ok {
        panic!("check failed: {what}");
    }
    kprintln!("PASS {what}");
}

fn memory_tests() {
    let before = mm::free_frames();
    let frames: Vec<u64> = (0..1000).map(|_| mm::alloc_frame().unwrap()).collect();
    let mut sorted = frames.clone();
    sorted.sort_unstable();
    sorted.dedup();
    check(sorted.len() == 1000, "frames are unique");
    frames.into_iter().for_each(mm::free_frame);
    check(mm::free_frames() == before, "frames all returned");

    let mut live: Vec<Box<[u8]>> = Vec::new();
    for i in 0..2000usize {
        live.push(vec![i as u8; 1 + i * 37 % 300].into_boxed_slice());
        if i % 3 == 0 {
            let victim = live.swap_remove(i * 7 % live.len());
            assert!(victim.iter().all(|&b| b == victim[0]), "heap corruption");
        }
    }
    check(live.iter().all(|b| b.iter().all(|&x| x == b[0])), "heap stress keeps data intact");
    drop(live);
    check(vec![0u8; 900 * 1024].len() == 900 * 1024, "heap coalesces after stress");
}

#[no_mangle]
extern "C" fn kmain(start_info: u64) -> ! {
    io::init_serial();
    kprintln!("UIOS 0.1 booting");
    unsafe {
        cpu::init();
        mm::init_frames(start_info);
        mm::init_paging();
        mm::init_heap();
        kprintln!("memory: {} MiB free", mm::free_frames() / 256);

        core::arch::asm!("int3");
        check(*BREAKPOINTS.get() == 1, "breakpoint exception returns");
        check(probe_write(&__text_start as *const u8 as u64) == 1, "kernel code is read-only");
        check(probe_write(0) == 1, "null page is unmapped");
    }
    memory_tests();

    unsafe { *FRAMES_BEFORE.get() = mm::free_frames() };
    {
        let console = Handle { object: Object::Console, rights: R_WRITE };
        let (a, b) = End::pair();
        let chan = |e| Handle { object: Object::Channel(e), rights: R_ALL };
        task::spawn("server", USER_IMAGE, 0, vec![console.clone(), chan(a)]);
        let movable = Handle { object: Object::Console, rights: R_WRITE | R_TRANSFER };
        task::spawn("client", USER_IMAGE, 1, vec![movable, chan(b)]);
        task::spawn("spin-a", USER_IMAGE, 2, vec![console.clone()]);
        task::spawn("spin-b", USER_IMAGE, 2, vec![console.clone()]);
        task::spawn("intruder", USER_IMAGE, 3, vec![console.clone()]);
        task::spawn("code-writer", USER_IMAGE, 4, vec![console.clone()]);
        task::spawn("port-user", USER_IMAGE, 5, vec![console.clone()]);
        let movable = Handle { object: Object::Console, rights: R_WRITE | R_TRANSFER };
        let (end, peer) = End::pair();
        drop(peer);
        task::spawn("lonely", USER_IMAGE, 6, vec![movable, chan(end)]);
        task::spawn("float-user", USER_IMAGE, 7, vec![console]);
    }
    unsafe {
        // With a process mapped, the kernel itself must not be able to touch its pages.
        task::enter_space(0);
        check(probe_write(task::USTACK_TOP - 8) == 1, "kernel cannot touch user pages directly");
        mm::switch(mm::kernel_space());
        task::start()
    }
}

/// Runs once no process can make progress.
pub fn finish(s: &mut Sched) -> ! {
    let exit = |n: &str| s.tasks.iter().find(|t| t.name == n).unwrap().exit;
    check(s.tasks.iter().all(|t| t.state == task::State::Dead), "no process is stuck");
    check(["server", "client", "spin-a", "spin-b", "lonely"].iter().all(|n| exit(n) == Some(0)), "good processes exit cleanly");
    check(["intruder", "code-writer", "port-user", "float-user"].iter().all(|n| exit(n).is_none()), "bad processes are killed");
    check(s.tasks.iter().filter(|t| t.name.starts_with("spin")).all(|t| t.preempted > 0), "timer preempts busy processes");
    s.tasks = Vec::new();
    check(mm::free_frames() == unsafe { *FRAMES_BEFORE.get() }, "process memory fully reclaimed");
    kprintln!("UIOS: all tests passed");
    io::qemu_exit(0x10)
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    kprintln!("PANIC: {info}");
    io::qemu_exit(0x11)
}
