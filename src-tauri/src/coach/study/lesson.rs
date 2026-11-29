//! Lezione (piano di studi, fase 2): dati deterministici dal dataset di `study.db`.
//!
//! - **Strutture, squilibri e finali**: le partite si raggruppano per struttura di pedoni del
//!   mediogioco, squilibri di materiale e tipi di finale (riconosciuti dal codice sulle posizioni
//!   delle mosse del giocatore); per ogni gruppo risultati, errori e costo, confrontati con la media.
//! - **Aperture**: per colore e famiglia, risultati, punto di uscita dalla teoria, mossa giocata
//!   contro le mosse di teoria dell'elenco dell'app, costo delle prime mosse dopo la teoria.
//!
//! Testi della base di conoscenza e note personali si aggiungono qui; le spiegazioni dell'AI
//! (teach.rs) partono da questi fatti.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use shakmaty::{fen::Fen, Color, Position};
use specta::Type;

use super::knowledge::{self, group_title};
use super::report::StudyExample;
use super::structure::{imbalances, pawn_structure, structure_key};
use super::theory;

/// Partite con l'etichetta perché un gruppo compaia nella Lezione.
const MIN_GAMES: u32 = 3;
/// Partite perché un gruppo o un'apertura possa essere un punto debole.
const MIN_WEAK_GAMES: u32 = 5;
/// Punto debole se il punteggio è almeno 10 punti percentuali sotto la media.
const LOW_SCORE: f64 = 10.0;
/// Come nel rapporto: errori più frequenti di 1,15 volte rispetto alle altre posizioni.
const WORSE_THAN_BASELINE: f64 = 1.15;
const MIN_MOVES: u32 = 8;
const MIN_ERRORS: u32 = 3;
/// Mosse del giocatore con l'etichetta perché valga per la partita (struttura e squilibri).
const MIN_TAG_MOVES: usize = 3;
/// Mosse in un finale perché la partita conti per quel finale.
const MIN_ENDGAME_MOVES: usize = 2;
/// Apertura costosa se le prime mosse dopo la teoria costano il 25% più della media.
const COSTLY: f64 = 1.25;
/// Uscita precoce: almeno una mossa intera prima della media.
const EARLY_PLIES: f64 = 2.0;
const EXAMPLES: usize = 3;
const EXITS: usize = 3;
const THEORY_MOVES: usize = 4;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct LessonGroup {
    /// "structure:iqp:own", "imbalance:bishopPair:opp", "endgame:rookEndgame".
    pub key: String,
    /// "structure", "imbalance" o "endgame".
    pub family: String,
    pub arg: String,
    pub title: String,
    pub games: u32,
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    /// Punti fatti in percentuale (0-100).
    pub score: f64,
    /// Mosse del giocatore in queste posizioni, errori (imprecisioni o peggio) e costo.
    pub moves: u32,
    pub errors: u32,
    pub cost: f64,
    /// Tasso di errore nelle altre posizioni (0-1).
    pub baseline: Option<f64>,
    pub weak: bool,
    pub examples: Vec<StudyExample>,
    pub knowledge: Option<String>,
    pub note: Option<String>,
    #[serde(default)]
    pub explanation: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExitMove {
    pub san: String,
    pub games: u32,
    pub score: f64,
    /// Probabilità di vittoria persa in media con questa mossa secondo Stockfish (solo per le
    /// mosse del giocatore).
    pub loss: Option<f64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct TheoryChoice {
    pub san: String,
    pub eco: String,
    pub name: String,
}

/// Un punto in cui la teoria finisce, raggiunto in più partite.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct OpeningExit {
    /// Ultima posizione da libro.
    pub fen: String,
    /// Mosse SAN fino a quella posizione.
    pub line: Vec<String>,
    pub games: u32,
    /// La prima mossa fuori dalla teoria era del giocatore (altrimenti dell'avversario).
    pub by_user: bool,
    /// Mosse giocate in quel punto, dalla più frequente.
    pub played: Vec<ExitMove>,
    /// Mosse di teoria in quel punto (elenco delle aperture dell'app).
    pub theory: Vec<TheoryChoice>,
    /// Partita più recente arrivata qui, per aprirla sulla scacchiera.
    pub example_db: String,
    pub example_game: i32,
    pub example_date: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct OpeningLesson {
    /// "repertoire:w:Italian Game".
    pub key: String,
    /// "w" o "b".
    pub color: String,
    pub family: String,
    pub eco: Option<String>,
    pub games: u32,
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    pub score: f64,
    /// Numero medio della mossa in cui si esce dalla teoria.
    pub avg_exit_move: f64,
    /// Partite in cui è il giocatore a uscire per primo dalla teoria.
    pub user_exits: u32,
    /// Errori e costo nelle prime 10 mosse del giocatore dopo la teoria.
    pub errors: u32,
    pub cost: f64,
    /// Motivi del "buco": "lowScore", "earlyExit", "costly".
    pub reasons: Vec<String>,
    pub weak: bool,
    /// Struttura di pedoni più frequente nel mediogioco (chiave e titolo).
    pub structure: Option<String>,
    pub structure_title: Option<String>,
    pub exits: Vec<OpeningExit>,
    pub note: Option<String>,
    #[serde(default)]
    pub explanation: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Type)]
#[serde(rename_all = "camelCase")]
pub struct StudyLesson {
    pub games: u32,
    /// Punteggio medio (0-100) di tutte le partite selezionate.
    pub score: f64,
    /// Media di uscita dalla teoria (mossa) e costo medio a partita dopo la teoria.
    pub avg_exit_move: f64,
    /// Elo medio del giocatore nelle partite (per la forza di Stockfish nello sparring).
    pub player_elo: Option<u32>,
    pub groups: Vec<LessonGroup>,
    pub openings: Vec<OpeningLesson>,
}

struct GameData {
    db: String,
    id: i32,
    color: Color,
    result: String,
    date: Option<String>,
    eco: Option<String>,
    opening: Option<String>,
    opening_line: Vec<String>,
    /// Semimosse che seguono la teoria dell'elenco, e posizione (chiave e FEN) dove finisce.
    theory_plies: u32,
    exit_key: Option<String>,
    exit_fen: Option<String>,
}

struct MoveData {
    game: usize,
    ply: u32,
    san: String,
    best_san: Option<String>,
    loss: f64,
    error: bool,
    phase: String,
    situation: String,
    clock: Option<f64>,
    tags: Vec<String>,
}

#[derive(Default, Clone, Copy)]
struct Results {
    wins: u32,
    draws: u32,
    losses: u32,
}

impl Results {
    fn add(&mut self, result: &str) {
        match result {
            "win" => self.wins += 1,
            "draw" => self.draws += 1,
            "loss" => self.losses += 1,
            _ => {}
        }
    }
    fn games(&self) -> u32 {
        self.wins + self.draws + self.losses
    }
    fn score(&self) -> f64 {
        let n = self.games();
        if n == 0 {
            0.0
        } else {
            100.0 * (self.wins as f64 + 0.5 * self.draws as f64) / n as f64
        }
    }
}

fn family_of(opening: &str) -> &str {
    opening.split(':').next().unwrap_or(opening).trim()
}

fn load_games(conn: &Connection) -> rusqlite::Result<Vec<GameData>> {
    let mut stmt = conn.prepare(
        "SELECT g.db_file, g.game_id, g.color, g.result, g.date, g.eco, g.opening, g.opening_line
         FROM games g JOIN sel ON sel.db_file = g.db_file AND sel.game_id = g.game_id
         ORDER BY g.date DESC, g.game_id DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        let color: String = r.get(2)?;
        let line: Vec<String> = r
            .get::<_, Option<String>>(7)?
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let (theory_plies, exit) = theory::theory_exit(&line);
        let known = !line.is_empty();
        Ok(GameData {
            db: r.get(0)?,
            id: r.get(1)?,
            color: if color == "w" {
                Color::White
            } else {
                Color::Black
            },
            result: r.get(3)?,
            date: r.get(4)?,
            eco: r.get(5)?,
            opening: r.get(6)?,
            theory_plies: theory_plies as u32,
            exit_key: known.then(|| theory::key_of(&exit)),
            exit_fen: known
                .then(|| Fen::from_position(&exit, shakmaty::EnPassantMode::Legal).to_string()),
            opening_line: line,
        })
    })?;
    rows.collect()
}

