//! Test programs. The kernel picks a role at spawn time.
#![no_std]
#![no_main]
use abi::*;
use core::arch::asm;

unsafe fn sys(n: u64, a: u64, b: u64, c: u64, d: u64) -> i64 {
    let r: i64;
    asm!("int 0x80", inlateout("rax") n => r, in("rdi") a, in("rsi") b, in("rdx") c, in("r10") d);
    r
}
fn exit(code: u64) -> ! {
    unsafe { sys(SYS_EXIT, code, 0, 0, 0) };
    loop {}
}
fn print(con: u64, s: &str) {
    unsafe { sys(SYS_WRITE, con, s.as_ptr() as u64, s.len() as u64, 0) };
}
fn send(ch: u64, m: &[u8], h: u64) -> i64 {
    unsafe { sys(SYS_SEND, ch, m.as_ptr() as u64, m.len() as u64, h) }
}
fn recv(ch: u64, buf: &mut [u8], h: &mut u64) -> i64 {
    unsafe { sys(SYS_RECV, ch, buf.as_mut_ptr() as u64, buf.len() as u64, h as *mut u64 as u64) }
}
fn dup(h: u64, rights: u32) -> i64 {
    unsafe { sys(SYS_DUP, h, rights as u64, 0, 0) }
}
fn close(h: u64) -> i64 {
    unsafe { sys(SYS_CLOSE, h, 0, 0, 0) }
}
fn expect(con: u64, ok: bool, what: &str) {
    print(con, if ok { "PASS " } else { "FAIL " });
    print(con, what);
    print(con, "\n");
    if !ok {
        exit(1);
    }
}

#[no_mangle]
#[link_section = ".text.start"]
pub extern "C" fn _start(role: u64, con: u64, ch: u64) -> ! {
    let mut buf = [0u8; MSG_MAX];
    let mut got = NO_HANDLE;
    match role {
        // server: blocks on an empty channel, then receives a capability
        0 => {
            let n = recv(ch, &mut buf, &mut got);
            expect(con, n == 4 && &buf[..4] == b"ping" && got != NO_HANDLE, "message and handle arrive");
            expect(con, send(got, b"x", NO_HANDLE) == E_INVALID, "console handle is not a channel");
            print(got, "PASS received capability is usable\n");
            expect(con, send(ch, b"pong", NO_HANDLE) == 0, "reply sent");
            expect(con, recv(ch, &mut buf, &mut got) == E_PEER_CLOSED, "peer exit is reported");
        }
        // client
        1 => {
            let read_only = dup(ch, R_READ) as u64;
            expect(con, send(read_only, b"no", NO_HANDLE) == E_ACCESS, "missing right is refused");
            let more = dup(read_only, R_ALL);
            expect(con, more == E_ACCESS, "rights cannot be regained");
            expect(con, close(read_only) == 0 && close(read_only) == E_BAD_HANDLE, "stale handle is rejected");
            let gift = dup(con, R_ALL) as u64;
            expect(con, gift as i64 == E_ACCESS, "console cannot be copied without DUP");
            let bad = unsafe { sys(SYS_SEND, ch, 0x100000, 4, NO_HANDLE) };
            expect(con, bad == E_FAULT, "kernel pointer is refused");
            let msg = b"ping";
            print(con, "client: moving console capability to server\n");
            if send(ch, msg, con) != 0 {
                exit(2);
            }
            // The console has moved away, so this process can no longer print.
            if unsafe { sys(SYS_WRITE, con, msg.as_ptr() as u64, 4, 0) } != E_BAD_HANDLE {
                exit(3);
            }
            if recv(ch, &mut buf, &mut got) != 4 || &buf[..4] != b"pong" {
                exit(4);
            }
        }
        // spinner: never yields
        2 => {
            let mut x = 0u64;
            for i in 0..30_000_000u64 {
                x = core::hint::black_box(x.wrapping_add(i));
            }
            expect(con, x != 0, "spinner finished");
        }
        // intruder: forged handles, then a read of kernel memory
        3 => {
            let all_refused = (0..4096u64).filter(|&h| h != con).all(|h| close(h) == E_BAD_HANDLE);
            expect(con, all_refused, "forged handles are rejected");
            unsafe { core::ptr::read_volatile(0x100000 as *const u8) };
            expect(con, false, "kernel memory must be unreadable");
        }
        4 => {
            unsafe { core::ptr::write_volatile(_start as usize as *mut u8, 0x90) };
            expect(con, false, "code must be read-only");
        }
        // sender whose peer is gone: a failed transfer must leave its handle usable
        6 => {
            if send(ch, b"x", con) != E_PEER_CLOSED {
                exit(5);
            }
            if unsafe { sys(SYS_WRITE, con, b"".as_ptr() as u64, 0, 0) } != 0 {
                print(0, "");
                exit(6);
            }
            expect(con, true, "failed transfer keeps the handle");
        }
        // floating point state is not saved per process, so it must be unusable
        7 => {
            unsafe { asm!("fninit", "fld1") };
            expect(con, false, "x87 must be disabled");
        }
        _ => {
            unsafe { asm!("out dx, al", in("dx") 0xf4u16, in("al") 0x10u8) };
            expect(con, false, "port I/O must be denied");
        }
    }
    exit(0)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    exit(99)
}
