fn main() {
    println!("cargo:rerun-if-changed=src/password.c");
    cc::Build::new()
        .file("src/password.c")
        .compile("uflinux_password");
    println!("cargo:rustc-link-lib=pam");
    println!("cargo:rerun-if-changed=src/monitor/ddc.c");
    let lib = pkg_config::Config::new()
        .atleast_version("2.2.1")
        .cargo_metadata(false)
        .probe("ddcutil")
        .expect("libddcutil development files");
    cc::Build::new()
        .file("src/monitor/ddc.c")
        .includes(lib.include_paths)
        .compile("uflinux_ddc");
    for path in lib.link_paths {
        println!("cargo:rustc-link-search=native={}", path.display());
    }
    for name in lib.libs {
        println!("cargo:rustc-link-lib={name}");
    }
}
