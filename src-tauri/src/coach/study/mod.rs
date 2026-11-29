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
mod engine;
mod explain;
mod games;
mod moments;
mod report;
mod store;
mod themes;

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
    let keys: Vec<(String, i32)> = games.into_iter().map(|g| (g.db, g.id)).collect();
    tauri::async_runtime::spawn_blocking(move || {
        let mut report = store::report(&path, &keys).map_err(|e| e.to_string())?;
        let n = report.overview.games;
        for a in report.aspects.iter_mut().filter(|a| a.weakness) {
            a.explanation = store::explanation(&path, &a.key, &explain::signature(a, n))
                .ok()
                .flatten();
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
