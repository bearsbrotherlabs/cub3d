use std::{env, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let version = Command::new(env::var_os("RUSTC").unwrap())
        .arg("--version")
        .output()
        .expect("query build compiler");
    println!(
        "cargo:rustc-env=CUB3D_RUSTC={}",
        String::from_utf8_lossy(&version.stdout).trim()
    );
}
