//! AI integrata (fork): un modello piccolo che gira sul computer con `llama-server` (llama.cpp),
//! avviato e chiuso dall'app. Programma e modello si scaricano dalla pagina Intelligenza
//! artificiale nella cartella `ai/` dei dati dell'app; poi non serve né internet né LM Studio.
//!
//! Per il resto del Coach è un server compatibile con l'API OpenAI come gli altri: `llm::chat`
//! riconosce l'indirizzo `BUILTIN_URL`, chiede qui un server acceso e gli manda la richiesta.

mod files;
mod server;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use log::{info, warn};
use once_cell::sync::OnceCell;
use serde::Serialize;
use specta::Type;

use super::types::CoachError;
use crate::progress::update_progress;
use crate::AppState;

pub use server::Lease;

/// Indirizzo dell'AI integrata nelle impostazioni del Coach (non è un vero indirizzo).
pub const BUILTIN_URL: &str = "builtin://ai";

/// Id dell'avanzamento dello scaricamento (eventi `progressEvent`).
const PROGRESS_ID: &str = "local_ai_download";

static AI_DIR: OnceCell<PathBuf> = OnceCell::new();
static DOWNLOADING: AtomicBool = AtomicBool::new(false);

pub fn is_builtin(url: &str) -> bool {
    url.trim() == BUILTIN_URL
}

/// Cartella dell'AI integrata, dentro la cartella dati dell'app (chiamata all'avvio).
pub fn init(app_data_dir: PathBuf) {
    let _ = AI_DIR.set(app_data_dir.join("ai"));
}

fn ai_dir() -> Result<&'static Path, String> {
    AI_DIR
        .get()
        .map(PathBuf::as_path)
        .ok_or_else(|| "cartella dati dell'app non trovata".to_string())
}

#[derive(Serialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct LocalAiStatus {
    /// Falso se per questo sistema non c'è il programma (per ora solo Mac Apple Silicon).
    pub supported: bool,
    /// Programma e modello scaricati e verificati.
    pub installed: bool,
    pub model: String,
    /// Byte ancora da scaricare.
    pub download_bytes: f64,
    /// Spazio occupato su disco.
    pub disk_bytes: f64,
    pub running: bool,
    pub downloading: bool,
}

#[tauri::command]
#[specta::specta]
pub async fn local_ai_status() -> Result<LocalAiStatus, String> {
    let ai = ai_dir()?;
    let model = &files::MODEL;
    let runtime_ok = files::RUNTIME
        .as_ref()
        .is_some_and(|r| files::runtime_installed(ai, r));
    let model_ok = files::model_installed(ai, model);
    let mut download_bytes = 0;
    if !runtime_ok {
        download_bytes += files::RUNTIME.as_ref().map_or(0, |r| r.asset.size);
    }
    if !model_ok {
        download_bytes += model.asset.size;
    }
    Ok(LocalAiStatus {
        supported: files::RUNTIME.is_some(),
        installed: runtime_ok && model_ok,
        model: model.id.to_string(),
        download_bytes: download_bytes as f64,
        disk_bytes: files::disk_usage(ai) as f64,
        running: server::running().await,
        downloading: DOWNLOADING.load(Ordering::Relaxed),
    })
}

/// Scarica quello che manca (programma e/o modello), con l'avanzamento negli eventi
/// `progressEvent` (id `local_ai_download`).
#[tauri::command]
#[specta::specta]
pub async fn local_ai_download(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    let Some(runtime) = files::RUNTIME.as_ref() else {
        return Err("l'AI integrata non è disponibile su questo sistema".to_string());
    };
    if DOWNLOADING.swap(true, Ordering::SeqCst) {
        return Err("scaricamento già in corso".to_string());
    }
    files::CANCEL.store(false, Ordering::SeqCst);
    let result = download_all(&app, &state, runtime).await;
    DOWNLOADING.store(false, Ordering::SeqCst);
    // Avanzamento chiuso anche in caso di errore: la pagina torna allo stato normale.
    let _ = update_progress(
        &state.progress_state,
        &app,
        PROGRESS_ID.to_string(),
        100.0,
        true,
    );
    match &result {
        Ok(()) => info!("AI integrata: {} scaricata", files::MODEL.id),
        Err(e) => warn!("AI integrata: scaricamento non riuscito: {e}"),
    }
    result
}

