//! Server della sezione web (axum, come i piccoli server già presenti nell'app).
//!
//! - Risponde solo agli indirizzi della rete locale (casa), mai a Internet.
//! - Tutto, pagine comprese, richiede il cookie di sessione, tranne la pagina di accesso.
//! - `/api/invoke` inoltra al gestore dei comandi della finestra dell'app solo i comandi di
//!   `ALLOWED`, con gli stessi controlli dell'app; niente accesso libero ai file.
//! - Le pagine arrivano da Vite durante lo sviluppo (`pnpm dev`) e dai file dell'app altrimenti.

use std::io::Write;
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::path::Path;
use std::sync::Arc;

use axum::{
    body::{Body, Bytes},
    extract::{ConnectInfo, State},
    http::{header, HeaderMap, Request, StatusCode, Uri},
    middleware::{self, Next},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
    Json, Router,
};
use flate2::{write::GzEncoder, Compression};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponse, InvokeResponseBody};
use tauri::webview::InvokeRequest;
use tauri::Manager;

const COOKIE: &str = "ecweb";

/// Comandi che la sezione web può chiamare: rivedere le partite (database, Coach, analisi) e
/// aggiornarle (download e conversione dei database degli account, analisi in blocco).
const ALLOWED: &[&str] = &[
    // Database delle partite
    "file_exists",
    "get_db_info",
    "get_games",
    "write_db_game",
    "web_update_account",
    // Lettura del PGN di una partita (parsePGN)
    "lex_pgn",
    // Analisi di Stockfish e Coach
    "analyze_game",
    "cancel_analysis",
    "get_progress",
    "get_opening_from_fens",
    "coach_cached_analysis",
    "coach_line_info",
    "coach_explain_move",
    // Impara dai tuoi errori
    "coach_learn_facts",
    "coach_explain_attempt",
    // Analisi in blocco (partite nuove)
    "study_analyzed",
    "study_classify",
    "study_start",
    "study_status",
    "study_pause",
    "study_cancel",
];

struct Ctx {
    app: tauri::AppHandle,
    password: String,
    token: String,
    /// Per prendere le pagine da Vite durante lo sviluppo.
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    http: reqwest::Client,
}

/// Token della sessione: SHA-256 di un segreto casuale (salvato nella cartella dati dell'app) e
/// della password. Resta uguale tra un avvio e l'altro, così il telefono resta collegato; cambia
/// se cambia la password.
pub fn session_token(data_dir: &Path, password: &str) -> std::io::Result<String> {
    std::fs::create_dir_all(data_dir)?;
    let path = data_dir.join("web-secret");
    let secret = match std::fs::read_to_string(&path) {
        Ok(s) if s.trim().len() >= 32 => s.trim().to_string(),
        _ => {
            let bytes: [u8; 32] = rand::random();
            let s: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            std::fs::write(&path, &s)?;
            s
        }
    };
    let digest = Sha256::digest(format!("{secret}:{password}").as_bytes());
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Confronto a tempo costante (non rivela quanti caratteri coincidono).
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// Indirizzi della rete di casa: locali, privati (192.168.x.x, 10.x.x.x, 172.16-31.x.x) e
/// link-local, anche IPv6.
fn is_home_network(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| v4.is_loopback() || v4.is_private() || v4.is_link_local())
        }
    }
}

fn has_session(headers: &HeaderMap, token: &str) -> bool {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .any(|(name, value)| name == COOKIE && same(value, token))
}

async fn guard(
    State(ctx): State<Arc<Ctx>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: Request<Body>,
    next: Next<Body>,
) -> Response {
    if !is_home_network(addr.ip()) {
        log::warn!("Sezione web: richiesta rifiutata da {addr}");
        return StatusCode::FORBIDDEN.into_response();
    }
    let path = req.uri().path();
    if path == "/login" || path == "/api/login" {
        return next.run(req).await;
    }
    if has_session(req.headers(), &ctx.token) {
        return next.run(req).await;
    }
    if path.starts_with("/api/") {
        StatusCode::UNAUTHORIZED.into_response()
    } else {
        Redirect::to("/login").into_response()
    }
}

