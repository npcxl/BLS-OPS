#[path = "build/apple.rs"]
mod apple;

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        apple::compile();
    }
    tauri_build::build()
}
