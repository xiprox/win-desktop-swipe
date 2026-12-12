//! Gives win-desktop-swipe.exe its icon as resource 1, the icon Explorer shows and the one GPUI loads
//! for its window class. GPUI's own resource is a manifest, so the two don't collide.

fn main() {
    println!("cargo:rerun-if-changed=icons/app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || !cfg!(windows) {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("icons/app.ico")
        .set("FileDescription", "Windows Desktop Swipe")
        .set("ProductName", "Windows Desktop Swipe");
    resource
        .compile()
        .expect("the icon should compile with the Windows SDK's rc.exe");
}
