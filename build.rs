//! Embeds the application icon and version info (`assets/app.rc`) into the .exe.

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");

    #[cfg(windows)]
    {
        let pkg_version = |part: &str| std::env::var(format!("CARGO_PKG_VERSION_{part}")).unwrap();
        embed_resource::compile(
            "assets/app.rc",
            &[
                format!("VERSION_MAJOR={}", pkg_version("MAJOR")),
                format!("VERSION_MINOR={}", pkg_version("MINOR")),
                format!("VERSION_PATCH={}", pkg_version("PATCH")),
                format!(
                    "VERSION_STR=\"{}\"",
                    std::env::var("CARGO_PKG_VERSION").unwrap()
                ),
            ],
        )
        .manifest_required()
        .expect("failed to compile assets/app.rc");
    }
}
