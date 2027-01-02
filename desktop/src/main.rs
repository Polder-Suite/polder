#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! One window with three webviews: our own title bar, a rail to switch between
//! installations, and the installation itself. The screens and the sign-in of an installation are its
//! own, and its pages cannot call into the app.

mod list;
mod server;

use std::{fs, io::ErrorKind, path::PathBuf};

use list::Servers;
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, Url, WebviewBuilder, WebviewUrl, Window,
    WindowEvent, window::WindowBuilder,
};

const TITLE_HEIGHT: f64 = 40.0;
const RAIL_WIDTH: f64 = 64.0;

/// Where Tauri serves the bundled page that asks for an address.
const START: &str = if cfg!(windows) {
    "http://tauri.localhost/index.html"
} else {
    "tauri://localhost/index.html"
};

fn servers_file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    Ok(dir.join("servers.txt"))
}

fn load(app: &AppHandle) -> Servers {
    match servers_file(app).map(fs::read_to_string) {
        Ok(Ok(text)) => Servers::read(&text),
        Ok(Err(error)) if error.kind() == ErrorKind::NotFound => Servers::first_run(),
        _ => Servers::default(),
    }
}

fn save(app: &AppHandle, servers: &Servers) -> Result<(), String> {
    let file = servers_file(app)?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::write(file, servers.write()).map_err(|e| e.to_string())
}

/// Shows an address next to the rail and lets the rail redraw itself.
fn show(app: &AppHandle, url: Url) -> Result<(), String> {
    if let Some(content) = app.get_webview("content") {
        content.navigate(url).map_err(|e| e.to_string())?;
    }
    redraw(app)
}

/// Tells the title bar and the rail that the servers changed.
fn redraw(app: &AppHandle) -> Result<(), String> {
    for label in ["title", "rail"] {
        if let Some(webview) = app.get_webview(label) {
            webview.eval("draw()").map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn show_start(app: &AppHandle) -> Result<(), String> {
    show(app, Url::parse(START).map_err(|e| e.to_string())?)
}

#[derive(Clone, serde::Serialize)]
struct List {
    all: Vec<String>,
    current: Option<String>,
}

#[tauri::command]
fn list_servers(app: AppHandle) -> List {
    let Servers { all, current } = load(&app);
    List { all, current }
}

#[tauri::command]
fn open_server(app: AppHandle, address: String) -> Result<(), String> {
    let url = server::parse(&address)?;
    let mut servers = load(&app);
    servers.open(url.as_str());
    save(&app, &servers)?;
    show(&app, url)
}

/// Shows the question for an address, with no server marked as open.
#[tauri::command]
fn add_server(app: AppHandle) -> Result<(), String> {
    let mut servers = load(&app);
    servers.current = None;
    save(&app, &servers)?;
    show_start(&app)
}

#[tauri::command]
fn remove_server(app: AppHandle, address: String) -> Result<(), String> {
    let mut servers = load(&app);
    let was_open = servers.current.as_deref() == Some(address.as_str());
    servers.remove(&address);
    save(&app, &servers)?;
    if was_open {
        return show_start(&app);
    }
    redraw(&app)
}

/// Keeps the title bar and the rail at their size and gives the server the rest.
fn layout(window: &Window) -> tauri::Result<()> {
    let size = window
        .inner_size()?
        .to_logical::<f64>(window.scale_factor()?);
    for webview in window.webviews() {
        let below = (size.height - TITLE_HEIGHT).max(0.0);
        let (x, y, width, height) = match webview.label() {
            "title" => (0.0, 0.0, size.width, TITLE_HEIGHT),
            "rail" => (0.0, TITLE_HEIGHT, RAIL_WIDTH, below),
            _ => (
                RAIL_WIDTH,
                TITLE_HEIGHT,
                (size.width - RAIL_WIDTH).max(0.0),
                below,
            ),
        };
        webview.set_position(LogicalPosition::new(x, y))?;
        webview.set_size(LogicalSize::new(width, height))?;
    }
    Ok(())
}

fn main() -> tauri::Result<()> {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            list_servers,
            open_server,
            add_server,
            remove_server
        ])
        .setup(|app| {
            let window = WindowBuilder::new(app, "main")
                .title("Polder Suite")
                .decorations(false)
                .inner_size(1200.0, 800.0)
                .min_inner_size(480.0, 360.0)
                .build()?;
            let first = load(app.handle())
                .current
                .and_then(|address| server::parse(&address).ok())
                .map_or_else(
                    || WebviewUrl::App("index.html".into()),
                    WebviewUrl::External,
                );
            // layout() below gives all three their real size.
            window.add_child(
                WebviewBuilder::new("title", WebviewUrl::App("title.html".into())),
                LogicalPosition::new(0.0, 0.0),
                LogicalSize::new(1200.0, TITLE_HEIGHT),
            )?;
            window.add_child(
                WebviewBuilder::new("rail", WebviewUrl::App("rail.html".into())),
                LogicalPosition::new(0.0, 0.0),
                LogicalSize::new(RAIL_WIDTH, 800.0),
            )?;
            window.add_child(
                WebviewBuilder::new("content", first),
                LogicalPosition::new(RAIL_WIDTH, 0.0),
                LogicalSize::new(1200.0 - RAIL_WIDTH, 800.0),
            )?;
            layout(&window)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if matches!(
                event,
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }
            ) && let Err(error) = layout(window)
            {
                eprintln!("could not resize the window: {error}");
            }
        })
        .run(tauri::generate_context!())
}
