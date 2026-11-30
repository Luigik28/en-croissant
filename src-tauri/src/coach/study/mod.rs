//! Piano di studi, Diagnosi punto 2 (fork): analisi Stockfish in blocco delle partite scelte.
//!
//! Più processi Stockfish lavorano in parallelo su partite diverse. Per ogni partita:
//! 1. passata veloce su tutte le posizioni dopo le mosse da libro;
//! 2. passata approfondita solo sui momenti utili alla Diagnosi (vedi `moments`);
//! 3. le linee finiscono nell'archivio delle analisi (lo stesso di report e Coach) e la partita
//!    in `study.db`, così un'analisi interrotta riprende saltando le partite già fatte.
//!
//! Il lavoro gira in background: si controlla con i comandi `study_*` (stato, pausa, annullo).

mod classify;
mod clocks;
#[cfg(test)]
mod dataset;
mod engine;
mod exercises;
mod explain;
mod games;
mod knowledge;
mod lesson;
mod moments;
mod report;
mod store;
mod structure;
mod teach;
mod themes;
mod theory;
mod verify;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use duckdb::DuckdbConnectionManager;
use lazy_static::lazy_static;
use log::{info, warn};
use r2d2::Pool;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shakmaty::Position;
use specta::Type;

use super::{book, cache};
use crate::AppState;
use engine::Worker;
use moments::{deep_targets, eval_of};

/// Hash di ogni processo Stockfish, in MB (4 processi = 256 MB, come da CLAUDE.md).
const HASH_MB: u32 = 64;

/// Una partita da analizzare.
#[derive(Deserialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyGameRef {
    /// Percorso del database.
    pub db: String,
    pub id: i32,
    /// Nome del giocatore in quel database (per sapere quali mosse sono sue).
    pub player: String,
    /// Semimosse, per la barra di avanzamento.
    pub plies: u32,
}

#[derive(Deserialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyStartRequest {
    /// Percorso del motore.
    pub engine: String,
    pub workers: u32,
    pub fast_depth: u32,
    pub deep_depth: u32,
    pub games: Vec<StudyGameRef>,
}

/// Stato dell'analisi in blocco, letto periodicamente dalla pagina.
#[derive(Serialize, Debug, Clone, Default, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyJobStatus {
    pub running: bool,
    pub paused: bool,
    pub finished: bool,
    pub cancelled: bool,
    pub games_total: u32,
    pub games_done: u32,
    /// Già analizzate in precedenza: saltate.
    pub games_skipped: u32,
    pub games_failed: u32,
    /// Posizioni delle partite da fare e quelle già percorse (per la barra).
    pub positions_total: u32,
    pub positions_done: u32,
    /// Posizioni passate davvero al motore (le altre erano libro, archivio o fine partita).
    pub positions_analyzed: u32,
    /// Tempo di lavoro, senza le pause.
    pub elapsed_ms: u32,
    /// Tempo rimanente stimato dalla velocità misurata.
    pub eta_ms: Option<u32>,
    pub last_error: Option<String>,
}

struct Job {
    status: Mutex<StudyJobStatus>,
    paused: AtomicBool,
    cancelled: AtomicBool,
    started: Instant,
    /// Tempo passato in pausa (ms) e inizio della pausa in corso.
    pause: Mutex<(u64, Option<Instant>)>,
}

impl Job {
    fn active_ms(&self) -> u64 {
        let (paused_ms, since) = *self.pause.lock().unwrap();
        let current = since.map(|s| s.elapsed().as_millis() as u64).unwrap_or(0);
        (self.started.elapsed().as_millis() as u64).saturating_sub(paused_ms + current)
    }

    fn update(&self, f: impl FnOnce(&mut StudyJobStatus)) {
        f(&mut self.status.lock().unwrap());
    }

    /// Aspetta durante la pausa; false se l'analisi è stata annullata.
    async fn keep_going(&self) -> bool {
        while self.paused.load(Ordering::SeqCst) && !self.cancelled.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        !self.cancelled.load(Ordering::SeqCst)
    }
}

lazy_static! {
    static ref JOB: Mutex<Option<Arc<Job>>> = Mutex::new(None);
}

fn current_job() -> Option<Arc<Job>> {
    JOB.lock().unwrap().clone()
}

/// Impostazioni del lavoro, condivise dai processi.
struct Settings {
    engine: PathBuf,
    fast_depth: u32,
    deep_depth: u32,
    archive: PathBuf,
    study: PathBuf,
}

#[tauri::command]
#[specta::specta]
pub async fn study_start(
    request: StudyStartRequest,
    state: tauri::State<'_, AppState>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    if current_job().is_some_and(|j| j.status.lock().unwrap().running) {
        return Err("c'è già un'analisi in corso".into());
    }
    let archive = cache::db_path(&app).ok_or("cartella dati dell'app non trovata")?;
    let study = store::db_path(&app).ok_or("cartella dati dell'app non trovata")?;

    // Partite già analizzate con queste profondità: si saltano.
    let dbs: Vec<String> = request
        .games
        .iter()
        .map(|g| g.db.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let done: HashSet<(String, i32)> =
        store::analyzed(&study, &dbs, request.fast_depth, request.deep_depth)
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect();
    let (skipped, todo): (Vec<_>, Vec<_>) = request
        .games
        .into_iter()
        .partition(|g| done.contains(&(g.db.clone(), g.id)));

    // Connessioni ai database (le stesse dell'app).
    let mut pools: HashMap<String, Arc<Pool<DuckdbConnectionManager>>> = HashMap::new();
    for db in &dbs {
        let pool = crate::db::get_duckdb_pool(&state, Path::new(db)).map_err(|e| e.to_string())?;
        pools.insert(db.clone(), pool);
    }

    let job = Arc::new(Job {
        status: Mutex::new(StudyJobStatus {
            running: true,
            games_total: todo.len() as u32,
            games_skipped: skipped.len() as u32,
            positions_total: todo.iter().map(|g| g.plies + 1).sum(),
            ..Default::default()
        }),
        paused: AtomicBool::new(false),
        cancelled: AtomicBool::new(false),
        started: Instant::now(),
        pause: Mutex::new((0, None)),
    });
    *JOB.lock().unwrap() = Some(job.clone());

    let settings = Arc::new(Settings {
        engine: PathBuf::from(request.engine),
        fast_depth: request.fast_depth,
        deep_depth: request.deep_depth.max(request.fast_depth),
        archive,
        study,
    });
    let workers = request.workers.clamp(1, 8) as usize;
    info!(
        "Diagnosi: analisi di {} partite ({} già fatte) con {} processi, profondità {} e {}",
        todo.len(),
        skipped.len(),
        workers,
        settings.fast_depth,
        settings.deep_depth
    );
    tauri::async_runtime::spawn(run_job(job, settings, pools, todo, workers));
    Ok(())
}

