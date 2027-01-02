#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! A window on one Polder Suite installation. The screens and the sign-in are
//! those of the server.

mod server;

use std::{fs, path::PathBuf};

use tauri::{
    AppHandle, Manager, Url, WebviewWindow,
    menu::{Menu, MenuItem, Submenu},
};

/// Where Tauri serves the bundled start page. The window cannot be asked for it
/// during setup, when it is still blank.
const START: &str = if cfg!(windows) {
    "http://tauri.localhost/"
} else {
    "tauri://localhost/"
};

fn server_file(app: &AppHandle) -> tauri::Result<PathBuf> {
    Ok(app.path().app_config_dir()?.join("server.txt"))
}

#[tauri::command]
fn saved_server(app: AppHandle) -> Option<String> {
    fs::read_to_string(server_file(&app).ok()?).ok()
}

#[tauri::command]
fn open_server(app: AppHandle, window: WebviewWindow, address: String) -> Result<(), String> {
    let url = server::parse(&address)?;
    let file = server_file(&app).map_err(|e| e.to_string())?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::write(file, url.as_str()).map_err(|e| e.to_string())?;
    window.navigate(url).map_err(|e| e.to_string())
}

fn main() -> tauri::Result<()> {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![saved_server, open_server])
        .menu(|app| {
            let change = MenuItem::with_id(app, "change", "Change server", true, None::<&str>)?;
            let server = Submenu::with_items(app, "Server", true, &[&change])?;
            Menu::with_items(app, &[&server])
        })
        .setup(|app| {
            if let Some(window) = app.get_webview_window("main") {
                // A saved server opens at once. The start page stays for changing it.
                if let Some(url) = saved_server(app.handle().clone())
                    .and_then(|address| server::parse(&address).ok())
                {
                    window.navigate(url)?;
                }
            }
            Ok(())
        })
        .on_menu_event(|app, event| {
            if event.id() == "change"
                && let Some(window) = app.get_webview_window("main")
                && let Ok(start) = Url::parse(START)
                && let Err(error) = window.navigate(start)
            {
                eprintln!("could not open the start page: {error}");
            }
        })
        .run(tauri::generate_context!())
}
