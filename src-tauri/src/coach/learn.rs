//! «Impara dai tuoi errori» (fork): dopo l'analisi di una partita si rivedono gli errori del
//! giocatore cercando una mossa migliore, come su Lichess. Qui i fatti deterministici su una mossa
//! provata: perché è sbagliata (senza rivelare la soluzione: l'esercizio continua) o perché è
//! giusta, le frecce da mostrare sulla scacchiera e il prompt per il paragrafo dell'AI.
//! Valutazioni e linee arrivano da Stockfish (frontend, comando `analyze_game`).

use std::time::Instant;

use log::info;
use serde::{Deserialize, Serialize};
use shakmaty::{Chess, Color, File, Move, Position, Square};
use specta::Type;

use super::facts::{
    ascii_board, captures_text, color_name, describe_move, describe_pin, double_attack_targets,
    ending, format_score, hanging_pieces, line_san, mate_for, material, move_facts, numbered_san,
    parse_line_moves, parse_move, parse_position, phase, piece_at_sq, piece_list, pins, points,
    settled_material, targets_list, value, with_indefinite, MoveInput,
};
use super::prompt::{Prompt, LEVEL_ADVANCED, LEVEL_BEGINNER};
use super::types::{CoachError, CoachExplanation, CoachLine, CoachScore, CoachSettings};

/// Una mossa provata nella posizione prima di un errore della partita, già giudicata da Stockfish.
#[derive(Deserialize, Serialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct LearnAttempt {
    /// Posizione dell'esercizio: quella prima dell'errore della partita.
    pub fen: String,
    /// Mossa provata, in UCI.
    pub move_uci: String,
    /// Categoria della mossa provata, con le soglie dell'app: "best", "excellent", "good",
    /// "?!", "?" o "??".
    pub category: String,
    /// Linee di Stockfish nella posizione dell'esercizio (la prima è la migliore).
    pub best_lines: Vec<CoachLine>,
    /// Linea di Stockfish dopo la mossa provata (risponde l'avversario); assente se la mossa
    /// chiude la partita.
    pub reply_line: Option<CoachLine>,
    /// Minaccia dell'avversario: la sua mossa migliore se toccasse a lui, in UCI. Il frontend la
    /// passa solo se conta davvero.
    pub threat_uci: Option<String>,
    /// Mossa giocata nella partita (l'errore), in UCI.
    pub game_move_uci: Option<String>,
    /// Linea di Stockfish dopo la mossa della partita.
    pub game_reply_line: Option<CoachLine>,
    /// Giudizio della mossa della partita: "?!", "?" o "??".
    pub game_annotation: String,
}

/// Freccia (con `dest`) o cerchio (senza) da disegnare sulla scacchiera.
#[derive(Serialize, Debug, Clone, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LearnShape {
    pub orig: String,
    pub dest: Option<String>,
    /// Pennello della scacchiera: "red" (la risposta che punisce, i pezzi in presa), "yellow"
    /// (i bersagli di doppi attacchi e inchiodature).
    pub brush: String,
}

#[derive(Serialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct LearnFacts {
    /// Mossa provata con il numero, per esempio "15. Nf3".
    pub san: String,
    /// Frasi brevi, la più importante per prima.
    pub reasons: Vec<String>,
    /// Variante di Stockfish con i numeri: dopo la mossa provata se è sbagliata, a partire dalla
    /// mossa provata se è giusta.
    pub line: String,
    pub shapes: Vec<LearnShape>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Outcome {
    Wrong,
    Good,
    Right,
}

fn outcome(category: &str) -> Outcome {
    match category {
        "best" | "excellent" => Outcome::Right,
        "good" => Outcome::Good,
        _ => Outcome::Wrong,
    }
}

fn category_label(category: &str) -> &'static str {
    match category {
        "best" => "la mossa migliore secondo Stockfish",
        "excellent" => "un'ottima mossa, vale quasi quanto la migliore",
        "good" => "una buona mossa, ma non la migliore",
        "?!" => "un'imprecisione",
        "?" => "un errore",
        _ => "un errore grave",
    }
}

fn annotation_label(annotation: &str) -> &'static str {
    match annotation {
        "??" => "errore grave",
        "?" => "errore",
        _ => "imprecisione",
    }
}

