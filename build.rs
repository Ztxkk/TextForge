//! Adds the icon and the version to the Windows program.

fn main() {
    println!("cargo:rerun-if-changed=assets/textforge.ico");
    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("assets/textforge.ico")
            .set("ProductName", "TextForge")
            .set("FileDescription", "TextForge")
            .set("CompanyName", env!("CARGO_PKG_AUTHORS"))
            .set("OriginalFilename", "textforge.exe")
            .set("LegalCopyright", "Copyright (c) 2026 ZTXk. MIT License.");
        resource.compile().expect("the resources of the program can be compiled");
    }
}
