fn main() {
    // The simple Pulse client, by its SONAME. The dev symlink and headers are not installed.
    // The target's OS, not the build machine's: a build script's own cfg is the build machine.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-lib=dylib:+verbatim=libpulse-simple.so.0");
    }
    tauri_build::build()
}