/// Casa di arrivo del pezzo che muove (nell'arrocco quella del re).
fn dest(m: Move) -> Square {
    match m {
        Move::Castle { king, rook } => {
            let file = if rook.file() > king.file() {
                File::G
            } else {
                File::C
            };
            Square::from_coords(file, king.rank())
        }
        _ => m.to(),
    }
}

fn arrow(orig: Square, dest: Square, brush: &str) -> LearnShape {
    LearnShape {
        orig: orig.to_string(),
        dest: Some(dest.to_string()),
        brush: brush.into(),
    }
}

fn circle(sq: Square, brush: &str) -> LearnShape {
    LearnShape {
        orig: sq.to_string(),
        dest: None,
        brush: brush.into(),
    }
}

fn move_arrow(m: Move, brush: &str) -> Option<LearnShape> {
    m.from().map(|from| arrow(from, dest(m), brush))
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Tutto quello che serve per i fatti, già letto dalla richiesta.
struct Ctx<'a> {
    req: &'a LearnAttempt,
    before: Chess,
    after: Chess,
    m: Move,
    san: String,
    mover: Color,
    best_moves: Vec<Move>,
    best_score: Option<CoachScore>,
    reply_moves: Vec<Move>,
    reply_score: Option<CoachScore>,
    /// Posizione con il tratto all'avversario e la sua minaccia.
    threat: Option<(Chess, Move)>,
    /// Materiale (chi muove − avversario) prima della mossa e alla fine della variante calma.
    d0: i32,
    played_line: Vec<Move>,
    played_end: i32,
    played_plies: usize,
}

impl<'a> Ctx<'a> {
    fn new(req: &'a LearnAttempt) -> Result<Self, String> {
        let before = parse_position(&req.fen)?;
        let m = parse_move(&before, &req.move_uci)?;
        let mover = before.turn();
        let mut after = before.clone();
        after.play_unchecked(m);
        let best = req.best_lines.first();
        let best_moves = best
            .map(|l| parse_line_moves(&before, &l.uci_moves))
            .unwrap_or_default();
        let reply_moves = req
            .reply_line
            .as_ref()
            .map(|l| parse_line_moves(&after, &l.uci_moves))
            .unwrap_or_default();
        let threat = req.threat_uci.as_deref().and_then(|uci| {
            let null = before.clone().swap_turn().ok()?;
            let t = parse_move(&null, uci).ok()?;
            Some((null, t))
        });
        let d0 = material(before.board(), mover) - material(before.board(), !mover);
        let mut played_line = vec![m];
        played_line.extend(reply_moves.iter().copied());
        let (played_end, played_plies) = settled_material(&before, &played_line, 8, mover);
        Ok(Ctx {
            req,
            san: numbered_san(&before, m),
            before,
            after,
            m,
            mover,
            best_moves,
            best_score: best.map(|l| l.score),
            reply_moves,
            reply_score: req.reply_line.as_ref().map(|l| l.score),
            threat,
            d0,
            played_line,
            played_end,
            played_plies,
        })
    }
}

/// Fatti sulla mossa provata. Per una mossa sbagliata non nominano mai la mossa giusta.
pub fn learn_facts(req: &LearnAttempt) -> Result<LearnFacts, String> {
    let c = Ctx::new(req)?;
    let mut reasons = Vec::new();
    let mut shapes = Vec::new();
    let line = match outcome(&req.category) {
        Outcome::Wrong => {
            wrong_facts(&c, &mut reasons, &mut shapes);
            req.reply_line
                .as_ref()
                .map(|l| line_san(&c.after, &l.uci_moves, 6))
                .unwrap_or_default()
        }
        Outcome::Good => {
            reasons.push(format!("{} è una buona mossa, ma c'è di meglio.", c.san));
            String::new()
        }
        Outcome::Right => {
            right_facts(&c, &mut reasons, &mut shapes);
            let mut uci = vec![req.move_uci.clone()];
            if let Some(l) = &req.reply_line {
                uci.extend(l.uci_moves.iter().cloned());
            }
            line_san(&c.before, &uci, 7)
        }
    };
    shapes.dedup();
    Ok(LearnFacts {
        san: c.san,
        reasons,
        line,
        shapes,
    })
}