/// Etichette di una posizione per il giocatore `me`: struttura (nel mediogioco), squilibri e
/// tipo di finale.
fn tags_of(fen: &str, me: Color, phase: &str, endgame: Option<&str>) -> Vec<String> {
    let mut tags = Vec::new();
    if phase == "opening" {
        return tags;
    }
    if let Some(pos) = theory::parse_fen(fen) {
        let board = pos.board();
        if phase == "middlegame" {
            if let Some(s) = pawn_structure(board) {
                tags.push(format!("structure:{}", structure_key(s, me)));
            }
        }
        for i in imbalances(board, me) {
            tags.push(format!("imbalance:{i}"));
        }
    }
    if let Some(e) = endgame {
        tags.push(format!("endgame:{e}"));
    }
    tags
}

fn load_moves(conn: &Connection, games: &[GameData]) -> rusqlite::Result<Vec<MoveData>> {
    let index: HashMap<(String, i32), usize> = games
        .iter()
        .enumerate()
        .map(|(i, g)| ((g.db.clone(), g.id), i))
        .collect();
    let mut stmt = conn.prepare(
        "SELECT m.db_file, m.game_id, m.ply, m.fen, m.san, m.best_san, m.loss, m.category, m.phase,
                m.endgame, m.situation, m.clock
         FROM moves m JOIN sel ON sel.db_file = m.db_file AND sel.game_id = m.game_id
         ORDER BY m.db_file, m.game_id, m.ply",
    )?;
    let mut out = Vec::new();
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let key: (String, i32) = (r.get(0)?, r.get(1)?);
        let Some(&game) = index.get(&key) else {
            continue;
        };
        let fen: String = r.get(3)?;
        let category: String = r.get(7)?;
        let phase: String = r.get(8)?;
        let endgame: Option<String> = r.get(9)?;
        let tags = tags_of(&fen, games[game].color, &phase, endgame.as_deref());
        out.push(MoveData {
            game,
            ply: r.get(2)?,
            san: r.get(4)?,
            best_san: r.get(5)?,
            loss: r.get(6)?,
            error: matches!(category.as_str(), "inaccuracy" | "mistake" | "blunder"),
            phase,
            situation: r.get(10)?,
            clock: r.get(11)?,
            tags,
        });
    }
    Ok(out)
}

