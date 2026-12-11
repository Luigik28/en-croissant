//! Fork: sezione web dell'app, per usarla dal telefono o da un altro computer sulla rete di casa.
//!
//! Il server parte dentro l'app desktop (interruttore in Impostazioni) e risponde solo agli
//! indirizzi della rete locale, dopo la password. Serve le pagine della sezione web (`web.html`)
//! e inoltra al gestore dei comandi dell'app solo quelli dell'elenco in `server.rs`, con gli
//! stessi controlli che valgono per la finestra dell'app.
//!
//! Le impostazioni dell'app desktop che servono alla sezione web (account, AI, motori, report)
//! stanno nel localStorage della finestra: il frontend desktop le copia qui con `web_set_shared`
//! e la pagina web le legge all'avvio.

pub mod accounts;
mod server;

use std::net::{IpAddr, UdpSocket};
use std::sync::{Mutex, RwLock};

use once_cell::sync::Lazy;
use serde::Serialize;
use specta::Type;
use tauri::Manager;

/// Server acceso: porta e canale per spegnerlo.
struct Running {
    port: u16,
    stop: tokio::sync::oneshot::Sender<()>,
}

static RUNNING: Lazy<Mutex<Option<Running>>> = Lazy::new(|| Mutex::new(None));

/// Impostazioni del desktop (JSON) da passare alla pagina web.
static SHARED: Lazy<RwLock<String>> = Lazy::new(|| RwLock::new("{}".to_string()));

pub(crate) fn shared_state() -> String {
    SHARED
        .read()
        .map(|s| s.clone())
        .unwrap_or_else(|_| "{}".to_string())
}

#[derive(Serialize, Type, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct WebStatus {
    pub running: bool,
    pub port: Option<u16>,
    /// Indirizzi da aprire dal telefono o dal PC: nome del Mac (`.local`) e indirizzo IP.
    pub urls: Vec<String>,
    /// Codice QR (SVG) del primo indirizzo.
    pub qr_svg: Option<String>,
}

/// Indirizzo del Mac sulla rete di casa: quello che userebbe per uscire verso Internet (la
/// "connessione" UDP non invia niente).
fn lan_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// Nome del Mac sulla rete locale (Bonjour), per esempio `mini-luigi.local`: non cambia quando
/// cambia l'indirizzo IP.
fn local_host_name() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("scutil")
            .args(["--get", "LocalHostName"])
            .output()
            .ok()?;
        let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if out.status.success() && !name.is_empty() {
            return Some(format!("{name}.local"));
        }
    }
    None
}

fn qr_svg(text: &str) -> Option<String> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    Some(
        code.render::<qrcode::render::svg::Color>()
            .min_dimensions(200, 200)
            .quiet_zone(true)
            .build(),
    )
}

fn status() -> WebStatus {
    let port = RUNNING.lock().ok().and_then(|r| r.as_ref().map(|r| r.port));
    let Some(port) = port else {
        return WebStatus {
            running: false,
            port: None,
            urls: vec![],
            qr_svg: None,
        };
    };
    let mut urls = Vec::new();
    if let Some(name) = local_host_name() {
        urls.push(format!("http://{name}:{port}"));
    }
    if let Some(ip) = lan_ip() {
        urls.push(format!("http://{ip}:{port}"));
    }
    // Il QR code usa l'indirizzo IP: il nome `.local` non sempre si risolve dal telefono.
    let qr = urls.last().and_then(|u| qr_svg(u));
    WebStatus {
        running: true,
        port: Some(port),
        urls,
        qr_svg: qr,
    }
}

/// Accende il server (o lo riaccende con porta e password nuove).
#[tauri::command]
#[specta::specta]
pub async fn web_start(
    app: tauri::AppHandle,
    port: u16,
    password: String,
) -> Result<WebStatus, String> {
    if password.trim().len() < 4 {
        return Err("La password deve avere almeno 4 caratteri.".into());
    }
    stop_server();
    let data_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let token = server::session_token(&data_dir, password.trim()).map_err(|e| e.to_string())?;
    // Il server appena spento può tenere la porta ancora per un attimo: si riprova per 2 secondi.
    let mut attempt = 0;
    let listener = loop {
        match std::net::TcpListener::bind(("0.0.0.0", port)) {
            Ok(listener) => break listener,
            Err(_) if attempt < 20 => {
                attempt += 1;
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            Err(e) => return Err(format!("Porta {port} non disponibile: {e}")),
        }
    };
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    server::spawn(app, listener, password.trim().to_string(), token, rx)?;
    if let Ok(mut running) = RUNNING.lock() {
        *running = Some(Running { port, stop: tx });
    }
    log::info!("Sezione web accesa sulla porta {port}");
    Ok(status())
}

fn stop_server() {
    if let Ok(mut running) = RUNNING.lock() {
        if let Some(r) = running.take() {
            let _ = r.stop.send(());
            log::info!("Sezione web spenta");
        }
    }
}

#[tauri::command]
#[specta::specta]
pub fn web_stop() -> WebStatus {
    stop_server();
    status()
}

#[tauri::command]
#[specta::specta]
pub fn web_status() -> WebStatus {
    status()
}

/// Impostazioni del desktop da passare alla pagina web (JSON scelto dal frontend desktop).
#[tauri::command]
#[specta::specta]
pub fn web_set_shared(state: String) {
    if let Ok(mut shared) = SHARED.write() {
        *shared = state;
    }
}