fn wrong_facts(c: &Ctx, reasons: &mut Vec<String>, shapes: &mut Vec<LearnShape>) {
    let opp = !c.mover;
    let reply = c.reply_moves.first().copied();
    let reply_san = reply.map(|r| numbered_san(&c.after, r));
    let loses_material = c.d0 - c.played_end >= 1;
    // Frasi che dicono che cosa non va (oltre alla risposta dell'avversario).
    let mut specific = false;

    // Matto subito.
    if let Some(n) = c.reply_score.as_ref().and_then(|s| mate_for(s, opp)) {
        reasons.push(match (&reply_san, n) {
            (Some(r), 1) => format!("{} permette il matto: {r}.", c.san),
            _ => format!(
                "Dopo {} il {} ha un matto forzato in {n}.",
                c.san,
                color_name(opp)
            ),
        });
        specific = true;
    }

    // La minaccia dell'avversario c'era già e la mossa non la para.
    if let (Some((_, t)), Some(r), Some(rs)) = (&c.threat, reply, &reply_san) {
        if t.from() == r.from() && t.to() == r.to() {
            reasons.push(format!(
                "Non para la minaccia del {}: {rs}.",
                color_name(opp)
            ));
            specific = true;
        }
    }

    // Pezzi in presa dopo la mossa: prima quello che la risposta cattura, poi i più preziosi.
    // Contano solo se la variante di Stockfish perde davvero materiale o li cattura subito.
    let hanging_before: Vec<Square> = hanging_pieces(c.before.board(), c.mover)
        .iter()
        .map(|h| h.square)
        .collect();
    let mut hanging = hanging_pieces(c.after.board(), c.mover);
    let captured_sq = reply.filter(|r| r.is_capture()).map(|r| r.to());
    hanging.sort_by_key(|h| (Some(h.square) != captured_sq, -value(h.role)));
    for h in hanging.iter().take(2) {
        if !(loses_material || Some(h.square) == captured_sq) {
            continue;
        }
        let piece = piece_at_sq(h.role, h.square);
        let e = ending(h.role);
        let how = if h.undefended {
            format!("non è difes{e}")
        } else {
            format!("è attaccat{e} da {}", with_indefinite(h.cheapest_attacker))
        };
        let new = h.square == dest(c.m) || !hanging_before.contains(&h.square);
        reasons.push(if new {
            format!("{} lascia in presa {piece}, che {how}.", c.san)
        } else {
            format!(
                "{} era già attaccat{e} e la mossa non lo mette al sicuro.",
                capitalize(&piece)
            )
        });
        shapes.push(circle(h.square, "red"));
        specific = true;
    }

    // La risposta dell'avversario e quello che ottiene.
    if let (Some(r), Some(rs)) = (reply, &reply_san) {
        reasons.push(format!(
            "La risposta migliore del {} è {rs}: {}.",
            color_name(opp),
            describe_move(&c.after, r)
        ));
        shapes.extend(move_arrow(r, "red"));
        let mut after_reply = c.after.clone();
        after_reply.play_unchecked(r);
        let to = dest(r);
        let targets = double_attack_targets(after_reply.board(), to);
        if targets.len() >= 2 {
            reasons.push(format!(
                "Dopo {rs} {} attacca contemporaneamente {} (doppio attacco).",
                piece_at_sq(r.promotion().unwrap_or(r.role()), to),
                targets_list(&targets)
            ));
            for (sq, _) in &targets {
                shapes.push(arrow(to, *sq, "yellow"));
            }
            specific = true;
        }
        let pinned_before: Vec<Square> = pins(c.after.board(), c.mover)
            .iter()
            .map(|p| p.pinned)
            .collect();
        for p in pins(after_reply.board(), c.mover) {
            if !pinned_before.contains(&p.pinned) {
                reasons.push(format!("Dopo {rs} {}.", describe_pin(&p)));
                shapes.push(arrow(p.pinner, p.target, "yellow"));
                specific = true;
            }
        }
    }

    // Bilancio del materiale lungo la variante.
    if loses_material {
        let lost = points(c.d0 - c.played_end);
        reasons.push(
            match captures_text(&c.before, &c.played_line, c.played_plies) {
                Some(t) => format!(
                    "Nella variante di Stockfish {t}: alla fine il {} perde circa {lost} di materiale.",
                    color_name(c.mover)
                ),
                None => format!(
                    "Nella variante di Stockfish il {} perde circa {lost} di materiale.",
                    color_name(c.mover)
                ),
            },
        );
        specific = true;
    }

    // Occasioni mancate, senza dire quale mossa: l'esercizio continua.
    let best_mate = c.best_score.as_ref().and_then(|s| mate_for(s, c.mover));
    let still_mate = c.reply_score.as_ref().and_then(|s| mate_for(s, c.mover));
    if best_mate.is_some() && still_mate.is_none() {
        reasons.push("Nella posizione c'è un matto forzato.".into());
    } else {
        let (best_end, _) = settled_material(&c.before, &c.best_moves, 8, c.mover);
        if best_end - c.played_end >= 2 && best_end > c.d0 {
            reasons.push("Nella posizione c'è un modo per guadagnare materiale.".into());
        }
    }

    if !specific {
        reasons
            .push("Non perde materiale subito, ma secondo Stockfish la posizione peggiora.".into());
    }
}

