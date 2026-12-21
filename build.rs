fn main() {
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("windows") => {
            #[cfg(windows)]
            windows_icon();
            return;
        }
        Ok("macos") => {}
        _ => panic!("WallRelay requires Windows or macOS."),
    }
    println!("cargo:rerun-if-changed=macos/platform.m");
    println!("cargo:rerun-if-changed=macos/video.m");
    cc::Build::new()
        .file("macos/platform.m")
        .file("macos/video.m")
        .flag("-fobjc-arc")
        .flag("-fblocks")
        .flag("-Wno-unused-parameter")
        .compile("wallrelay_macos");
    for fw in [
        "AppKit",
        "AVFoundation",
        "CoreMedia",
        "CoreVideo",
        "Carbon",
        "CoreGraphics",
        "ImageIO",
        "CoreServices",
        "UniformTypeIdentifiers",
        "OpenGL",
    ] {
        println!("cargo:rustc-link-lib=framework={fw}");
    }
}

// Package the same artwork Slint uses in the executable and notification area.
#[cfg(windows)]
fn windows_icon() {
    use resvg::{tiny_skia, usvg};
    println!("cargo:rerun-if-changed=ui/icons/logo.svg");
    println!("cargo:rerun-if-changed=windows/WallRelay.manifest");
    let tree =
        usvg::Tree::from_data(include_bytes!("ui/icons/logo.svg"), &Default::default()).unwrap();
    let sizes = [16, 24, 32, 48, 64, 256];
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut images = Vec::new();
    for size in sizes {
        let mut bitmap = tiny_skia::Pixmap::new(size, size).unwrap();
        let scale = size as f32 / tree.size().width();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut bitmap.as_mut(),
        );
        let pixels: Vec<_> = bitmap
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let p = pixel.demultiply();
                [p.red(), p.green(), p.blue(), p.alpha()]
            })
            .collect();
        let start = images.len();
        let mut png = png::Encoder::new(&mut images, size, size);
        png.set_color(png::ColorType::Rgba);
        png.write_header()
            .unwrap()
            .write_image_data(&pixels)
            .unwrap();
        ico.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend(((images.len() - start) as u32).to_le_bytes());
        ico.extend(((6 + sizes.len() * 16 + start) as u32).to_le_bytes());
    }
    ico.extend(images);
    let path = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("WallRelay.ico");
    std::fs::write(&path, ico).unwrap();
    winresource::WindowsResource::new()
        .set_manifest_file("windows/WallRelay.manifest")
        .set_icon(path.to_str().unwrap())
        .set("ProductName", "WallRelay")
        .set("FileDescription", "WallRelay")
        .compile()
        .unwrap();
}
