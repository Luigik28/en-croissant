//! Classificazione di una partita analizzata (Diagnosi punto 3): fatti deterministici, niente AI.
//!
//! Da una partita e dalle linee del motore di ogni posizione (archivio delle analisi) ricava:
//! - una riga per la partita (risultato, apertura, uscita dal libro, "vantaggio buttato");
//! - una riga per ogni mossa del giocatore dopo il libro (categoria, fase, situazione, orologio,
//!   occasioni, errori dell'avversario da punire);
//! - i temi tattici di ogni mossa in tre direzioni: `missed` (era nella linea migliore e non è
//!   stato giocato), `found` (occasione colta), `allowed` (dopo un errore, la risposta migliore
//!   dell'avversario lo sfrutta).
//!
//! Soglie (decise con Luigi): zeitnot sotto il 10% del tempo iniziale; "in vantaggio" dal 65% di
//! probabilità di vittoria, "in svantaggio" sotto il 35%; "vantaggio buttato" se si è raggiunto
//! almeno il 75% e non si è vinto. Categorie con le soglie dell'app.

use serde_json::Value;
use shakmaty::{Chess, Color, Position};

use super::clocks::base_seconds;
use super::games::LoadedGame;
use super::moments::{eval_of, win_chance, Eval, OPPONENT_ERROR, OPPORTUNITY_GAP};
use super::themes::{endgame_type, line_themes};
use crate::coach::book::last_book_index;
use crate::coach::facts::{parse_line_moves, phase, san};

/// Versione delle regole: se cambia, le partite si riclassificano.
/// 3: prime mosse della partita, per il punto di uscita dalla teoria della Lezione.
pub const CLASSIFIER_VERSION: i32 = 3;

/// Semimosse salvate in `opening_line` (abbastanza per qualsiasi linea dell'elenco aperture).
const OPENING_LINE_PLIES: usize = 40;

const WINNING: f64 = 65.0;
const LOSING: f64 = 35.0;
const THROWN: f64 = 75.0;
const TIME_TROUBLE: f64 = 0.10;

#[derive(Debug, Clone, PartialEq)]
pub struct GameRow {
    /// 'w' o 'b'.
    pub color: char,
    /// "win", "draw", "loss" o "unknown", dal punto di vista del giocatore.
    pub result: &'static str,
    pub date: Option<String>,
    pub speed: Option<&'static str>,
    pub time_control: String,
    pub player_elo: Option<i32>,
    pub opponent_elo: Option<i32>,
    pub eco: Option<String>,
    pub opening: Option<String>,
    /// Semimosse da libro all'inizio della partita.
    pub book_plies: u32,
    /// Prime mosse SAN della partita (al massimo 40 semimosse), separate da spazi.
    pub opening_line: String,
    /// Massima probabilità di vittoria raggiunta dopo il libro (0-100).
    pub max_win: f64,
    pub thrown: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MoveRow {
    /// Numero della semimossa (1 = prima mossa del Bianco).
    pub ply: u32,
    /// Posizione prima della mossa.
    pub fen: String,
    pub san: String,
    pub best_san: Option<String>,
    /// Valutazioni dal punto di vista del Bianco, in centipedoni (±1000 = matto).
    pub eval_before: i32,
    pub eval_after: i32,
    /// Probabilità di vittoria persa dal giocatore (0-100, mai negativa).
    pub loss: f64,
    pub category: &'static str,
    /// "opening", "middlegame" o "endgame".
    pub phase: &'static str,
    pub endgame: Option<&'static str>,
    /// "winning", "equal" o "losing", prima della mossa.
    pub situation: &'static str,
    /// Secondi rimasti dopo la mossa.
    pub clock: Option<f64>,
    pub time_trouble: Option<bool>,
    /// C'era una mossa nettamente migliore delle altre.
    pub opportunity: bool,
    /// L'avversario aveva appena perso almeno 10 punti.
    pub to_punish: bool,
    /// Se `to_punish`: la risposta ha tenuto almeno metà del guadagno.
    pub punished: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ThemeRow {
    pub ply: u32,
    pub theme: &'static str,
    /// "missed", "found" o "allowed".
    pub direction: &'static str,
}

pub struct Classified {
    pub game: GameRow,
    pub moves: Vec<MoveRow>,
    pub themes: Vec<ThemeRow>,
}

/// Cadenza dal TimeControl, come nel frontend (regola di Lichess: base + 40 × incremento).
pub fn speed_of(tc: &str) -> Option<&'static str> {
    let tc = tc.trim();
    if tc == "-" || tc.contains('/') {
        return Some("correspondence");
    }
    let mut parts = tc.split('+');
    let base: u32 = parts.next()?.parse().ok()?;
    let inc: u32 = parts.next().map_or(Some(0), |i| i.parse().ok())?;
    Some(match base + 40 * inc {
        0..=179 => "bullet",
        180..=479 => "blitz",
        480..=1499 => "rapid",
        _ => "classical",
    })
}

pub fn category(loss: f64, is_best: bool) -> &'static str {
    if is_best {
        "best"
    } else if loss <= 2.0 {
        "excellent"
    } else if loss <= 5.0 {
        "good"
    } else if loss <= 10.0 {
        "inaccuracy"
    } else if loss <= 20.0 {
        "mistake"
    } else {
        "blunder"
    }
}

