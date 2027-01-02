//! The desktop shell (northstar §24.2, ADR-0031). It owns only what a web page
//! cannot do: the window, the native folder picker and single-instance
//! handling. It finds the running daemon through `run/api.json`, or starts the
//! `daemon` binary that sits next to it, and hands the page the WebSocket URL
//! and session token before any script runs. All features live in the daemon
//! and are reached over JSON-RPC (D-093).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

mod frame;
mod menus;
mod updates;

use core_settings::Paths;
use serde_json::{Value, json};
use tauri::{Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

/// How long a freshly started daemon may take to publish its endpoint.
const START_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug)]
struct Endpoint {
    url: String,
    token: String,
}

fn read_endpoint(file: &Path) -> Option<Endpoint> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
    Some(Endpoint {
        url: v.get("url")?.as_str()?.to_owned(),
        token: v.get("token")?.as_str()?.to_owned(),
    })
}

/// The daemon answers on its loopback port.
fn reachable(url: &str) -> bool {
    url.strip_prefix("ws://")
        .and_then(|rest| rest.split('/').next())
        .and_then(|addr| addr.parse::<SocketAddr>().ok())
        .is_some_and(|a| TcpStream::connect_timeout(&a, Duration::from_millis(300)).is_ok())
}

fn daemon_binary() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "daemon.exe"
    } else {
        "daemon"
    };
    let bin = std::env::current_exe().ok()?.with_file_name(name);
    bin.exists().then_some(bin)
}

