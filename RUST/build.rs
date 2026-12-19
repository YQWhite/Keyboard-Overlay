fn main() {
    println!("cargo:rerun-if-changed=assets/keyloom.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/keyloom.ico");
        resource.set_manifest_file("assets/app.manifest");
        resource.set("ProductName", "Keyloom 键流");
        resource.set("FileDescription", "Keyloom Native Keyboard Overlay");
        resource.set("LegalCopyright", "MIT licensed");
        resource
            .compile()
            .expect("Windows resource compilation failed");
    }
}
