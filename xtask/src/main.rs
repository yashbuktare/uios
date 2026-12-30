//! `cargo xtask run|test`
use std::process::{exit, Command};

fn run(c: &mut Command) {
    let ok = c.status().expect("failed to start tool").success();
    if !ok {
        exit(1);
    }
}

fn build(pkg: &str, user_bin: Option<&std::path::Path>) {
    let mut c = Command::new("cargo");
    c.args(["build", "--release", "-p", pkg, "--target", "x86_64-unknown-none"])
        .args(["-Zbuild-std=core,alloc", "-Zbuild-std-features=compiler-builtins-mem"])
        .env("RUSTC_BOOTSTRAP", "1"); // build-std on the pinned stable compiler
    if let Some(p) = user_bin {
        c.env("UIOS_USER_BIN", p);
    }
    run(&mut c);
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "test".into());
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::env::set_current_dir(root).unwrap();
    let out = root.join("target/x86_64-unknown-none/release");
    build("user", None);
    let bin = out.join("user.bin");
    run(Command::new("objcopy").args(["-O", "binary"]).arg(out.join("user")).arg(&bin));
    build("kernel", Some(&bin));

    let mut q = Command::new("timeout");
    q.args(["60", "qemu-system-x86_64", "-cpu", "max", "-m", "128M", "-display", "none", "-serial", "stdio", "-no-reboot"])
        .args(["-device", "isa-debug-exit,iobase=0xf4,iosize=0x04", "-kernel"])
        .arg(out.join("kernel"));
    if mode == "run" {
        q.status().unwrap();
        return;
    }
    let o = q.output().expect("qemu");
    let log = String::from_utf8_lossy(&o.stdout);
    print!("{log}{}", String::from_utf8_lossy(&o.stderr));
    let passed = o.status.code() == Some(33) && !log.contains("FAIL") && log.contains("all tests passed");
    println!("result: {} (qemu status {:?})", if passed { "PASSED" } else { "FAILED" }, o.status.code());
    exit(if passed { 0 } else { 1 });
}
