//! Archivio delle analisi di Stockfish (fork, Coach).
//!
//! Ogni analisi della partita (report o Coach, entrambi passano da `analyze_game`) salva qui le
//! linee di ogni posizione: le prime scelte del motore con varianti e valutazioni. Serve a
//! - riconoscere la mossa "Migliore" (esattamente la prima scelta del motore);
//! - far riusare al Coach l'analisi del report senza rilanciare Stockfish, e viceversa.
//!
//! Database SQLite `coach_analysis.db` nella cartella dati dell'app. La chiave è la posizione
//! senza contatori delle mosse, quindi un'analisi vale anche per un'altra partita che ci arriva.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use log::warn;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use shakmaty::{fen::Fen, CastlingMode, Chess, EnPassantMode};
use tauri::Manager;

const FILE_NAME: &str = "coach_analysis.db";

/// Percorso dell'archivio nella cartella dati dell'app.
pub fn db_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join(FILE_NAME))
}

fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS positions (
            key TEXT PRIMARY KEY,
            depth INTEGER NOT NULL,
            is_sacrifice INTEGER NOT NULL,
            lines TEXT NOT NULL,
            updated INTEGER NOT NULL
        );",
    )?;
    Ok(conn)
}

/// Chiave della posizione: FEN senza i due contatori finali, con l'en passant solo se legale.
pub fn position_key(fen: &str) -> Option<String> {
    let fen: Fen = fen.trim().parse().ok()?;
    let setup = fen.into_setup();
    let mode = CastlingMode::detect(&setup);
    let pos: Chess = setup.position(mode).ok()?;
    let full = Fen::from_position(&pos, EnPassantMode::Legal).to_string();
    Some(full.split(' ').take(4).collect::<Vec<_>>().join(" "))
}

/// Una posizione analizzata, pronta da salvare.
pub struct StoredPosition {
    pub key: String,
    pub depth: u32,
    pub is_sacrifice: bool,
    /// Le linee del motore in JSON (lo stesso formato `BestMoves[]` del frontend).
    pub lines: String,
}

/// Salva le posizioni; un'analisi meno profonda non sostituisce quella già presente.
pub fn save(path: &Path, items: &[StoredPosition]) -> rusqlite::Result<()> {
    let mut conn = open(path)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let tx = conn.transaction()?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO positions (key, depth, is_sacrifice, lines, updated)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(key) DO UPDATE SET
                depth = excluded.depth, is_sacrifice = excluded.is_sacrifice,
                lines = excluded.lines, updated = excluded.updated
             WHERE excluded.depth >= positions.depth",
        )?;
        for it in items {
            stmt.execute(params![it.key, it.depth, it.is_sacrifice, it.lines, now])?;
        }
    }
    tx.commit()
}

/// Linee salvate per ogni FEN (None se la posizione non è mai stata analizzata).
pub fn load(path: &Path, fens: &[String]) -> rusqlite::Result<Vec<Option<(String, bool)>>> {
    if !path.exists() {
        return Ok(vec![None; fens.len()]);
    }
    let conn = open(path)?;
    let mut stmt = conn.prepare("SELECT lines, is_sacrifice FROM positions WHERE key = ?1")?;
    fens.iter()
        .map(|fen| match position_key(fen) {
            Some(key) => stmt
                .query_row(params![key], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional(),
            None => Ok(None),
        })
        .collect()
}

/// Profondità della prima linea, letta dal JSON delle linee.
fn depth_of(lines: &Value) -> u32 {
    lines[0]["depth"].as_u64().unwrap_or(0) as u32
}

/// Prima mossa della prima linea in SAN, se c'è.
pub fn best_san(lines: &str) -> Option<String> {
    let v: Value = serde_json::from_str(lines).ok()?;
    v[0]["sanMoves"][0].as_str().map(str::to_string)
}

/// Chiamata da `analyze_game` alla fine di ogni analisi: (FEN, linee, sacrificio) per posizione.
/// Gli errori finiscono nel log: l'archivio non deve mai far fallire l'analisi.
pub fn store_analysis<'a, T: Serialize + 'a>(
    app: &tauri::AppHandle,
    items: impl Iterator<Item = (String, &'a Vec<T>, bool)>,
) {
    let Some(path) = db_path(app) else {
        warn!("Coach: cartella dati dell'app non trovata, analisi non archiviata");
        return;
    };
    let positions: Vec<StoredPosition> = items
        .filter(|(_, best, _)| !best.is_empty())
        .filter_map(|(fen, best, is_sacrifice)| {
            let value = serde_json::to_value(best).ok()?;
            Some(StoredPosition {
                key: position_key(&fen)?,
                depth: depth_of(&value),
                is_sacrifice,
                lines: value.to_string(),
            })
        })
        .collect();
    if let Err(e) = save(&path, &positions) {
        warn!("Coach: impossibile archiviare l'analisi: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(depth: u32, san: &str) -> String {
        format!(r#"[{{"depth":{depth},"sanMoves":["{san}"],"uciMoves":["e2e4"]}}]"#)
    }

    fn stored(fen: &str, depth: u32, san: &str) -> StoredPosition {
        StoredPosition {
            key: position_key(fen).unwrap(),
            depth,
            is_sacrifice: false,
            lines: lines(depth, san),
        }
    }

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

    #[test]
    fn key_ignores_move_counters() {
        let other = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 7 30";
        assert_eq!(position_key(START), position_key(other));
        assert_eq!(position_key("non una fen"), None);
    }

    #[test]
    fn save_load_and_keep_the_deepest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        // Archivio non ancora creato: niente posizioni, nessun errore.
        assert_eq!(load(&path, &[START.to_string()]).unwrap(), vec![None]);

        save(&path, &[stored(START, 20, "e4")]).unwrap();
        save(&path, &[stored(START, 12, "d4")]).unwrap(); // meno profonda: ignorata
        let got = load(
            &path,
            &[START.to_string(), "8/8/8/8/8/8/8/8 w - - 0 1".into()],
        )
        .unwrap();
        assert_eq!(best_san(&got[0].as_ref().unwrap().0).as_deref(), Some("e4"));
        assert_eq!(got[1], None);

        save(&path, &[stored(START, 24, "Nf3")]).unwrap(); // più profonda: sostituisce
        let got = load(&path, &[START.to_string()]).unwrap();
        assert_eq!(
            best_san(&got[0].as_ref().unwrap().0).as_deref(),
            Some("Nf3")
        );
    }
}