const LOGIN_PAGE: &str = r##"<!doctype html>
<html lang="it">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<meta name="theme-color" content="#1A1B1E" />
<title>En Croissant</title>
<style>
  body { margin: 0; min-height: 100vh; display: flex; align-items: center; justify-content: center;
         background: #1A1B1E; color: #C1C2C5; font-family: -apple-system, system-ui, sans-serif; }
  form { width: min(320px, 86vw); display: flex; flex-direction: column; gap: 12px; }
  h1 { font-size: 22px; margin: 0 0 8px; color: #fff; }
  input, button { font-size: 17px; padding: 12px; border-radius: 8px; border: 1px solid #373A40; }
  input { background: #25262B; color: #fff; }
  button { background: #228BE6; color: #fff; border: none; font-weight: 600; }
  p { margin: 0; min-height: 20px; color: #FA5252; font-size: 14px; }
</style>
</head>
<body>
<form id="f">
  <h1>En Croissant</h1>
  <input id="p" type="password" placeholder="Password" autocomplete="current-password" autofocus />
  <button type="submit">Entra</button>
  <p id="e"></p>
</form>
<script>
document.getElementById("f").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  const r = await fetch("/api/login", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ password: document.getElementById("p").value }),
  });
  if (r.ok) location.href = "/";
  else document.getElementById("e").textContent = "Password sbagliata.";
});
</script>
</body>
</html>"##;

async fn login_page() -> Html<&'static str> {
    Html(LOGIN_PAGE)
}

#[derive(Deserialize)]
struct LoginRequest {
    password: String,
}