fn phase_key(pos: &Chess) -> &'static str {
    match phase(pos.board(), pos.fullmoves().get()) {
        "apertura" => "opening",
        "finale" => "endgame",
        _ => "middlegame",
    }
}

/// Matto annunciato dal motore per `side` nella prima linea (numero di mosse), se c'è.
fn mate_for(lines: &Value, side: Color) -> Option<u32> {
    let value = &lines[0]["score"]["value"];
    if value["type"].as_str()? != "mate" {
        return None;
    }
    let n = value["value"].as_i64()?;
    let n = if side == Color::White { n } else { -n };
    (n > 0).then_some(n as u32)
}

fn best_uci(lines: &Value) -> Vec<String> {
    lines[0]["uciMoves"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| m.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Valutazione della posizione finale (matto o patta), che il motore non analizza.
fn final_eval(pos: &Chess) -> Option<Eval> {
    if pos.is_checkmate() {
        let best = if pos.turn() == Color::White {
            -1000
        } else {
            1000
        };
        Some(Eval { best, second: None })
    } else if pos.is_game_over() {
        Some(Eval {
            best: 0,
            second: None,
        })
    } else {
        None
    }
}

/// Classifica la partita per `player`; None se il giocatore non è uno dei due.
pub fn classify(game: &LoadedGame, lines: &[Option<Value>], player: &str) -> Option<Classified> {
    let color = game.color_of(player)?;
    let n = game.positions.len();
    if n == 0 {
        return None;
    }
    let start = (last_book_index(&game.fens) as usize).min(n - 1);
    let evals: Vec<Option<Eval>> = (0..n)
        .map(|k| {
            lines
                .get(k)
                .and_then(|l| l.as_ref())
                .and_then(eval_of)
                .or_else(|| final_eval(&game.positions[k]))
        })
        .collect();
    let win = |k: usize| evals[k].map(|e| win_chance(e.best, color));

    // Partita.
    let result = match (game.result.as_str(), color) {
        ("1-0", Color::White) | ("0-1", Color::Black) => "win",
        ("1-0", Color::Black) | ("0-1", Color::White) => "loss",
        ("1/2-1/2", _) => "draw",
        _ => "unknown",
    };
    let max_win = (start..n).filter_map(win).fold(0.0, f64::max);
    let opening = (start > 0)
        .then(|| {
            crate::opening::book_opening(
                &game.positions[start].to_setup(shakmaty::EnPassantMode::Legal),
            )
        })
        .flatten();
    let (white_elo, black_elo) = (game.white_elo, game.black_elo);
    let row = GameRow {
        color: if color == Color::White { 'w' } else { 'b' },
        result,
        date: game.date.clone(),
        speed: speed_of(&game.time_control),
        time_control: game.time_control.clone(),
        player_elo: if color == Color::White {
            white_elo
        } else {
            black_elo
        },
        opponent_elo: if color == Color::White {
            black_elo
        } else {
            white_elo
        },
        eco: opening.as_ref().map(|o| o.0.clone()),
        opening: opening.map(|o| o.1),
        book_plies: start as u32,
        opening_line: (0..OPENING_LINE_PLIES.min(n - 1))
            .filter_map(|k| game.moves.get(k).map(|&m| san(&game.positions[k], m)))
            .collect::<Vec<_>>()
            .join(" "),
        max_win,
        thrown: max_win >= THROWN && result != "win",
    };

    // Mosse del giocatore dopo il libro.
    let base = base_seconds(&game.time_control);
    let mut moves = Vec::new();
    let mut themes = Vec::new();
    for k in start..n - 1 {
        let pos = &game.positions[k];
        if pos.turn() != color {
            continue;
        }
        let (Some(before), Some(after), Some(w_before), Some(w_after)) =
            (evals[k], evals[k + 1], win(k), win(k + 1))
        else {
            continue;
        };
        let Some(&played) = game.moves.get(k) else {
            continue;
        };
        let ply = k as u32 + 1;
        let loss = (w_before - w_after).max(0.0);
        let line = lines.get(k).and_then(|l| l.as_ref());
        let best_moves = line
            .map(|l| parse_line_moves(pos, &best_uci(l)))
            .unwrap_or_default();
        let best_san = line
            .and_then(|l| l[0]["sanMoves"][0].as_str())
            .map(str::to_string);
        let is_best = best_moves.first() == Some(&played);
        let cat = category(loss, is_best);
        let is_error = matches!(cat, "inaccuracy" | "mistake" | "blunder");

        let opportunity = before.second.is_some_and(|s| {
            win_chance(before.best, color) - win_chance(s, color) >= OPPORTUNITY_GAP
        });
        // Errore dell'avversario alla mossa precedente: la risposta lo ha punito?
        let opp_loss = (k > start)
            .then(|| evals[k - 1].zip(Some(before)))
            .flatten()
            .map(|(prev, cur)| win_chance(prev.best, !color) - win_chance(cur.best, !color));
        let to_punish = opp_loss.is_some_and(|l| l >= OPPONENT_ERROR);
        let punished = to_punish.then(|| loss < 0.5 * opp_loss.unwrap_or(0.0));

        let clock = game.clocks.get(k).copied().flatten();
        let time_trouble = base.zip(clock).map(|(b, c)| c < TIME_TROUBLE * b);
        let ph = phase_key(pos);
        moves.push(MoveRow {
            ply,
            fen: game.fens[k].clone(),
            san: san(pos, played),
            best_san,
            eval_before: before.best,
            eval_after: after.best,
            loss,
            category: cat,
            phase: ph,
            endgame: (ph == "endgame").then(|| endgame_type(pos)).flatten(),
            situation: if w_before >= WINNING {
                "winning"
            } else if w_before <= LOSING {
                "losing"
            } else {
                "equal"
            },
            clock,
            time_trouble,
            opportunity,
            to_punish,
            punished,
        });

        // Temi: la linea migliore (mancata o colta) e la risposta dell'avversario all'errore.
        let missed = is_error || (opportunity && !is_best) || punished == Some(false);
        let found = !missed && is_best && (opportunity || to_punish);
        if missed || found {
            let mate = line.and_then(|l| mate_for(l, color));
            for theme in line_themes(pos, &best_moves, mate) {
                themes.push(ThemeRow {
                    ply,
                    theme,
                    direction: if missed { "missed" } else { "found" },
                });
            }
        }
        if is_error {
            if let Some(reply) = lines.get(k + 1).and_then(|l| l.as_ref()) {
                let after_pos = &game.positions[k + 1];
                let reply_moves = parse_line_moves(after_pos, &best_uci(reply));
                let mate = mate_for(reply, !color);
                for theme in line_themes(after_pos, &reply_moves, mate) {
                    themes.push(ThemeRow {
                        ply,
                        theme,
                        direction: "allowed",
                    });
                }
            }
        }
    }
    Some(Classified {
        game: row,
        moves,
        themes,
    })
}

#[cfg(test)]
mod tests {
    use super::super::games::positions_from;
    use super::*;
    use serde_json::json;
    use shakmaty::san::San;

    /// Partita costruita: mosse SAN e, per ogni posizione, la valutazione (Bianco) e la
    /// prima mossa del motore in UCI.
    fn game(sans: &[&str], result: &str, white: &str) -> LoadedGame {
        let mut pos = Chess::default();
        let mut moves = Vec::new();
        for s in sans {
            let m = s.parse::<San>().unwrap().to_move(&pos).unwrap();
            pos.play_unchecked(m);
            moves.push(m);
        }
        let positions = positions_from(None, &moves).unwrap();
        let fens = positions.iter().map(super::super::games::fen_of).collect();
        LoadedGame {
            positions,
            fens,
            moves,
            white: white.into(),
            black: "Rivale".into(),
            result: result.into(),
            time_control: "180".into(),
            // Tempo dopo ogni mossa: 1. h4, 1... a5, 2. h5, 2... a4, 3. h6.
            clocks: vec![
                Some(170.0),
                Some(160.0),
                Some(150.0),
                Some(140.0),
                Some(5.0),
            ],
            ..Default::default()
        }
    }

    fn lines(cp: i32, best_uci: &str, best_san: &str) -> Option<Value> {
        Some(json!([{
            "score": {"value": {"type": "cp", "value": cp}},
            "uciMoves": [best_uci],
            "sanMoves": [best_san],
            "depth": 18
        }]))
    }

    #[test]
    fn time_controls_and_categories() {
        assert_eq!(speed_of("120+1"), Some("bullet"));
        assert_eq!(speed_of("180"), Some("blitz"));
        assert_eq!(speed_of("600"), Some("rapid"));
        assert_eq!(speed_of("1/86400"), Some("correspondence"));
        assert_eq!(category(0.0, true), "best");
        assert_eq!(category(1.5, false), "excellent");
        assert_eq!(category(4.0, false), "good");
        assert_eq!(category(8.0, false), "inaccuracy");
        assert_eq!(category(15.0, false), "mistake");
        assert_eq!(category(30.0, false), "blunder");
    }

    #[test]
    fn user_moves_errors_and_thrown_advantage() {
        // 1. h4 a5 2. h5 a4 3. h6 (fuori dal libro dopo 1. h4): il Bianco è l'utente.
        let g = game(&["h4", "a5", "h5", "a4", "h6"], "0-1", "Luigik28");
        let l = vec![
            lines(20, "e2e4", "e4"),   // 0: prima di 1. h4
            lines(0, "e7e5", "e5"),    // 1
            lines(400, "h4h5", "h5"),  // 2: il Bianco è in vantaggio (fittizio)
            lines(380, "a5a4", "a4"),  // 3
            lines(390, "d2d4", "d4"),  // 4: la migliore era d4
            lines(-300, "a4a3", "a3"), // 5: dopo 3. h6 il Bianco è perso
        ];
        let c = classify(&g, &l, "luigik28").unwrap();
        assert_eq!(c.game.color, 'w');
        assert_eq!(c.game.result, "loss");
        assert_eq!(c.game.book_plies, 2); // 1. h4 a5 è teoria (apertura Kádas)
        assert!(c.game.thrown, "raggiunto il 75% e partita persa");
        // Mosse del Bianco dopo il libro: 2. h5 (ply 3) e 3. h6 (ply 5).
        let plies: Vec<u32> = c.moves.iter().map(|m| m.ply).collect();
        assert_eq!(plies, vec![3, 5]);
        let h5 = &c.moves[0];
        assert_eq!(h5.category, "best");
        assert_eq!(h5.situation, "winning");
        assert_eq!(h5.time_trouble, Some(false));
        let h6 = &c.moves[1];
        assert_eq!(h6.category, "blunder");
        assert_eq!(h6.best_san.as_deref(), Some("d4"));
        // Orologio dopo 3. h6: 5 secondi su 180 → zeitnot.
        assert_eq!(h6.clock, Some(5.0));
        assert_eq!(h6.time_trouble, Some(true));
        // L'utente non è nella partita: niente classificazione.
        assert!(classify(&g, &l, "altro").is_none());
    }

    #[test]
    fn unpunished_opponent_error() {
        // Dopo il libro (1. h4 a5) il Nero sbaglia con 2... a4 (da pari a +4) e il Bianco con
        // 3. h6 restituisce quasi tutto: errore non punito.
        let g = game(&["h4", "a5", "h5", "a4", "h6"], "1/2-1/2", "Luigik28");
        let l = vec![
            lines(20, "e2e4", "e4"),
            lines(0, "e7e5", "e5"),
            lines(10, "d2d4", "d4"),
            lines(10, "e7e5", "e5"),
            lines(400, "d2d4", "d4"),
            lines(20, "a4a3", "a3"),
        ];
        let c = classify(&g, &l, "Luigik28").unwrap();
        let reply = c.moves.iter().find(|m| m.ply == 5).unwrap();
        assert!(reply.to_punish);
        assert_eq!(reply.punished, Some(false));
        assert_eq!(reply.situation, "winning");
        assert_eq!(c.game.result, "draw");
    }
}