/// Etichette che valgono per l'intera partita: la struttura più frequente, gli squilibri
/// presenti in almeno 3 mosse, i finali con almeno 2 mosse.
fn game_tags(moves: &[&MoveData]) -> Vec<String> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for m in moves {
        for t in &m.tags {
            *counts.entry(t.as_str()).or_default() += 1;
        }
    }
    let mut out = Vec::new();
    let structure = counts
        .iter()
        .filter(|(t, n)| t.starts_with("structure:") && **n >= MIN_TAG_MOVES)
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)));
    if let Some((t, _)) = structure {
        out.push(t.to_string());
    }
    for (t, n) in &counts {
        if (t.starts_with("imbalance:") && *n >= MIN_TAG_MOVES)
            || (t.starts_with("endgame:") && *n >= MIN_ENDGAME_MOVES)
        {
            out.push(t.to_string());
        }
    }
    out.sort();
    out
}

fn example(m: &MoveData, g: &GameData) -> StudyExample {
    StudyExample {
        db: g.db.clone(),
        game_id: g.id,
        ply: m.ply,
        san: m.san.clone(),
        best_san: m.best_san.clone(),
        loss: m.loss,
        date: g.date.clone(),
        opening: g.opening.clone(),
        phase: m.phase.clone(),
        situation: m.situation.clone(),
        clock: m.clock,
    }
}

/// Famiglie dei gruppi e fasi in cui si confrontano.
const FAMILIES: [&str; 3] = ["structure", "imbalance", "endgame"];

fn in_scope(family: &str, phase: &str) -> bool {
    match family {
        "structure" => phase == "middlegame",
        "endgame" => phase == "endgame",
        _ => phase != "opening",
    }
}

