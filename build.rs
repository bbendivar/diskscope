//! Embeds the program icon and version details in the Windows executables.

fn main() {
    println!("cargo:rerun-if-changed=assets/diskscope.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/diskscope.ico");
        resource.set("FileDescription", "DiskScope");
        resource.set("ProductName", "DiskScope");
        if let Err(e) = resource.compile() {
            // The program works without an icon.
            println!("cargo:warning=no icon embedded: {e}");
        }
    }
}
