fn main() {
    println!("cargo:rerun-if-changed=vendor/minacalc");

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .define("STANDALONE_CALC", None)
        .include("vendor/minacalc")
        .include("vendor/minacalc/MinaCalc")
        .file("vendor/minacalc/MinaCalc/MinaCalc.cpp")
        .file("vendor/minacalc/api.cpp")
        .warnings(false);

    // gcc 9 understands c++2a, not c++20. MSVC wants /std:c++20.
    if build.get_compiler().is_like_msvc() {
        build.std("c++20");
    } else if build.is_flag_supported("-std=c++20").unwrap_or(false) {
        build.flag("-std=c++20");
    } else {
        build.flag("-std=c++2a");
    }

    build.compile("minacalc");

    embed_windows_icon();
}

/// Explorer reads the program icon from the executable's resources, not from
/// the window icon the app sets at runtime.
fn embed_windows_icon() {
    const ICON: &str = "assets/logo/logo-square-color.ico";
    println!("cargo:rerun-if-changed={ICON}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon(ICON);
    res.compile().expect("embed the Windows program icon");
}
