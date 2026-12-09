//! On Windows, build the app icon (`packaging/icons/monk.ico`) into
//! `monk-app.exe`, so Explorer, the taskbar and the installer's shortcuts
//! show it. Elsewhere the packages carry the icon as files.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=packaging/icons/monk.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("packaging/icons/monk.ico");
        if let Err(e) = res.compile() {
            panic!("cannot build the icon into monk-app.exe: {e}");
        }
    }
}
