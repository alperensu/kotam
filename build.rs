fn main() {
    println!("cargo:rerun-if-changed=assets/kotam.ico");
    println!("cargo:rerun-if-changed=Cargo.toml");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/kotam.ico")
            .set("ProductName", "Kotam")
            .set("OriginalFilename", "kotam.exe")
            .set("LegalCopyright", "Copyright (c) 2026 Kotam contributors")
            .compile()
            .expect("Windows resources could not be compiled");
    }
}
