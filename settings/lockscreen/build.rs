fn main() {
    println!("cargo:rerun-if-changed=src/unlock.c");
    cc::Build::new().file("src/unlock.c").compile("unlock");
    println!("cargo:rustc-link-lib=pam");
}
