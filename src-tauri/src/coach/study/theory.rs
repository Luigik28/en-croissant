//! Albero della teoria dall'elenco delle aperture dell'app (`src-tauri/data/*.tsv`, circa 3.600
//! linee con nome ed ECO): per ogni posizione, le mosse di teoria con quante linee dell'elenco le
//! seguono. Serve alla Lezione (che cosa dice la teoria dove il giocatore ne esce) e all'Esercizio
//! (repertorio da memorizzare con la modalità pratica). Nessuna mossa "a memoria": solo l'elenco.

use std::collections::HashMap;

use lazy_static::lazy_static;
use shakmaty::{fen::Fen, san::San, Chess, Color, EnPassantMode, Position};

/// Una mossa di teoria in una posizione.
#[derive(Debug, Clone, PartialEq)]
pub struct TheoryMove {
    pub san: String,
    /// Linee dell'elenco che passano per questa mossa (la più "ramificata" è la principale).
    pub lines: u32,
    /// Apertura con il nome più vicino che segue questa mossa.
    pub eco: String,
    pub name: String,
    /// Lunghezza in semimosse di quella linea (per scegliere il nome più vicino).
    name_plies: usize,
}

/// Chiave di una posizione: pezzi, tratto, arrocchi ed en passant (senza contatori), così le
/// trasposizioni coincidono.
pub fn key_of(pos: &Chess) -> String {
    let fen = Fen::from_position(pos, EnPassantMode::Legal).to_string();
    fen.split(' ').take(4).collect::<Vec<_>>().join(" ")
}

pub fn parse_fen(fen: &str) -> Option<Chess> {
    fen.parse::<Fen>()
        .ok()?
        .into_setup()
        .position(shakmaty::CastlingMode::Standard)
        .ok()
}

fn build() -> HashMap<String, Vec<TheoryMove>> {
    let mut tree: HashMap<String, Vec<TheoryMove>> = HashMap::new();
    for (eco, name, pgn) in crate::opening::book_lines() {
        let sans: Vec<San> = pgn
            .split_whitespace()
            .filter_map(|t| t.parse::<San>().ok())
            .collect();
        let plies = sans.len();
        let mut pos = Chess::default();
        for san in sans {
            let Ok(m) = san.to_move(&pos) else {
                break;
            };
            let text = San::from_move(&pos, m).to_string();
            let branches = tree.entry(key_of(&pos)).or_default();
            match branches.iter_mut().find(|b| b.san == text) {
                Some(b) => {
                    b.lines += 1;
                    if plies < b.name_plies {
                        b.eco = eco.clone();
                        b.name = name.clone();
                        b.name_plies = plies;
                    }
                }
                None => branches.push(TheoryMove {
                    san: text,
                    lines: 1,
                    eco: eco.clone(),
                    name: name.clone(),
                    name_plies: plies,
                }),
            }
            pos.play_unchecked(m);
        }
    }
    for branches in tree.values_mut() {
        branches.sort_by(|a, b| b.lines.cmp(&a.lines).then_with(|| a.san.cmp(&b.san)));
    }
    tree
}

lazy_static! {
    static ref TREE: HashMap<String, Vec<TheoryMove>> = build();
}

/// Mosse di teoria nella posizione, dalla più seguita.
pub fn moves_at(pos: &Chess) -> Vec<TheoryMove> {
    TREE.get(&key_of(pos)).cloned().unwrap_or_default()
}

fn play(pos: &Chess, san: &str) -> Option<Chess> {
    let m = san.parse::<San>().ok()?.to_move(pos).ok()?;
    let mut next = pos.clone();
    next.play_unchecked(m);
    Some(next)
}

/// Posizione dopo una sequenza di mosse SAN dalla posizione iniziale.
pub fn replay(sans: &[String]) -> Option<Chess> {
    sans.iter()
        .try_fold(Chess::default(), |pos, san| play(&pos, san))
}

/// SAN senza simboli di scacco e matto, per confrontare le mosse.
fn plain(san: &str) -> &str {
    san.trim_end_matches(['+', '#'])
}

/// Semimosse iniziali della linea (SAN dalla posizione iniziale) che seguono la teoria
/// dell'elenco, e posizione in cui la teoria finisce. Una mossa è di teoria se una linea
/// dell'elenco la gioca in quella posizione (trasposizioni comprese).
pub fn theory_exit(line: &[String]) -> (usize, Chess) {
    let mut pos = Chess::default();
    for (i, san) in line.iter().enumerate() {
        let in_theory = moves_at(&pos).iter().any(|m| plain(&m.san) == plain(san));
        let next = if in_theory { play(&pos, san) } else { None };
        match next {
            Some(next) => pos = next,
            None => return (i, pos),
        }
    }
    (line.len(), pos)
}

/// Linea principale della teoria da `pos`: ogni volta la mossa più seguita.
pub fn main_line(pos: &Chess, max_plies: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut pos = pos.clone();
    while out.len() < max_plies {
        let Some(m) = moves_at(&pos).into_iter().next() else {
            break;
        };
        let Some(next) = play(&pos, &m.san) else {
            break;
        };
        out.push(m.san);
        pos = next;
    }
    out
}

struct Node {
    san: String,
    children: Vec<Node>,
}

