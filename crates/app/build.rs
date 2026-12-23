use std::{env, error::Error};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=exeplain.manifest");
    println!("cargo::rerun-if-changed=exeplain.ico");
    if env::var("CARGO_CFG_TARGET_OS")? == "windows" {
        winresource::WindowsResource::new()
            .set_icon("exeplain.ico")
            .set_manifest_file("exeplain.manifest")
            .set("ProductName", "Exeplain")
            .set("FileDescription", "Exeplain")
            .compile()?;
    }
    Ok(())
}
