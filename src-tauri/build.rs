#[path = "build/command_catalog.rs"]
mod command_catalog;

#[path = "build/apple.rs"]
mod apple;

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        apple::compile();
    }
    command_catalog::generate();
    tauri_build::build()
}