/// Gli errori più costosi con l'etichetta (nelle partite che la hanno), uno per partita, prima
/// quelli delle partite perse.
fn group_examples(
    tag: &str,
    moves: &[MoveData],
    games: &[GameData],
    tags_by_game: &[Vec<String>],
) -> Vec<StudyExample> {
    let mut best: HashMap<usize, &MoveData> = HashMap::new();
    for m in moves.iter().filter(|m| {
        m.error && m.tags.iter().any(|t| t == tag) && tags_by_game[m.game].iter().any(|t| t == tag)
    }) {
        let e = best.entry(m.game).or_insert(m);
        if m.loss > e.loss {
            *e = m;
        }
    }
    let mut list: Vec<&MoveData> = best.into_values().collect();
    list.sort_by(|a, b| {
        let lost = |m: &MoveData| games[m.game].result == "loss";
        lost(b)
            .cmp(&lost(a))
            .then(b.loss.total_cmp(&a.loss))
            .then(a.game.cmp(&b.game))
    });
    list.into_iter()
        .take(EXAMPLES)
        .map(|m| example(m, &games[m.game]))
        .collect()
}

fn groups(
    games: &[GameData],
    moves: &[MoveData],
    overall: f64,
    notes: Option<&Path>,
) -> Vec<LessonGroup> {
    // Etichette di ogni partita e risultati per etichetta.
    let mut by_game: Vec<Vec<&MoveData>> = vec![vec![]; games.len()];
    for m in moves {
        by_game[m.game].push(m);
    }
    let tags_by_game: Vec<Vec<String>> = by_game.iter().map(|ms| game_tags(ms)).collect();
    let mut results: HashMap<String, Results> = HashMap::new();
    for (i, g) in games.iter().enumerate() {
        for t in &tags_by_game[i] {
            results.entry(t.clone()).or_default().add(&g.result);
        }
    }
    // Mosse, errori e costo per etichetta, solo nelle partite che hanno l'etichetta; totali per
    // famiglia nelle posizioni della stessa fase, per il confronto ("altrove").
    let mut stats: HashMap<&str, (u32, u32, f64)> = HashMap::new();
    let mut scope: HashMap<&str, (u32, u32)> = HashMap::new();
    for m in moves {
        for family in FAMILIES {
            if in_scope(family, &m.phase) {
                let s = scope.entry(family).or_default();
                s.0 += 1;
                s.1 += m.error as u32;
            }
        }
        for t in m.tags.iter().filter(|t| tags_by_game[m.game].contains(t)) {
            let s = stats.entry(t.as_str()).or_default();
            s.0 += 1;
            if m.error {
                s.1 += 1;
                s.2 += m.loss;
            }
        }
    }

    let mut out: Vec<LessonGroup> = results
        .into_iter()
        .filter(|(_, r)| r.games() >= MIN_GAMES)
        .map(|(tag, r)| {
            let (family, arg) = tag.split_once(':').unwrap_or((tag.as_str(), ""));
            let (moves_n, errors, cost) = stats.get(tag.as_str()).copied().unwrap_or_default();
            let (scope_moves, scope_errors) = scope.get(family).copied().unwrap_or_default();
            let others = scope_moves.saturating_sub(moves_n);
            let baseline =
                (others > 0).then(|| scope_errors.saturating_sub(errors) as f64 / others as f64);
            let rate = if moves_n > 0 {
                errors as f64 / moves_n as f64
            } else {
                0.0
            };
            let score = r.score();
            // Punto debole: si fanno pochi punti, oppure si sbaglia di più che altrove senza
            // compensare con i risultati.
            let more_errors = moves_n >= MIN_MOVES
                && errors >= MIN_ERRORS
                && baseline.is_some_and(|b| b > 0.0 && rate >= b * WORSE_THAN_BASELINE);
            let weak = r.games() >= MIN_WEAK_GAMES
                && (score <= overall - LOW_SCORE
                    || (more_errors && score <= overall - LOW_SCORE / 2.0));
            let base = knowledge::base(arg);
            LessonGroup {
                title: group_title(family, arg),
                knowledge: knowledge::lookup(family, arg).map(|k| k.text.to_string()),
                note: notes.and_then(|d| knowledge::read_note(d, &[base])),
                examples: group_examples(&tag, moves, games, &tags_by_game),
                key: tag.clone(),
                family: family.to_string(),
                arg: arg.to_string(),
                games: r.games(),
                wins: r.wins,
                draws: r.draws,
                losses: r.losses,
                score,
                moves: moves_n,
                errors,
                cost,
                baseline,
                weak,
                explanation: None,
            }
        })
        .collect();
    // Prima i punti deboli, poi i punti persi rispetto alla media (partite × differenza).
    let deficit = |g: &LessonGroup| (overall - g.score) * g.games as f64;
    out.sort_by(|a, b| {
        b.weak
            .cmp(&a.weak)
            .then(deficit(b).total_cmp(&deficit(a)))
            .then(a.key.cmp(&b.key))
    });
    out
}

