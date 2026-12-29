const SOURCES: [&str; 2] = ["src/toolkit.cpp", "src/view.cpp"];
const HEADERS: [&str; 2] = ["src/toolkit.h", "src/view.h"];

/// The folders of `/usr/include/KF6` the view includes from, itself or through another.
const KDE_HEADERS: [&str; 6] = [
    "KConfigCore",
    "KCoreAddons",
    "KIO",
    "KIOGui",
    "KService",
    "KWindowSystem",
];

const KDE_LIBRARIES: [&str; 5] = [
    "LayerShellQtInterface",
    "KF6CoreAddons",
    "KF6KIOGui",
    "KF6Service",
    "KF6WindowSystem",
];

fn main() -> Result<(), pkg_config::Error> {
    for file in SOURCES.iter().chain(&HEADERS) {
        println!("cargo::rerun-if-changed={file}");
    }
    let qt = pkg_config::Config::new()
        .atleast_version("6.8")
        .probe("Qt6Widgets")?;
    cc::Build::new()
        .cpp(true)
        .std("c++20")
        .files(SOURCES)
        .includes(&qt.include_paths)
        // KDE's libraries ship no pkg-config files.
        .includes(KDE_HEADERS.map(|folder| format!("/usr/include/KF6/{folder}")))
        .flag("-fno-exceptions")
        .flag("-Wno-deprecated-declarations")
        .compile("view");
    for library in KDE_LIBRARIES {
        println!("cargo::rustc-link-lib={library}");
    }
    // After the view, which uses it.
    for library in &qt.libs {
        println!("cargo::rustc-link-lib={library}");
    }
    Ok(())
}
