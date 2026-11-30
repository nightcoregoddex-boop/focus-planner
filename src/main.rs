//! Focus Planner — desktop app.
//!
//! A native window (WebView2) showing the planner UI, plus a tiny local web
//! server on 127.0.0.1 that serves the embedded UI and fetches calendar
//! feeds (.ics) for it. Planner data lives in the WebView's storage under
//! %LOCALAPPDATA%\FocusPlanner.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    fs,
    io::Read,
    path::PathBuf,
    sync::Arc,
    thread,
    time::Duration,
};

use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::{Icon, UserAttentionType, WindowBuilder},
};
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

/// Fixed port so the page's origin (and therefore its saved data) never changes.
const PORT: u16 = 47615;

const INDEX: &[u8] = include_bytes!("../assets/index.html");
const ICON192: &[u8] = include_bytes!("../assets/icon-192.png");
const ICON512: &[u8] = include_bytes!("../assets/icon-512.png");
const MANIFEST: &[u8] = include_bytes!("../assets/manifest.webmanifest");
const ICON_RGBA: &[u8] = include_bytes!("../assets/icon-64.rgba");

enum UserEvent {
    Attention,
}

fn data_dir() -> PathBuf {
    let d = dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("FocusPlanner");
    let _ = fs::create_dir_all(&d);
    d
}

// ---------------------------------------------------------------- local server

/// Starts the local server. Returns false if the port is taken
/// (most likely another Focus Planner window is already serving it).
fn start_server() -> bool {
    let server = match tiny_http::Server::http(("127.0.0.1", PORT)) {
        Ok(s) => s,
        Err(_) => return false,
    };
    thread::spawn(move || {
        let tls = native_tls::TlsConnector::new().ok().map(Arc::new);
        let mut builder = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(25))
            .user_agent("FocusPlanner/2.0");
        if let Some(tls) = tls {
            builder = builder.tls_connector(tls);
        }
        let agent = builder.build();
        for req in server.incoming_requests() {
            let agent = agent.clone();
            thread::spawn(move || handle(req, &agent));
        }
    });
    true
}

fn respond(req: tiny_http::Request, code: u16, body: Vec<u8>, ctype: &str) {
    let header = |k: &str, v: &str| tiny_http::Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap();
    let resp = tiny_http::Response::from_data(body)
        .with_status_code(code)
        .with_header(header("Content-Type", ctype))
        .with_header(header("Cache-Control", "no-cache"));
    let _ = req.respond(resp);
}

fn text(req: tiny_http::Request, code: u16, msg: &str) {
    respond(req, code, msg.as_bytes().to_vec(), "text/plain; charset=utf-8");
}

fn handle(req: tiny_http::Request, agent: &ureq::Agent) {
    let url = req.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((url.as_str(), ""));
    // A custom header means other websites in a browser can't use these endpoints.
    let trusted = req
        .headers()
        .iter()
        .any(|h| h.field.equiv("X-Planner") && h.value.as_str() == "1");

    match path {
        "/" | "/index.html" => respond(req, 200, INDEX.to_vec(), "text/html; charset=utf-8"),
        "/icon-192.png" => respond(req, 200, ICON192.to_vec(), "image/png"),
        "/icon-512.png" => respond(req, 200, ICON512.to_vec(), "image/png"),
        "/manifest.webmanifest" => respond(req, 200, MANIFEST.to_vec(), "application/manifest+json"),
        "/seed.json" if trusted => match fs::read(data_dir().join("seed.json")) {
            Ok(b) => respond(req, 200, b, "application/json"),
            Err(_) => text(req, 404, "no seed"),
        },
        "/seed/consumed" if trusted => {
            let d = data_dir();
            let _ = fs::rename(d.join("seed.json"), d.join("seed.imported.json"));
            text(req, 200, "ok")
        }
        "/proxy/ping" if trusted => text(req, 200, "ok"),
        "/proxy" if trusted => {
            let target = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("url="))
                .map(percent_decode)
                .unwrap_or_default();
            fetch_calendar(req, agent, target.trim())
        }
        p if p.starts_with("/proxy") || p.starts_with("/seed") => text(req, 403, "forbidden"),
        _ => text(req, 404, "not found"),
    }
}

