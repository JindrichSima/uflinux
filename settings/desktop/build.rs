use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=data/icons");
    println!("cargo:rerun-if-changed=data/icons.gresource.xml");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("icons.gresource");
    let status = Command::new("glib-compile-resources")
        .args([
            "data/icons.gresource.xml",
            "--sourcedir=data/icons",
            "--target",
        ])
        .arg(output)
        .status()
        .expect("glib-compile-resources is required to build the desktop icons");
    assert!(status.success(), "Failed to compile desktop icons");
}
