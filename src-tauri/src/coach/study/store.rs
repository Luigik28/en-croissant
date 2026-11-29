//! Memoria del giocatore (`study.db`, SQLite nella cartella dati dell'app).
//! Per ora: le partite già analizzate dalla Diagnosi, per non rifarle e per misurare la velocità.
//! Il punto 3 aggiungerà gli errori classificati.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection};
use tauri::Manager;

const FILE_NAME: &str = "study.db";

pub fn db_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join(FILE_NAME))
}

fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(10))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS analyzed_games (
            db_file TEXT NOT NULL,
            game_id INTEGER NOT NULL,
            player TEXT NOT NULL,
            fast_depth INTEGER NOT NULL,
            deep_depth INTEGER NOT NULL,
            positions INTEGER NOT NULL,
            engine_ms INTEGER NOT NULL,
            analyzed_at INTEGER NOT NULL,
            PRIMARY KEY (db_file, game_id)
        );",
    )?;
    Ok(conn)
}

/// Una partita analizzata: profondità usate, posizioni passate al motore e tempo del motore.
pub struct AnalyzedGame<'a> {
    pub db_file: &'a str,
    pub game_id: i32,
    pub player: &'a str,
    pub fast_depth: u32,
    pub deep_depth: u32,
    pub positions: u32,
    pub engine_ms: u64,
}

pub fn mark_analyzed(path: &Path, g: &AnalyzedGame) -> rusqlite::Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    open(path)?.execute(
        "INSERT OR REPLACE INTO analyzed_games
            (db_file, game_id, player, fast_depth, deep_depth, positions, engine_ms, analyzed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            g.db_file,
            g.game_id,
            g.player,
            g.fast_depth,
            g.deep_depth,
            g.positions,
            g.engine_ms as i64,
            now
        ],
    )?;
    Ok(())
}

/// Partite dei database indicati già analizzate con profondità almeno pari a quelle richieste.
pub fn analyzed(
    path: &Path,
    db_files: &[String],
    fast_depth: u32,
    deep_depth: u32,
) -> rusqlite::Result<Vec<(String, i32)>> {
    if !path.exists() {
        return Ok(vec![]);
    }
    let conn = open(path)?;
    let mut stmt = conn.prepare(
        "SELECT db_file, game_id FROM analyzed_games
         WHERE db_file = ?1 AND fast_depth >= ?2 AND deep_depth >= ?3",
    )?;
    let mut out = Vec::new();
    for db in db_files {
        let rows = stmt.query_map(params![db, fast_depth, deep_depth], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
        for row in rows {
            out.push(row?);
        }
    }
    Ok(out)
}

/// Secondi di motore per posizione misurati finora (un solo processo), se ci sono dati.
pub fn seconds_per_position(path: &Path) -> rusqlite::Result<Option<f64>> {
    if !path.exists() {
        return Ok(None);
    }
    let (positions, ms): (i64, i64) = open(path)?.query_row(
        "SELECT COALESCE(SUM(positions), 0), COALESCE(SUM(engine_ms), 0) FROM analyzed_games",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok((positions > 0).then(|| ms as f64 / 1000.0 / positions as f64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzed_games_respect_depths() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        assert!(analyzed(&path, &["a".into()], 10, 18).unwrap().is_empty());
        assert_eq!(seconds_per_position(&path).unwrap(), None);

        let g = |id, deep| AnalyzedGame {
            db_file: "a",
            game_id: id,
            player: "p",
            fast_depth: 10,
            deep_depth: deep,
            positions: 50,
            engine_ms: 5000,
        };
        mark_analyzed(&path, &g(1, 18)).unwrap();
        mark_analyzed(&path, &g(2, 14)).unwrap();
        // Con profondità approfondita 18, la partita 2 (analizzata a 14) va rifatta.
        assert_eq!(
            analyzed(&path, &["a".into()], 10, 18).unwrap(),
            vec![("a".to_string(), 1)]
        );
        assert_eq!(
            analyzed(&path, &["a".into(), "b".into()], 10, 14)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(seconds_per_position(&path).unwrap(), Some(0.1));
    }
}
