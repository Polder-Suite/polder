use std::{fs, io, path::Path};

/// The start page looks like the web screens, so it takes their colours, fonts
/// and logo instead of keeping its own copies.
const THEME: &[(&str, &str)] = &[
    ("../web/ui/src/tokens.css", "ui/theme/tokens.css"),
    (
        "../web/ui/src/fonts/Figtree-Variable.woff2",
        "ui/theme/fonts/Figtree-Variable.woff2",
    ),
    (
        "../web/ui/src/fonts/IBMPlexMono-Medium.woff2",
        "ui/theme/fonts/IBMPlexMono-Medium.woff2",
    ),
    ("../assets/icon.svg", "ui/theme/logo.svg"),
];

fn copy_theme() -> io::Result<()> {
    fs::create_dir_all("ui/theme/fonts")?;
    for (from, to) in THEME {
        println!("cargo:rerun-if-changed={from}");
        fs::copy(Path::new(from), to)?;
    }
    Ok(())
}

fn main() {
    copy_theme().expect("failed to copy the theme of the web screens");
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "list_servers",
            "open_server",
            "add_server",
            "rename_server",
            "remove_server",
            "open_dialog",
            "close_dialog",
        ]),
    ))
    .expect("failed to run the Tauri build script");
}
