# UIOS 0.2: kernel prototype (x86-64, QEMU only)

## Run
Needs Rust 1.91 with the `rust-src` component, `lld`, `objcopy` and `qemu-system-x86_64`
(Ubuntu 24.04: `apt install rustc-1.91 cargo-1.91 rust-1.91-src lld binutils qemu-system-x86`,
then put `/usr/lib/rust-1.91/bin` on PATH).

    cargo xtask test    # build, boot, check results
    cargo xtask run     # boot and show serial output

The first build may download crates that the Rust standard library itself depends on.
The kernel and user programs use no third-party crates.

## What exists
PVH boot into 64-bit mode; exception handling; frame allocator from the firmware memory map;
W^X page tables; kernel heap; per-process address spaces; preemptive round-robin scheduling;
SMEP/SMAP (when the CPU has them); x87/SIMD disabled; system calls; channels with bounded queues; handles with rights that can be moved and narrowed.

## Differences from the design document
- Boots through QEMU's PVH loader, not Limine. It will not boot on a physical PC.
- Serial output only; no framebuffer yet.
- Uses `int 0x80`, the legacy PIC and PIT. `syscall` and APIC come later.

## Known limitations
- Kernel is mapped in low memory and uses at most 1 GiB of RAM; both must change.
- Handles cannot be revoked once given. Kernel memory is not charged to processes.
- Single core. Global state relies on interrupts being off in the kernel.
- Processes are created only by the kernel; no create-channel or spawn system calls.
- Any send or close wakes every blocked process, which then retries.
- Handles sent in a loop across two or more channels can leak.
- Kernel stacks have no guard pages.
- One thread per process; no floating point or SIMD in user programs.
- `unsafe` code has had no independent review or fuzzing.

## Next (M5)
Initial RAM disk, init process, user-space serial driver (I/O port and interrupt
capabilities), and a shell.
