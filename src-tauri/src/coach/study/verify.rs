//! Verifica (piano di studi, fase 4): i punti deboli migliorano nelle partite reali?
//!
//! Le partite analizzate si dividono in **prima** e **dopo** una data (l'inizio dell'allenamento
//! scelto dall'utente, oppure la metà delle partite). Per ogni periodo si rifà il rapporto di
//! diagnosi con le stesse regole; i punti deboli si confrontano con un test statistico sulle due
//! proporzioni (tasso di errore), così "migliorato" e "peggiorato" valgono solo per differenze
//! nette. L'andamento è a blocchi di partite consecutive (anche con pochi mesi di dati) e c'è il
//! riepilogo degli esercizi fatti. Tutto deterministico: l'AI commenta solo questi numeri.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use specta::Type;

use super::exercises::EXERCISE;
use super::report::{self, StudyOverview, StudyReport};
use super::store::fill_selection;

/// Occasioni minime in ciascun periodo per giudicare un punto debole.
const MIN_OCCASIONS: u32 = 8;
/// Soglia del test (z ≥ 1,645: differenza sicura al 90%, a una coda).
const Z: f64 = 1.645;
/// Partite per blocco del grafico: almeno 20, al massimo 10 blocchi.
const MIN_BLOCK: usize = 20;
const MAX_BLOCKS: usize = 10;
/// Punti deboli seguiti.
const TRACKED: usize = 8;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct VerifyNumbers {
    pub occasions: u32,
    pub errors: u32,
    /// Probabilità di vittoria persa in totale (punti).
    pub cost: f64,
    /// Partite del periodo (per il costo a partita).
    pub games: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct AspectTrend {
    pub key: String,
    pub family: String,
    pub arg: Option<String>,
    pub before: VerifyNumbers,
    pub after: VerifyNumbers,
    /// "better", "worse", "same" o "few" (pochi dati).
    pub verdict: String,
    pub weak_before: bool,
    pub weak_after: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct VerifyPeriod {
    /// Data della prima e dell'ultima partita ("YYYY.MM.DD").
    pub from: Option<String>,
    pub to: Option<String>,
    pub overview: StudyOverview,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct BlockAspect {
    pub key: String,
    pub occasions: u32,
    pub errors: u32,
}

/// Un blocco di partite consecutive, per il grafico dell'andamento.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct VerifyBlock {
    pub from: Option<String>,
    pub to: Option<String>,
    pub overview: StudyOverview,
    pub aspects: Vec<BlockAspect>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct TrainingStats {
    /// Esercizi disponibili nelle partite e quelli fatti almeno una volta.
    pub exercises: u32,
    pub practiced: u32,
    /// Tentativi in tutto, sbagliati, e esercizi giusti all'ultimo tentativo.
    pub reviews: u32,
    pub lapses: u32,
    pub last_correct: u32,
    /// Esercizi la cui prossima ripetizione è nel futuro.
    pub learned: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyVerify {
    /// Data che divide i periodi: la prima partita del periodo "dopo".
    pub reference: Option<String>,
    pub before: VerifyPeriod,
    pub after: VerifyPeriod,
    pub aspects: Vec<AspectTrend>,
    pub blocks: Vec<VerifyBlock>,
    pub training: TrainingStats,
    /// Commento dell'AI già generato per questi dati, se c'è.
    #[serde(default)]
    pub explanation: Option<String>,
}

/// Giudizio sul tasso di errore: test z su due proporzioni.
pub fn verdict(before: VerifyNumbers, after: VerifyNumbers) -> &'static str {
    if before.occasions < MIN_OCCASIONS || after.occasions < MIN_OCCASIONS {
        return "few";
    }
    let (o1, o2) = (before.occasions as f64, after.occasions as f64);
    let (p1, p2) = (before.errors as f64 / o1, after.errors as f64 / o2);
    let p = (before.errors + after.errors) as f64 / (o1 + o2);
    let se = (p * (1.0 - p) * (1.0 / o1 + 1.0 / o2)).sqrt();
    if se == 0.0 {
        return "same";
    }
    let z = (p2 - p1) / se;
    if z <= -Z {
        "better"
    } else if z >= Z {
        "worse"
    } else {
        "same"
    }
}

/// Partite per blocco: almeno MIN_BLOCK, al massimo MAX_BLOCKS blocchi.
pub fn block_size(games: usize) -> usize {
    MIN_BLOCK.max(games.div_ceil(MAX_BLOCKS))
}

fn report_for(conn: &mut Connection, keys: &[(String, i32)]) -> rusqlite::Result<StudyReport> {
    if keys.is_empty() {
        return Ok(StudyReport::default());
    }
    fill_selection(conn, keys)?;
    report::build(conn)
}

fn numbers(r: &StudyReport, key: &str) -> VerifyNumbers {
    let games = r.overview.games;
    r.aspects
        .iter()
        .find(|a| a.key == key)
        .map(|a| VerifyNumbers {
            occasions: a.occasions,
            errors: a.errors,
            cost: a.cost,
            games,
        })
        .unwrap_or(VerifyNumbers {
            games,
            ..Default::default()
        })
}

fn training(conn: &Connection, now_ms: i64) -> rusqlite::Result<TrainingStats> {
    let exercises: u32 = conn.query_row(
        &format!(
            "SELECT COUNT(*) FROM moves m
             JOIN sel ON sel.db_file = m.db_file AND sel.game_id = m.game_id WHERE {EXERCISE}"
        ),
        [],
        |r| r.get(0),
    )?;
    let (practiced, reviews, lapses, last_correct, learned) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(e.reps), 0), COALESCE(SUM(e.lapses), 0),
                COALESCE(SUM(e.last_correct), 0),
                COALESCE(SUM(CASE WHEN e.due > ?1 THEN 1 ELSE 0 END), 0)
         FROM exercises e JOIN sel ON sel.db_file = e.db_file AND sel.game_id = e.game_id",
        params![now_ms],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    Ok(TrainingStats {
        exercises,
        practiced,
        reviews,
        lapses,
        last_correct,
        learned,
    })
}

fn period(games: &[(String, i32, String)], r: &StudyReport) -> VerifyPeriod {
    let date = |g: Option<&(String, i32, String)>| g.map(|g| g.2.clone()).filter(|d| !d.is_empty());
    VerifyPeriod {
        from: date(games.first()),
        to: date(games.last()),
        overview: r.overview.clone(),
    }
}

/// Verifica sulle partite indicate; `from` ("YYYY.MM.DD") è l'inizio del periodo "dopo",
/// altrimenti le partite si dividono a metà.
pub fn build(
    conn: &mut Connection,
    keys: &[(String, i32)],
    from: Option<&str>,
    now_ms: i64,
) -> rusqlite::Result<StudyVerify> {
    if keys.is_empty() {
        return Ok(StudyVerify::default());
    }
    fill_selection(conn, keys)?;
    let training = training(conn, now_ms)?;
    // Partite in ordine di data (senza data: prima di tutte).
    let mut dated: Vec<(String, i32, String)> = {
        let mut stmt = conn.prepare(
            "SELECT g.db_file, g.game_id, COALESCE(g.date, '') FROM games g
             JOIN sel ON sel.db_file = g.db_file AND sel.game_id = g.game_id",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    dated.sort_by(|a, b| a.2.cmp(&b.2).then(a.0.cmp(&b.0)).then(a.1.cmp(&b.1)));
    let split = match from {
        Some(d) => dated
            .iter()
            .position(|g| g.2.as_str() >= d)
            .unwrap_or(dated.len()),
        None => dated.len() / 2,
    };
    let reference = dated
        .get(split)
        .map(|g| g.2.clone())
        .filter(|d| !d.is_empty())
        .or(from.map(str::to_string));
    let key_of = |g: &(String, i32, String)| (g.0.clone(), g.1);
    let before_keys: Vec<(String, i32)> = dated[..split].iter().map(key_of).collect();
    let after_keys: Vec<(String, i32)> = dated[split..].iter().map(key_of).collect();
    let rb = report_for(conn, &before_keys)?;
    let ra = report_for(conn, &after_keys)?;

    // Punti deboli del periodo "prima" (dal più costoso), poi quelli nuovi del periodo "dopo".
    let mut tracked: Vec<&report::StudyAspect> = rb.aspects.iter().filter(|a| a.weakness).collect();
    for a in ra.aspects.iter().filter(|a| a.weakness) {
        if !tracked.iter().any(|t| t.key == a.key) {
            tracked.push(a);
        }
    }
    tracked.truncate(TRACKED);
    let aspects: Vec<AspectTrend> = tracked
        .iter()
        .map(|a| {
            let (b, n) = (numbers(&rb, &a.key), numbers(&ra, &a.key));
            let weak = |r: &StudyReport| r.aspects.iter().any(|x| x.key == a.key && x.weakness);
            AspectTrend {
                key: a.key.clone(),
                family: a.family.clone(),
                arg: a.arg.clone(),
                before: b,
                after: n,
                verdict: verdict(b, n).to_string(),
                weak_before: weak(&rb),
                weak_after: weak(&ra),
            }
        })
        .collect();

    // Andamento a blocchi di partite consecutive.
    let size = block_size(dated.len());
    let mut blocks = Vec::new();
    for chunk in dated.chunks(size) {
        let keys: Vec<(String, i32)> = chunk.iter().map(key_of).collect();
        let r = report_for(conn, &keys)?;
        blocks.push(VerifyBlock {
            from: period(chunk, &r).from,
            to: period(chunk, &r).to,
            aspects: aspects
                .iter()
                .map(|t| {
                    let n = numbers(&r, &t.key);
                    BlockAspect {
                        key: t.key.clone(),
                        occasions: n.occasions,
                        errors: n.errors,
                    }
                })
                .collect(),
            overview: r.overview,
        });
    }

    Ok(StudyVerify {
        reference,
        before: period(&dated[..split], &rb),
        after: period(&dated[split..], &ra),
        aspects,
        blocks,
        training,
        explanation: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(occasions: u32, errors: u32) -> VerifyNumbers {
        VerifyNumbers {
            occasions,
            errors,
            cost: 0.0,
            games: 10,
        }
    }

    #[test]
    fn verdict_needs_a_clear_difference() {
        // Dal 40% al 20% su 100 occasioni: migliorato; al contrario peggiorato.
        assert_eq!(verdict(n(100, 40), n(100, 20)), "better");
        assert_eq!(verdict(n(100, 20), n(100, 40)), "worse");
        // Dal 40% al 35%: la differenza non è netta.
        assert_eq!(verdict(n(100, 40), n(100, 35)), "same");
        // Troppo poche occasioni in un periodo.
        assert_eq!(verdict(n(100, 40), n(5, 0)), "few");
        // Nessun errore in entrambi: stabile.
        assert_eq!(verdict(n(20, 0), n(20, 0)), "same");
    }

    #[test]
    fn blocks_of_games() {
        assert_eq!(block_size(10), 20);
        assert_eq!(block_size(430), 43);
        assert_eq!(block_size(1000), 100);
    }

    #[test]
    fn periods_split_by_date_or_in_half() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("study.db");
        let mut conn = super::super::store::connect(&path).unwrap();
        let mut keys = Vec::new();
        for i in 0..30 {
            let date = format!("2026.{:02}.{:02}", 10 + i / 20, 1 + i % 20);
            conn.execute(
                "INSERT INTO games (db_file, game_id, player, color, result, date, book_plies,
                    max_win, thrown, classifier)
                 VALUES ('a', ?1, 'p', 'w', ?2, ?3, 0, 50, 0, 3)",
                params![i, if i < 15 { "loss" } else { "win" }, date],
            )
            .unwrap();
            // Una mossa sbagliata nelle prime partite, giusta nelle ultime.
            conn.execute(
                "INSERT INTO moves (db_file, game_id, ply, fen, san, best_san, eval_before,
                    eval_after, loss, category, phase, situation, opportunity, to_punish)
                 VALUES ('a', ?1, 21, 'f', 'Qd2', 'Nxe5', 0, 0, ?2, ?3, 'middlegame', 'equal', 0, 0)",
                params![
                    i,
                    if i < 15 { 30.0 } else { 0.0 },
                    if i < 15 { "blunder" } else { "best" }
                ],
            )
            .unwrap();
            keys.push(("a".to_string(), i));
        }
        let v = build(&mut conn, &keys, None, 0).unwrap();
        assert_eq!(v.before.overview.games, 15);
        assert_eq!(v.after.overview.games, 15);
        assert_eq!(v.reference.as_deref(), Some("2026.10.16"));
        assert_eq!(v.before.overview.losses, 15);
        assert_eq!(v.after.overview.wins, 15);
        assert_eq!(v.blocks.len(), 2);
        assert_eq!(v.training.exercises, 15);

        let v = build(&mut conn, &keys, Some("2026.11.01"), 0).unwrap();
        assert_eq!(v.before.overview.games, 20);
        assert_eq!(v.after.overview.games, 10);
        assert_eq!(v.after.from.as_deref(), Some("2026.11.01"));
    }
}