/// Attach to a running daemon, or start one and wait for its endpoint.
fn attach_or_start(paths: &Paths) -> Result<Endpoint, String> {
    let file = paths.run.join("api.json");
    if let Some(ep) = read_endpoint(&file).filter(|ep| reachable(&ep.url)) {
        return Ok(ep);
    }
    let bin = daemon_binary().ok_or("the daemon binary is not installed next to the shell")?;
    // A stale endpoint from a daemon that is gone.
    let _ = std::fs::remove_file(&file);
    let start = || {
        Command::new(&bin)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot start the daemon at {}: {e}", bin.display()))
    };
    let mut child = start()?;
    let started = Instant::now();
    while started.elapsed() < START_TIMEOUT {
        if let Some(ep) = read_endpoint(&file).filter(|ep| reachable(&ep.url)) {
            return Ok(ep);
        }
        // It ends at once while an earlier one is still closing: try again.
        if matches!(child.try_wait(), Ok(Some(_))) {
            std::thread::sleep(Duration::from_millis(250));
            child = start()?;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    Err(format!(
        "the daemon did not start within {} s",
        START_TIMEOUT.as_secs()
    ))
}

/// What the page that is loaded was given (ADR-0148).
#[derive(Default)]
struct Page {
    /// The port its policy lets it talk to.
    port: AtomicU16,
    /// The token it has already.
    token: Mutex<Option<String>>,
}

impl Page {
    /// A page is loaded: it may talk to this port, and has no token yet.
    fn opens(&self, port: u16) {
        self.port.store(port, Ordering::SeqCst);
        *self.token.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// The endpoint, once for each page and daemon; nothing when the page has it.
    fn give(&self, ep: &Endpoint) -> Value {
        if port_of(&ep.url) != Some(self.port.load(Ordering::SeqCst)) {
            return json!({ "moved": true });
        }
        let mut had = self.token.lock().unwrap_or_else(PoisonError::into_inner);
        if had.as_deref() == Some(&ep.token) {
            return Value::Null;
        }
        *had = Some(ep.token.clone());
        json!({ "url": ep.url, "token": ep.token })
    }
}

fn port_of(url: &str) -> Option<u16> {
    url.rsplit(':').next()?.parse().ok()
}

/// The daemon's port in place of any: the page reaches nothing else.
fn only_port(policy: &str, port: u16) -> String {
    policy.replace("ws://127.0.0.1:*", &format!("ws://127.0.0.1:{port}"))
}

/// Whether the window may go there: to the app itself, and nowhere else.
/// Pages of the web open in the person's browser (`open_web`).
fn is_app(url: &tauri::Url) -> bool {
    match (url.scheme(), url.host_str()) {
        ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost")) => true,
        ("http", Some("localhost")) => cfg!(dev),
        _ => false,
    }
}

/// The current daemon endpoint, starting the daemon if it is not running. The
/// page calls this at its start, and when its connection stays down (OS-level
/// process control, D-093), so a restarted daemon heals without relaunching
/// the window.
#[tauri::command]
fn daemon_endpoint(page: State<'_, Page>) -> Result<Value, String> {
    // The page must not bring back the daemon that is just ending.
    if RESTARTING.load(Ordering::SeqCst) {
        return Err("restarting".to_owned());
    }
    let paths = Paths::resolve().map_err(|e| e.to_string())?;
    Ok(page.give(&attach_or_start(&paths)?))
}

static RESTARTING: AtomicBool = AtomicBool::new(false);
/// How long the daemon may take to end what it runs.
const STOP_TIMEOUT: Duration = Duration::from_secs(40);

/// Whether a daemon runs: it holds its lock until its very end.
fn daemon_lives(paths: &Paths) -> bool {
    std::fs::File::open(paths.run.join("daemon.lock")).is_ok_and(|f| f.try_lock().is_err())
}

/// Starts the app anew once the daemon has ended, which the page asks of it
/// (`kernel.stop`) after calling this. One that does not end stays, and the new
/// window is given to it.
#[tauri::command]
fn restart_app(app: tauri::AppHandle) -> Result<(), String> {
    let paths = Paths::resolve().map_err(|e| e.to_string())?;
    if RESTARTING.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    std::thread::spawn(move || {
        let asked = Instant::now();
        while daemon_lives(&paths) && asked.elapsed() < STOP_TIMEOUT {
            std::thread::sleep(Duration::from_millis(50));
        }
        app.request_restart();
    });
    Ok(())
}

/// Whether an address is one for the person's browser: the web and nothing else.
fn is_web(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://"))
        && url.len() < 4096
        && url
            .chars()
            .all(|c| c.is_ascii_graphic() && !"\"'`<>\\^{|}".contains(c))
}

/// Opens a web page in the person's own browser.
#[tauri::command]
fn open_web(url: String) -> Result<(), String> {
    if !is_web(&url) {
        return Err("Only web pages are opened this way.".to_owned());
    }
    let (program, before): (&str, &[&str]) = match std::env::consts::OS {
        "macos" => ("open", &[]),
        // Not `cmd /c start`: it would read `&` in an address as a command.
        "windows" => ("rundll32", &["url.dll,FileProtocolHandler"]),
        _ => ("xdg-open", &[]),
    };
    let mut child = std::process::Command::new(program)
        .args(before)
        .arg(&url)
        .spawn()
        .map_err(|e| format!("Could not open the browser: {e}"))?;
    // Some of them stay until the browser closes.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The system clipboard, kept open: on Linux its text is gone when it closes.
#[derive(Default)]
struct Clip(Mutex<Option<arboard::Clipboard>>);

impl Clip {
    fn with<T>(
        &self,
        run: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
    ) -> Result<T, String> {
        let say = |e: arboard::Error| format!("The clipboard cannot be used: {e}");
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let clip = match held.take() {
            Some(c) => c,
            None => arboard::Clipboard::new().map_err(say)?,
        };
        run(held.insert(clip)).map_err(say)
    }

    fn files(&self) -> Result<Vec<PathBuf>, String> {
        self.with(|c| match c.get().file_list() {
            Err(arboard::Error::ContentNotAvailable) => Ok(Vec::new()),
            other => other,
        })
    }

    fn text(&self) -> Result<String, String> {
        self.with(|c| match c.get_text() {
            // Empty, or a picture.
            Err(arboard::Error::ContentNotAvailable) => Ok(String::new()),
            other => other,
        })
    }
}

/// Copies text. The page itself may do so only in the moment of a click, not
/// once an answer it waited for is there.
#[tauri::command]
fn copy_text(clip: State<'_, Clip>, text: String) -> Result<(), String> {
    clip.with(|c| c.set_text(text))
}

/// A name for a file, never a path.
fn file_name(name: &str) -> String {
    let own: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
                '-'
            } else {
                c
            }
        })
        .take(120)
        .collect();
    match own.trim_matches(['.', ' ']) {
        "" => "output.log".to_owned(),
        n => n.to_owned(),
    }
}

/// Asks where to save a text and writes it there. The place comes from the
/// person alone, never from the page; nothing when they changed their mind.
#[tauri::command]
async fn save_text(
    app: tauri::AppHandle,
    name: String,
    text: String,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let work = move || {
        let Some(place) = app
            .dialog()
            .file()
            .set_file_name(file_name(&name))
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let path = place.into_path().map_err(|e| e.to_string())?;
        std::fs::write(&path, text).map_err(|e| format!("It could not be saved: {e}"))?;
        Ok(Some(path.display().to_string()))
    };
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
}

/// Places the person chose in a dialog, and nothing was put there yet.
#[derive(Default)]
struct Chosen(Mutex<Vec<PathBuf>>);

/// Asks where a file shall go that is still being written. Only a place
/// from here is taken by `keep_file`.
#[tauri::command]
async fn choose_place(app: tauri::AppHandle, name: String) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let work = move || {
        let Some(place) = app
            .dialog()
            .file()
            .set_file_name(file_name(&name))
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let path = place.into_path().map_err(|e| e.to_string())?;
        let shown = path.display().to_string();
        let chosen: State<'_, Chosen> = app.state();
        chosen
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(path);
        Ok(Some(shown))
    };
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
}