async fn run_job(
    job: Arc<Job>,
    settings: Arc<Settings>,
    pools: HashMap<String, Arc<Pool<DuckdbConnectionManager>>>,
    games: Vec<StudyGameRef>,
    workers: usize,
) {
    let queue = Arc::new(Mutex::new(VecDeque::from(games)));
    let pools = Arc::new(pools);
    let mut handles = Vec::new();
    for _ in 0..workers {
        let (job, settings, queue, pools) =
            (job.clone(), settings.clone(), queue.clone(), pools.clone());
        handles.push(tauri::async_runtime::spawn(async move {
            let mut worker = match Worker::start(settings.engine.clone(), HASH_MB).await {
                Ok(w) => w,
                Err(e) => {
                    warn!("Diagnosi: motore non avviato: {e}");
                    job.update(|s| s.last_error = Some(format!("motore non avviato: {e}")));
                    return;
                }
            };
            loop {
                if !job.keep_going().await {
                    return;
                }
                let Some(game) = queue.lock().unwrap().pop_front() else {
                    return;
                };
                let Some(pool) = pools.get(&game.db) else {
                    continue;
                };
                if let Err(e) = analyze_game(&mut worker, pool, &game, &settings, &job).await {
                    if job.cancelled.load(Ordering::SeqCst) {
                        return;
                    }
                    warn!(
                        "Diagnosi: partita {} di {} non analizzata: {e}",
                        game.id, game.db
                    );
                    job.update(|s| {
                        s.games_failed += 1;
                        s.last_error = Some(e);
                    });
                    // Il motore potrebbe essersi chiuso: se ne avvia un altro.
                    match Worker::start(settings.engine.clone(), HASH_MB).await {
                        Ok(w) => worker = w,
                        Err(_) => return,
                    }
                }
            }
        }));
    }
    for h in handles {
        let _ = h.await;
    }
    let cancelled = job.cancelled.load(Ordering::SeqCst);
    let elapsed = job.active_ms();
    job.update(|s| {
        s.running = false;
        s.paused = false;
        s.finished = !cancelled;
        s.cancelled = cancelled;
        s.elapsed_ms = elapsed as u32;
        s.eta_ms = None;
    });
    info!(
        "Diagnosi: analisi {}",
        if cancelled { "annullata" } else { "completata" }
    );
}

/// Profondità delle linee salvate (prima linea).
fn depth_of(lines: &Value) -> u32 {
    lines[0]["depth"].as_u64().unwrap_or(0) as u32
}

async fn analyze_game(
    worker: &mut Worker,
    pool: &Arc<Pool<DuckdbConnectionManager>>,
    game: &StudyGameRef,
    settings: &Settings,
    job: &Job,
) -> Result<(), String> {
    let loaded = games::load_game(pool, game.id)?;
    let n = loaded.positions.len();
    let user = loaded.color_of(&game.player);
    let turns: Vec<_> = loaded.positions.iter().map(|p| p.turn()).collect();
    // Le mosse da libro non si analizzano: si parte dalla posizione dopo l'ultima.
    let start = (book::last_book_index(&loaded.fens) as usize).min(n.saturating_sub(1));

    // Linee già nell'archivio (anche da report e Coach).
    let archived = cache::load(&settings.archive, &loaded.fens).map_err(|e| e.to_string())?;
    let mut lines: Vec<Option<Value>> = archived
        .into_iter()
        .map(|a| a.and_then(|(json, _)| serde_json::from_str(&json).ok()))
        .collect();
    lines.resize(n, None);

    let mut to_save: HashMap<usize, Value> = HashMap::new();
    let mut analyzed = 0u32;
    let mut engine_ms = 0u64;
    // Le posizioni del libro contano come percorse.
    job.update(|s| s.positions_done += start as u32);

    // 1. Passata veloce.
    for k in start..n {
        if !job.keep_going().await {
            return Err("annullata".into());
        }
        let pos = &loaded.positions[k];
        let known = lines[k]
            .as_ref()
            .is_some_and(|l| depth_of(l) >= settings.fast_depth);
        if !pos.is_game_over() && !known {
            let t = Instant::now();
            let best = worker.analyze(pos, settings.fast_depth).await?;
            engine_ms += t.elapsed().as_millis() as u64;
            analyzed += 1;
            let value = serde_json::to_value(&best).map_err(|e| e.to_string())?;
            to_save.insert(k, value.clone());
            lines[k] = Some(value);
        }
        job.update(|s| {
            s.positions_done += 1;
            s.positions_analyzed += u32::from(!known && !pos.is_game_over());
        });
    }

    // 2. Passata approfondita sui momenti utili.
    let evals: Vec<_> = lines.iter().map(|l| l.as_ref().and_then(eval_of)).collect();
    for k in deep_targets(&evals, &turns, start, user) {
        if !job.keep_going().await {
            return Err("annullata".into());
        }
        let pos = &loaded.positions[k];
        let deep_enough = lines[k]
            .as_ref()
            .is_some_and(|l| depth_of(l) >= settings.deep_depth);
        if pos.is_game_over() || deep_enough {
            continue;
        }
        let t = Instant::now();
        let best = worker.analyze(pos, settings.deep_depth).await?;
        engine_ms += t.elapsed().as_millis() as u64;
        analyzed += 1;
        let value = serde_json::to_value(&best).map_err(|e| e.to_string())?;
        to_save.insert(k, value.clone());
        lines[k] = Some(value);
        job.update(|s| s.positions_analyzed += 1);
    }

    // 3. Salvataggio: archivio delle posizioni e partita analizzata.
    let stored: Vec<cache::StoredPosition> = to_save
        .into_iter()
        .filter_map(|(k, value)| {
            Some(cache::StoredPosition {
                key: cache::position_key(&loaded.fens[k])?,
                depth: depth_of(&value),
                is_sacrifice: false,
                lines: value.to_string(),
            })
        })
        .collect();
    cache::save(&settings.archive, &stored).map_err(|e| e.to_string())?;
    store::mark_analyzed(
        &settings.study,
        &store::AnalyzedGame {
            db_file: &game.db,
            game_id: game.id,
            player: &game.player,
            fast_depth: settings.fast_depth,
            deep_depth: settings.deep_depth,
            positions: analyzed,
            engine_ms,
        },
    )
    .map_err(|e| e.to_string())?;
    // 4. Classificazione (punto 3): fatti deterministici nel dataset di study.db.
    save_classified(settings, game, &loaded, &lines);

    let elapsed = job.active_ms();
    job.update(|s| {
        s.games_done += 1;
        s.elapsed_ms = elapsed as u32;
        let done = s.games_done + s.games_failed;
        let remaining = s.games_total.saturating_sub(done);
        s.eta_ms = (done > 0).then(|| (elapsed / done as u64 * remaining as u64) as u32);
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn study_status() -> Option<StudyJobStatus> {
    let job = current_job()?;
    let elapsed = job.active_ms();
    let mut status = job.status.lock().unwrap().clone();
    if status.running {
        status.elapsed_ms = elapsed as u32;
        status.paused = job.paused.load(Ordering::SeqCst);
    }
    Some(status)
}

#[tauri::command]
#[specta::specta]
pub fn study_pause(paused: bool) {
    let Some(job) = current_job() else {
        return;
    };
    let was = job.paused.swap(paused, Ordering::SeqCst);
    let mut pause = job.pause.lock().unwrap();
    match (was, paused) {
        (false, true) => pause.1 = Some(Instant::now()),
        (true, false) => {
            if let Some(since) = pause.1.take() {
                pause.0 += since.elapsed().as_millis() as u64;
            }
        }
        _ => {}
    }
    drop(pause);
    job.update(|s| s.paused = paused);
}

#[tauri::command]
#[specta::specta]
pub fn study_cancel() {
    if let Some(job) = current_job() {
        job.cancelled.store(true, Ordering::SeqCst);
        job.paused.store(false, Ordering::SeqCst);
    }
}

/// Partita già analizzata (database e id).
#[derive(Serialize, Deserialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyGameKey {
    pub db: String,
    pub id: i32,
}

#[derive(Serialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyAnalyzed {
    pub games: Vec<StudyGameKey>,
    /// Secondi di motore per posizione misurati finora (un solo processo), se ci sono dati.
    pub seconds_per_position: Option<f64>,
    /// Partite già classificate con le regole attuali (dataset della Diagnosi).
    pub classified: Vec<StudyGameKey>,
}

/// Partite già analizzate con le profondità indicate, e velocità misurata, per il riepilogo.
#[tauri::command]
#[specta::specta]
pub async fn study_analyzed(
    dbs: Vec<String>,
    fast_depth: u32,
    deep_depth: u32,
    app: tauri::AppHandle,
) -> Result<StudyAnalyzed, String> {
    let path = store::db_path(&app).ok_or("cartella dati dell'app non trovata")?;
    let games = store::analyzed(&path, &dbs, fast_depth, deep_depth)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|(db, id)| StudyGameKey { db, id })
        .collect();
    let seconds_per_position = store::seconds_per_position(&path).map_err(|e| e.to_string())?;
    let classified = store::classified(&path, &dbs)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|(db, id)| StudyGameKey { db, id })
        .collect();
    Ok(StudyAnalyzed {
        classified,
        games,
        seconds_per_position,
    })
}

