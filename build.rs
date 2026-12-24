#[cfg(windows)]
fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/skin/vibe.ico");
    // Checking another system's code from Windows needs no Windows icon.
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return Ok(());
    }
    winresource::WindowsResource::new()
        .set_icon("src/skin/vibe.ico")
        .set("ProductName", "Vibe")
        .set("FileDescription", "Vibe desktop music studio")
        .set("OriginalFilename", "Vibe-Windows-x64.exe")
        .set("InternalName", "Vibe")
        .compile()
}
#[cfg(not(windows))]
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
}