async fn login(State(ctx): State<Arc<Ctx>>, Json(req): Json<LoginRequest>) -> Response {
    if !same(req.password.trim(), &ctx.password) {
        // Rallenta i tentativi a caso.
        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let cookie = format!(
        "{COOKIE}={}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000",
        ctx.token
    );
    ([(header::SET_COOKIE, cookie)], Json(json!({ "ok": true }))).into_response()
}

async fn shared() -> Response {
    (
        [(header::CONTENT_TYPE, "application/json")],
        super::shared_state(),
    )
        .into_response()
}

#[derive(Deserialize)]
struct InvokeHttpRequest {
    cmd: String,
    #[serde(default)]
    args: Value,
}

fn error(status: StatusCode, message: String) -> Response {
    (status, Json(json!({ "message": message }))).into_response()
}

/// Inoltra un comando al gestore dei comandi della finestra dell'app, come se lo chiamasse lei.
async fn invoke(
    State(ctx): State<Arc<Ctx>>,
    headers: HeaderMap,
    Json(req): Json<InvokeHttpRequest>,
) -> Response {
    if !ALLOWED.contains(&req.cmd.as_str()) {
        return error(
            StatusCode::FORBIDDEN,
            format!("Comando non disponibile nella sezione web: {}", req.cmd),
        );
    }
    let Some(window) = ctx.app.get_webview_window("main") else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Finestra dell'app chiusa".into(),
        );
    };
    let url = match window.url() {
        Ok(url) => url,
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let args = if req.args.is_null() {
        json!({})
    } else {
        req.args
    };
    let (tx, rx) = tokio::sync::oneshot::channel::<InvokeResponse>();
    let request = InvokeRequest {
        cmd: req.cmd.clone(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url,
        body: InvokeBody::Json(args),
        headers: tauri::http::HeaderMap::new(),
        invoke_key: ctx.app.invoke_key().to_string(),
    };
    window.on_message(
        request,
        Box::new(move |_webview, _cmd, response, _callback, _error| {
            let _ = tx.send(response);
        }),
    );
    match rx.await {
        Ok(InvokeResponse::Ok(InvokeResponseBody::Json(body))) => {
            // Compressa: l'elenco di tutte le partite di un account arriva a qualche MB.
            let mut res = finish(
                "/api/invoke",
                "application/json".to_string(),
                body.into_bytes(),
                accepts_gzip(&headers),
            );
            res.headers_mut().remove(header::CACHE_CONTROL);
            res
        }
        Ok(InvokeResponse::Ok(InvokeResponseBody::Raw(bytes))) => {
            ([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response()
        }
        // Errore del comando (per esempio `Result::Err`): la pagina lo riceve come lo riceverebbe
        // la finestra dell'app.
        Ok(InvokeResponse::Err(e)) => (StatusCode::UNPROCESSABLE_ENTITY, Json(e.0)).into_response(),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Nessuna risposta dal comando {}", req.cmd),
        ),
    }
}

/// Pagine e file statici: da Vite durante lo sviluppo, dai file dell'app altrimenti.
async fn static_files(State(ctx): State<Arc<Ctx>>, uri: Uri, headers: HeaderMap) -> Response {
    // Il canale del ricaricamento automatico di Vite non passa da qui: senza, la pagina funziona.
    if headers.contains_key(header::UPGRADE) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let path = match uri.path() {
        "/" | "" => "/web.html",
        p => p,
    };
    if path.split('/').any(|part| part == "..") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let gzip_ok = accepts_gzip(&headers);

    #[cfg(debug_assertions)]
    {
        // La pagina compilata da `pnpm dev` (vite.config.ts, webBundle): molto più leggera dei
        // file di sviluppo. Quello che non c'è (immagini dei pezzi e delle scacchiere) lo dà Vite.
        let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dist-web");
        if dist.join("web.html").is_file() {
            if let Ok(bytes) = tokio::fs::read(dist.join(path.trim_start_matches('/'))).await {
                return finish(path, mime_for(path).to_string(), bytes, gzip_ok);
            }
        }
        if let Some(dev_url) = ctx.app.config().build.dev_url.clone() {
            let query = uri.query().map(|q| format!("?{q}")).unwrap_or_default();
            let target = format!("{}{path}{query}", dev_url.as_str().trim_end_matches('/'));
            return match ctx.http.get(&target).send().await {
                Ok(res) => {
                    let status = StatusCode::from_u16(res.status().as_u16())
                        .unwrap_or(StatusCode::BAD_GATEWAY);
                    let content_type = res
                        .headers()
                        .get(reqwest::header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("application/octet-stream")
                        .to_string();
                    match res.bytes().await {
                        Ok(body) if status.is_success() => {
                            finish(path, content_type, body.to_vec(), gzip_ok)
                        }
                        Ok(body) => (
                            status,
                            [(header::CONTENT_TYPE, content_type)],
                            Bytes::from(body.to_vec()),
                        )
                            .into_response(),
                        Err(e) => error(StatusCode::BAD_GATEWAY, e.to_string()),
                    }
                }
                Err(e) => error(
                    StatusCode::BAD_GATEWAY,
                    format!("Vite non risponde (pnpm dev è avviato?): {e}"),
                ),
            };
        }
    }

    let _ = &ctx;
    match ctx.app.asset_resolver().get(path.to_string()) {
        Some(asset) => finish(path, asset.mime_type, asset.bytes, gzip_ok),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("gzip"))
}

/// Tipo dei file della pagina compilata.
#[cfg_attr(not(debug_assertions), allow(dead_code))]
fn mime_for(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

/// Risposta con i file: compressi (gzip) se sono testo, e in cache sul telefono per sempre se
/// hanno l'impronta nel nome (`/assets/`), altrimenti ricontrollati ogni volta.
fn finish(path: &str, content_type: String, bytes: Vec<u8>, gzip_ok: bool) -> Response {
    let cache = if path.starts_with("/assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let text = content_type.starts_with("text/")
        || content_type.contains("javascript")
        || content_type.contains("json")
        || content_type.contains("svg");
    if gzip_ok && text && bytes.len() > 1024 {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::new(6));
        if encoder.write_all(&bytes).is_ok() {
            if let Ok(zipped) = encoder.finish() {
                return (
                    [
                        (header::CONTENT_TYPE, content_type),
                        (header::CACHE_CONTROL, cache.to_string()),
                        (header::CONTENT_ENCODING, "gzip".to_string()),
                        (header::VARY, "Accept-Encoding".to_string()),
                    ],
                    zipped,
                )
                    .into_response();
            }
        }
    }
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, cache.to_string()),
        ],
        bytes,
    )
        .into_response()
}

pub fn spawn(
    app: tauri::AppHandle,
    listener: TcpListener,
    password: String,
    token: String,
    stop: tokio::sync::oneshot::Receiver<()>,
) -> Result<(), String> {
    let ctx = Arc::new(Ctx {
        app,
        password,
        token,
        http: reqwest::Client::new(),
    });
    let router = Router::new()
        .route("/login", get(login_page))
        .route("/api/login", post(login))
        .route("/api/shared", get(shared))
        .route("/api/invoke", post(invoke))
        .fallback(static_files)
        .layer(middleware::from_fn_with_state(ctx.clone(), guard))
        .with_state(ctx);
    let server = axum::Server::from_tcp(listener)
        .map_err(|e| e.to_string())?
        .serve(router.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(async {
            let _ = stop.await;
        });
    tauri::async_runtime::spawn(async move {
        if let Err(e) = server.await {
            log::warn!("Sezione web: {e}");
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_home_addresses_are_accepted() {
        for ip in [
            "127.0.0.1",
            "192.168.1.20",
            "10.0.0.5",
            "172.20.1.1",
            "169.254.3.4",
        ] {
            assert!(is_home_network(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "100.100.1.1", "172.32.0.1", "2a00:1450::1"] {
            assert!(!is_home_network(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["::1", "fe80::1", "fd00::5", "::ffff:192.168.1.3"] {
            assert!(is_home_network(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn session_cookie_is_checked() {
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, "a=1; ecweb=abc".parse().unwrap());
        assert!(has_session(&headers, "abc"));
        assert!(!has_session(&headers, "abd"));
        assert!(!has_session(&HeaderMap::new(), "abc"));
    }

    #[test]
    fn token_depends_on_password_and_stays_the_same() {
        let dir = std::env::temp_dir().join(format!("ecweb-test-{}", std::process::id()));
        let a = session_token(&dir, "secret").unwrap();
        assert_eq!(a, session_token(&dir, "secret").unwrap());
        assert_ne!(a, session_token(&dir, "other").unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }
}
