//! Puts the app icon (assets/icon.ico) and version info into the Windows exe.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "MediaDrop Music");
        res.set("FileDescription", "MediaDrop Music");
        if let Err(e) = res.compile() {
            // A build without the Windows SDK's rc.exe still works, without the exe icon.
            println!("cargo:warning=no icon in the exe: {e}");
        }
    }
}
