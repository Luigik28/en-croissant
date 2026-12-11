//! Coach (fork): spiega le mosse con un LLM locale (LM Studio).
//!
//! Divisione dei compiti: Stockfish calcola (le linee arrivano dal frontend, che riusa
//! `analyze_game`), questo modulo estrae i fatti dalla posizione e costruisce il prompt,
//! l'LLM scrive solo la spiegazione in italiano.

mod book;
pub mod cache;
pub mod check;
pub mod facts;
pub mod learn;
mod llm;
pub mod local;
pub mod prompt;
pub mod study;
pub mod types;

use std::time::Instant;

use log::{info, warn};
use serde::Serialize;
use specta::Type;

use types::{CoachError, CoachExplanation, CoachMoveRequest, CoachSettings};

#[tauri::command]
#[specta::specta]
pub async fn coach_explain_move(
    mut request: CoachMoveRequest,
    settings: CoachSettings,
) -> Result<CoachExplanation, CoachError> {
    // Ai servizi cloud non si inviano i nomi dei giocatori: bastano colori ed Elo.
    if !settings.share_player_names {
        request.game.white = None;
        request.game.black = None;
    }
    let prompt = prompt::build_prompt(&request).map_err(CoachError::InvalidInput)?;
    let start = Instant::now();
    let text = llm::chat(&settings, &prompt.system, &prompt.user)
        .await
        .inspect_err(|e| log_failure("spiegazione", &settings.url, &settings.model, e))?;
    let elapsed_ms = start.elapsed().as_millis().min(u32::MAX as u128) as u32;
    info!(
        "Coach: spiegata la mossa {} con {} in {} ms",
        request.move_uci, settings.model, elapsed_ms
    );
    Ok(CoachExplanation {
        text,
        model: settings.model,
        elapsed_ms,
        prompt: prompt.user,
    })
}

#[tauri::command]
#[specta::specta]
pub async fn coach_list_models(
    url: String,
    api_key: Option<String>,
    key_check_path: Option<String>,
) -> Result<Vec<String>, CoachError> {
    llm::list_models(&url, api_key.as_deref(), key_check_path.as_deref())
        .await
        .inspect_err(|e| log_failure("elenco dei modelli", &url, "", e))
}

/// Errore del server LLM nel log: servizio, modello e motivo. Mai la chiave né il prompt.
fn log_failure(what: &str, url: &str, model: &str, error: &CoachError) {
    let host = url
        .split("://")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .unwrap_or(url);
    warn!("Coach: errore in {what} ({host} {model}): {error:?}");
}

/// Informazioni per le categorie delle mosse di una linea. `fens[0]` è la posizione iniziale,
/// `fens[i]` quella dopo la mossa i.
#[derive(Serialize, Debug, Type)]
#[serde(rename_all = "camelCase")]
pub struct CoachLineInfo {
    /// Indice dell'ultima mossa da libro (0 = nessuna): le mosse 1..=last_book sono da libro.
    pub last_book: u32,
    /// Per ogni posizione, la prima scelta di Stockfish in SAN, se è nell'archivio delle analisi.
    pub best_san: Vec<Option<String>>,
}

#[tauri::command]
#[specta::specta]
pub async fn coach_line_info(fens: Vec<String>, app: tauri::AppHandle) -> CoachLineInfo {
    let best_san = cached(&app, &fens)
        .into_iter()
        .map(|c| c.and_then(|c| cache::best_san(&c.lines)))
        .collect();
    CoachLineInfo {
        last_book: book::last_book_index(&fens),
        best_san,
    }
}

/// Analisi archiviata di una posizione.
#[derive(Serialize, Debug, Type)]
#[serde(rename_all = "camelCase")]
pub struct CoachCachedAnalysis {
    /// Linee del motore in JSON, nel formato `BestMoves[]`.
    pub lines: String,
    pub is_sacrifice: bool,
}

/// Analisi archiviate per ogni FEN (null se la posizione non è mai stata analizzata).
#[tauri::command]
#[specta::specta]
pub async fn coach_cached_analysis(
    fens: Vec<String>,
    app: tauri::AppHandle,
) -> Vec<Option<CoachCachedAnalysis>> {
    cached(&app, &fens)
}

fn cached(app: &tauri::AppHandle, fens: &[String]) -> Vec<Option<CoachCachedAnalysis>> {
    let loaded = cache::db_path(app)
        .ok_or_else(|| "cartella dati dell'app non trovata".to_string())
        .and_then(|path| cache::load(&path, fens).map_err(|e| e.to_string()));
    match loaded {
        Ok(rows) => rows
            .into_iter()
            .map(|r| {
                r.map(|(lines, is_sacrifice)| CoachCachedAnalysis {
                    lines,
                    is_sacrifice,
                })
            })
            .collect(),
        Err(e) => {
            warn!("Coach: archivio delle analisi non leggibile: {e}");
            fens.iter().map(|_| None).collect()
        }
    }
}