/// Numero della mossa (1, 2, ...) della prima mossa fuori dalla teoria.
fn exit_move(theory_plies: u32) -> f64 {
    (theory_plies / 2 + 1) as f64
}

fn openings(
    games: &[GameData],
    moves: &[MoveData],
    overall: f64,
    notes: Option<&Path>,
) -> (f64, Vec<OpeningLesson>) {
    let with_opening: Vec<usize> = (0..games.len())
        .filter(|&i| games[i].opening.is_some() && games[i].exit_key.is_some())
        .collect();
    if with_opening.is_empty() {
        return (0.0, vec![]);
    }
    let avg_plies = with_opening
        .iter()
        .map(|&i| games[i].theory_plies as f64)
        .sum::<f64>()
        / with_opening.len() as f64;
    // Costo delle prime 10 mosse dopo la teoria, per partita.
    let mut after_book: Vec<(u32, f64)> = vec![(0, 0.0); games.len()];
    for m in moves {
        let g = &games[m.game];
        if m.error && m.ply <= g.theory_plies + 20 {
            after_book[m.game].0 += 1;
            after_book[m.game].1 += m.loss;
        }
    }
    let avg_cost =
        with_opening.iter().map(|&i| after_book[i].1).sum::<f64>() / with_opening.len() as f64;

    // Giudizio di Stockfish sulle mosse del giocatore, per le mosse giocate all'uscita.
    let move_loss: HashMap<(usize, u32), f64> =
        moves.iter().map(|m| ((m.game, m.ply), m.loss)).collect();

    // Struttura più frequente di ogni partita (per l'apertura).
    let mut by_game: Vec<Vec<&MoveData>> = vec![vec![]; games.len()];
    for m in moves {
        by_game[m.game].push(m);
    }
    let structure_of: Vec<Option<String>> = by_game
        .iter()
        .map(|ms| {
            game_tags(ms)
                .into_iter()
                .find_map(|t| t.strip_prefix("structure:").map(str::to_string))
        })
        .collect();

    let mut families: HashMap<(char, String), Vec<usize>> = HashMap::new();
    for &i in &with_opening {
        let g = &games[i];
        let c = if g.color == Color::White { 'w' } else { 'b' };
        let fam = family_of(g.opening.as_deref().unwrap_or("")).to_string();
        families.entry((c, fam)).or_default().push(i);
    }

    let mut out = Vec::new();
    for ((c, family), idx) in families {
        let mut r = Results::default();
        for &i in &idx {
            r.add(&games[i].result);
        }
        if r.games() < MIN_GAMES {
            continue;
        }
        let n = idx.len() as f64;
        let plies = idx
            .iter()
            .map(|&i| games[i].theory_plies as f64)
            .sum::<f64>()
            / n;
        let user_exits = idx
            .iter()
            .filter(|&&i| {
                let g = &games[i];
                (g.theory_plies % 2 == 0) == (g.color == Color::White)
            })
            .count() as u32;
        let errors: u32 = idx.iter().map(|&i| after_book[i].0).sum();
        let cost: f64 = idx.iter().map(|&i| after_book[i].1).sum();
        let mut reasons = Vec::new();
        if r.score() <= overall - LOW_SCORE {
            reasons.push("lowScore".to_string());
        }
        if user_exits * 2 >= idx.len() as u32 && plies + EARLY_PLIES <= avg_plies {
            reasons.push("earlyExit".to_string());
        }
        if avg_cost > 0.0 && cost / n >= COSTLY * avg_cost {
            reasons.push("costly".to_string());
        }
        let weak = r.games() >= MIN_WEAK_GAMES && !reasons.is_empty();

        // ECO, nome completo e struttura più frequenti.
        let most = |f: &dyn Fn(usize) -> Option<String>| {
            let mut counts: HashMap<String, usize> = HashMap::new();
            for &i in &idx {
                if let Some(v) = f(i) {
                    *counts.entry(v).or_default() += 1;
                }
            }
            counts
                .into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
                .map(|(v, _)| v)
        };
        let eco = most(&|i| games[i].eco.clone());
        let full_name = most(&|i| games[i].opening.clone());
        let structure = most(&|i| structure_of[i].clone());

        let mut names: Vec<&str> = vec![];
        if let Some(e) = &eco {
            names.push(e);
        }
        if let Some(f) = &full_name {
            names.push(f);
        }
        names.push(&family);

        out.push(OpeningLesson {
            key: format!("repertoire:{c}:{family}"),
            color: c.to_string(),
            eco: eco.clone(),
            games: r.games(),
            wins: r.wins,
            draws: r.draws,
            losses: r.losses,
            score: r.score(),
            avg_exit_move: idx
                .iter()
                .map(|&i| exit_move(games[i].theory_plies))
                .sum::<f64>()
                / n,
            user_exits,
            errors,
            cost,
            reasons,
            weak,
            structure_title: structure.as_deref().map(|s| group_title("structure", s)),
            structure,
            exits: exits(games, &idx, &move_loss),
            note: notes.and_then(|d| knowledge::read_note(d, &names)),
            family,
            explanation: None,
        });
    }
    out.sort_by(|a, b| {
        b.weak
            .cmp(&a.weak)
            .then(b.games.cmp(&a.games))
            .then(a.key.cmp(&b.key))
    });
    let avg_exit = with_opening
        .iter()
        .map(|&i| exit_move(games[i].theory_plies))
        .sum::<f64>()
        / with_opening.len() as f64;
    (avg_exit, out)
}

