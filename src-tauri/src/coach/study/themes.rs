//! Temi tattici di una linea del motore (logica pura, testabile).
//!
//! `line_themes` dice che cosa ottiene chi gioca la linea a partire da una posizione: matto,
//! pezzo in presa, forchetta, inchiodatura, attacco di scoperta, promozione o, in mancanza di un
//! tema riconosciuto, un guadagno di materiale generico. Le chiavi sono quelle dei temi dei puzzle
//! di Lichess (tranne `materialGain`), così gli esercizi potranno cercare puzzle dello stesso tema.
//!
//! Usato in due direzioni dalla classificazione: sulla linea migliore del giocatore (tema
//! *mancato*) e sulla risposta migliore dell'avversario dopo un errore (tema *subito*).

use std::collections::BTreeSet;

use shakmaty::{attacks, Bitboard, Chess, Color, Move, Position, Rank, Role};

use crate::coach::facts::{
    double_attack_targets, hanging_pieces, material, pins, settled_material, value,
};

/// Guadagno minimo di materiale (in punti) perché un tema tattico conti.
const MIN_GAIN: i32 = 2;
/// Semimosse della linea considerate per il bilancio di materiale.
const LINE_PLIES: usize = 8;

fn diff(pos: &Chess, side: Color) -> i32 {
    material(pos.board(), side) - material(pos.board(), !side)
}

/// Il re di `mated` è sull'ultima traversa e lo scacco arriva lungo la traversa (torre o donna).
fn back_rank_mate(pos: &Chess, mated: Color) -> bool {
    let board = pos.board();
    let Some(king) = board.king_of(mated) else {
        return false;
    };
    let back = if mated == Color::White {
        Rank::First
    } else {
        Rank::Eighth
    };
    if king.rank() != back {
        return false;
    }
    let checkers = pos.checkers();
    !checkers.is_empty()
        && checkers
            .into_iter()
            .all(|c| c.rank() == back && matches!(board.role_at(c), Some(Role::Rook | Role::Queen)))
}

/// Dopo la mossa `m` di `side` (da `before` ad `after`), un pezzo a lungo raggio diverso da quello
/// mosso attacca un bersaglio importante che prima era coperto dal pezzo mosso.
fn discovered_attack(before: &Chess, after: &Chess, m: Move, side: Color) -> bool {
    let Some(from) = m.from() else {
        return false;
    };
    let board = after.board();
    let enemies = board.by_color(!side);
    for slider in board.by_color(side) & board.sliders() {
        if slider == m.to() {
            continue;
        }
        let new = board.attacks_from(slider) & enemies & !before.board().attacks_from(slider);
        for target in new {
            let Some(role) = board.role_at(target) else {
                continue;
            };
            let important = role == Role::King || value(role) >= 5;
            if important && attacks::between(slider, target).contains(from) {
                return true;
            }
        }
    }
    false
}

/// Temi della linea `line` giocata a partire da `pos` (muove `pos.turn()`).
/// `mate_in` è il matto annunciato dal motore per chi muove, se c'è.
pub fn line_themes(pos: &Chess, line: &[Move], mate_in: Option<u32>) -> BTreeSet<&'static str> {
    let side = pos.turn();
    let mut themes = BTreeSet::new();
    if line.is_empty() {
        return themes;
    }
    let start = diff(pos, side);
    let (settled, _) = settled_material(pos, line, LINE_PLIES, side);
    let gain = settled - start;

    // Matto: dal punteggio del motore; sull'ultima traversa se la linea arriva al matto.
    if let Some(n) = mate_in.filter(|n| *n >= 1) {
        themes.insert("mate");
        if let Some(key) =
            ["mateIn1", "mateIn2", "mateIn3", "mateIn4", "mateIn5"].get(n as usize - 1)
        {
            themes.insert(key);
        }
        let mut p = pos.clone();
        for m in line {
            if !p.is_legal(*m) {
                break;
            }
            p.play_unchecked(*m);
        }
        if p.is_checkmate() && p.turn() != side && back_rank_mate(&p, !side) {
            themes.insert("backRankMate");
        }
    }

    // Le prime due mosse di chi gioca la linea (semimosse 0 e 2).
    let mut p = pos.clone();
    for (k, m) in line.iter().take(3).enumerate() {
        if !p.is_legal(*m) {
            break;
        }
        let before = p.clone();
        p.play_unchecked(*m);
        if k % 2 == 1 {
            continue;
        }
        if m.is_promotion() {
            themes.insert("promotion");
        }
        if gain < MIN_GAIN && mate_in.is_none() {
            continue;
        }
        // Pezzo in presa: la prima mossa cattura un pezzo indifeso o attaccato da uno di valore minore.
        if k == 0 && m.is_capture() {
            let hanging = hanging_pieces(before.board(), !side);
            if hanging.iter().any(|h| h.square == m.to()) {
                themes.insert("hangingPiece");
            }
        }
        // Forchetta: il pezzo mosso attacca due bersagli importanti.
        if double_attack_targets(p.board(), m.to()).len() >= 2 {
            themes.insert("fork");
        }
        // Inchiodatura nuova su un pezzo avversario.
        let pinned_before: Vec<_> = pins(before.board(), !side)
            .iter()
            .map(|x| x.pinned)
            .collect();
        if pins(p.board(), !side)
            .iter()
            .any(|x| !pinned_before.contains(&x.pinned))
        {
            themes.insert("pin");
        }
        if discovered_attack(&before, &p, *m, side) {
            themes.insert("discoveredAttack");
        }
    }

    let tactical = ["hangingPiece", "fork", "pin", "discoveredAttack", "mate"];
    if gain >= MIN_GAIN && !tactical.iter().any(|t| themes.contains(t)) {
        themes.insert("materialGain");
    }
    themes
}

