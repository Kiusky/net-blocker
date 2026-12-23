fn main() {
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("windows") {
        let out = std::env::var("OUT_DIR").unwrap();
        let res = format!("{}/app.res", out);
        let status = std::process::Command::new("x86_64-w64-mingw32-windres")
            .args(["resources/app.rc", "-O", "coff", "-o", &res])
            .status()
            .expect("windres");
        assert!(status.success(), "windres failed");
        println!("cargo:rustc-link-arg={}", res);
        println!("cargo:rerun-if-changed=resources/app.rc");
        println!("cargo:rerun-if-changed=resources/net-blocker.ico");
    }
}