/// Albero del repertorio da `pos`: per il giocatore `me` la mossa principale, per l'avversario
/// fino a `branches` risposte di teoria.
fn grow(pos: &Chess, me: Color, plies: usize, branches: usize) -> Vec<Node> {
    if plies == 0 {
        return vec![];
    }
    let take = if pos.turn() == me { 1 } else { branches };
    moves_at(pos)
        .into_iter()
        .take(take)
        .filter_map(|m| {
            let next = play(pos, &m.san)?;
            Some(Node {
                children: grow(&next, me, plies - 1, branches),
                san: m.san,
            })
        })
        .collect()
}

fn push_move(out: &mut String, ply: usize, san: &str, number: bool) {
    if !out.is_empty() && !out.ends_with('(') {
        out.push(' ');
    }
    let n = ply / 2 + 1;
    if ply % 2 == 0 {
        out.push_str(&format!("{n}. "));
    } else if number {
        out.push_str(&format!("{n}... "));
    }
    out.push_str(san);
}

fn write_nodes(out: &mut String, nodes: &[Node], ply: usize, number: bool) {
    let Some(main) = nodes.first() else {
        return;
    };
    push_move(out, ply, &main.san, number);
    for alt in &nodes[1..] {
        out.push_str(" (");
        push_move(out, ply, &alt.san, true);
        write_nodes(out, &alt.children, ply + 1, false);
        out.push(')');
    }
    write_nodes(out, &main.children, ply + 1, nodes.len() > 1);
}

/// Movetext PGN (con varianti) del repertorio di teoria per `me`: le mosse `prefix` fino al punto
/// di uscita, poi l'albero della teoria per `plies` semimosse. None se dal punto di uscita la
/// teoria dell'elenco non continua.
pub fn repertoire_movetext(
    prefix: &[String],
    me: Color,
    plies: usize,
    branches: usize,
) -> Option<String> {
    let exit = replay(prefix)?;
    let tree = grow(&exit, me, plies, branches);
    if tree.is_empty() {
        return None;
    }
    let mut out = String::new();
    for (ply, san) in prefix.iter().enumerate() {
        push_move(&mut out, ply, san, false);
    }
    write_nodes(&mut out, &tree, prefix.len(), false);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn theory_moves_from_the_openings_list() {
        let start = moves_at(&Chess::default());
        let sans: Vec<&str> = start.iter().map(|m| m.san.as_str()).collect();
        assert!(sans.contains(&"e4") && sans.contains(&"d4"));
        // e4 è la mossa con più linee dell'elenco.
        assert_eq!(start[0].san, "e4");

        // Dopo 1. e4 e6 la teoria continua con 2. d4 (Difesa francese).
        let french = replay(&line("e4 e6")).unwrap();
        let moves = moves_at(&french);
        assert_eq!(moves[0].san, "d4");
        assert!(moves[0].name.starts_with("French Defense"));

        // Trasposizione: 1. d4 Nf6 2. c4 e6 3. Nc3 Bb4 e 1. c4 e6 2. d4 Nf6 3. Nc3 Bb4 coincidono.
        let a = replay(&line("d4 Nf6 c4 e6 Nc3 Bb4")).unwrap();
        let b = replay(&line("c4 e6 d4 Nf6 Nc3 Bb4")).unwrap();
        assert_eq!(key_of(&a), key_of(&b));
        assert!(!moves_at(&a).is_empty());

        // Uscita dalla teoria: 1. e4 b6 2. d4 è teoria (Difesa Owen), 2... a5 no.
        let (n, pos) = theory_exit(&line("e4 b6 d4 a5 Nf3"));
        assert_eq!(n, 3);
        assert_eq!(key_of(&pos), key_of(&replay(&line("e4 b6 d4")).unwrap()));
        // Gli scacchi (+) non contano nel confronto; una linea tutta di teoria finisce in fondo.
        assert_eq!(theory_exit(&line("e4 e5 Nf3 Nc6 Bb5")).0, 5);
        assert_eq!(theory_exit(&[]).0, 0);

        // Posizione fuori dall'elenco: nessuna mossa.
        assert!(moves_at(&replay(&line("a4 h5 Ra3 Rh6")).unwrap()).is_empty());
    }

    #[test]
    fn main_line_and_repertoire() {
        let ml = main_line(&replay(&line("e4 e5 Nf3 Nc6 Bc4")).unwrap(), 4);
        assert!(!ml.is_empty() && ml.len() <= 4);

        // Repertorio del Nero dopo 1. e4 c5: una mossa del Nero per volta, varianti del Bianco.
        let text = repertoire_movetext(&line("e4 c5"), Color::Black, 4, 2).unwrap();
        assert!(text.starts_with("1. e4 c5 2. "), "{text}");
        assert!(text.contains('('), "{text}");
        // Il PGN si rilegge: ogni mossa della linea principale è legale.
        let main: Vec<String> = text
            .split(|c| c == '(' || c == ')')
            .next()
            .unwrap()
            .split_whitespace()
            .filter(|t| !t.ends_with('.'))
            .map(str::to_string)
            .collect();
        assert!(replay(&main).is_some(), "{text}");

        // Numerazione dopo una variante del Bianco: la mossa del Nero riprende con "N...".
        assert!(text.contains(") 2... ") || !text.contains(")"), "{text}");

        // Fuori dall'elenco: niente repertorio.
        assert_eq!(
            repertoire_movetext(&line("a4 h5 Ra3 Rh6"), Color::White, 6, 2),
            None
        );
    }
}