/// Classifica una partita analizzata e salva il risultato; gli errori finiscono nel log.
fn save_classified(
    settings: &Settings,
    game: &StudyGameRef,
    loaded: &games::LoadedGame,
    lines: &[Option<Value>],
) -> bool {
    let Some(c) = classify::classify(loaded, lines, &game.player) else {
        return false;
    };
    match store::save_classification(&settings.study, &game.db, game.id, &game.player, &c) {
        Ok(()) => true,
        Err(e) => {
            warn!(
                "Diagnosi: classificazione della partita {} non salvata: {e}",
                game.id
            );
            false
        }
    }
}

/// Classifica partite già analizzate (senza motore: legge le linee dall'archivio), per esempio
/// quelle analizzate prima che esistesse la classificazione. Restituisce quante ne ha classificate.
#[tauri::command]
#[specta::specta]
pub async fn study_classify(
    games: Vec<StudyGameRef>,
    state: tauri::State<'_, AppState>,
    app: tauri::AppHandle,
) -> Result<u32, String> {
    let settings = Settings {
        engine: PathBuf::new(),
        fast_depth: 0,
        deep_depth: 0,
        archive: cache::db_path(&app).ok_or("cartella dati dell'app non trovata")?,
        study: store::db_path(&app).ok_or("cartella dati dell'app non trovata")?,
    };
    let mut pools: HashMap<String, Arc<Pool<DuckdbConnectionManager>>> = HashMap::new();
    for g in &games {
        if !pools.contains_key(&g.db) {
            let pool =
                crate::db::get_duckdb_pool(&state, Path::new(&g.db)).map_err(|e| e.to_string())?;
            pools.insert(g.db.clone(), pool);
        }
    }
    let t = Instant::now();
    let count = tauri::async_runtime::spawn_blocking(move || {
        let mut count = 0u32;
        for g in &games {
            let Some(pool) = pools.get(&g.db) else {
                continue;
            };
            let loaded = match games::load_game(pool, g.id) {
                Ok(l) => l,
                Err(e) => {
                    warn!("Diagnosi: partita {} non letta: {e}", g.id);
                    continue;
                }
            };
            let lines: Vec<Option<Value>> = cache::load(&settings.archive, &loaded.fens)
                .unwrap_or_default()
                .into_iter()
                .map(|a| a.and_then(|(json, _)| serde_json::from_str(&json).ok()))
                .collect();
            count += u32::from(save_classified(&settings, g, &loaded, &lines));
        }
        count
    })
    .await
    .map_err(|e| e.to_string())?;
    info!(
        "Diagnosi: classificate {count} partite in {} ms",
        t.elapsed().as_millis()
    );
    Ok(count)
}

#[derive(Serialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyCount {
    pub key: String,
    pub count: u32,
}

#[derive(Serialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyThemeCount {
    pub theme: String,
    /// "missed", "found" o "allowed".
    pub direction: String,
    pub count: u32,
}

/// Conteggi del dataset per le partite indicate (riquadro di controllo della Diagnosi).
#[derive(Serialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyDataset {
    pub games: u32,
    pub moves: u32,
    pub errors: u32,
    pub thrown: u32,
    pub by_category: Vec<StudyCount>,
    pub by_theme: Vec<StudyThemeCount>,
}