/// The file of an export, when `from` is one: straight in the folder for them.
fn exported(cache: &Path, from: &str) -> Option<PathBuf> {
    let from = Path::new(from);
    // Rows of a database, and notes of the memory.
    let own = ["db-out", "notes-out"].map(|d| cache.join(d));
    let is = own.iter().any(|o| from.parent() == Some(o.as_path()));
    (is && from.is_file()).then(|| from.to_path_buf())
}

/// Moves a finished export to a place that the person chose before.
#[tauri::command]
async fn keep_file(chosen: State<'_, Chosen>, from: String, to: String) -> Result<(), String> {
    let paths = Paths::resolve().map_err(|e| e.to_string())?;
    let from = exported(&paths.cache, &from).ok_or("this is not a file of an export")?;
    let to = {
        let mut all = chosen.0.lock().unwrap_or_else(PoisonError::into_inner);
        let at = all
            .iter()
            .position(|p| p.display().to_string() == to)
            .ok_or("this place was not chosen")?;
        all.remove(at)
    };
    let work = move || {
        // Another disk cannot be reached by a rename.
        std::fs::rename(&from, &to)
            .or_else(|_| std::fs::copy(&from, &to).map(|_| ()))
            .map_err(|e| format!("It could not be saved: {e}"))
    };
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
}

/// The text on the clipboard; empty when it holds something else.
#[tauri::command]
fn paste_text(clip: State<'_, Clip>) -> Result<String, String> {
    clip.text()
}

/// Puts files on the clipboard, for Finder, Explorer and other programs too.
#[tauri::command]
fn copy_files(clip: State<'_, Clip>, paths: Vec<PathBuf>) -> Result<(), String> {
    clip.with(|c| c.set().file_list(&paths))
}

/// Files on the clipboard; none when it holds something else.
#[tauri::command]
fn paste_files(clip: State<'_, Clip>) -> Result<Vec<PathBuf>, String> {
    clip.files()
}

