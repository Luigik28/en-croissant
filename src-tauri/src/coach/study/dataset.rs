//! Prompt veri per l'AI integrata (fork, solo test): valutazione dei modelli piccoli e dati di
//! allenamento. Tutti i prompt sono quelli che l'app manderebbe davvero, **senza nomi dei
//! giocatori**:
//! - spiegazioni delle mosse del Coach, dalle mosse del giocatore dopo il libro (`moves`) con le
//!   linee di Stockfish dell'archivio;
//! - spiegazioni dei punti deboli, lezioni (punti deboli, strutture e finali, aperture) e
//!   commento della verifica, su vari gruppi di partite per avere numeri diversi.
//!
//! Le partite con `game_id % 10 == 0` e il gruppo "eval" restano fuori dall'allenamento.
//!
//! ```sh
//! STUDY_DB=copia/study.db ARCHIVE=copia/coach_analysis.db OUT=cartella \
//!   cargo test --no-default-features -- --ignored export_prompts --nocapture
//! ```
//! Variabili facoltative: MOVES (mosse da esportare, predefinito 1200).

use std::collections::HashSet;
use std::io::Write;
use std::path::PathBuf;

use rand::seq::SliceRandom;
use rand::SeedableRng;
use serde_json::{json, Value};
use shakmaty::fen::Fen;
use shakmaty::san::San;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, EnPassantMode, Position};

use super::{example_lines, explain, lesson, store, teach, verify};
use crate::coach::cache;
use crate::coach::prompt::{build_prompt, Prompt};
use crate::coach::types::{CoachGameInfo, CoachLine, CoachMoveRequest, CoachScore};

fn line_of(best: &Value) -> Option<CoachLine> {
    let uci: Vec<String> = best["uciMoves"]
        .as_array()?
        .iter()
        .filter_map(|m| m.as_str().map(str::to_string))
        .collect();
    if uci.is_empty() {
        return None;
    }
    let v = &best["score"]["value"];
    let n = v["value"].as_i64()? as i32;
    let score = if v["type"].as_str() == Some("mate") {
        CoachScore {
            cp: None,
            mate: Some(n),
        }
    } else {
        CoachScore {
            cp: Some(n),
            mate: None,
        }
    };
    Some(CoachLine {
        uci_moves: uci,
        score,
    })
}

fn lines_of(json: &str) -> Vec<CoachLine> {
    serde_json::from_str::<Value>(json)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(line_of)
        .collect()
}

fn annotation(category: &str) -> &'static str {
    match category {
        "blunder" => "??",
        "mistake" => "?",
        "inaccuracy" => "?!",
        _ => "",
    }
}

struct Row {
    db: String,
    game: i32,
    ply: u32,
    fen: String,
    san: String,
    category: String,
    clock: Option<f64>,
    color: String,
    player_elo: Option<i32>,
    opponent_elo: Option<i32>,
    opening: Option<String>,
    eco: Option<String>,
}

fn record(
    out: &mut Vec<Value>,
    seen: &mut HashSet<String>,
    id: String,
    kind: &str,
    split: &str,
    p: &Prompt,
    meta: Value,
) {
    let h = teach::signature(p);
    if !seen.insert(h) {
        return;
    }
    out.push(json!({
        "id": id,
        "kind": kind,
        "split": split,
        "system": p.system,
        "user": p.user,
        "meta": meta,
    }));
}

