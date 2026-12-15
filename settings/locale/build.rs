fn main() {
    println!("cargo:rerun-if-changed=src/native.c");
    println!("cargo:rerun-if-changed=src/format.c");
    cc::Build::new()
        .files(["src/native.c", "src/format.c"])
        .compile("locale");
    for lib in ["icui18n", "icuuc", "xkbcommon"] {
        println!("cargo:rustc-link-lib={lib}");
    }
}
