//! Puts deckd's logo and name into the exe (Explorer, Task Manager, window, taskbar).
fn main() {
    println!("cargo:rerun-if-changed=assets/deckd.ico");
    println!("cargo:rerun-if-changed=assets/deckd-off.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon_with_id("assets/deckd.ico", "1")
        .set_icon_with_id("assets/deckd-off.ico", "2")
        // Task Manager shows this as the process name.
        .set("FileDescription", "deckd")
        .set("ProductName", "deckd");
    res.compile().expect("exe resources");
}
