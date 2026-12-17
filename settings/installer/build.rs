fn main() {
    println!("cargo::rustc-check-cfg=cfg(uflinux_adwaita)");
    println!("cargo::rustc-check-cfg=cfg(uflinux_setup)");
    println!("cargo::rustc-cfg=uflinux_adwaita");
    println!("cargo::rustc-cfg=uflinux_setup");
}
