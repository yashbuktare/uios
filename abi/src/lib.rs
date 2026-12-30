//! System call ABI shared by the kernel and user space.
//! Call: `int 0x80`, rax = number, rdi/rsi/rdx/r10 = arguments, rax = result.
#![no_std]
pub const SYS_EXIT: u64 = 0; // (code)
pub const SYS_WRITE: u64 = 1; // (console, ptr, len)
pub const SYS_SEND: u64 = 2; // (channel, ptr, len, handle_to_move | NO_HANDLE)
pub const SYS_RECV: u64 = 3; // (channel, ptr, cap, out_handle_ptr) -> len
pub const SYS_CLOSE: u64 = 4; // (handle)
pub const SYS_DUP: u64 = 5; // (handle, rights) -> handle

pub const NO_HANDLE: u64 = u64::MAX;
pub const MSG_MAX: usize = 64;

pub const R_READ: u32 = 1;
pub const R_WRITE: u32 = 2;
pub const R_DUP: u32 = 4;
pub const R_TRANSFER: u32 = 8;
pub const R_ALL: u32 = 15;

pub const E_BAD_HANDLE: i64 = -1;
pub const E_ACCESS: i64 = -2;
pub const E_FAULT: i64 = -3;
pub const E_INVALID: i64 = -4;
pub const E_FULL: i64 = -5;
pub const E_PEER_CLOSED: i64 = -6;
pub const E_NO_SYSCALL: i64 = -7;
