//! Rapporto di diagnosi (punto 4): aspetti del gioco con occasioni, errori e costo, dal dataset
//! di `study.db` (punto 3). Tutto deterministico: l'AI spiega i risultati nel punto 5.
//!
//! Il **costo** è la probabilità di vittoria persa in totale negli errori dell'aspetto (punti
//! 0-100 sommati: 100 punti = una partita intera). Un aspetto è un **punto debole** se ha abbastanza
//! esempi e, quando c'è un termine di confronto, se lì si sbaglia più che altrove.

use rusqlite::{params_from_iter, Connection};
use serde::{Deserialize, Serialize};
use specta::Type;

/// Errore = imprecisione o peggio.
const ERR: &str = "m.category IN ('inaccuracy', 'mistake', 'blunder')";
/// Base delle query: mosse del giocatore delle partite selezionate, con i dati della partita.
const BASE: &str = "moves m JOIN sel ON sel.db_file = m.db_file AND sel.game_id = m.game_id
     JOIN games g ON g.db_file = m.db_file AND g.game_id = m.game_id";
const THEMES: &str = " JOIN move_themes t ON t.db_file = m.db_file AND t.game_id = m.game_id
     AND t.ply = m.ply";
/// Famiglia dell'apertura: il nome prima dei due punti ("Italian Game: Giuoco Piano" → "Italian Game").
const OPENING_FAMILY: &str =
    "(CASE WHEN instr(g.opening, ':') > 0 THEN substr(g.opening, 1, instr(g.opening, ':') - 1)
      ELSE g.opening END)";
/// Le prime 10 mosse del giocatore dopo l'uscita dal libro.
const AFTER_BOOK: &str = "m.ply <= g.book_plies + 20";

const MIN_OCCASIONS: u32 = 8;
const MIN_MISSED_OCCASIONS: u32 = 5;
const MIN_ERRORS: u32 = 3;
/// Quanto peggio che altrove (tasso di errore) perché un aspetto situazionale sia un punto debole.
const WORSE_THAN_BASELINE: f64 = 1.15;
/// Tattiche mancate: punto debole se se ne manca almeno il 30%.
const MISSED_RATE: f64 = 0.30;
/// Conversione: punto debole anche se almeno il 15% delle partite è un vantaggio buttato.
const THROWN_RATE: f64 = 0.15;
const EXAMPLES: usize = 3;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyExample {
    pub db: String,
    pub game_id: i32,
    pub ply: u32,
    pub san: String,
    pub best_san: Option<String>,
    pub loss: f64,
    pub date: Option<String>,
    pub opening: Option<String>,
    pub phase: String,
    pub situation: String,
    pub clock: Option<f64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyAspect {
    /// Chiave unica, per esempio "missed:fork" o "opening:Italian Game".
    pub key: String,
    /// "missed", "allowed", "unpunished", "time", "conversion", "defense", "phase", "endgame",
    /// "opening".
    pub family: String,
    /// Tema, fase, tipo di finale o apertura, secondo la famiglia.
    pub arg: Option<String>,
    pub occasions: u32,
    pub errors: u32,
    /// Probabilità di vittoria persa in totale negli errori (punti, 100 = una partita).
    pub cost: f64,
    /// Tasso di errore altrove, per confronto (0-1), se ha senso.
    pub baseline: Option<f64>,
    pub weakness: bool,
    pub examples: Vec<StudyExample>,
    /// Solo per la conversione: partite con il vantaggio buttato.
    #[serde(default)]
    pub thrown_games: Option<u32>,
    /// Spiegazione dell'AI già generata per questi dati (punto 5), se c'è.
    #[serde(default)]
    pub explanation: Option<String>,
    /// Lezione: testo della base di conoscenza sull'argomento, se c'è.
    #[serde(default)]
    pub knowledge: Option<String>,
    /// Lezione dell'AI già generata per questi dati, se c'è.
    #[serde(default)]
    pub lesson: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyOverview {
    pub games: u32,
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    pub thrown: u32,
    pub moves: u32,
    pub errors: u32,
    pub cost: f64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyReport {
    pub overview: StudyOverview,
    /// Tutti gli aspetti con abbastanza dati, ordinati per costo (i punti deboli hanno `weakness`).
    pub aspects: Vec<StudyAspect>,
}

/// Occasioni, errori e costo per una condizione sulle mosse.
fn counts(
    conn: &Connection,
    from: &str,
    occ: &str,
    err: &str,
    args: &[String],
) -> rusqlite::Result<(u32, u32, f64)> {
    conn.query_row(
        &format!(
            "SELECT COUNT(*), COALESCE(SUM(CASE WHEN {err} THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN {err} THEN m.loss ELSE 0 END), 0)
             FROM {from} WHERE {occ}"
        ),
        params_from_iter(args.iter()),
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
}

/// Gli errori più costosi di un aspetto, al massimo uno per partita (il più costoso).
fn examples(
    conn: &Connection,
    from: &str,
    occ: &str,
    err: &str,
    args: &[String],
) -> rusqlite::Result<Vec<StudyExample>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT db_file, game_id, ply, san, best_san, loss, date, opening, phase, situation, clock
         FROM (
            SELECT m.db_file, m.game_id, m.ply, m.san, m.best_san, m.loss, g.date, g.opening,
                   m.phase, m.situation, m.clock,
                   ROW_NUMBER() OVER (PARTITION BY m.db_file, m.game_id ORDER BY m.loss DESC) AS n
            FROM {from} WHERE ({occ}) AND ({err})
         )
         WHERE n = 1 ORDER BY loss DESC LIMIT {EXAMPLES}"
    ))?;
    let rows = stmt.query_map(params_from_iter(args.iter()), |r| {
        Ok(StudyExample {
            db: r.get(0)?,
            game_id: r.get(1)?,
            ply: r.get(2)?,
            san: r.get(3)?,
            best_san: r.get(4)?,
            loss: r.get(5)?,
            date: r.get(6)?,
            opening: r.get(7)?,
            phase: r.get(8)?,
            situation: r.get(9)?,
            clock: r.get(10)?,
        })
    })?;
    rows.collect()
}

fn rate(errors: u32, occasions: u32) -> f64 {
    if occasions == 0 {
        0.0
    } else {
        errors as f64 / occasions as f64
    }
}

/// Valori distinti di una colonna per le partite selezionate.
fn distinct(conn: &Connection, sql: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| r.get::<_, Option<String>>(0))?;
    Ok(rows.filter_map(|r| r.ok().flatten()).collect())
}

