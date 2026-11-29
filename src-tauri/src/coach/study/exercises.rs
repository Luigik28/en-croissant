//! Esercizio (piano di studi, fase 3): le posizioni appena prima degli errori del giocatore.
//!
//! Gli esercizi nascono dal dataset della Diagnosi (errori ed errori gravi, più le occasioni
//! tattiche mancate), con la linea migliore dall'archivio delle analisi. La ripetizione
//! dilazionata usa FSRS come la modalità pratica dell'app: lo stato della scheda lo calcola il
//! frontend con `ts-fsrs` e qui si salva in `study.db` (tabella `exercises`). La mossa del
//! giocatore la giudica Stockfish: vale se è la migliore o se perde al massimo 2 punti di
//! probabilità di vittoria (categoria "Eccellente").

use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyExercise {
    pub db: String,
    pub game_id: i32,
    pub ply: u32,
    /// Posizione prima della mossa sbagliata (tocca al giocatore).
    pub fen: String,
    /// "w" o "b".
    pub color: String,
    /// Mossa giocata in partita e mossa migliore secondo Stockfish (SAN).
    pub san: String,
    pub best_san: String,
    /// Linea migliore dall'archivio delle analisi (SAN, dalla mossa migliore).
    pub best_line: Vec<String>,
    pub loss: f64,
    pub category: String,
    pub phase: String,
    pub endgame: Option<String>,
    pub situation: String,
    /// L'avversario aveva appena sbagliato (errore da punire) e l'allievo era in zeitnot.
    pub to_punish: bool,
    pub time_trouble: Option<bool>,
    /// Temi tattici mancati e concessi con la mossa giocata.
    pub missed: Vec<String>,
    pub allowed: Vec<String>,
    pub date: Option<String>,
    pub opening: Option<String>,
    /// Stato FSRS in JSON (ts-fsrs `Card`), assente se l'esercizio non è mai stato fatto.
    pub card: Option<String>,
    /// Prossima ripetizione (millisecondi dal 1970).
    pub due: Option<f64>,
    pub reps: u32,
    pub lapses: u32,
    pub last_correct: Option<bool>,
}

/// Mosse `m` che diventano esercizi: errori ed errori gravi con una mossa migliore diversa, più
/// le occasioni tattiche mancate.
pub const EXERCISE: &str = "m.best_san IS NOT NULL AND m.best_san <> m.san
    AND (m.category IN ('mistake', 'blunder')
         OR EXISTS (SELECT 1 FROM move_themes t WHERE t.db_file = m.db_file
                    AND t.game_id = m.game_id AND t.ply = m.ply AND t.direction = 'missed'))";

/// Linea migliore (SAN) dalle linee del motore in JSON, al massimo `max` semimosse.
pub fn best_line(lines: &str, max: usize) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<Value>(lines) else {
        return vec![];
    };
    v[0]["sanMoves"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(str::to_string))
                .take(max)
                .collect()
        })
        .unwrap_or_default()
}

/// Esercizi delle partite nella tabella temporanea `sel`, con lo stato della ripetizione.
pub fn list(conn: &Connection, archive: Option<&Path>) -> rusqlite::Result<Vec<StudyExercise>> {
    let mut themes: HashMap<(String, i32, u32), (Vec<String>, Vec<String>)> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT t.db_file, t.game_id, t.ply, t.theme, t.direction
             FROM move_themes t JOIN sel ON sel.db_file = t.db_file AND sel.game_id = t.game_id
             WHERE t.direction IN ('missed', 'allowed')",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let key = (r.get(0)?, r.get(1)?, r.get(2)?);
            let theme: String = r.get(3)?;
            let direction: String = r.get(4)?;
            let e = themes.entry(key).or_default();
            if direction == "missed" {
                e.0.push(theme);
            } else {
                e.1.push(theme);
            }
        }
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT m.db_file, m.game_id, m.ply, m.fen, g.color, m.san, m.best_san, m.loss,
                m.category, m.phase, m.endgame, m.situation, g.date, g.opening,
                e.card, e.due, e.reps, e.lapses, e.last_correct, m.to_punish, m.time_trouble
         FROM moves m
         JOIN sel ON sel.db_file = m.db_file AND sel.game_id = m.game_id
         JOIN games g ON g.db_file = m.db_file AND g.game_id = m.game_id
         LEFT JOIN exercises e ON e.db_file = m.db_file AND e.game_id = m.game_id AND e.ply = m.ply
         WHERE {EXERCISE}
         ORDER BY m.loss DESC"
    ))?;
    let rows = stmt.query_map([], |r| {
        let key: (String, i32, u32) = (r.get(0)?, r.get(1)?, r.get(2)?);
        let (missed, allowed) = themes.get(&key).cloned().unwrap_or_default();
        Ok(StudyExercise {
            db: key.0,
            game_id: key.1,
            ply: key.2,
            fen: r.get(3)?,
            color: r.get(4)?,
            san: r.get(5)?,
            best_san: r.get(6)?,
            best_line: vec![],
            loss: r.get(7)?,
            category: r.get(8)?,
            phase: r.get(9)?,
            endgame: r.get(10)?,
            situation: r.get(11)?,
            to_punish: r.get(19)?,
            time_trouble: r.get(20)?,
            missed,
            allowed,
            date: r.get(12)?,
            opening: r.get(13)?,
            card: r.get(14)?,
            due: r.get::<_, Option<i64>>(15)?.map(|d| d as f64),
            reps: r.get::<_, Option<u32>>(16)?.unwrap_or(0),
            lapses: r.get::<_, Option<u32>>(17)?.unwrap_or(0),
            last_correct: r.get(18)?,
        })
    })?;
    let mut out: Vec<StudyExercise> = rows.collect::<rusqlite::Result<_>>()?;
    if let Some(archive) = archive {
        let fens: Vec<String> = out.iter().map(|e| e.fen.clone()).collect();
        if let Ok(lines) = crate::coach::cache::load(archive, &fens) {
            for (e, l) in out.iter_mut().zip(lines) {
                if let Some((json, _)) = l {
                    e.best_line = best_line(&json, 8);
                }
            }
        }
    }
    Ok(out)
}