/// Tipo di finale secondo i pezzi rimasti (come i temi di Lichess), se è un finale "puro".
pub fn endgame_type(pos: &Chess) -> Option<&'static str> {
    let b = pos.board();
    let has = |bb: Bitboard| bb.any();
    let (q, r, bi, n) = (b.queens(), b.rooks(), b.bishops(), b.knights());
    match (has(q), has(r), has(bi), has(n)) {
        (false, false, false, false) => Some("pawnEndgame"),
        (true, false, false, false) => Some("queenEndgame"),
        (false, true, false, false) => Some("rookEndgame"),
        (false, false, true, false) => Some("bishopEndgame"),
        (false, false, false, true) => Some("knightEndgame"),
        (true, true, false, false) => Some("queenRookEndgame"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::{fen::Fen, san::San, CastlingMode};

    fn pos(fen: &str) -> Chess {
        fen.parse::<Fen>()
            .unwrap()
            .into_setup()
            .position(CastlingMode::Standard)
            .unwrap()
    }

    fn line(p: &Chess, sans: &[&str]) -> Vec<Move> {
        let mut p = p.clone();
        sans.iter()
            .map(|s| {
                let m = s.parse::<San>().unwrap().to_move(&p).unwrap();
                p.play_unchecked(m);
                m
            })
            .collect()
    }

    fn themes(fen: &str, sans: &[&str], mate: Option<u32>) -> Vec<&'static str> {
        let p = pos(fen);
        line_themes(&p, &line(&p, sans), mate).into_iter().collect()
    }

    #[test]
    fn knight_fork() {
        // Il cavallo in c7 attacca re e torre: poi prende la torre.
        let t = themes(
            "r3k3/8/8/1N6/8/8/8/4K3 w - - 0 1",
            &["Nc7+", "Kd7", "Nxa8"],
            None,
        );
        assert!(t.contains(&"fork"), "{t:?}");
    }

    #[test]
    fn hanging_piece_capture() {
        // La donna nera in d5 non è difesa: Bxd5.
        let t = themes("4k3/8/8/3q4/8/1B6/8/4K3 w - - 0 1", &["Bxd5"], None);
        assert_eq!(t, vec!["hangingPiece"]);
    }

    #[test]
    fn absolute_pin_wins_material() {
        // Bb5 inchioda il cavallo c6 al re e8; dopo ...a6 l'alfiere lo cattura con scacco.
        let t = themes(
            "4k3/p7/2n5/8/8/8/8/4KB2 w - - 0 1",
            &["Bb5", "a6", "Bxc6+"],
            None,
        );
        assert!(t.contains(&"pin"), "{t:?}");
    }

    #[test]
    fn discovered_attack_on_queen() {
        // Bd4+ dà scacco e scopre la torre e1 sulla donna e7, che cade.
        let t = themes(
            "8/4q1k1/8/8/8/4B3/8/4RK2 w - - 0 1",
            &["Bd4+", "Kg8", "Rxe7"],
            None,
        );
        assert!(t.contains(&"discoveredAttack"), "{t:?}");
    }

    #[test]
    fn back_rank_mate_and_mate_in_n() {
        let t = themes("6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1", &["Ra8#"], Some(1));
        assert!(
            t.contains(&"mate") && t.contains(&"mateIn1") && t.contains(&"backRankMate"),
            "{t:?}"
        );
    }

    #[test]
    fn promotion_and_plain_material() {
        let t = themes("8/P6k/8/8/8/8/8/K7 w - - 0 1", &["a8=Q"], None);
        assert!(t.contains(&"promotion"), "{t:?}");
        // Linea senza guadagno: nessun tema.
        let t = themes("4k3/8/8/8/8/8/8/R3K3 w - - 0 1", &["Ra7", "Kd8"], None);
        assert!(t.is_empty(), "{t:?}");
    }

    #[test]
    fn endgame_types() {
        assert_eq!(
            endgame_type(&pos("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1")),
            Some("pawnEndgame")
        );
        assert_eq!(
            endgame_type(&pos("4k3/r7/8/8/8/8/4P3/R3K3 w - - 0 1")),
            Some("rookEndgame")
        );
        assert_eq!(
            endgame_type(&pos("4k3/r7/8/8/8/8/4P3/2B1K3 w - - 0 1")),
            None
        );
    }
}
