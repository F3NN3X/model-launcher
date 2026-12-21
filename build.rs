//! Embeds the app icon (resource 1, which gpui loads for its windows) and the
//! version info. No manifest: gpui embeds its own, and a second one is a
//! duplicate-resource link error.

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon_with_id("assets/app.ico", "1")
        .set("ProductName", "Model Launcher")
        .set("FileDescription", "Model Launcher");
    if let Err(err) = res.compile() {
        // a missing resource compiler only costs the icon, not the build.
        println!("cargo:warning=app icon not embedded: {err}");
    }
}
