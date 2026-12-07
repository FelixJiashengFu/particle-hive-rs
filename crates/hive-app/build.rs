fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "Particle HIVE RS");
        res.set(
            "FileDescription",
            "GPU Force-Field & Molecular Dynamics Studio",
        );
        res.compile()
            .expect("Failed to compile Windows icon resource");
    }
}
