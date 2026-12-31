fn main() {
    match std::env::var("CARGO_CFG_TARGET_OS").unwrap().as_str() {
        "macos" => {
            println!("cargo:rerun-if-changed=native/view.m");
            println!("cargo:rerun-if-changed=native/thumbnail.m");
            cc::Build::new()
                .file("native/view.m")
                .file("native/thumbnail.m")
                .flag("-fobjc-arc")
                .flag("-fblocks")
                .compile("ipfsviewer");
            for f in [
                "AppKit",
                "WebKit",
                "Foundation",
                "ImageIO",
                "AVFoundation",
                "CoreMedia",
                "CoreGraphics",
            ] {
                println!("cargo:rustc-link-lib=framework={f}")
            }
        }
        "linux" => {
            println!("cargo:rerun-if-changed=native/view.c");
            println!("cargo:rerun-if-changed=native/picker.c");
            let lib = pkg_config::Config::new()
                .cargo_metadata(false)
                .probe("webkit2gtk-4.1")
                .expect("Install libwebkit2gtk-4.1-dev");
            cc::Build::new()
                .includes(lib.include_paths)
                .file("native/view.c")
                .file("native/picker.c")
                .compile("ipfsviewer");
            pkg_config::probe_library("webkit2gtk-4.1").unwrap();
        }
        _ => {}
    }
}
