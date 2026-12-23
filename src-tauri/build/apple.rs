use std::{env, path::PathBuf, process::Command};

pub fn compile() {
    println!("cargo:rerun-if-changed=macos");
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => panic!("unknown Mac CPU"),
    };
    let obj = dir.join("shell.o");
    let deployment = env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "10.15".into());
    assert!(Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "clang",
            "-fobjc-arc",
            "-fblocks",
            "-arch",
            arch
        ])
        .arg(format!("-mmacosx-version-min={deployment}"))
        .args(["-c", "macos/Shell.m", "-o"])
        .arg(&obj)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("xcrun")
        .args(["ar", "rcs"])
        .arg(dir.join("libops_shell.a"))
        .arg(obj)
        .status()
        .unwrap()
        .success());
    println!("cargo:rustc-link-search=native={}", dir.display());
    println!("cargo:rustc-link-lib=static=ops_shell");
    for framework in [
        "AppKit",
        "WebKit",
        "Quartz",
        "QuartzCore",
        "UserNotifications",
        "LocalAuthentication",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
