//! Puts the icon, the program's name and its licence into the Windows executable. Other systems need nothing.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=packaging/taskdeck.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("packaging/taskdeck.ico").set("FileDescription", "Taskdeck").set("ProductName", "Taskdeck");
        res.set("LegalCopyright", "\u{a9} 2026 Mohammad Owais, MIT License");
        if let Err(e) = res.compile() {
            panic!("cannot add the icon to the program: {e}");
        }
    }
}
