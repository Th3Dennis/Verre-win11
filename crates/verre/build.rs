#[cfg(windows)]
fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=verre.ico");
    winresource::WindowsResource::new()
        .set_icon("verre.ico")
        .set("FileDescription", "Verre")
        .set("ProductName", "Verre")
        .compile()
}

#[cfg(not(windows))]
fn main() {}
