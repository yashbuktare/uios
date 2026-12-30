fn main() {
    let d = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-arg=-T{d}/linker.ld");
    println!("cargo:rerun-if-changed=linker.ld");
    println!("cargo:rerun-if-env-changed=UIOS_USER_BIN");
    println!("cargo:rerun-if-changed={}", std::env::var("UIOS_USER_BIN").unwrap());
}