/// I punti di uscita dalla teoria più frequenti tra le partite indicate.
fn exits(
    games: &[GameData],
    idx: &[usize],
    move_loss: &HashMap<(usize, u32), f64>,
) -> Vec<OpeningExit> {
    let mut by_exit: HashMap<&str, Vec<usize>> = HashMap::new();
    for &i in idx {
        if let Some(key) = games[i].exit_key.as_deref() {
            by_exit.entry(key).or_default().push(i);
        }
    }
    let mut list: Vec<Vec<usize>> = by_exit.into_values().collect();
    // Dalla più frequente; a parità, quella con la partita più recente (indici in ordine di data).
    list.sort_by(|a, b| b.len().cmp(&a.len()).then(a[0].cmp(&b[0])));
    list.into_iter()
        .take(EXITS)
        .map(|ids| {
            let first = &games[ids[0]];
            let plies = first.theory_plies as usize;
            let mut played: HashMap<String, (Results, Vec<f64>)> = HashMap::new();
            for &i in &ids {
                let g = &games[i];
                if let Some(san) = g.opening_line.get(g.theory_plies as usize) {
                    let e = played.entry(san.clone()).or_default();
                    e.0.add(&g.result);
                    if let Some(&l) = move_loss.get(&(i, g.theory_plies + 1)) {
                        e.1.push(l);
                    }
                }
            }
            let mut played: Vec<ExitMove> = played
                .into_iter()
                .map(|(san, (r, losses))| ExitMove {
                    san,
                    games: r.games(),
                    score: r.score(),
                    loss: (!losses.is_empty())
                        .then(|| losses.iter().sum::<f64>() / losses.len() as f64),
                })
                .collect();
            played.sort_by(|a, b| b.games.cmp(&a.games).then(a.san.cmp(&b.san)));
            let fen = first.exit_fen.clone().unwrap_or_default();
            let theory_moves = theory::parse_fen(&fen)
                .map(|p| theory::moves_at(&p))
                .unwrap_or_default();
            OpeningExit {
                line: first.opening_line[..plies.min(first.opening_line.len())].to_vec(),
                games: ids.len() as u32,
                by_user: (plies % 2 == 0) == (first.color == Color::White),
                played,
                theory: theory_moves
                    .into_iter()
                    .take(THEORY_MOVES)
                    .map(|m| TheoryChoice {
                        san: m.san,
                        eco: m.eco,
                        name: m.name,
                    })
                    .collect(),
                example_db: first.db.clone(),
                example_game: first.id,
                example_date: first.date.clone(),
                fen,
            }
        })
        .collect()
}