async fn download_all(
    app: &tauri::AppHandle,
    state: &tauri::State<'_, AppState>,
    runtime: &files::Runtime,
) -> Result<(), String> {
    let ai = ai_dir()?;
    let model = &files::MODEL;
    let need_runtime = !files::runtime_installed(ai, runtime);
    let need_model = !files::model_installed(ai, model);
    let total = (if need_runtime { runtime.asset.size } else { 0 })
        + (if need_model { model.asset.size } else { 0 });
    let mut done: u64 = 0;
    // Un evento ogni mezzo punto percentuale basta per la barra.
    let mut last = -1.0_f32;
    let mut report = |bytes: u64| {
        let pct = if total == 0 {
            100.0
        } else {
            (bytes as f32 / total as f32 * 100.0).min(99.9)
        };
        if pct - last >= 0.5 {
            last = pct;
            let _ = update_progress(
                &state.progress_state,
                app,
                PROGRESS_ID.to_string(),
                pct,
                false,
            );
        }
    };
    report(0);
    files::remove_stale(ai, model, Some(runtime));
    if need_runtime {
        let archive = ai.join("runtime").join(runtime.asset.file);
        files::download(&runtime.asset, &archive, |b| report(done + b)).await?;
        let extracted = files::extract_runtime(&archive, ai, runtime);
        let _ = std::fs::remove_file(&archive);
        extracted?;
        files::mark_verified(&files::runtime_dir(ai, runtime), runtime.asset.sha256)?;
        done += runtime.asset.size;
    }
    if need_model {
        let path = files::model_path(ai, model);
        files::download(&model.asset, &path, |b| report(done + b)).await?;
        files::mark_verified(&path, model.asset.sha256)?;
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn local_ai_cancel() {
    files::CANCEL.store(true, Ordering::SeqCst);
}

/// Chiude il server ed elimina programma e modello.
#[tauri::command]
#[specta::specta]
pub async fn local_ai_delete() -> Result<(), String> {
    let ai = ai_dir()?;
    if DOWNLOADING.load(Ordering::Relaxed) {
        return Err("scaricamento in corso".to_string());
    }
    server::stop(ai).await;
    if ai.exists() {
        std::fs::remove_dir_all(ai).map_err(|e| e.to_string())?;
    }
    info!("AI integrata: eliminata");
    Ok(())
}

/// Server acceso per una richiesta: indirizzo e nome del modello. Errore chiaro se l'AI non è
/// stata scaricata.
pub async fn lease() -> Result<(Lease, String), CoachError> {
    let ai = ai_dir().map_err(CoachError::Server)?;
    let runtime = files::RUNTIME.as_ref().ok_or_else(|| {
        CoachError::NotInstalled("l'AI integrata non è disponibile su questo sistema".to_string())
    })?;
    let model = &files::MODEL;
    if !files::runtime_installed(ai, runtime) || !files::model_installed(ai, model) {
        return Err(CoachError::NotInstalled(String::new()));
    }
    let lease = server::lease(ai, runtime, model)
        .await
        .map_err(|e| CoachError::Server(format!("AI integrata: {e}")))?;
    Ok((lease, model.id.to_string()))
}

/// Modelli dell'AI integrata (per la verifica della connessione).
pub fn models() -> Result<Vec<String>, CoachError> {
    let ai = ai_dir().map_err(CoachError::Server)?;
    let installed = files::RUNTIME
        .as_ref()
        .is_some_and(|r| files::runtime_installed(ai, r))
        && files::model_installed(ai, &files::MODEL);
    if installed {
        Ok(vec![files::MODEL.id.to_string()])
    } else {
        Err(CoachError::NotInstalled(String::new()))
    }
}

/// Chiude il server all'uscita dall'app.
pub fn shutdown() {
    server::shutdown(AI_DIR.get().map(PathBuf::as_path));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_url_is_recognized() {
        assert!(is_builtin("builtin://ai"));
        assert!(is_builtin(" builtin://ai "));
        assert!(!is_builtin("http://localhost:1234/v1"));
    }

    /// Richiesta vera del Coach (6... Ba7?, Partita Italiana) senza i nomi dei giocatori, come
    /// le riceve l'AI integrata. Valutazioni dal punto di vista del Bianco.
    fn sample_request() -> crate::coach::types::CoachMoveRequest {
        use crate::coach::types::{CoachGameInfo, CoachLine, CoachMoveRequest, CoachScore};
        let line = |uci: &[&str], cp: i32| CoachLine {
            uci_moves: uci.iter().map(|m| m.to_string()).collect(),
            score: CoachScore {
                cp: Some(cp),
                mate: None,
            },
        };
        CoachMoveRequest {
            fen: "r1bqk1nr/1pp2ppp/2np4/p1b1p3/2B1P3/2NPBN2/PPP2PPP/R2QK2R b KQkq - 1 6".into(),
            move_uci: "c5a7".into(),
            best_lines: vec![
                line(&["c6d4", "h2h3", "a5a4", "a2a3", "c7c6", "e1g1"], 13),
                line(&["c5e3", "f2e3", "g8f6"], 18),
            ],
            reply_line: Some(line(
                &["e3a7", "a8a7", "d3d4", "e5d4", "f3d4", "g8f6", "d1d2"],
                143,
            )),
            annotation: "?".into(),
            book: false,
            clock_seconds: Some(584.0),
            game: CoachGameInfo {
                white_elo: Some(1183),
                black_elo: Some(1178),
                user_color: Some("black".into()),
                ..Default::default()
            },
            level: "beginner".into(),
        }
    }

    /// Prova vera: scarica (se manca) e avvia l'AI integrata in una cartella temporanea, poi
    /// chiede la spiegazione di una mossa con il prompt vero del Coach.
    /// `cargo test --no-default-features -- --ignored local_ai_real`
    /// Variabile AI_DIR per riusare una cartella già scaricata.
    #[tokio::test]
    #[ignore]
    async fn local_ai_real() {
        let dir = std::env::var("AI_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir().join("encroissant-ai-test"));
        let ai = dir.join("ai");
        init(dir.clone());
        let runtime = files::RUNTIME.as_ref().unwrap();
        if !files::runtime_installed(&ai, runtime) {
            let archive = ai.join("runtime").join(runtime.asset.file);
            files::download(&runtime.asset, &archive, |_| {})
                .await
                .unwrap();
            files::extract_runtime(&archive, &ai, runtime).unwrap();
            std::fs::remove_file(&archive).unwrap();
            files::mark_verified(&files::runtime_dir(&ai, runtime), runtime.asset.sha256).unwrap();
        }
        if !files::model_installed(&ai, &files::MODEL) {
            let path = files::model_path(&ai, &files::MODEL);
            files::download(&files::MODEL.asset, &path, |_| {})
                .await
                .unwrap();
            files::mark_verified(&path, files::MODEL.asset.sha256).unwrap();
        }
        let settings = crate::coach::types::CoachSettings {
            url: BUILTIN_URL.to_string(),
            model: String::new(),
            temperature: 0.3,
            max_tokens: 300,
            api_key: None,
            reasoning_effort: None,
            share_player_names: false,
        };
        let prompt = crate::coach::prompt::build_prompt(&sample_request()).unwrap();
        let start = std::time::Instant::now();
        let text = crate::coach::llm::chat(&settings, &prompt.system, &prompt.user)
            .await
            .unwrap();
        let issues = crate::coach::check::check(&prompt.user, &text);
        println!("{} ms: {text}\nproblemi: {issues:?}", start.elapsed().as_millis());
        assert!(!text.is_empty());
        assert!(server::running().await);
        shutdown();
    }
}