#[tauri::command]
#[specta::specta]
pub async fn study_dataset(
    games: Vec<StudyGameKey>,
    app: tauri::AppHandle,
) -> Result<StudyDataset, String> {
    let path = store::db_path(&app).ok_or("cartella dati dell'app non trovata")?;
    let keys: Vec<(String, i32)> = games.into_iter().map(|g| (g.db, g.id)).collect();
    let s = store::dataset_summary(&path, &keys).map_err(|e| e.to_string())?;
    Ok(StudyDataset {
        games: s.games,
        moves: s.moves,
        errors: s.errors,
        thrown: s.thrown,
        by_category: s
            .by_category
            .into_iter()
            .map(|(key, count)| StudyCount { key, count })
            .collect(),
        by_theme: s
            .by_theme
            .into_iter()
            .map(|(theme, direction, count)| StudyThemeCount {
                theme,
                direction,
                count,
            })
            .collect(),
    })
}

/// Rapporto di diagnosi (punto 4) sulle partite indicate, con le spiegazioni dell'AI già
/// generate per gli stessi dati (punto 5).
#[tauri::command]
#[specta::specta]
pub async fn study_report(
    games: Vec<StudyGameKey>,
    app: tauri::AppHandle,
) -> Result<report::StudyReport, String> {
    let path = store::db_path(&app).ok_or("cartella dati dell'app non trovata")?;
    let archive = cache::db_path(&app);
    let keys: Vec<(String, i32)> = games.into_iter().map(|g| (g.db, g.id)).collect();
    tauri::async_runtime::spawn_blocking(move || {
        let mut report = store::report(&path, &keys).map_err(|e| e.to_string())?;
        let n = report.overview.games;
        let conn = store::connect(&path).ok();
        for a in report.aspects.iter_mut().filter(|a| a.weakness) {
            a.explanation = store::explanation(&path, &a.key, &explain::signature(a, n))
                .ok()
                .flatten();
            // Lezione (fase 2): base di conoscenza e lezione dell'AI già generata.
            a.knowledge = teach::aspect_knowledge(a).map(|k| k.text.to_string());
            if let Some(conn) = &conn {
                let lines = example_lines(conn, archive.as_deref(), &a.examples);
                let prompt = teach::aspect_prompt(a, n, &lines);
                a.lesson =
                    store::explanation(&path, &lesson_key(&a.key), &teach::signature(&prompt))
                        .ok()
                        .flatten();
            }
        }
        Ok(report)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyExplanation {
    pub text: String,
    pub model: String,
    pub elapsed_ms: u32,
}

/// Spiegazione dell'AI di un punto debole (punto 5), salvata in study.db per non rigenerarla.
#[tauri::command]
#[specta::specta]
pub async fn study_explain(
    aspect: report::StudyAspect,
    games: u32,
    settings: crate::coach::types::CoachSettings,
    app: tauri::AppHandle,
) -> Result<StudyExplanation, crate::coach::types::CoachError> {
    let prompt = explain::build_prompt(&aspect, games);
    let start = Instant::now();
    let text = crate::coach::llm::chat(&settings, &prompt.system, &prompt.user)
        .await
        .inspect_err(|e| {
            crate::coach::log_failure(
                "spiegazione del punto debole",
                &settings.url,
                &settings.model,
                e,
            )
        })?;
    let elapsed_ms = start.elapsed().as_millis().min(u32::MAX as u128) as u32;
    if let Some(path) = store::db_path(&app) {
        if let Err(e) = store::save_explanation(
            &path,
            &aspect.key,
            &explain::signature(&aspect, games),
            &settings.model,
            &text,
        ) {
            warn!("Diagnosi: spiegazione non salvata: {e}");
        }
    }
    info!(
        "Diagnosi: spiegato il punto debole {} con {} in {} ms",
        aspect.key, settings.model, elapsed_ms
    );
    Ok(StudyExplanation {
        text,
        model: settings.model,
        elapsed_ms,
    })
}

/// Chiave delle lezioni in `explanations`, separata da quella delle spiegazioni della Diagnosi.
fn lesson_key(key: &str) -> String {
    format!("lesson:{key}")
}

/// Linea migliore dell'archivio per ogni esempio (dalla posizione prima della mossa sbagliata).
fn example_lines(
    conn: &rusqlite::Connection,
    archive: Option<&Path>,
    examples: &[report::StudyExample],
) -> Vec<Option<Vec<String>>> {
    let Some(archive) = archive else {
        return vec![None; examples.len()];
    };
    let fens: Vec<String> = examples
        .iter()
        .map(|e| {
            conn.query_row(
                "SELECT fen FROM moves WHERE db_file = ?1 AND game_id = ?2 AND ply = ?3",
                rusqlite::params![e.db, e.game_id, e.ply],
                |r| r.get(0),
            )
            .unwrap_or_default()
        })
        .collect();
    match cache::load(archive, &fens) {
        Ok(lines) => lines
            .into_iter()
            .map(|l| {
                l.map(|(json, _)| exercises::best_line(&json, 6))
                    .filter(|line| !line.is_empty())
            })
            .collect(),
        Err(_) => vec![None; examples.len()],
    }
}

/// Lezione (fase 2) sulle partite indicate: gruppi per struttura, squilibrio e finale, aperture
/// per colore, con le lezioni dell'AI già generate per gli stessi dati. `notes_dir` è la
/// cartella delle note personali (file .md o .txt), se c'è.
#[tauri::command]
#[specta::specta]
pub async fn study_lesson(
    games: Vec<StudyGameKey>,
    notes_dir: Option<String>,
    app: tauri::AppHandle,
) -> Result<lesson::StudyLesson, String> {
    let path = store::db_path(&app).ok_or("cartella dati dell'app non trovata")?;
    let archive = cache::db_path(&app);
    let keys: Vec<(String, i32)> = games.into_iter().map(|g| (g.db, g.id)).collect();
    tauri::async_runtime::spawn_blocking(move || {
        if !path.exists() || keys.is_empty() {
            return Ok(lesson::StudyLesson::default());
        }
        let conn = store::open_selection(&path, &keys).map_err(|e| e.to_string())?;
        let notes = notes_dir.map(PathBuf::from);
        if let Some(dir) = &notes {
            // Cartella delle note personali, pronta perché l'utente ci scriva.
            if let Err(e) = std::fs::create_dir_all(dir) {
                warn!("Lezione: cartella delle note non creata: {e}");
            }
        }
        let mut l = lesson::build(&conn, notes.as_deref()).map_err(|e| e.to_string())?;
        let (n, score, avg_exit) = (l.games, l.score, l.avg_exit_move);
        for g in l.groups.iter_mut() {
            let lines = example_lines(&conn, archive.as_deref(), &g.examples);
            let prompt = teach::group_prompt(g, n, score, &lines);
            g.explanation =
                store::explanation(&path, &lesson_key(&g.key), &teach::signature(&prompt))
                    .ok()
                    .flatten();
        }
        for o in l.openings.iter_mut() {
            let prompt = teach::opening_prompt(o, n, score, avg_exit);
            o.explanation =
                store::explanation(&path, &lesson_key(&o.key), &teach::signature(&prompt))
                    .ok()
                    .flatten();
        }
        Ok(l)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Chiede la lezione all'AI e la salva in study.db con la firma del prompt.
async fn ask_lesson(
    key: &str,
    prompt: crate::coach::prompt::Prompt,
    settings: crate::coach::types::CoachSettings,
    app: &tauri::AppHandle,
) -> Result<StudyExplanation, crate::coach::types::CoachError> {
    let start = Instant::now();
    let text = crate::coach::llm::chat(&settings, &prompt.system, &prompt.user)
        .await
        .inspect_err(|e| {
            crate::coach::log_failure(
                "lezione del piano di studi",
                &settings.url,
                &settings.model,
                e,
            )
        })?;
    let elapsed_ms = start.elapsed().as_millis().min(u32::MAX as u128) as u32;
    if let Some(path) = store::db_path(app) {
        if let Err(e) = store::save_explanation(
            &path,
            &lesson_key(key),
            &teach::signature(&prompt),
            &settings.model,
            &text,
        ) {
            warn!("Lezione: testo non salvato: {e}");
        }
    }
    info!(
        "Lezione: {key} spiegata con {} in {} ms",
        settings.model, elapsed_ms
    );
    Ok(StudyExplanation {
        text,
        model: settings.model,
        elapsed_ms,
    })
}

/// Linee migliori degli esempi, aprendo study.db (per i comandi delle lezioni).
fn lines_for(
    app: &tauri::AppHandle,
    examples: &[report::StudyExample],
) -> Vec<Option<Vec<String>>> {
    let archive = cache::db_path(app);
    match store::db_path(app).map(|p| store::connect(&p)) {
        Some(Ok(conn)) => example_lines(&conn, archive.as_deref(), examples),
        _ => vec![None; examples.len()],
    }
}

/// Lezione dell'AI su un punto debole della Diagnosi.
#[tauri::command]
#[specta::specta]
pub async fn study_lesson_aspect(
    aspect: report::StudyAspect,
    games: u32,
    settings: crate::coach::types::CoachSettings,
    app: tauri::AppHandle,
) -> Result<StudyExplanation, crate::coach::types::CoachError> {
    let lines = lines_for(&app, &aspect.examples);
    let prompt = teach::aspect_prompt(&aspect, games, &lines);
    ask_lesson(&aspect.key, prompt, settings, &app).await
}

/// Lezione dell'AI su una struttura, uno squilibrio o un tipo di finale.
#[tauri::command]
#[specta::specta]
pub async fn study_lesson_group(
    group: lesson::LessonGroup,
    games: u32,
    score: f64,
    settings: crate::coach::types::CoachSettings,
    app: tauri::AppHandle,
) -> Result<StudyExplanation, crate::coach::types::CoachError> {
    let lines = lines_for(&app, &group.examples);
    let prompt = teach::group_prompt(&group, games, score, &lines);
    ask_lesson(&group.key, prompt, settings, &app).await
}

/// Lezione dell'AI su un'apertura del repertorio.
#[tauri::command]
#[specta::specta]
pub async fn study_lesson_opening(
    opening: lesson::OpeningLesson,
    games: u32,
    score: f64,
    avg_exit: f64,
    settings: crate::coach::types::CoachSettings,
    app: tauri::AppHandle,
) -> Result<StudyExplanation, crate::coach::types::CoachError> {
    let prompt = teach::opening_prompt(&opening, games, score, avg_exit);
    ask_lesson(&opening.key, prompt, settings, &app).await
}

/// Verifica (fase 4) sulle partite indicate: periodi prima e dopo `from` ("YYYY.MM.DD", oppure
/// la metà delle partite), punti deboli a confronto, andamento a blocchi ed esercizi fatti, con il
/// commento dell'AI già generato per gli stessi dati.
#[tauri::command]
#[specta::specta]
pub async fn study_verify(
    games: Vec<StudyGameKey>,
    from: Option<String>,
    app: tauri::AppHandle,
) -> Result<verify::StudyVerify, String> {
    let path = store::db_path(&app).ok_or("cartella dati dell'app non trovata")?;
    let keys: Vec<(String, i32)> = games.into_iter().map(|g| (g.db, g.id)).collect();
    tauri::async_runtime::spawn_blocking(move || {
        if !path.exists() || keys.is_empty() {
            return Ok(verify::StudyVerify::default());
        }
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let mut conn = store::connect(&path).map_err(|e| e.to_string())?;
        let mut v =
            verify::build(&mut conn, &keys, from.as_deref(), now_ms).map_err(|e| e.to_string())?;
        let prompt = teach::verify_prompt(&v);
        v.explanation = store::explanation(&path, VERIFY_KEY, &teach::signature(&prompt))
            .ok()
            .flatten();
        Ok(v)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Chiave del commento sui progressi in `explanations`.
const VERIFY_KEY: &str = "verify";

/// Commento dell'AI sui progressi (Verifica), salvato in study.db.
#[tauri::command]
#[specta::specta]
pub async fn study_verify_explain(
    verify: verify::StudyVerify,
    settings: crate::coach::types::CoachSettings,
    app: tauri::AppHandle,
) -> Result<StudyExplanation, crate::coach::types::CoachError> {
    let prompt = teach::verify_prompt(&verify);
    let start = Instant::now();
    let text = crate::coach::llm::chat(&settings, &prompt.system, &prompt.user)
        .await
        .inspect_err(|e| {
            crate::coach::log_failure("verifica dei progressi", &settings.url, &settings.model, e)
        })?;
    let elapsed_ms = start.elapsed().as_millis().min(u32::MAX as u128) as u32;
    if let Some(path) = store::db_path(&app) {
        if let Err(e) = store::save_explanation(
            &path,
            VERIFY_KEY,
            &teach::signature(&prompt),
            &settings.model,
            &text,
        ) {
            warn!("Verifica: commento non salvato: {e}");
        }
    }
    info!(
        "Verifica: commento con {} in {} ms",
        settings.model, elapsed_ms
    );
    Ok(StudyExplanation {
        text,
        model: settings.model,
        elapsed_ms,
    })
}

/// Repertorio di teoria da un punto di uscita: movetext PGN con varianti (per la modalità
/// pratica) e linea principale fino alla fine della teoria (per lo sparring).
#[derive(Serialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyTheory {
    pub movetext: String,
    pub main_line: Vec<String>,
}

#[tauri::command]
#[specta::specta]
pub fn study_theory(line: Vec<String>, color: String, plies: u32) -> Option<StudyTheory> {
    let me = if color == "w" {
        shakmaty::Color::White
    } else {
        shakmaty::Color::Black
    };
    let movetext = theory::repertoire_movetext(&line, me, plies as usize, 2)?;
    let exit = theory::replay(&line)?;
    let mut main_line = line;
    main_line.extend(theory::main_line(&exit, plies as usize));
    Some(StudyTheory {
        movetext,
        main_line,
    })
}

/// Esercizi (fase 3) delle partite indicate, con lo stato della ripetizione dilazionata.
#[tauri::command]
#[specta::specta]
pub async fn study_exercises(
    games: Vec<StudyGameKey>,
    app: tauri::AppHandle,
) -> Result<Vec<exercises::StudyExercise>, String> {
    let path = store::db_path(&app).ok_or("cartella dati dell'app non trovata")?;
    let archive = cache::db_path(&app);
    let keys: Vec<(String, i32)> = games.into_iter().map(|g| (g.db, g.id)).collect();
    tauri::async_runtime::spawn_blocking(move || {
        if !path.exists() || keys.is_empty() {
            return Ok(vec![]);
        }
        let conn = store::open_selection(&path, &keys).map_err(|e| e.to_string())?;
        exercises::list(&conn, archive.as_deref()).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Salva lo stato FSRS di un esercizio dopo un tentativo.
#[tauri::command]
#[specta::specta]
pub async fn study_exercise_review(
    db: String,
    game_id: i32,
    ply: u32,
    card: String,
    due: f64,
    correct: bool,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let path = store::db_path(&app).ok_or("cartella dati dell'app non trovata")?;
    tauri::async_runtime::spawn_blocking(move || {
        let conn = store::connect(&path).map_err(|e| e.to_string())?;
        exercises::save_review(&conn, &db, game_id, ply, &card, due, correct)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Giudizio di Stockfish su una mossa dell'esercizio.
#[derive(Serialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyMoveCheck {
    pub san: String,
    pub best_san: String,
    /// Linea migliore (SAN) dalla posizione dell'esercizio.
    pub best_line: Vec<String>,
    /// Probabilità di vittoria persa rispetto alla mossa migliore (0-100).
    pub loss: f64,
    /// Categoria della mossa, con le soglie dell'app.
    pub category: String,
}

/// Valutazione dal punto di vista del Bianco dopo la mossa, se la partita è finita.
fn final_cp(pos: &shakmaty::Chess, mover: shakmaty::Color) -> Option<i32> {
    if pos.is_checkmate() {
        Some(if mover == shakmaty::Color::White {
            1000
        } else {
            -1000
        })
    } else if pos.is_game_over() {
        Some(0)
    } else {
        None
    }
}

/// Analizza la posizione dell'esercizio e quella dopo la mossa del giocatore alla stessa
/// profondità, con un processo Stockfish avviato apposta (1 thread, 64 MB).
#[tauri::command]
#[specta::specta]
pub async fn study_check_move(
    engine: String,
    fen: String,
    uci: String,
    depth: u32,
) -> Result<StudyMoveCheck, String> {
    let pos = theory::parse_fen(&fen).ok_or("posizione non valida")?;
    let m = crate::coach::facts::parse_move(&pos, &uci)?;
    let san = crate::coach::facts::san(&pos, m);
    let mover = pos.turn();
    let mut worker = Worker::start(PathBuf::from(engine), HASH_MB).await?;
    let before =
        serde_json::to_value(worker.analyze(&pos, depth).await?).map_err(|e| e.to_string())?;
    let best = eval_of(&before).ok_or("nessuna valutazione dal motore")?;
    let mut after = pos.clone();
    after.play_unchecked(m);
    let after_cp = match final_cp(&after, mover) {
        Some(cp) => cp,
        None => {
            let lines = serde_json::to_value(worker.analyze(&after, depth).await?)
                .map_err(|e| e.to_string())?;
            eval_of(&lines)
                .ok_or("nessuna valutazione dal motore")?
                .best
        }
    };
    worker.quit().await;
    let best_line: Vec<String> = before[0]["sanMoves"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(str::to_string))
                .take(8)
                .collect()
        })
        .unwrap_or_default();
    let best_uci = before[0]["uciMoves"][0].as_str().unwrap_or("");
    let loss =
        (moments::win_chance(best.best, mover) - moments::win_chance(after_cp, mover)).max(0.0);
    let is_best = best_uci == uci;
    Ok(StudyMoveCheck {
        best_san: best_line.first().cloned().unwrap_or_default(),
        category: classify::category(loss, is_best).to_string(),
        san,
        best_line,
        loss,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rapporto vero: partite già analizzate nell'app (study.db e archivio della cartella dati,
    /// letti senza modificarli), classificate su una copia del database, in una cartella temporanea.
    /// `STUDY_DB=<copia .duckdb> STUDY_PLAYER=<username> STUDY_DATA_DIR=<cartella dati>
    ///  cargo test real_report -- --ignored --nocapture`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn real_report() {
        let db = std::env::var("STUDY_DB").expect("STUDY_DB");
        let player = std::env::var("STUDY_PLAYER").expect("STUDY_PLAYER");
        let data = PathBuf::from(std::env::var("STUDY_DATA_DIR").expect("STUDY_DATA_DIR"));
        let file_name = Path::new(&db)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let real_study = rusqlite::Connection::open_with_flags(
            data.join("study.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let ids: Vec<i32> = {
            let mut stmt = real_study
                .prepare("SELECT game_id FROM analyzed_games WHERE db_file LIKE ?1")
                .unwrap();
            stmt.query_map([format!("%{file_name}")], |r| r.get(0))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        let pool = Arc::new(
            Pool::builder()
                .max_size(2)
                .build(DuckdbConnectionManager::file(&db).unwrap())
                .unwrap(),
        );
        let dir = tempfile::tempdir().unwrap();
        let settings = Settings {
            engine: PathBuf::new(),
            fast_depth: 0,
            deep_depth: 0,
            archive: data.join("coach_analysis.db"),
            study: dir.path().join("study.db"),
        };
        let t = Instant::now();
        let mut keys = Vec::new();
        for &id in &ids {
            let loaded = games::load_game(&pool, id).unwrap();
            let lines: Vec<Option<Value>> = cache::load(&settings.archive, &loaded.fens)
                .unwrap()
                .into_iter()
                .map(|a| a.and_then(|(json, _)| serde_json::from_str(&json).ok()))
                .collect();
            let game = StudyGameRef {
                db: db.clone(),
                id,
                player: player.clone(),
                plies: 0,
            };
            if save_classified(&settings, &game, &loaded, &lines) {
                keys.push((db.clone(), id));
            }
        }
        eprintln!(
            "classificate {} partite su {} in {} ms",
            keys.len(),
            ids.len(),
            t.elapsed().as_millis()
        );
        let t = Instant::now();
        let r = store::report(&settings.study, &keys).unwrap();
        eprintln!(
            "rapporto in {} ms: {:?}",
            t.elapsed().as_millis(),
            r.overview
        );
        for a in r.aspects.iter().take(15) {
            eprintln!(
                "{} {:<32} occasioni {:>5} errori {:>4} costo {:>7.0} confronto {:?}",
                if a.weakness { "*" } else { " " },
                a.key,
                a.occasions,
                a.errors,
                a.cost,
                a.baseline.map(|b| (b * 1000.0).round() / 10.0)
            );
        }
        if let Some(w) = r.aspects.iter().find(|a| a.weakness) {
            eprintln!(
                "\n--- prompt del primo punto debole ---\n{}",
                explain::build_prompt(w, r.overview.games).user
            );
        }
        // Con STUDY_LLM_URL e STUDY_LLM_MODEL: spiegazione dei primi tre punti deboli.
        if let (Ok(url), Ok(model)) = (
            std::env::var("STUDY_LLM_URL"),
            std::env::var("STUDY_LLM_MODEL"),
        ) {
            let settings = crate::coach::types::CoachSettings {
                url,
                model,
                temperature: 0.3,
                max_tokens: 400,
                api_key: None,
                reasoning_effort: Some("none".into()),
                share_player_names: false,
            };
            for w in r.aspects.iter().filter(|a| a.weakness).take(3) {
                let p = explain::build_prompt(w, r.overview.games);
                let t = Instant::now();
                match crate::coach::llm::chat(&settings, &p.system, &p.user).await {
                    Ok(text) => eprintln!(
                        "\n=== {} ({:.1} s, {} parole)\n{text}",
                        w.key,
                        t.elapsed().as_secs_f32(),
                        text.split_whitespace().count()
                    ),
                    Err(e) => eprintln!("\n=== {}: errore {e:?}", w.key),
                }
            }
        }

        // Lezione (fase 2) sulle stesse partite, ed esercizi (fase 3).
        let t = Instant::now();
        let conn = store::open_selection(&settings.study, &keys).unwrap();
        let l = lesson::build(&conn, None).unwrap();
        eprintln!(
            "\nlezione in {} ms: {} partite, {:.0}% dei punti, uscita media alla mossa {:.1}, Elo {:?}",
            t.elapsed().as_millis(),
            l.games,
            l.score,
            l.avg_exit_move,
            l.player_elo
        );
        for g in l.groups.iter().take(15) {
            eprintln!(
                "{} {:<34} partite {:>3} punti {:>3.0}% mosse {:>5} errori {:>4} costo {:>6.0}",
                if g.weak { "*" } else { " " },
                g.key,
                g.games,
                g.score,
                g.moves,
                g.errors,
                g.cost
            );
        }
        for o in l.openings.iter().take(12) {
            eprintln!(
                "{} {:<40} partite {:>3} punti {:>3.0}% uscita {:.1} {:?} {:?}",
                if o.weak { "*" } else { " " },
                o.key,
                o.games,
                o.score,
                o.avg_exit_move,
                o.reasons,
                o.structure
            );
            for e in &o.exits {
                eprintln!(
                    "     dopo {} ({} partite, utente {}): giocate {:?} teoria {:?}",
                    e.line.join(" "),
                    e.games,
                    e.by_user,
                    e.played.iter().map(|p| &p.san).collect::<Vec<_>>(),
                    e.theory.iter().map(|t| &t.san).collect::<Vec<_>>()
                );
            }
        }
        let t = Instant::now();
        let mut vconn = store::connect(&settings.study).unwrap();
        let v = verify::build(&mut vconn, &keys, None, 0).unwrap();
        eprintln!(
            "\nverifica in {} ms: riferimento {:?}, prima {} partite, dopo {} partite, {} blocchi",
            t.elapsed().as_millis(),
            v.reference,
            v.before.overview.games,
            v.after.overview.games,
            v.blocks.len()
        );
        for a in &v.aspects {
            eprintln!(
                "  {:<28} {:>4}/{:<5} → {:>4}/{:<5} {}",
                a.key,
                a.before.errors,
                a.before.occasions,
                a.after.errors,
                a.after.occasions,
                a.verdict
            );
        }
        eprintln!(
            "\n--- prompt della verifica ---\n{}",
            teach::verify_prompt(&v).user
        );
        let ex = exercises::list(&conn, Some(&settings.archive)).unwrap();
        eprintln!(
            "esercizi: {} (con linea migliore: {})",
            ex.len(),
            ex.iter().filter(|e| !e.best_line.is_empty()).count()
        );
        if let Some(g) = l.groups.first() {
            let lines = example_lines(&conn, Some(&settings.archive), &g.examples);
            let p = teach::group_prompt(g, l.games, l.score, &lines);
            eprintln!("\n--- prompt del primo gruppo ---\n{}", p.user);
        }
        if let Some(o) = l.openings.iter().find(|o| o.weak).or(l.openings.first()) {
            let p = teach::opening_prompt(o, l.games, l.score, l.avg_exit_move);
            eprintln!("\n--- prompt della prima apertura ---\n{}", p.user);
            if let Some(e) = o.exits.iter().find(|e| e.by_user) {
                let me = if o.color == "w" {
                    shakmaty::Color::White
                } else {
                    shakmaty::Color::Black
                };
                eprintln!(
                    "\n--- repertoire ---\n{:?}",
                    theory::repertoire_movetext(&e.line, me, 10, 2)
                );
            }
        }
        if let (Ok(url), Ok(model)) = (
            std::env::var("STUDY_LLM_URL"),
            std::env::var("STUDY_LLM_MODEL"),
        ) {
            let settings_llm = crate::coach::types::CoachSettings {
                url,
                model,
                temperature: 0.3,
                max_tokens: 500,
                api_key: None,
                reasoning_effort: Some("none".into()),
                share_player_names: false,
            };
            let mut prompts = Vec::new();
            if let Some(g) = l.groups.first() {
                let lines = example_lines(&conn, Some(&settings.archive), &g.examples);
                prompts.push((
                    g.key.clone(),
                    teach::group_prompt(g, l.games, l.score, &lines),
                ));
            }
            if let Some(o) = l.openings.iter().find(|o| o.weak).or(l.openings.first()) {
                prompts.push((
                    o.key.clone(),
                    teach::opening_prompt(o, l.games, l.score, l.avg_exit_move),
                ));
            }
            prompts.push(("verify".to_string(), teach::verify_prompt(&v)));
            if let Some(w) = r.aspects.iter().find(|a| a.weakness) {
                let lines = example_lines(&conn, Some(&settings.archive), &w.examples);
                prompts.push((
                    w.key.clone(),
                    teach::aspect_prompt(w, r.overview.games, &lines),
                ));
            }
            for (key, p) in prompts {
                let t = Instant::now();
                match crate::coach::llm::chat(&settings_llm, &p.system, &p.user).await {
                    Ok(text) => eprintln!(
                        "\n=== lezione {key} ({:.1} s, {} parole)\n{text}",
                        t.elapsed().as_secs_f32(),
                        text.split_whitespace().count()
                    ),
                    Err(e) => eprintln!("\n=== lezione {key}: errore {e:?}"),
                }
            }
        }
        assert!(!keys.is_empty());
    }

    /// Prova vera su una copia di un database dell'utente:
    /// `STOCKFISH_PATH=… STUDY_DB=<copia .duckdb> STUDY_PLAYER=<username>
    ///  cargo test real_games -- --ignored --nocapture`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn real_games() {
        let engine = std::env::var("STOCKFISH_PATH").expect("STOCKFISH_PATH");
        let db = std::env::var("STUDY_DB").expect("STUDY_DB");
        let player = std::env::var("STUDY_PLAYER").expect("STUDY_PLAYER");
        let dir = tempfile::tempdir().unwrap();
        let manager = DuckdbConnectionManager::file(&db).unwrap();
        let pool = Arc::new(Pool::builder().max_size(2).build(manager).unwrap());
        let ids: Vec<i32> = {
            let conn = pool.get().unwrap();
            let mut stmt = conn
                .prepare(
                    "SELECT id FROM games WHERE white = ? OR black = ?
                     ORDER BY utc_timestamp DESC LIMIT 5",
                )
                .unwrap();
            stmt.query_map(duckdb::params![player, player], |r| r.get(0))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        let settings = Settings {
            engine: engine.into(),
            fast_depth: 10,
            deep_depth: 18,
            archive: dir.path().join("coach_analysis.db"),
            study: dir.path().join("study.db"),
        };
        let job = Job {
            status: Mutex::new(StudyJobStatus::default()),
            paused: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            started: Instant::now(),
            pause: Mutex::new((0, None)),
        };
        let mut worker = Worker::start(settings.engine.clone(), HASH_MB)
            .await
            .unwrap();
        for &id in &ids {
            let game = StudyGameRef {
                db: db.clone(),
                id,
                player: player.clone(),
                plies: 0,
            };
            let before = job.status.lock().unwrap().positions_analyzed;
            let t = Instant::now();
            analyze_game(&mut worker, &pool, &game, &settings, &job)
                .await
                .unwrap();
            let loaded = games::load_game(&pool, id).unwrap();
            let after = job.status.lock().unwrap().positions_analyzed;
            eprintln!(
                "partita {id}: {} posizioni, libro fino a {}, {} analisi, {:.1} s",
                loaded.positions.len(),
                book::last_book_index(&loaded.fens),
                after - before,
                t.elapsed().as_secs_f32()
            );
        }
        // Tutte segnate come analizzate, velocità misurata, archivio leggibile come BestMoves[].
        assert_eq!(
            store::analyzed(&settings.study, std::slice::from_ref(&db), 10, 18)
                .unwrap()
                .len(),
            ids.len()
        );
        let spp = store::seconds_per_position(&settings.study)
            .unwrap()
            .unwrap();
        eprintln!("secondi di motore per analisi: {spp:.3}");

        // Dataset (punto 3): partite classificate, tempi letti, apertura, categorie e temi.
        let keys: Vec<(String, i32)> = ids.iter().map(|id| (db.clone(), *id)).collect();
        let summary = store::dataset_summary(&settings.study, &keys).unwrap();
        eprintln!("dataset: {summary:?}");
        assert_eq!(summary.games as usize, ids.len());
        assert!(summary.moves > 0);
        let conn = rusqlite::Connection::open(&settings.study).unwrap();
        let with_clock: u32 = conn
            .query_row(
                "SELECT COUNT(*) FROM moves WHERE clock IS NOT NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        eprintln!(
            "mosse con il tempo dell'orologio: {with_clock} su {}",
            summary.moves
        );
        let mut stmt = conn
            .prepare(
                "SELECT game_id, color, result, speed, eco, opening, book_plies, thrown FROM games",
            )
            .unwrap();
        let rows = stmt
            .query_map([], |r| {
                Ok(format!(
                    "{} {} {} {:?} {:?} {:?} libro {} buttato {}",
                    r.get::<_, i32>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, i32>(6)?,
                    r.get::<_, bool>(7)?
                ))
            })
            .unwrap();
        for row in rows {
            eprintln!("  partita {}", row.unwrap());
        }
        let loaded = games::load_game(&pool, ids[0]).unwrap();
        let k = loaded.fens.len() - 2;
        let row = cache::load(&settings.archive, &[loaded.fens[k].clone()]).unwrap();
        let lines: Value = serde_json::from_str(&row[0].as_ref().unwrap().0).unwrap();
        assert!(lines[0]["sanMoves"][0].is_string());
        assert!(lines[0]["score"]["value"]["type"].is_string());
    }
}
