//! Processo `llama-server` dell'AI integrata (fork): si avvia alla prima richiesta, ascolta solo
//! sul computer stesso (127.0.0.1, porta libera) e si chiude dopo qualche minuto senza richieste
//! e all'uscita dall'app.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use lazy_static::lazy_static;
use log::{info, warn};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

use super::files::{self, Model, Runtime};

/// Minuti senza richieste dopo i quali il server si chiude e libera la memoria.
const IDLE: Duration = Duration::from_secs(5 * 60);
/// Tempo massimo per caricare il modello.
const STARTUP: Duration = Duration::from_secs(90);

struct Running {
    child: Child,
    port: u16,
    /// Chiave casuale di questa sessione: senza, qualsiasi pagina web aperta nel browser potrebbe
    /// usare il server (llama-server accetta richieste da tutte le origini).
    key: String,
}

lazy_static! {
    static ref SERVER: Mutex<Option<Running>> = Mutex::new(None);
    static ref EPOCH: Instant = Instant::now();
}

/// Richieste in corso e momento dell'ultima (millisecondi da EPOCH): letti dal controllo
/// dell'inattività senza bloccare le richieste.
static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);
static LAST_USED: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    EPOCH.elapsed().as_millis() as u64
}

/// Server in uso da una richiesta: finché esiste, il server non si chiude per inattività.
pub struct Lease {
    pub base: String,
    pub key: String,
}

impl Drop for Lease {
    fn drop(&mut self) {
        LAST_USED.store(now_ms(), Ordering::Relaxed);
        IN_FLIGHT.fetch_sub(1, Ordering::Relaxed);
    }
}

pub async fn running() -> bool {
    let mut guard = SERVER.lock().await;
    alive(&mut guard)
}

/// Vero se il processo c'è ancora; se è terminato da solo, lo dimentica.
fn alive(guard: &mut Option<Running>) -> bool {
    match guard.as_mut().map(|r| r.child.try_wait()) {
        Some(Ok(None)) => true,
        Some(_) => {
            *guard = None;
            false
        }
        None => false,
    }
}

/// Indirizzo del server, avviandolo se serve.
pub async fn lease(ai: &Path, runtime: &Runtime, model: &Model) -> Result<Lease, String> {
    let mut guard = SERVER.lock().await;
    if !alive(&mut guard) {
        *guard = Some(start(ai, runtime, model).await?);
        tokio::spawn(watch_idle());
    }
    let (port, key) = guard
        .as_ref()
        .map(|r| (r.port, r.key.clone()))
        .unwrap_or_default();
    IN_FLIGHT.fetch_add(1, Ordering::Relaxed);
    LAST_USED.store(now_ms(), Ordering::Relaxed);
    Ok(Lease {
        base: format!("http://127.0.0.1:{port}/v1"),
        key,
    })
}

pub fn args(model_path: &Path, model: &Model, port: u16, key: &str) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "--model".into(),
        model_path.to_string_lossy().into_owned(),
        "--alias".into(),
        model.id.into(),
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string(),
        "--ctx-size".into(),
        model.context.to_string(),
        // Una richiesta alla volta: tutta la finestra di contesto per quella.
        "--parallel".into(),
        "1".into(),
        // Tutto il modello sulla GPU (Metal).
        "--n-gpu-layers".into(),
        "999".into(),
        "--no-webui".into(),
        "--api-key".into(),
        key.into(),
    ];
    args.extend(model.args.iter().map(|a| a.to_string()));
    args
}

fn pid_file(ai: &Path) -> PathBuf {
    ai.join("server.pid")
}

fn log_file(ai: &Path) -> PathBuf {
    ai.join("server.log")
}

