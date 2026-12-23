fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/listener_macos.c");
        cc::Build::new()
            .file("src/listener_macos.c")
            .compile("listener");
    }
}
