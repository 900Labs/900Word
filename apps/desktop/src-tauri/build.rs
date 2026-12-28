fn main() {
    tauri_build::build();

    // tauri-winres links the generated resources to package binaries only.
    // Our desktop examples also import TaskDialogIndirect and therefore need
    // the same Common Controls v6 manifest before Windows can enter main().
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
        // embed-resource selects its compiler by host, even for cross builds.
        let filename = if cfg!(all(windows, not(target_env = "msvc"))) {
            "libresource.a"
        } else {
            "resource.lib"
        };
        let resource = out.join(filename);
        assert!(resource.is_file(), "missing Tauri Windows resource");
        println!("cargo:rustc-link-arg-examples={}", resource.display());
    }
}