async fn start(ai: &Path, runtime: &Runtime, model: &Model) -> Result<Running, String> {
    kill_stale(ai, runtime);
    let binary = files::runtime_binary(ai, runtime);
    let model_path = files::model_path(ai, model);
    let port = free_port()?;
    let key = random_key();
    let log = std::fs::File::create(log_file(ai)).map_err(|e| e.to_string())?;
    let log_err = log.try_clone().map_err(|e| e.to_string())?;
    let started = Instant::now();
    let mut child = Command::new(&binary)
        .args(args(&model_path, model, port, &key))
        .current_dir(files::runtime_dir(ai, runtime))
        .stdin(std::process::Stdio::null())
        .stdout(log)
        .stderr(log_err)
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("avvio di {} non riuscito: {e}", runtime.binary))?;
    if let Some(pid) = child.id() {
        let _ = std::fs::write(pid_file(ai), pid.to_string());
    }
    let health = format!("http://127.0.0.1:{port}/health");
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
        .map_err(|e| e.to_string())?;
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!(
                "il server si è chiuso durante l'avvio ({status}): {}",
                log_tail(ai)
            ));
        }
        // 503 finché il modello si carica, 200 quando è pronto.
        if let Ok(r) = http.get(&health).send().await {
            if r.status().is_success() {
                break;
            }
        }
        if started.elapsed() > STARTUP {
            let _ = child.start_kill();
            return Err(format!(
                "il modello non si è caricato in tempo: {}",
                log_tail(ai)
            ));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    info!(
        "AI integrata: {} pronto sulla porta {port} in {} ms",
        model.id,
        started.elapsed().as_millis()
    );
    Ok(Running { child, port, key })
}

/// Ultime righe del log del server, per capire perché non è partito.
fn log_tail(ai: &Path) -> String {
    let text = std::fs::read_to_string(log_file(ai)).unwrap_or_default();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(3)..].join(" | ")
}

fn random_key() -> String {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    (0..32)
        .map(|_| format!("{:x}", rng.gen_range(0..16u8)))
        .collect()
}

fn free_port() -> Result<u16, String> {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .map_err(|e| format!("nessuna porta libera: {e}"))
}

/// Un server rimasto acceso da una sessione precedente (per esempio dopo un arresto anomalo
/// dell'app): si chiude solo se è proprio il nostro programma, mai quello di LM Studio.
fn kill_stale(ai: &Path, runtime: &Runtime) {
    use sysinfo::{Pid, PidExt, ProcessExt, System, SystemExt};
    let file = pid_file(ai);
    let Some(pid) = std::fs::read_to_string(&file)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
    else {
        return;
    };
    let _ = std::fs::remove_file(&file);
    let mut sys = System::new();
    sys.refresh_processes();
    let ours = files::runtime_binary(ai, runtime);
    if let Some(p) = sys.process(Pid::from_u32(pid)) {
        if p.exe() == ours.as_path() {
            warn!("AI integrata: chiudo il server rimasto acceso (pid {pid})");
            p.kill();
        }
    }
}

/// Chiude il server dopo IDLE senza richieste.
async fn watch_idle() {
    loop {
        tokio::time::sleep(Duration::from_secs(30)).await;
        let mut guard = SERVER.lock().await;
        if !alive(&mut guard) {
            return;
        }
        let idle = now_ms().saturating_sub(LAST_USED.load(Ordering::Relaxed));
        if IN_FLIGHT.load(Ordering::Relaxed) == 0 && idle > IDLE.as_millis() as u64 {
            info!(
                "AI integrata: chiudo il server dopo {} s senza richieste",
                idle / 1000
            );
            if let Some(mut r) = guard.take() {
                let _ = r.child.kill().await;
            }
            return;
        }
    }
}

/// Chiude il server (eliminazione del modello).
pub async fn stop(ai: &Path) {
    let mut guard = SERVER.lock().await;
    if let Some(mut r) = guard.take() {
        let _ = r.child.kill().await;
    }
    let _ = std::fs::remove_file(pid_file(ai));
}

/// Chiude il server all'uscita dall'app, senza attendere: si chiama fuori da un contesto async.
pub fn shutdown(ai: Option<&Path>) {
    if let Ok(mut guard) = SERVER.try_lock() {
        if let Some(r) = guard.as_mut() {
            let _ = r.child.start_kill();
        }
        *guard = None;
    }
    if let Some(ai) = ai {
        let _ = std::fs::remove_file(pid_file(ai));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_listens_only_locally_with_model_args() {
        let a = args(Path::new("/ai/models/m.gguf"), &files::MODEL, 4321, "k");
        let joined = a.join(" ");
        assert!(joined.contains("--host 127.0.0.1"));
        assert!(joined.contains("--port 4321"));
        assert!(joined.contains("--model /ai/models/m.gguf"));
        assert!(joined.contains(&format!("--alias {}", files::MODEL.id)));
        assert!(joined.contains("--parallel 1"));
        assert!(joined.contains("--api-key k"));
        assert!(joined.ends_with("--reasoning-budget 0"));
    }

    #[test]
    fn keys_are_random() {
        let (a, b) = (random_key(), random_key());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }

    #[test]
    fn a_port_is_free() {
        assert!(free_port().unwrap() > 0);
    }
}
