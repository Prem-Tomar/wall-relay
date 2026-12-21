fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        panic!("This release of WallRelay targets macOS.");
    }
    println!("cargo:rerun-if-changed=macos/platform.m");
    cc::Build::new()
        .file("macos/platform.m")
        .flag("-fobjc-arc")
        .flag("-fblocks")
        .flag("-Wno-unused-parameter")
        .compile("wallrelay_macos");
    for fw in [
        "AppKit",
        "CoreGraphics",
        "ImageIO",
        "CoreServices",
        "UniformTypeIdentifiers",
        "OpenGL",
    ] {
        println!("cargo:rustc-link-lib=framework={fw}");
    }
}