fn right_facts(c: &Ctx, reasons: &mut Vec<String>, shapes: &mut Vec<LearnShape>) {
    let opp = !c.mover;
    let is_best = c.best_moves.first() == Some(&c.m);
    // Valutazione dopo la mossa (dal lato del Bianco).
    let score_after = if is_best && c.reply_score.is_none() {
        c.best_score
    } else {
        c.reply_score
    };

    if c.after.is_checkmate() {
        reasons.push(format!("{} dà scacco matto.", c.san));
        return;
    }
    if is_best {
        reasons.push(format!("{} è la mossa migliore secondo Stockfish.", c.san));
    } else {
        let best_san = c.best_moves.first().map(|b| numbered_san(&c.before, *b));
        reasons.push(match best_san {
            Some(b) => format!(
                "{} è un'ottima mossa: vale quasi quanto {b}, la prima scelta di Stockfish.",
                c.san
            ),
            None => format!("{} è un'ottima mossa.", c.san),
        });
    }
    if let Some(n) = score_after.as_ref().and_then(|s| mate_for(s, c.mover)) {
        reasons.push(format!("Porta a un matto forzato in {n}."));
    }

    // Cattura un pezzo in presa.
    if let (Some(captured), Move::Normal { to, .. }) = (c.m.capture(), c.m) {
        if hanging_pieces(c.before.board(), opp)
            .iter()
            .any(|h| h.square == to)
        {
            reasons.push(format!(
                "Cattura {} del {}, che era in presa.",
                piece_at_sq(captured, to),
                color_name(opp)
            ));
        }
    }

    // Doppio attacco.
    let to = dest(c.m);
    if !matches!(c.m, Move::Castle { .. }) {
        let targets = double_attack_targets(c.after.board(), to);
        if targets.len() >= 2 {
            reasons.push(format!(
                "Con {} {} attacca contemporaneamente {} (doppio attacco).",
                c.san,
                piece_at_sq(c.m.promotion().unwrap_or(c.m.role()), to),
                targets_list(&targets)
            ));
            for (sq, _) in &targets {
                shapes.push(arrow(to, *sq, "yellow"));
            }
        }
    }

    // Pezzi che erano in presa e non lo sono più.
    let hanging_before = hanging_pieces(c.before.board(), c.mover);
    let hanging_after: Vec<Square> = hanging_pieces(c.after.board(), c.mover)
        .iter()
        .map(|h| h.square)
        .collect();
    for h in &hanging_before {
        let piece = piece_at_sq(h.role, h.square);
        if c.m.from() == Some(h.square) {
            if !hanging_after.contains(&to) {
                reasons.push(format!("Mette al sicuro {piece}, che era in presa."));
            }
        } else if !hanging_after.contains(&h.square)
            && c.after.board().color_at(h.square) == Some(c.mover)
        {
            reasons.push(format!("Dopo {} {piece} non è più in presa.", c.san));
        }
    }

    // Minaccia parata: non è più giocabile, o il pezzo che catturava non è più in presa.
    if let Some((null, t)) = &c.threat {
        let legal = c.after.legal_moves().contains(t);
        let was_hanging = hanging_before.iter().any(|h| h.square == t.to());
        let defended = t.is_capture() && was_hanging && !hanging_after.contains(&t.to());
        if !legal || defended {
            reasons.push(format!(
                "Para la minaccia del {}: {}.",
                color_name(opp),
                threat_san(&c.before, null, *t)
            ));
        }
    }

    // Materiale guadagnato lungo la variante.
    let gained = c.played_end - c.d0;
    if gained >= 1 {
        let gained = points(gained);
        reasons.push(
            match captures_text(&c.before, &c.played_line, c.played_plies) {
                Some(t) => format!(
                    "Nella variante di Stockfish {t}: alla fine il {} guadagna circa {gained} di materiale.",
                    color_name(c.mover)
                ),
                None => format!(
                    "Nella variante di Stockfish il {} guadagna circa {gained} di materiale.",
                    color_name(c.mover)
                ),
            },
        );
    }

    // Che cosa non andava nella mossa della partita.
    if let Some(game_move) = game_move(c) {
        if game_move != c.m {
            let facts = move_facts(&MoveInput {
                before: &c.before,
                played: game_move,
                best_line: c.req.best_lines.first().map(|l| l.uci_moves.as_slice()),
                best_score: c.best_score,
                reply_line: c
                    .req
                    .game_reply_line
                    .as_ref()
                    .map(|l| l.uci_moves.as_slice()),
                reply_score: c.req.game_reply_line.as_ref().map(|l| l.score),
                annotation: game_annotation(c.req),
            });
            let game_san = numbered_san(&c.before, game_move);
            if let Some(kind) = facts.error_kind {
                reasons.push(if kind.starts_with("errore") {
                    format!("Nella partita era stato giocato {game_san}: {kind}.")
                } else {
                    format!("Nella partita era stato giocato {game_san}, che {kind}.")
                });
            }
        }
    }
}

