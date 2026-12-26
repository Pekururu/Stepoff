//! Gives the Windows executable its icon.
fn main() {
    println!("cargo:rerun-if-changed=assets/logo/stepoff.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        winresource::WindowsResource::new()
            .set_icon("assets/logo/stepoff.ico")
            .compile()
            .expect("embed the icon");
    }
}
