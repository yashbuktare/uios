use core::arch::asm;
use core::fmt::{self, Write};

pub unsafe fn outb(port: u16, v: u8) {
    asm!("out dx, al", in("dx") port, in("al") v, options(nomem, nostack));
}
unsafe fn inb(port: u16) -> u8 {
    let v: u8;
    asm!("in al, dx", out("al") v, in("dx") port, options(nomem, nostack));
    v
}

const COM1: u16 = 0x3f8;

pub fn init_serial() {
    unsafe {
        for (off, v) in [(1, 0), (3, 0x80), (0, 1), (1, 0), (3, 3), (2, 0xc7)] {
            outb(COM1 + off, v);
        }
    }
}

pub struct Serial;
impl Serial {
    pub fn bytes(&mut self, s: &[u8]) {
        for &b in s {
            unsafe {
                while inb(COM1 + 5) & 0x20 == 0 {}
                outb(COM1, b);
            }
        }
    }
}
impl Write for Serial {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.bytes(s.as_bytes());
        Ok(())
    }
}

#[macro_export]
macro_rules! kprintln {
    ($($t:tt)*) => {{ use core::fmt::Write; let _ = writeln!($crate::io::Serial, $($t)*); }};
}

/// Exit QEMU via isa-debug-exit. Process exit status is (code << 1) | 1.
pub fn qemu_exit(code: u8) -> ! {
    unsafe {
        outb(0xf4, code);
        loop {
            asm!("cli", "hlt");
        }
    }
}