/// Minaccia con il numero giusto: dopo la "mossa passata" del Nero tocca al Bianco della mossa
/// successiva (la posizione con il tratto scambiato ha ancora il numero di prima).
fn threat_san(before: &Chess, null: &Chess, t: Move) -> String {
    let n = before.fullmoves().get() + u32::from(before.turn() == Color::Black);
    let san = super::facts::san(null, t);
    match null.turn() {
        Color::White => format!("{n}. {san}"),
        Color::Black => format!("{n}... {san}"),
    }
}

fn game_move(c: &Ctx) -> Option<Move> {
    c.req
        .game_move_uci
        .as_deref()
        .and_then(|u| parse_move(&c.before, u).ok())
}

fn game_annotation(req: &LearnAttempt) -> &str {
    match req.game_annotation.as_str() {
        "??" | "?" | "?!" => &req.game_annotation,
        _ => "?",
    }
}

// ---------------------------------------------------------------------------
// Prompt per il paragrafo dell'AI
// ---------------------------------------------------------------------------

const LEARN_SYSTEM: &str = "Sei un allenatore di scacchi e commenti in italiano un esercizio: in una posizione di una partita reale si cerca una mossa migliore di quella giocata. Il programma ha già giudicato con Stockfish la mossa provata e ha calcolato i fatti.

Regole obbligatorie:
- Usa solo le mosse, le varianti e i fatti presenti nei dati. Non inventare mosse, non calcolare varianti tue e non cambiare le valutazioni.
- Scrivi le mosse in notazione algebrica esattamente come compaiono nei dati (per esempio Nxd4). Lettere dei pezzi: K re, Q donna, R torre, B alfiere, N cavallo; senza lettera è un pedone.
- Non affermare nulla che non sia nei dati: se una minaccia, una casa o un pezzo non sono citati, non parlarne.
- Descrivi le valutazioni con le parole dei dati (equilibrio, vantaggio netto, vantaggio decisivo...), senza scrivere i numeri.
- Scrivi un solo paragrafo di 2-3 frasi, al massimo 70 parole, senza titoli, elenchi, grassetto o simboli di formattazione.
- Scrivi in forma impersonale: non rivolgerti a chi legge e non dare del tu (niente «hai sbagliato», «devi», «la tua mossa»). Scrivi per esempio «è una mossa sbagliata», «il Bianco perde un pezzo».";

