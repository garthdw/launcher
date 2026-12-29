fn main() -> Result<(), pkg_config::Error> {
    println!("cargo::rerun-if-changed=src/view.cpp");
    println!("cargo::rerun-if-changed=src/view.h");
    let qt = pkg_config::Config::new()
        .atleast_version("6.8")
        .probe("Qt6Widgets")?;
    cc::Build::new()
        .cpp(true)
        .std("c++20")
        .file("src/view.cpp")
        .includes(&qt.include_paths)
        // Neither ships a pkg-config file.
        .include("/usr/include/KF6/KWindowSystem")
        .flag("-fno-exceptions")
        .flag("-Wno-deprecated-declarations")
        .compile("view");
    println!("cargo::rustc-link-lib=LayerShellQtInterface");
    println!("cargo::rustc-link-lib=KF6WindowSystem");
    // After the view, which uses it.
    for library in &qt.libs {
        println!("cargo::rustc-link-lib={library}");
    }
    pkg_config::probe_library("wayland-client")?;
    Ok(())
}
