fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        println!("cargo:rerun-if-changed=app.ico");
        println!("cargo:rerun-if-changed=app.manifest");
        println!("cargo:rerun-if-changed=data/hijri_months.txt");

        let mut res = winresource::WindowsResource::new();
        res.set_icon("app.ico");
        res.set_manifest_file("app.manifest");
        res.compile()
            .expect("failed to compile Windows resources (rc.exe / manifest / icon)");
    }
}
