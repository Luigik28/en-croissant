//! Momenti da approfondire nella seconda passata di Stockfish (logica pura, testabile).
//!
//! Le posizioni di una partita sono numerate da 0 (posizione iniziale); la mossa k porta dalla
//! posizione k alla k+1 e la gioca chi ha il tratto nella posizione k.

use std::collections::BTreeSet;

use serde_json::Value;
use shakmaty::Color;

/// Valutazione di una posizione dal punto di vista del Bianco, in centipedoni limitati a ±1000
/// (il matto vale ±1000), come nel resto dell'app.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eval {
    pub best: i32,
    /// Seconda scelta del motore, se c'era più di una mossa legale.
    pub second: Option<i32>,
}

const CP_CEILING: i32 = 1000;

/// Soglie in punti di probabilità di vittoria (0-100), le stesse del report e del Coach.
pub const USER_ERROR: f64 = 5.0;
pub const OPPONENT_ERROR: f64 = 10.0;
pub const OPPORTUNITY_GAP: f64 = 10.0;

/// Probabilità di vittoria (0-100) per `color`, con la formula del report.
pub fn win_chance(cp_white: i32, color: Color) -> f64 {
    let cp = if color == Color::White {
        cp_white
    } else {
        -cp_white
    };
    let cp = cp.clamp(-CP_CEILING, CP_CEILING) as f64;
    50.0 + 50.0 * (2.0 / (1.0 + (-0.003_682_08 * cp).exp()) - 1.0)
}

/// Punteggio di una linea `BestMoves` in JSON (`score.value`: `{type: "cp"|"mate", value}`),
/// già dal punto di vista del Bianco.
fn line_cp(line: &Value) -> Option<i32> {
    let value = &line["score"]["value"];
    let n = value["value"].as_i64()? as i32;
    match value["type"].as_str()? {
        "cp" => Some(n.clamp(-CP_CEILING, CP_CEILING)),
        "mate" => Some(if n > 0 { CP_CEILING } else { -CP_CEILING }),
        _ => None,
    }
}

/// Valutazione dalle linee del motore (`BestMoves[]` in JSON).
pub fn eval_of(lines: &Value) -> Option<Eval> {
    let lines = lines.as_array()?;
    Some(Eval {
        best: line_cp(lines.first()?)?,
        second: lines.get(1).and_then(line_cp),
    })
}

fn decided(a: i32, b: i32) -> bool {
    a.abs() >= CP_CEILING && b.abs() >= CP_CEILING && a.signum() == b.signum()
}

/// Posizioni da analizzare a fondo:
/// - prima e dopo le mosse del giocatore che perdono almeno `USER_ERROR` punti;
/// - dopo gli errori dell'avversario di almeno `OPPONENT_ERROR` punti, e dopo la risposta del
///   giocatore (per capire se l'errore è stato punito);
/// - prima e dopo le mosse del giocatore quando una mossa era nettamente migliore delle altre
///   (occasioni: la prima scelta supera la seconda di almeno `OPPORTUNITY_GAP` punti).
///
/// `turns[k]` è chi ha il tratto nella posizione k; si giudicano solo le mosse da `start` in poi
/// (prima ci sono le mosse da libro). Senza giocatore noto si giudicano entrambi i colori.
/// Le posizioni già decise (matto o ±10 da entrambe le parti) non servono.
pub fn deep_targets(
    evals: &[Option<Eval>],
    turns: &[Color],
    start: usize,
    user: Option<Color>,
) -> BTreeSet<usize> {
    let mut targets = BTreeSet::new();
    let n = evals.len().min(turns.len());
    for k in start..n.saturating_sub(1) {
        let (Some(before), Some(after)) = (evals[k], evals[k + 1]) else {
            continue;
        };
        if decided(before.best, after.best) {
            continue;
        }
        let mover = turns[k];
        let is_user = user.is_none_or(|u| u == mover);
        let loss = win_chance(before.best, mover) - win_chance(after.best, mover);
        if is_user {
            if loss >= USER_ERROR {
                targets.extend([k, k + 1]);
            }
            if let Some(second) = before.second {
                let gap = win_chance(before.best, mover) - win_chance(second, mover);
                if gap >= OPPORTUNITY_GAP {
                    targets.extend([k, k + 1]);
                }
            }
        } else if loss >= OPPONENT_ERROR {
            targets.insert(k + 1);
            if k + 2 < n {
                targets.insert(k + 2);
            }
        }
    }
    targets
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn e(best: i32) -> Option<Eval> {
        Some(Eval { best, second: None })
    }

    fn turns(n: usize) -> Vec<Color> {
        (0..n)
            .map(|i| {
                if i % 2 == 0 {
                    Color::White
                } else {
                    Color::Black
                }
            })
            .collect()
    }

    #[test]
    fn scores_from_engine_lines() {
        let lines = json!([
            {"score": {"value": {"type": "cp", "value": 35}}},
            {"score": {"value": {"type": "mate", "value": -3}}},
        ]);
        assert_eq!(
            eval_of(&lines),
            Some(Eval {
                best: 35,
                second: Some(-1000)
            })
        );
        assert_eq!(eval_of(&json!([])), None);
        assert!((win_chance(0, Color::White) - 50.0).abs() < 1e-9);
        assert!(win_chance(300, Color::White) > 70.0);
        assert!(win_chance(300, Color::Black) < 30.0);
    }

    #[test]
    fn user_error_and_unpunished_opponent_error() {
        // Posizioni 0-5: il Bianco (giocatore) sbaglia alla mossa 2 (posizione 2 → 3).
        let evals = vec![e(20), e(25), e(30), e(-250), e(-240), e(-245)];
        let t = deep_targets(&evals, &turns(6), 0, Some(Color::White));
        assert_eq!(t.into_iter().collect::<Vec<_>>(), vec![2, 3]);

        // Il Nero (avversario) sbaglia alla mossa 1 (posizione 1 → 2): si approfondiscono la
        // posizione dopo l'errore e quella dopo la risposta del Bianco.
        let evals = vec![e(20), e(25), e(400), e(390), e(395)];
        let t = deep_targets(&evals, &turns(5), 0, Some(Color::White));
        assert_eq!(t.into_iter().collect::<Vec<_>>(), vec![2, 3]);
    }

    #[test]
    fn opportunities_book_and_decided_positions() {
        // Occasione: alla posizione 2 la prima scelta del Bianco vale molto più della seconda.
        let mut evals = vec![e(20), e(25), e(300), e(290)];
        evals[2] = Some(Eval {
            best: 300,
            second: Some(0),
        });
        let t = deep_targets(&evals, &turns(4), 0, Some(Color::White));
        assert!(t.contains(&2) && t.contains(&3));

        // Le mosse prima di `start` (libro) non si giudicano.
        let evals = vec![e(20), e(-300), e(-290)];
        assert!(deep_targets(&evals, &turns(3), 1, Some(Color::White)).is_empty());

        // Partita già decisa: niente approfondimenti.
        let evals = vec![e(1000), e(1000), e(1000)];
        assert!(deep_targets(&evals, &turns(3), 0, Some(Color::Black)).is_empty());
    }
}