#[test]
#[ignore]
fn export_prompts() {
    let study = PathBuf::from(std::env::var("STUDY_DB").expect("STUDY_DB"));
    let archive = PathBuf::from(std::env::var("ARCHIVE").expect("ARCHIVE"));
    let out_dir = PathBuf::from(std::env::var("OUT").expect("OUT"));
    let max_moves: usize = std::env::var("MOVES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1200);
    std::fs::create_dir_all(&out_dir).unwrap();
    let conn = store::connect(&study).unwrap();
    let mut out: Vec<Value> = Vec::new();
    let mut seen = HashSet::new();

    // --- Spiegazioni delle mosse ---------------------------------------------------------
    let rows: Vec<Row> = {
        let mut stmt = conn
            .prepare(
                "SELECT m.db_file, m.game_id, m.ply, m.fen, m.san, m.category, m.clock,
                        g.color, g.player_elo, g.opponent_elo, g.opening, g.eco
                 FROM moves m JOIN games g ON g.db_file = m.db_file AND g.game_id = m.game_id",
            )
            .unwrap();
        stmt.query_map([], |r| {
            Ok(Row {
                db: r.get(0)?,
                game: r.get(1)?,
                ply: r.get(2)?,
                fen: r.get(3)?,
                san: r.get(4)?,
                category: r.get(5)?,
                clock: r.get(6)?,
                color: r.get(7)?,
                player_elo: r.get(8)?,
                opponent_elo: r.get(9)?,
                opening: r.get(10)?,
                eco: r.get(11)?,
            })
        })
        .unwrap()
        .flatten()
        .collect()
    };
    // Proporzioni come nell'uso vero: errori, imprecisioni e mosse buone (partita intera) più
    // mosse qualsiasi (spiegazione su richiesta).
    let mut rng = rand::rngs::StdRng::seed_from_u64(7);
    let mut by_cat: std::collections::HashMap<&str, Vec<&Row>> = Default::default();
    for r in &rows {
        let c = match r.category.as_str() {
            "blunder" | "mistake" => "error",
            "inaccuracy" => "inaccuracy",
            _ => "good",
        };
        by_cat.entry(c).or_default().push(r);
    }
    let quota = [("error", 0.40), ("inaccuracy", 0.20), ("good", 0.40)];
    let mut picked: Vec<&Row> = Vec::new();
    for (c, share) in quota {
        let mut v = by_cat.remove(c).unwrap_or_default();
        v.shuffle(&mut rng);
        picked.extend(v.into_iter().take((max_moves as f64 * share) as usize));
    }
    let mut moves = 0;
    for (i, r) in picked.iter().enumerate() {
        let Ok(fen) = r.fen.parse::<Fen>() else {
            continue;
        };
        let Ok(before) = fen.into_position::<Chess>(CastlingMode::Standard) else {
            continue;
        };
        let Some(mv) = r
            .san
            .parse::<San>()
            .ok()
            .and_then(|s| s.to_move(&before).ok())
        else {
            continue;
        };
        let mut after = before.clone();
        after.play_unchecked(mv);
        let after_fen = Fen::from_position(&after, EnPassantMode::Legal).to_string();
        let loaded = cache::load(&archive, &[r.fen.clone(), after_fen]).unwrap();
        let Some((best_json, _)) = &loaded[0] else {
            continue;
        };
        let best_lines = lines_of(best_json);
        if best_lines.is_empty() {
            continue;
        }
        // Senza linea dopo la mossa resta valida solo se la mossa chiude la partita.
        let reply_line = loaded[1]
            .as_ref()
            .and_then(|(j, _)| lines_of(j).into_iter().next());
        if reply_line.is_none() && !after.is_game_over() {
            continue;
        }
        let white = r.color == "white";
        let (white_elo, black_elo) = if white {
            (r.player_elo, r.opponent_elo)
        } else {
            (r.opponent_elo, r.player_elo)
        };
        let req = CoachMoveRequest {
            fen: r.fen.clone(),
            move_uci: UciMove::from_standard(mv).to_string(),
            best_lines: best_lines.into_iter().take(3).collect(),
            reply_line,
            annotation: annotation(&r.category).to_string(),
            book: false,
            clock_seconds: r.clock,
            game: CoachGameInfo {
                white: None,
                black: None,
                white_elo,
                black_elo,
                opening: r.opening.clone(),
                eco: r.eco.clone(),
                user_color: Some(r.color.clone()),
            },
            level: if i % 3 == 0 { "advanced" } else { "beginner" }.to_string(),
        };
        let Ok(p) = build_prompt(&req) else {
            continue;
        };
        let split = if r.game % 10 == 0 { "eval" } else { "train" };
        record(
            &mut out,
            &mut seen,
            format!("move:{}:{}:{}", r.db, r.game, r.ply),
            "move",
            split,
            &p,
            json!({"category": r.category, "level": req.level}),
        );
        moves += 1;
    }
    eprintln!("mosse: {moves}");

    // --- Piano di studi su vari gruppi di partite ----------------------------------------
    let mut games: Vec<(String, i32, String)> = {
        let mut stmt = conn
            .prepare("SELECT db_file, game_id, COALESCE(date, '') FROM games ORDER BY date")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .flatten()
            .collect()
    };
    let keys = |v: &[(String, i32, String)]| -> Vec<(String, i32)> {
        v.iter().map(|(d, g, _)| (d.clone(), *g)).collect()
    };
    let n = games.len();
    let mut groups: Vec<(String, Vec<(String, i32)>)> = vec![
        ("all".into(), keys(&games)),
        ("last100".into(), keys(&games[n.saturating_sub(100)..])),
        ("last200".into(), keys(&games[n.saturating_sub(200)..])),
        ("last300".into(), keys(&games[n.saturating_sub(300)..])),
        ("first-half".into(), keys(&games[..n / 2])),
        ("second-half".into(), keys(&games[n / 2..])),
    ];
    for seed in 1..=6 {
        let mut g = games.clone();
        g.shuffle(&mut rand::rngs::StdRng::seed_from_u64(seed));
        g.truncate(n * 6 / 10);
        groups.push((format!("random{seed}"), keys(&g)));
    }
    games.shuffle(&mut rand::rngs::StdRng::seed_from_u64(99));
    games.truncate(n / 2);
    groups.push(("eval".into(), keys(&games)));

    for (name, keys) in &groups {
        let split = if name == "eval" { "eval" } else { "train" };
        let r = store::report(&study, keys).unwrap();
        let total = r.overview.games;
        let sel = store::open_selection(&study, keys).unwrap();
        for a in r.aspects.iter().filter(|a| a.weakness) {
            let p = explain::build_prompt(a, total);
            record(
                &mut out,
                &mut seen,
                format!("aspect:{name}:{}", a.key),
                "aspect",
                split,
                &p,
                json!({}),
            );
            let lines = example_lines(&sel, Some(&archive), &a.examples);
            let p = teach::aspect_prompt(a, total, &lines);
            record(
                &mut out,
                &mut seen,
                format!("lesson:{name}:{}", a.key),
                "lesson",
                split,
                &p,
                json!({}),
            );
        }
        let l = lesson::build(&sel, None).unwrap();
        for g in &l.groups {
            let lines = example_lines(&sel, Some(&archive), &g.examples);
            let p = teach::group_prompt(g, l.games, l.score, &lines);
            record(
                &mut out,
                &mut seen,
                format!("group:{name}:{}", g.key),
                "group",
                split,
                &p,
                json!({"weak": g.weak}),
            );
        }
        for o in &l.openings {
            let p = teach::opening_prompt(o, l.games, l.score, l.avg_exit_move);
            record(
                &mut out,
                &mut seen,
                format!("opening:{name}:{}", o.key),
                "opening",
                split,
                &p,
                json!({"weak": o.weak}),
            );
        }
        let mut vconn = store::connect(&study).unwrap();
        let v = verify::build(&mut vconn, keys, None, 0).unwrap();
        let p = teach::verify_prompt(&v);
        record(
            &mut out,
            &mut seen,
            format!("verify:{name}"),
            "verify",
            split,
            &p,
            json!({}),
        );
        eprintln!(
            "{name}: {} partite, totale prompt {}",
            keys.len(),
            out.len()
        );
    }

    let mut f = std::fs::File::create(out_dir.join("prompts.jsonl")).unwrap();
    for v in &out {
        writeln!(f, "{v}").unwrap();
    }
    let count = |split: &str, kind: &str| {
        out.iter()
            .filter(|v| v["split"] == split && v["kind"] == kind)
            .count()
    };
    for kind in ["move", "aspect", "lesson", "group", "opening", "verify"] {
        eprintln!(
            "{kind}: {} allenamento, {} valutazione",
            count("train", kind),
            count("eval", kind)
        );
    }
}