/// Lezione sulle partite già scritte nella tabella temporanea `sel`.
pub fn build(conn: &Connection, notes: Option<&Path>) -> rusqlite::Result<StudyLesson> {
    let games = load_games(conn)?;
    if games.is_empty() {
        return Ok(StudyLesson::default());
    }
    let moves = load_moves(conn, &games)?;
    let mut all = Results::default();
    for g in &games {
        all.add(&g.result);
    }
    let overall = all.score();
    let (avg_exit_move, openings) = openings(&games, &moves, overall, notes);
    let player_elo: Option<f64> = conn.query_row(
        "SELECT AVG(g.player_elo) FROM games g
         JOIN sel ON sel.db_file = g.db_file AND sel.game_id = g.game_id
         WHERE g.player_elo IS NOT NULL",
        [],
        |r| r.get(0),
    )?;
    Ok(StudyLesson {
        games: all.games(),
        score: overall,
        avg_exit_move,
        player_elo: player_elo.map(|e| e.round() as u32),
        groups: groups(&games, &moves, overall, notes),
        openings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tagged(tags: &[&str]) -> MoveData {
        MoveData {
            game: 0,
            ply: 30,
            san: "Rd1".into(),
            best_san: None,
            loss: 1.0,
            error: false,
            phase: "middlegame".into(),
            situation: "equal".into(),
            clock: None,
            tags: tags.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn game_tags_need_enough_moves() {
        let ms = [
            tagged(&["structure:iqp:own", "imbalance:bishopPair:own"]),
            tagged(&["structure:iqp:own", "imbalance:bishopPair:own"]),
            tagged(&["structure:iqp:own", "endgame:rookEndgame"]),
            tagged(&["structure:carlsbad:opp", "endgame:rookEndgame"]),
        ];
        let refs: Vec<&MoveData> = ms.iter().collect();
        // Struttura più frequente con almeno 3 mosse; coppia degli alfieri solo in 2 mosse.
        assert_eq!(
            game_tags(&refs),
            vec![
                "endgame:rookEndgame".to_string(),
                "structure:iqp:own".to_string()
            ]
        );
    }

    #[test]
    fn tags_from_positions() {
        // Mediogioco con il pedone isolato del Nero (Tarrasch), due alfieri per parte: solo la struttura.
        let fen = "r1bq1rk1/pp3ppp/2n2n2/2bp4/8/2N2NP1/PP2PPBP/R1BQ1RK1 w - - 0 10";
        let tags = tags_of(fen, Color::Black, "middlegame", None);
        assert_eq!(tags, vec!["structure:iqp:own".to_string()]);
        // In apertura nessuna etichetta; nel finale il tipo di finale.
        assert!(tags_of(fen, Color::White, "opening", None).is_empty());
        let end = tags_of(
            "8/5k2/8/8/8/8/5K2/R7 w - - 0 1",
            Color::White,
            "endgame",
            Some("rookEndgame"),
        );
        assert_eq!(end, vec!["endgame:rookEndgame".to_string()]);
    }

    #[test]
    fn results_and_exit_moves() {
        let mut r = Results::default();
        for res in ["win", "draw", "loss", "loss", "unknown"] {
            r.add(res);
        }
        assert_eq!(r.games(), 4);
        assert_eq!(r.score(), 37.5);
        // 4 semimosse di teoria: la prima fuori è la 3ª mossa del Bianco.
        assert_eq!(exit_move(4), 3.0);
        assert_eq!(exit_move(5), 3.0);
        assert_eq!(family_of("Italian Game: Giuoco Piano"), "Italian Game");
    }
}
