fn main() {
    // The simple Pulse client, by its SONAME. The dev symlink and headers are not installed.
    #[cfg(target_os = "linux")]
    println!("cargo:rustc-link-lib=dylib:+verbatim=libpulse-simple.so.0");
    tauri_build::build()
}
