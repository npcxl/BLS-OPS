// Prevents an extra console window on Windows builds.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() {
    if let Err(error) = rust_ops_app::run() {
        eprintln!("BLS-OPS 启动失败: {error:#}");
        std::process::exit(1);
    }
}