/// Rapporto sulle partite già scritte nella tabella temporanea `sel`.
pub fn build(conn: &Connection) -> rusqlite::Result<StudyReport> {
    let none: Vec<String> = vec![];
    let one = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, u32>(0));

    let games = one("SELECT COUNT(*) FROM games g JOIN sel ON sel.db_file = g.db_file AND sel.game_id = g.game_id")?;
    let by_result = |res: &str| {
        one(&format!(
            "SELECT COUNT(*) FROM games g JOIN sel ON sel.db_file = g.db_file
             AND sel.game_id = g.game_id WHERE g.result = '{res}'"
        ))
    };
    let thrown = one(
        "SELECT COUNT(*) FROM games g JOIN sel ON sel.db_file = g.db_file
         AND sel.game_id = g.game_id WHERE g.thrown = 1",
    )?;
    let (moves, errors, cost) = counts(conn, BASE, "1", ERR, &none)?;
    let overview = StudyOverview {
        games,
        wins: by_result("win")?,
        draws: by_result("draw")?,
        losses: by_result("loss")?,
        thrown,
        moves,
        errors,
        cost,
    };

    let mut aspects = Vec::new();
    let mut push = |family: &str,
                    arg: Option<String>,
                    (occasions, errors, cost): (u32, u32, f64),
                    baseline: Option<f64>,
                    weakness: bool,
                    examples: Vec<StudyExample>| {
        aspects.push(StudyAspect {
            key: match &arg {
                Some(a) => format!("{family}:{a}"),
                None => family.to_string(),
            },
            family: family.to_string(),
            arg,
            occasions,
            errors,
            cost,
            baseline,
            weakness,
            examples,
            thrown_games: None,
            explanation: None,
            knowledge: None,
            lesson: None,
        });
    };
    let themed = format!("{BASE}{THEMES}");

    // Tattiche mancate: occasioni = temi nella linea migliore (mancati o colti).
    for theme in distinct(
        conn,
        "SELECT DISTINCT t.theme FROM move_themes t JOIN sel ON sel.db_file = t.db_file
         AND sel.game_id = t.game_id
         WHERE t.direction IN ('missed', 'found') AND t.theme NOT LIKE 'mateIn%'",
    )? {
        let args = vec![theme.clone()];
        let occ = "t.theme = ?1 AND t.direction IN ('missed', 'found')";
        let err = "t.direction = 'missed'";
        let c = counts(conn, &themed, occ, err, &args)?;
        let weak =
            c.0 >= MIN_MISSED_OCCASIONS && c.1 >= MIN_ERRORS && rate(c.1, c.0) >= MISSED_RATE;
        let ex = examples(conn, &themed, occ, err, &args)?;
        push("missed", Some(theme), c, None, weak, ex);
    }

    // Tattiche subite: errori che concedono il tema all'avversario, su tutte le mosse.
    for theme in distinct(
        conn,
        "SELECT DISTINCT t.theme FROM move_themes t JOIN sel ON sel.db_file = t.db_file
         AND sel.game_id = t.game_id
         WHERE t.direction = 'allowed' AND t.theme NOT LIKE 'mateIn%'",
    )? {
        let args = vec![theme.clone()];
        let occ = "t.theme = ?1 AND t.direction = 'allowed'";
        let (n, _, c) = counts(conn, &themed, occ, "1", &args)?;
        let ex = examples(conn, &themed, occ, "1", &args)?;
        push(
            "allowed",
            Some(theme),
            (moves, n, c),
            None,
            n >= MIN_ERRORS,
            ex,
        );
    }

    // Aspetti situazionali, confrontati con un "altrove".
    let mut situational = |family: &str,
                           arg: Option<String>,
                           occ: &str,
                           base_occ: &str,
                           args: Vec<String>|
     -> rusqlite::Result<()> {
        let c = counts(conn, BASE, occ, ERR, &args)?;
        let b = counts(conn, BASE, base_occ, ERR, &args)?;
        let baseline = (b.0 > 0).then(|| rate(b.1, b.0));
        let weak = c.0 >= MIN_OCCASIONS
            && c.1 >= MIN_ERRORS
            && baseline.is_none_or(|b| rate(c.1, c.0) >= b * WORSE_THAN_BASELINE);
        let ex = examples(conn, BASE, occ, ERR, &args)?;
        push(family, arg, c, baseline, weak, ex);
        Ok(())
    };
    situational(
        "time",
        None,
        "m.time_trouble = 1",
        "m.time_trouble = 0",
        vec![],
    )?;
    situational(
        "conversion",
        None,
        "m.situation = 'winning'",
        "m.situation = 'equal'",
        vec![],
    )?;
    situational(
        "defense",
        None,
        "m.situation = 'losing'",
        "m.situation = 'equal'",
        vec![],
    )?;
    for phase in ["opening", "middlegame", "endgame"] {
        situational(
            "phase",
            Some(phase.into()),
            "m.phase = ?1",
            "m.phase <> ?1",
            vec![phase.into()],
        )?;
    }
    for ending in distinct(
        conn,
        "SELECT DISTINCT m.endgame FROM moves m JOIN sel ON sel.db_file = m.db_file
         AND sel.game_id = m.game_id WHERE m.endgame IS NOT NULL",
    )? {
        situational(
            "endgame",
            Some(ending.clone()),
            "m.endgame = ?1",
            "m.phase = 'endgame' AND (m.endgame IS NULL OR m.endgame <> ?1)",
            vec![ending],
        )?;
    }
    for family in distinct(
        conn,
        &format!(
            "SELECT {OPENING_FAMILY} FROM games g JOIN sel ON sel.db_file = g.db_file
             AND sel.game_id = g.game_id WHERE g.opening IS NOT NULL
             GROUP BY 1 HAVING COUNT(*) >= 3"
        ),
    )? {
        situational(
            "opening",
            Some(family.clone()),
            &format!("{OPENING_FAMILY} = ?1 AND {AFTER_BOOK}"),
            &format!("({OPENING_FAMILY} IS NULL OR {OPENING_FAMILY} <> ?1) AND {AFTER_BOOK}"),
            vec![family],
        )?;
    }

    // Errori dell'avversario non puniti.
    let occ = "m.to_punish = 1";
    let err = "m.punished = 0";
    let c = counts(conn, BASE, occ, err, &none)?;
    let ex = examples(conn, BASE, occ, err, &none)?;
    push(
        "unpunished",
        None,
        c,
        None,
        c.0 >= MIN_OCCASIONS && c.1 >= MIN_ERRORS,
        ex,
    );

    // Le fasi intere sono troppo generiche per allenarsi: restano solo come confronto.
    // La conversione è un punto debole anche quando si buttano molte partite vinte.
    for a in aspects.iter_mut() {
        if a.family == "phase" {
            a.weakness = false;
        }
        if a.family == "conversion" {
            a.thrown_games = Some(thrown);
            let many = thrown >= MIN_ERRORS && thrown as f64 >= THROWN_RATE * games as f64;
            a.weakness = a.weakness || (many && a.errors >= MIN_ERRORS);
        }
    }
    // Solo gli aspetti con qualche errore, dal più costoso.
    aspects.retain(|a| a.errors > 0);
    aspects.sort_by(|a, b| b.cost.total_cmp(&a.cost));
    Ok(StudyReport { overview, aspects })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coach::study::classify::{Classified, GameRow, MoveRow, ThemeRow};
    use crate::coach::study::store;

    fn mv(
        ply: u32,
        loss: f64,
        category: &'static str,
        situation: &'static str,
        tt: bool,
    ) -> MoveRow {
        MoveRow {
            ply,
            fen: "8/8/8/8/8/8/8/8 w - - 0 1".into(),
            san: format!("m{ply}"),
            best_san: Some(format!("b{ply}")),
            eval_before: 0,
            eval_after: 0,
            loss,
            category,
            phase: "middlegame",
            endgame: None,
            situation,
            clock: Some(30.0),
            time_trouble: Some(tt),
            opportunity: false,
            to_punish: false,
            punished: None,
        }
    }

    #[test]
    fn weaknesses_ranked_by_cost() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("study.db");
        // 10 partite: ognuna con 4 mosse pari corrette, 1 errore in zeitnot (30 punti) e una
        // forchetta subita nello stesso errore.
        let mut keys = Vec::new();
        for id in 0..10 {
            let mut moves: Vec<MoveRow> = (1..=4)
                .map(|k| mv(2 * k + 1, 0.5, "excellent", "equal", false))
                .collect();
            moves.push(mv(11, 30.0, "blunder", "equal", true));
            moves.push(mv(13, 0.5, "best", "equal", true));
            let c = Classified {
                game: GameRow {
                    color: 'w',
                    result: if id % 2 == 0 { "loss" } else { "win" },
                    date: Some("2026.11.10".into()),
                    speed: Some("blitz"),
                    time_control: "180".into(),
                    player_elo: Some(1200),
                    opponent_elo: Some(1210),
                    eco: Some("C50".into()),
                    opening: Some("Italian Game: Giuoco Piano".into()),
                    book_plies: 6,
                    opening_line: String::new(),
                    max_win: 60.0,
                    thrown: false,
                },
                moves,
                themes: vec![ThemeRow {
                    ply: 11,
                    theme: "fork",
                    direction: "allowed",
                }],
            };
            store::save_classification(&path, "db", id, "p", &c).unwrap();
            keys.push(("db".to_string(), id));
        }
        let report = store::report(&path, &keys).unwrap();
        assert_eq!(report.overview.games, 10);
        assert_eq!(report.overview.moves, 60);
        assert_eq!(report.overview.errors, 10);
        assert_eq!((report.overview.wins, report.overview.losses), (5, 5));

        // Zeitnot: 10 errori su 20 mosse contro 0 su 40 altrove → punto debole.
        let time = report.aspects.iter().find(|a| a.key == "time").unwrap();
        assert_eq!((time.occasions, time.errors), (20, 10));
        assert!(time.weakness);
        assert!((time.cost - 300.0).abs() < 1e-6);
        assert_eq!(time.examples.len(), EXAMPLES);
        assert_eq!(time.examples[0].ply, 11);
        // Forchetta subita: 10 volte, stesso costo.
        let fork = report
            .aspects
            .iter()
            .find(|a| a.key == "allowed:fork")
            .unwrap();
        assert_eq!(fork.errors, 10);
        assert!(fork.weakness);
        // Apertura con almeno 3 partite: presente; ordinamento per costo decrescente.
        assert!(report
            .aspects
            .iter()
            .any(|a| a.key == "opening:Italian Game"));
        assert!(report.aspects.windows(2).all(|w| w[0].cost >= w[1].cost));
    }
}