/// Prompt con i soli fatti calcolati. Per una mossa sbagliata non contiene la mossa migliore né
/// la sua variante: l'AI non può rivelare la soluzione.
pub fn build_learn_prompt(
    req: &LearnAttempt,
    facts: &LearnFacts,
    level: &str,
) -> Result<Prompt, String> {
    let c = Ctx::new(req)?;
    let mover = color_name(c.mover);
    let kind = outcome(&req.category);
    let mut u = String::new();

    u.push_str("ESERCIZIO\n");
    u.push_str(&format!(
        "Posizione di una partita reale: muove il {mover}, il giocatore che si allena. Fase della partita: {}.\n",
        phase(c.before.board(), c.before.fullmoves().get())
    ));
    let game = game_move(&c);
    if let Some(g) = game {
        u.push_str(&format!(
            "Nella partita era stato giocato {} ({}).\n",
            numbered_san(&c.before, g),
            annotation_label(game_annotation(req))
        ));
    }
    u.push('\n');

    u.push_str("MOSSA PROVATA\n");
    u.push_str(&format!(
        "{}: {}.\nGiudizio di Stockfish: {}.\n\n",
        c.san,
        describe_move(&c.before, c.m),
        category_label(&req.category)
    ));

    u.push_str(&format!(
        "VALUTAZIONI DI STOCKFISH (dal punto di vista del {mover})\n"
    ));
    if let Some(b) = &c.best_score {
        u.push_str(&format!(
            "Con il gioco migliore: {}.\n",
            format_score(b, c.mover)
        ));
    }
    match &c.reply_score {
        Some(r) => u.push_str(&format!(
            "Dopo la mossa provata: {}.\n",
            format_score(r, c.mover)
        )),
        None if c.after.is_checkmate() => u.push_str("Dopo la mossa provata: scacco matto.\n"),
        None => {}
    }
    // Senza questa l'AI ricavava il giudizio sulla mossa della partita da quello della mossa
    // provata (per esempio «porta all'equilibrio» quando dava un vantaggio netto all'avversario).
    if let (Some(g), Some(l)) = (game, &req.game_reply_line) {
        if g != c.m {
            u.push_str(&format!(
                "Dopo la mossa della partita {}: {}.\n",
                numbered_san(&c.before, g),
                format_score(&l.score, c.mover)
            ));
        }
    }
    u.push('\n');

    if !facts.line.is_empty() {
        let title = if kind == Outcome::Right {
            "VARIANTE DI STOCKFISH CON LA MOSSA PROVATA".to_string()
        } else {
            format!(
                "VARIANTE DI STOCKFISH DOPO LA MOSSA PROVATA (risponde il {})",
                color_name(!c.mover)
            )
        };
        u.push_str(&format!("{title}\n{}.\n\n", facts.line));
    }
    if kind == Outcome::Right {
        if let (Some(g), Some(l)) = (game, &req.game_reply_line) {
            if g != c.m {
                let mut after_game = c.before.clone();
                after_game.play_unchecked(g);
                let line = line_san(&after_game, &l.uci_moves, 6);
                if !line.is_empty() {
                    u.push_str(&format!(
                        "VARIANTE DI STOCKFISH DOPO LA MOSSA DELLA PARTITA {}\n{line}.\n\n",
                        numbered_san(&c.before, g)
                    ));
                }
            }
        }
    }

    if !facts.reasons.is_empty() {
        u.push_str("FATTI (calcolati dal programma)\n");
        for r in &facts.reasons {
            u.push_str(&format!("- {}\n", r.trim_end_matches('.')));
        }
        u.push('\n');
    }

    u.push_str(&format!(
        "POSIZIONE DELL'ESERCIZIO (muove il {mover})\n{}\n(lettere maiuscole = Bianco, minuscole = Nero)\nPezzi del Bianco: {}.\nPezzi del Nero: {}.\n\n",
        ascii_board(c.before.board()),
        piece_list(c.before.board(), Color::White),
        piece_list(c.before.board(), Color::Black)
    ));

    u.push_str("COMPITO\n");
    u.push_str(&match kind {
        Outcome::Wrong => format!(
            "Spiega perché {} non va, partendo dai fatti e dalla variante di Stockfish dopo la mossa provata. Non dire quale sarebbe la mossa giusta e non citare altre mosse del {mover} oltre a quelle della variante: l'esercizio continua.",
            c.san
        ),
        Outcome::Good => format!(
            "Spiega in breve che {} è una mossa accettabile ma non la migliore, senza dire quale sarebbe la mossa migliore: l'esercizio continua.",
            c.san
        ),
        Outcome::Right => format!(
            "Spiega perché {} è la mossa giusta: che cosa ottiene secondo la variante di Stockfish e, se i dati lo dicono, che cosa non andava nella mossa della partita.",
            c.san
        ),
    });

    let level = if level == "advanced" {
        LEVEL_ADVANCED
    } else {
        LEVEL_BEGINNER
    };
    Ok(Prompt {
        system: format!("{LEARN_SYSTEM}\n{level}"),
        user: u,
    })
}