fn fetch_calendar(req: tiny_http::Request, agent: &ureq::Agent, target: &str) {
    let mut url = target.to_string();
    if url.to_ascii_lowercase().starts_with("webcal://") {
        url = format!("https://{}", &url[9..]);
    }
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return text(req, 400, "Not a web link");
    }
    match agent.get(&url).call() {
        Ok(r) => {
            let mut buf = Vec::new();
            let _ = r.into_reader().take(15_000_000).read_to_end(&mut buf);
            let head = &buf[..buf.len().min(4000)];
            if !head.windows(15).any(|w| w == b"BEGIN:VCALENDAR") {
                return text(req, 422, "That link didn't return a calendar (.ics)");
            }
            respond(req, 200, buf, "text/calendar; charset=utf-8")
        }
        Err(e) => text(req, 502, &format!("Could not fetch feed: {e}")),
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ------------------------------------------------------------------- IPC

/// Messages from the page: `window.ipc.postMessage(JSON)`.
fn handle_ipc(body: &str, proxy: &tao::event_loop::EventLoopProxy<UserEvent>) {
    let Ok(msg) = serde_json::from_str::<serde_json::Value>(body) else { return };
    match msg["cmd"].as_str() {
        Some("notify") => {
            let title = msg["title"].as_str().unwrap_or("Focus Planner").to_string();
            let text = msg["body"].as_str().unwrap_or("").to_string();
            thread::spawn(move || {
                let _ = notify_rust::Notification::new()
                    .appname("Focus Planner")
                    .summary(&title)
                    .body(&text)
                    .show();
            });
            let _ = proxy.send_event(UserEvent::Attention);
        }
        Some("log") => {
            use std::io::Write;
            let path = data_dir().join("app.log");
            if fs::metadata(&path).map(|m| m.len() > 512_000).unwrap_or(false) {
                let _ = fs::rename(&path, data_dir().join("app.old.log"));
            }
            if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
                let secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let _ = writeln!(f, "[{secs}] {}", msg["msg"].as_str().unwrap_or(""));
            }
        }
        Some("open") => {
            if let Some(u) = msg["url"].as_str() {
                if u.starts_with("http://") || u.starts_with("https://") {
                    let _ = open::that_detached(u);
                }
            }
        }
        _ => {}
    }
}

// ------------------------------------------------------------------- main

fn main() {
    // If the port is busy, another instance is already serving the same page — just open a window onto it.
    start_server();

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("Focus Planner")
        .with_inner_size(LogicalSize::new(1280.0, 860.0))
        .with_min_inner_size(LogicalSize::new(420.0, 480.0))
        .with_window_icon(Icon::from_rgba(ICON_RGBA.to_vec(), 64, 64).ok())
        .build(&event_loop)
        .expect("could not create the window");

    let home = format!("http://localhost:{PORT}/");
    let home_nav = home.clone();
    let mut context = WebContext::new(Some(data_dir().join("webview")));

    // One-time hand-over of data from the browser version, run before the page's own script.
    // Empty app → take the whole thing. Existing data → only add tasks it doesn't have yet.
    let seed_path = data_dir().join("seed.json");
    let seed_script = match fs::read_to_string(&seed_path) {
        Ok(s) if serde_json::from_str::<serde_json::Value>(&s).is_ok() => format!(
            "(function(){{try{{var K='focusPlanner.v1',s={seed};var c=JSON.parse(localStorage.getItem(K)||'null');\
             if(!c||(!c.onboarded&&!(c.tasks||[]).length)){{localStorage.setItem(K,JSON.stringify(s));window.__seeded=true;return;}}\
             var have={{}};(c.tasks||[]).forEach(function(t){{have[t.id]=1;}});\
             var add=(s.tasks||[]).filter(function(t){{return !have[t.id];}});\
             if(add.length){{c.tasks=(c.tasks||[]).concat(add);localStorage.setItem(K,JSON.stringify(c));window.__seeded=true;}}\
             }}catch(e){{}}}})();",
            seed = s.trim()
        ),
        _ => String::new(),
    };

    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_initialization_script(seed_script.as_str())
        .with_url(home.as_str())
        .with_devtools(cfg!(debug_assertions))
        .with_ipc_handler(move |req| handle_ipc(req.body(), &proxy))
        // Links that open a new window (target=_blank) go to the normal browser.
        .with_new_window_req_handler(|url, _features| {
            if url.starts_with("http://") || url.starts_with("https://") {
                let _ = open::that_detached(&url);
            }
            NewWindowResponse::Deny
        })
        // Keep the app window on the planner; anything else opens in the browser.
        .with_navigation_handler(move |url| {
            if url.starts_with(&home_nav) || url.starts_with("about:") || url.starts_with("blob:") || url.starts_with("data:") {
                true
            } else {
                let _ = open::that_detached(&url);
                false
            }
        })
        // Backups and exports go straight to the Downloads folder.
        .with_download_started_handler(|_url, path| {
            if let Some(dl) = dirs::download_dir() {
                if let Some(name) = path.file_name().map(|n| n.to_owned()) {
                    *path = dl.join(name);
                }
            }
            true
        })
        .build(&window)
        .expect("could not start WebView2");

    if !seed_script.is_empty() {
        let _ = fs::rename(&seed_path, data_dir().join("seed.imported.json"));
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        let _keep_alive = &webview;
        match event {
            Event::UserEvent(UserEvent::Attention) => {
                if !window.is_focused() {
                    window.request_user_attention(Some(UserAttentionType::Informational));
                }
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *control_flow = ControlFlow::Exit,
            _ => {}
        }
    });
}