/// Kinds that an app shows and none runs: a script or an app is never opened.
fn is_shown(path: &std::path::Path) -> bool {
    const KINDS: &[&str] = &[
        "html", "htm", "pdf", "png", "jpg", "jpeg", "gif", "webp", "svg", "csv", "tsv", "xls",
        "xlsx", "doc", "docx", "ppt", "pptx", "md", "txt", "log", "json", "xml", "yml", "yaml",
    ];
    path.is_absolute()
        && path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| KINDS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Opens a file in the app the system has for it.
#[tauri::command]
fn open_file(path: String) -> Result<(), String> {
    // As the disk has it: a link must not lead to something that runs.
    let real = std::fs::canonicalize(&path)
        .map_err(|_| "It is not on this computer any more.".to_owned())?;
    if !is_shown(&real) {
        return Err("Files of this kind are not opened this way.".to_owned());
    }
    let program = match std::env::consts::OS {
        "macos" => "open",
        "windows" => "explorer",
        _ => "xdg-open",
    };
    let shown = real.to_string_lossy();
    // Explorer does not read the long form of a path.
    let shown = shown.strip_prefix(r"\\?\").unwrap_or(&shown);
    let mut child = std::process::Command::new(program)
        .arg(shown)
        .spawn()
        .map_err(|e| format!("Could not open it: {e}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Shows a file or folder in the system's file manager. Nothing is opened or run.
#[tauri::command]
fn show_file(path: String) -> Result<(), String> {
    let p = std::path::Path::new(&path);
    if !p.is_absolute() || !p.exists() {
        return Err("It is not on this computer any more.".to_owned());
    }
    let mut c = match std::env::consts::OS {
        "macos" => {
            let mut c = std::process::Command::new("open");
            c.arg("-R").arg(p);
            c
        }
        "windows" => {
            let mut c = std::process::Command::new("explorer");
            c.arg(format!("/select,{}", path.replace('/', "\\")));
            c
        }
        _ => {
            let mut c = std::process::Command::new("xdg-open");
            c.arg(if p.is_dir() {
                p
            } else {
                p.parent().unwrap_or(p)
            });
            c
        }
    };
    let mut child = c
        .spawn()
        .map_err(|e| format!("Could not open the file manager: {e}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The page's menus, for the system's bar (macOS only; elsewhere the page shows them itself).
#[tauri::command]
fn set_menus(app: tauri::AppHandle, menus: Vec<menus::Entry>) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Ok(());
    }
    menus::set(&app, &menus).map_err(|e| e.to_string())
}

fn run() -> Result<(), String> {
    let started = Instant::now();
    let perf = std::env::var_os("SHELL_PERF").is_some();
    let paths = Paths::resolve().map_err(|e| e.to_string())?;
    let port = port_of(&attach_or_start(&paths)?.url).ok_or("the daemon has no address")?;
    let api = paths.run.join("api.json");
    // The window frame of this platform: who draws the window buttons and where.
    let os = std::env::consts::OS;
    let layout = if os == "linux" {
        frame::linux_layout()
    } else {
        None
    };
    let frame = frame::frame_for(os, layout.as_deref());
    let init = format!(
        "window.__SHELL__ = {};",
        json!({ "platform": os, "frame": frame.to_json() })
    );

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Got::default())
        .manage(Page::default())
        .manage(Clip::default())
        .manage(Chosen::default())
        .invoke_handler(tauri::generate_handler![
            daemon_endpoint,
            restart_app,
            open_web,
            open_file,
            copy_text,
            paste_text,
            copy_files,
            paste_files,
            save_text,
            choose_place,
            keep_file,
            show_file,
            set_menus,
            updates::update_look,
            updates::update_get,
            updates::update_put
        ])
        .on_menu_event(|app, e| {
            let _ = app.emit("menu", e.id().as_ref());
        })
        .on_page_load(move |_, load| {
            if perf && load.event() == tauri::webview::PageLoadEvent::Finished {
                eprintln!(
                    "page loaded {} ms after start",
                    started.elapsed().as_millis()
                );
            }
        })
        .setup(move |app| {
            let pages = app.handle().clone();
            let window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title(core_product::DISPLAY_NAME)
                    .inner_size(1280.0, 800.0)
                    .min_inner_size(360.0, 480.0)
                    .initialization_script(&init)
                    .on_navigation(is_app)
                    .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
                    .on_web_resource_request(move |_, response| {
                        // Only the page itself carries a policy: it is being loaded.
                        let Some(policy) =
                            response.headers_mut().get_mut("Content-Security-Policy")
                        else {
                            return;
                        };
                        // The daemon may have another port than when the app began.
                        let port = read_endpoint(&api)
                            .and_then(|ep| port_of(&ep.url))
                            .unwrap_or(port);
                        pages.state::<Page>().opens(port);
                        let narrow = policy.to_str().map(|p| only_port(p, port));
                        if let Some(p) = narrow.ok().and_then(|p| p.parse().ok()) {
                            *policy = p;
                        }
                    });
            #[cfg(target_os = "macos")]
            let window = {
                let (x, y) = frame.lights.unwrap_or((0.0, 0.0));
                window
                    .title_bar_style(tauri::TitleBarStyle::Overlay)
                    .hidden_title(true)
                    .traffic_light_position(tauri::LogicalPosition::new(x, y))
            };
            // Elsewhere the app draws its bar and the window buttons itself.
            #[cfg(not(target_os = "macos"))]
            let window = window.decorations(!frame.drawn).shadow(true);
            window.build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .map_err(|e| e.to_string())
}

/// What to do when the app does not start, as after an update that went wrong.
fn no_start(why: &str, site: &str) -> String {
    let more = if site.is_empty() {
        String::new()
    } else {
        format!(" If it happens again, earlier versions are at {site}.")
    };
    format!(
        "Open it again in a moment. Your settings and projects are kept.{more}\n\nWhat went wrong: {why}"
    )
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}: {e}", core_product::DISPLAY_NAME);
            // An installed app has no terminal to say it in.
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title(format!("{} did not start", core_product::DISPLAY_NAME))
                .set_description(no_start(&e, core_product::WEBSITE))
                .show();
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::{
        Clip, Endpoint, Page, Paths, daemon_lives, exported, file_name, is_app, is_web, only_port,
    };

    #[test]
    fn a_page_gets_the_token_once_and_only_for_its_port() {
        let ep = |port: u16, token: &str| Endpoint {
            url: format!("ws://127.0.0.1:{port}"),
            token: token.to_owned(),
        };
        let page = Page::default();
        page.opens(4000);
        assert_eq!(page.give(&ep(4000, "a"))["token"], "a");
        assert!(page.give(&ep(4000, "a")).is_null(), "it has it already");
        assert_eq!(page.give(&ep(4000, "b"))["token"], "b", "a new daemon");
        let moved = page.give(&ep(4001, "c"));
        assert!(moved["moved"] == true && moved["token"].is_null());
        page.opens(4001);
        assert_eq!(page.give(&ep(4001, "c"))["token"], "c", "loaded again");
    }

    #[test]
    fn the_page_reaches_the_daemon_and_nothing_else() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let policy = conf["app"]["security"]["csp"].as_str().unwrap();
        let now = only_port(policy, 4000);
        assert!(now.contains(" ws://127.0.0.1:4000;"), "{now}");
        assert!(
            !now.contains('*') && now.starts_with("default-src 'none'"),
            "{now}"
        );
        let to = |u: &str| is_app(&u.parse().unwrap());
        assert!(to("tauri://localhost/index.html") && to("http://tauri.localhost/"));
        for out in [
            "https://example.com/",
            "tauri://elsewhere/",
            "http://tauri.localhost.example.com/",
            "file:///etc/passwd",
            "data:text/html,x",
            "about:blank",
        ] {
            assert!(!to(out), "{out}");
        }
    }

    #[test]
    fn only_the_file_of_an_export_is_moved() {
        let cache = std::env::temp_dir().join(format!("exports-{}", std::process::id()));
        std::fs::create_dir_all(cache.join("db-out/in")).unwrap();
        std::fs::create_dir_all(cache.join("notes-out")).unwrap();
        for f in ["db-out/1-1", "db-out/in/2", "notes-out/a.zip", "other"] {
            std::fs::write(cache.join(f), "x").unwrap();
        }
        let is = |p: &str| exported(&cache, &cache.join(p).display().to_string()).is_some();
        assert!(is("db-out/1-1") && is("notes-out/a.zip"));
        for p in [
            "other",
            "db-out/../other",
            "db-out/in/2",
            "db-out/in",
            "db-out/9",
        ] {
            assert!(!is(p), "{p}");
        }
        std::fs::remove_dir_all(&cache).unwrap();
    }

    /// With the real clipboard, so only when asked for; text on it is put back.
    #[test]
    fn text_goes_to_the_clipboard_and_back() {
        if std::env::var_os("CLIPBOARD_TEST").is_none() {
            return;
        }
        let clip = Clip::default();
        let before = clip.text();
        let text = "{\n  \"name\": \"Zoë 你好 🙂\"\n}";
        let set = clip.with(|c| c.set_text(text));
        let got = clip.text();
        let file = std::env::temp_dir().join("clipboard test.txt");
        std::fs::write(&file, "x").unwrap();
        let set_files = clip.with(|c| c.set().file_list(std::slice::from_ref(&file)));
        let got_files = clip.files();
        let _ = std::fs::remove_file(&file);
        if let Ok(b) = before {
            let _ = clip.with(|c| c.set_text(b));
        }
        assert_eq!(set_files, Ok(()));
        let names: Vec<_> = got_files
            .unwrap()
            .iter()
            .filter_map(|p| p.file_name().map(std::ffi::OsStr::to_os_string))
            .collect();
        assert_eq!(names, [file.file_name().unwrap()]);
        assert_eq!(set, Ok(()));
        assert_eq!(got.as_deref(), Ok(text));
    }

    #[test]
    fn a_file_name_is_no_path() {
        assert_eq!(file_name("../../etc/passwd"), "-..-etc-passwd");
        assert_eq!(file_name("shop api: 1.log"), "shop api- 1.log");
        assert_eq!(file_name(" .. "), "output.log");
    }

    #[test]
    fn a_daemon_lives_while_it_holds_its_lock() {
        let dir = std::env::temp_dir().join(format!("shell-lock-{}", std::process::id()));
        let paths = Paths::under(&dir);
        assert!(!daemon_lives(&paths));
        std::fs::create_dir_all(&paths.run).unwrap();
        let lock = std::fs::File::create(paths.run.join("daemon.lock")).unwrap();
        assert!(!daemon_lives(&paths));
        lock.try_lock().unwrap();
        assert!(daemon_lives(&paths));
        drop(lock);
        assert!(!daemon_lives(&paths));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_web_pages_open() {
        assert!(is_web("https://git.example.com/pay/core/pull/12?a=1&b=2#c"));
        for no in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://x.example/a b",
            "https://x.example/\"&calc",
            "-a Calculator",
        ] {
            assert!(!is_web(no), "{no}");
        }
    }
}
