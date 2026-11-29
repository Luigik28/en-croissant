//! Memoria del giocatore (`study.db`, SQLite nella cartella dati dell'app):
//! - `analyzed_games`: partite già analizzate da Stockfish (per non rifarle e per la velocità);
//! - `games`, `moves`, `move_themes`: il dataset della Diagnosi (punto 3), ricavato dalla
//!   classificazione deterministica delle partite analizzate.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection};
use tauri::Manager;

use super::classify::{Classified, CLASSIFIER_VERSION};
use super::report::StudyReport;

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
        );
        CREATE TABLE IF NOT EXISTS games (
            db_file TEXT NOT NULL,
            game_id INTEGER NOT NULL,
            player TEXT NOT NULL,
            color TEXT NOT NULL,
            result TEXT NOT NULL,
            date TEXT,
            speed TEXT,
            time_control TEXT,
            player_elo INTEGER,
            opponent_elo INTEGER,
            eco TEXT,
            opening TEXT,
            book_plies INTEGER NOT NULL,
            opening_line TEXT,
            max_win REAL NOT NULL,
            thrown INTEGER NOT NULL,
            classifier INTEGER NOT NULL,
            PRIMARY KEY (db_file, game_id)
        );
        CREATE TABLE IF NOT EXISTS moves (
            db_file TEXT NOT NULL,
            game_id INTEGER NOT NULL,
            ply INTEGER NOT NULL,
            fen TEXT NOT NULL,
            san TEXT NOT NULL,
            best_san TEXT,
            eval_before INTEGER NOT NULL,
            eval_after INTEGER NOT NULL,
            loss REAL NOT NULL,
            category TEXT NOT NULL,
            phase TEXT NOT NULL,
            endgame TEXT,
            situation TEXT NOT NULL,
            clock REAL,
            time_trouble INTEGER,
            opportunity INTEGER NOT NULL,
            to_punish INTEGER NOT NULL,
            punished INTEGER,
            PRIMARY KEY (db_file, game_id, ply)
        );
        CREATE TABLE IF NOT EXISTS explanations (
            aspect TEXT NOT NULL,
            signature TEXT NOT NULL,
            model TEXT NOT NULL,
            text TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            PRIMARY KEY (aspect, signature)
        );
        CREATE TABLE IF NOT EXISTS move_themes (
            db_file TEXT NOT NULL,
            game_id INTEGER NOT NULL,
            ply INTEGER NOT NULL,
            theme TEXT NOT NULL,
            direction TEXT NOT NULL,
            PRIMARY KEY (db_file, game_id, ply, theme, direction)
        );
        CREATE TABLE IF NOT EXISTS exercises (
            db_file TEXT NOT NULL,
            game_id INTEGER NOT NULL,
            ply INTEGER NOT NULL,
            card TEXT NOT NULL,
            due INTEGER NOT NULL,
            reps INTEGER NOT NULL,
            lapses INTEGER NOT NULL,
            last_correct INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            PRIMARY KEY (db_file, game_id, ply)
        );",
    )?;
    // Colonne aggiunte dopo la prima versione: le partite vecchie si riclassificano da sole
    // (CLASSIFIER_VERSION) e le riempiono.
    for (column, kind) in [("opening_line", "TEXT")] {
        let exists = conn
            .prepare("SELECT 1 FROM pragma_table_info('games') WHERE name = ?1")?
            .exists([column])?;
        if !exists {
            conn.execute_batch(&format!("ALTER TABLE games ADD COLUMN {column} {kind}"))?;
        }
    }
    Ok(conn)
}

/// Connessione a study.db con le tabelle pronte (per la Lezione e l'Esercizio).
pub fn connect(path: &Path) -> rusqlite::Result<Connection> {
    open(path)
}

/// Salva la classificazione di una partita, sostituendo quella precedente.
pub fn save_classification(
    path: &Path,
    db_file: &str,
    game_id: i32,
    player: &str,
    c: &Classified,
) -> rusqlite::Result<()> {
    let mut conn = open(path)?;
    let tx = conn.transaction()?;
    for table in ["games", "moves", "move_themes"] {
        tx.execute(
            &format!("DELETE FROM {table} WHERE db_file = ?1 AND game_id = ?2"),
            params![db_file, game_id],
        )?;
    }
    let g = &c.game;
    tx.execute(
        "INSERT INTO games (db_file, game_id, player, color, result, date, speed, time_control,
            player_elo, opponent_elo, eco, opening, book_plies, max_win, thrown, classifier,
            opening_line)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            db_file,
            game_id,
            player,
            g.color.to_string(),
            g.result,
            g.date,
            g.speed,
            g.time_control,
            g.player_elo,
            g.opponent_elo,
            g.eco,
            g.opening,
            g.book_plies,
            g.max_win,
            g.thrown,
            CLASSIFIER_VERSION,
            g.opening_line
        ],
    )?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO moves (db_file, game_id, ply, fen, san, best_san, eval_before, eval_after,
                loss, category, phase, endgame, situation, clock, time_trouble, opportunity,
                to_punish, punished)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
        )?;
        for m in &c.moves {
            stmt.execute(params![
                db_file,
                game_id,
                m.ply,
                m.fen,
                m.san,
                m.best_san,
                m.eval_before,
                m.eval_after,
                m.loss,
                m.category,
                m.phase,
                m.endgame,
                m.situation,
                m.clock,
                m.time_trouble,
                m.opportunity,
                m.to_punish,
                m.punished
            ])?;
        }
        let mut stmt = tx.prepare(
            "INSERT OR IGNORE INTO move_themes (db_file, game_id, ply, theme, direction)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for t in &c.themes {
            stmt.execute(params![db_file, game_id, t.ply, t.theme, t.direction])?;
        }
    }
    tx.commit()
}