/// Salva lo stato della ripetizione dopo un tentativo.
pub fn save_review(
    conn: &Connection,
    db: &str,
    game_id: i32,
    ply: u32,
    card: &str,
    due: f64,
    correct: bool,
) -> rusqlite::Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    conn.execute(
        "INSERT INTO exercises (db_file, game_id, ply, card, due, reps, lapses, last_correct,
            updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?7, ?8)
         ON CONFLICT(db_file, game_id, ply) DO UPDATE SET
            card = excluded.card, due = excluded.due, reps = exercises.reps + 1,
            lapses = exercises.lapses + excluded.lapses, last_correct = excluded.last_correct,
            updated_at = excluded.updated_at",
        params![
            db,
            game_id,
            ply,
            card,
            due as i64,
            (!correct) as i32,
            correct,
            now
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn best_line_from_engine_json() {
        let json = r#"[{"sanMoves":["Nc7+","Kf8","Nxa8","Qd7"],"depth":18}]"#;
        assert_eq!(best_line(json, 3), vec!["Nc7+", "Kf8", "Nxa8"]);
        assert!(best_line("non json", 3).is_empty());
        assert!(best_line("[]", 3).is_empty());
    }

    #[test]
    fn exercises_from_errors_with_review_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("study.db");
        let conn = crate::coach::study::store::connect(&path).unwrap();
        conn.execute_batch(
            "INSERT INTO games (db_file, game_id, player, color, result, book_plies, max_win,
                thrown, classifier, date, opening)
             VALUES ('a', 1, 'p', 'w', 'loss', 4, 50, 0, 2, '2026.11.01', 'Italian Game');
             INSERT INTO moves (db_file, game_id, ply, fen, san, best_san, eval_before, eval_after,
                loss, category, phase, situation, opportunity, to_punish)
             VALUES
                ('a', 1, 11, 'f1', 'Bd3', 'Nxe5', 0, -300, 25, 'blunder', 'middlegame', 'equal', 1, 0),
                ('a', 1, 13, 'f2', 'h3', 'Rd1', 0, -40, 4, 'good', 'middlegame', 'equal', 0, 0),
                ('a', 1, 15, 'f3', 'Qd2', 'Bxf7+', 0, -50, 6, 'inaccuracy', 'middlegame', 'equal', 1, 0),
                ('a', 1, 17, 'f4', 'Re1', 'Re1', 0, 0, 0, 'best', 'middlegame', 'equal', 0, 0);
             INSERT INTO move_themes VALUES ('a', 1, 15, 'fork', 'missed');
             INSERT INTO move_themes VALUES ('a', 1, 11, 'hangingPiece', 'allowed');
             CREATE TEMP TABLE sel (db_file TEXT, game_id INTEGER);
             INSERT INTO sel VALUES ('a', 1);",
        )
        .unwrap();
        let ex = list(&conn, None).unwrap();
        // Errore grave e occasione tattica mancata; non la mossa buona né la migliore.
        let plies: Vec<u32> = ex.iter().map(|e| e.ply).collect();
        assert_eq!(plies, vec![11, 15]);
        assert_eq!(ex[0].allowed, vec!["hangingPiece"]);
        assert_eq!(ex[1].missed, vec!["fork"]);
        assert_eq!(ex[0].card, None);
        assert_eq!(ex[0].reps, 0);

        save_review(&conn, "a", 1, 11, "{\"due\":1}", 1000.0, false).unwrap();
        save_review(&conn, "a", 1, 11, "{\"due\":2}", 2000.0, true).unwrap();
        let ex = list(&conn, None).unwrap();
        assert_eq!(ex[0].card.as_deref(), Some("{\"due\":2}"));
        assert_eq!(ex[0].due, Some(2000.0));
        assert_eq!((ex[0].reps, ex[0].lapses), (2, 1));
        assert_eq!(ex[0].last_correct, Some(true));
    }
}