// ---------------------------------------------------------------------------
// Comandi
// ---------------------------------------------------------------------------

#[tauri::command]
#[specta::specta]
pub async fn coach_learn_facts(attempt: LearnAttempt) -> Result<LearnFacts, String> {
    learn_facts(&attempt)
}

/// Paragrafo dell'AI sulla mossa provata. Il prompt non contiene i nomi dei giocatori.
#[tauri::command]
#[specta::specta]
pub async fn coach_explain_attempt(
    attempt: LearnAttempt,
    level: String,
    settings: CoachSettings,
) -> Result<CoachExplanation, CoachError> {
    let facts = learn_facts(&attempt).map_err(CoachError::InvalidInput)?;
    let prompt = build_learn_prompt(&attempt, &facts, &level).map_err(CoachError::InvalidInput)?;
    let start = Instant::now();
    let text = super::llm::chat(&settings, &prompt.system, &prompt.user)
        .await
        .inspect_err(|e| super::log_failure("esercizio", &settings.url, &settings.model, e))?;
    let elapsed_ms = start.elapsed().as_millis().min(u32::MAX as u128) as u32;
    info!(
        "Coach: spiegato il tentativo {} con {} in {} ms",
        attempt.move_uci, settings.model, elapsed_ms
    );
    Ok(CoachExplanation {
        text,
        model: settings.model,
        elapsed_ms,
        prompt: prompt.user,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(uci: &[&str], cp: i32) -> CoachLine {
        CoachLine {
            uci_moves: uci.iter().map(|m| m.to_string()).collect(),
            score: CoachScore {
                cp: Some(cp),
                mate: None,
            },
        }
    }

    fn attempt(fen: &str, uci: &str, category: &str) -> LearnAttempt {
        LearnAttempt {
            fen: fen.into(),
            move_uci: uci.into(),
            category: category.into(),
            best_lines: vec![],
            reply_line: None,
            threat_uci: None,
            game_move_uci: None,
            game_reply_line: None,
            game_annotation: "?".into(),
        }
    }

    // Cavallo bianco in c3, pedone nero in c6: Nb5 lascia il cavallo al pedone.
    const HANGING: &str = "4k3/8/2p5/8/8/2N5/8/4K3 w - - 0 1";

    #[test]
    fn wrong_move_explains_without_revealing_the_solution() {
        let mut a = attempt(HANGING, "c3b5", "??");
        a.best_lines = vec![line(&["c3e4", "e8d7"], 0)];
        a.reply_line = Some(line(&["c6b5", "e1d2"], -300));
        let f = learn_facts(&a).unwrap();
        let all = f.reasons.join(" ");
        assert!(
            all.contains("1. Nb5 lascia in presa il cavallo in b5"),
            "{all}"
        );
        assert!(
            all.contains("La risposta migliore del Nero è 1... cxb5"),
            "{all}"
        );
        assert!(all.contains("perde circa 3 punti"), "{all}");
        assert!(!all.contains("Ne4"), "rivela la soluzione: {all}");
        assert!(f.shapes.contains(&arrow(Square::C6, Square::B5, "red")));
        assert!(f.shapes.contains(&circle(Square::B5, "red")));
        assert_eq!(f.line, "1... cxb5 2. Kd2");

        let p = build_learn_prompt(&a, &f, "beginner").unwrap();
        assert!(!p.user.contains("Ne4"), "il prompt rivela la soluzione");
        assert!(p.user.contains("Non dire quale sarebbe la mossa giusta"));
    }

    #[test]
    fn right_move_explains_the_fork_and_the_game_mistake() {
        // Cavallo in b5: Nc7+ attacca re e torre.
        let fen = "r3k3/8/8/1N6/8/8/8/4K3 w - - 0 1";
        let mut a = attempt(fen, "b5c7", "best");
        a.best_lines = vec![line(&["b5c7", "e8d7", "c7a8"], 500)];
        a.reply_line = Some(line(&["e8d7", "c7a8"], 500));
        a.game_move_uci = Some("e1d2".into());
        a.game_reply_line = Some(line(&["a8a2"], 0));
        let f = learn_facts(&a).unwrap();
        let all = f.reasons.join(" ");
        assert!(all.contains("1. Nc7+ è la mossa migliore"), "{all}");
        assert!(all.contains("doppio attacco"), "{all}");
        assert!(all.contains("guadagna circa 5 punti"), "{all}");
        assert!(
            all.contains("Nella partita era stato giocato 1. Kd2"),
            "{all}"
        );
        assert!(f.shapes.contains(&arrow(Square::C7, Square::A8, "yellow")));
        assert_eq!(f.line, "1. Nc7+ Kd7 2. Nxa8");
        let p = build_learn_prompt(&a, &f, "beginner").unwrap();
        assert!(
            p.user
                .contains("Dopo la mossa della partita 1. Kd2: +0.00, equilibrio."),
            "{}",
            p.user
        );
    }

    #[test]
    fn right_move_parries_the_threat() {
        // Il pedone in e5 minaccia il cavallo in d4: Nf3 lo mette al sicuro.
        let fen = "4k3/8/8/4p3/3N4/8/8/4K3 w - - 0 1";
        let mut a = attempt(fen, "d4f3", "best");
        a.best_lines = vec![line(&["d4f3", "e8d7"], 0)];
        a.threat_uci = Some("e5d4".into());
        let f = learn_facts(&a).unwrap();
        let all = f.reasons.join(" ");
        assert!(all.contains("Mette al sicuro il cavallo in d4"), "{all}");
        assert!(
            all.contains("Para la minaccia del Nero: 1... exd4"),
            "{all}"
        );
    }

    #[test]
    fn wrong_move_that_ignores_the_threat() {
        let fen = "4k3/8/8/4p3/3N4/8/8/4K3 w - - 0 1";
        let mut a = attempt(fen, "e1d2", "??");
        a.best_lines = vec![line(&["d4f3"], 0)];
        a.reply_line = Some(line(&["e5d4"], -300));
        a.threat_uci = Some("e5d4".into());
        let f = learn_facts(&a).unwrap();
        let all = f.reasons.join(" ");
        assert!(
            all.contains("Non para la minaccia del Nero: 1... exd4"),
            "{all}"
        );
        assert!(all.contains("Il cavallo in d4 era già attaccato"), "{all}");
        assert!(!all.contains("Nf3"), "{all}");
    }

    #[test]
    fn threat_number_after_black_to_move() {
        // Muove il Nero alla mossa 11: la minaccia del Bianco è alla mossa 12.
        let fen = "4k3/8/8/3n4/8/2N5/8/4K3 b - - 0 11";
        let mut a = attempt(fen, "d5b4", "best");
        a.best_lines = vec![line(&["d5b4"], 0)];
        a.threat_uci = Some("c3d5".into());
        let f = learn_facts(&a).unwrap();
        let all = f.reasons.join(" ");
        assert!(
            all.contains("Para la minaccia del Bianco: 12. Nxd5"),
            "{all}"
        );
    }

    #[test]
    fn castling_in_both_notations() {
        let fen = "4k3/8/8/8/8/8/8/4K2R w K - 0 1";
        for uci in ["e1g1", "e1h1"] {
            let mut a = attempt(fen, uci, "best");
            a.best_lines = vec![line(&["e1g1"], 0)];
            let f = learn_facts(&a).unwrap();
            assert_eq!(f.san, "1. O-O");
            assert!(
                f.reasons[0].contains("è la mossa migliore"),
                "{:?}",
                f.reasons
            );
        }
    }
}