/// Partite dei database indicati classificate con le regole attuali.
pub fn classified(path: &Path, db_files: &[String]) -> rusqlite::Result<Vec<(String, i32)>> {
    if !path.exists() {
        return Ok(vec![]);
    }
    let conn = open(path)?;
    let mut stmt =
        conn.prepare("SELECT db_file, game_id FROM games WHERE db_file = ?1 AND classifier = ?2")?;
    let mut out = Vec::new();
    for db in db_files {
        for row in stmt.query_map(params![db, CLASSIFIER_VERSION], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })? {
            out.push(row?);
        }
    }
    Ok(out)
}

/// Conteggi del dataset per un gruppo di partite, per il riquadro di controllo.
#[derive(Debug, Default, PartialEq)]
pub struct DatasetSummary {
    pub games: u32,
    pub moves: u32,
    /// Imprecisioni, errori ed errori gravi.
    pub errors: u32,
    pub thrown: u32,
    pub by_category: Vec<(String, u32)>,
    /// (tema, direzione, mosse).
    pub by_theme: Vec<(String, String, u32)>,
}

/// Connessione con la tabella temporanea `sel` riempita con le partite indicate.
pub fn open_selection(path: &Path, keys: &[(String, i32)]) -> rusqlite::Result<Connection> {
    let mut conn = open(path)?;
    fill_selection(&mut conn, keys)?;
    Ok(conn)
}

/// Riempie (sostituendola) la tabella temporanea `sel` con le partite indicate.
pub fn fill_selection(conn: &mut Connection, keys: &[(String, i32)]) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS sel (db_file TEXT, game_id INTEGER);
         DELETE FROM sel;",
    )?;
    let tx = conn.transaction()?;
    {
        let mut stmt = tx.prepare("INSERT INTO sel (db_file, game_id) VALUES (?1, ?2)")?;
        for (db, id) in keys {
            stmt.execute(params![db, id])?;
        }
    }
    tx.commit()
}

/// Rapporto di diagnosi (punto 4) sulle partite indicate.
pub fn report(path: &Path, keys: &[(String, i32)]) -> rusqlite::Result<StudyReport> {
    if !path.exists() || keys.is_empty() {
        return Ok(StudyReport::default());
    }
    super::report::build(&open_selection(path, keys)?)
}

/// Spiegazione dell'AI già generata per un aspetto con questi dati (stessa firma).
pub fn explanation(path: &Path, aspect: &str, signature: &str) -> rusqlite::Result<Option<String>> {
    if !path.exists() {
        return Ok(None);
    }
    use rusqlite::OptionalExtension;
    open(path)?
        .query_row(
            "SELECT text FROM explanations WHERE aspect = ?1 AND signature = ?2",
            params![aspect, signature],
            |r| r.get(0),
        )
        .optional()
}

pub fn save_explanation(
    path: &Path,
    aspect: &str,
    signature: &str,
    model: &str,
    text: &str,
) -> rusqlite::Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    open(path)?.execute(
        "INSERT OR REPLACE INTO explanations (aspect, signature, model, text, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![aspect, signature, model, text, now],
    )?;
    Ok(())
}

pub fn dataset_summary(path: &Path, keys: &[(String, i32)]) -> rusqlite::Result<DatasetSummary> {
    if !path.exists() || keys.is_empty() {
        return Ok(DatasetSummary::default());
    }
    let conn = open_selection(path, keys)?;
    let one = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, u32>(0));
    let games = one("SELECT COUNT(*) FROM games JOIN sel USING (db_file, game_id)")?;
    let thrown =
        one("SELECT COUNT(*) FROM games JOIN sel USING (db_file, game_id) WHERE thrown = 1")?;
    let moves = one("SELECT COUNT(*) FROM moves JOIN sel USING (db_file, game_id)")?;
    let errors = one(
        "SELECT COUNT(*) FROM moves JOIN sel USING (db_file, game_id)
         WHERE category IN ('inaccuracy', 'mistake', 'blunder')",
    )?;
    let mut stmt = conn.prepare(
        "SELECT category, COUNT(*) FROM moves JOIN sel USING (db_file, game_id)
         GROUP BY category",
    )?;
    let by_category = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut stmt = conn.prepare(
        "SELECT theme, direction, COUNT(*) FROM move_themes JOIN sel USING (db_file, game_id)
         GROUP BY theme, direction ORDER BY COUNT(*) DESC",
    )?;
    let by_theme = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(DatasetSummary {
        games,
        moves,
        errors,
        thrown,
        by_category,
        by_theme,
    })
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
