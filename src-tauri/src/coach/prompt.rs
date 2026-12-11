//! Costruzione del prompt per l'LLM: system prompt in italiano e messaggio con i soli fatti già calcolati.

use shakmaty::{Color, Position};

use super::facts::{
    ascii_board, color_name, describe_move, format_score, line_san, material, move_facts,
    numbered_san, parse_line_moves, parse_move, parse_position, phase, piece_list,
    strengths_weaknesses, MoveInput,
};
use super::types::CoachMoveRequest;

pub struct Prompt {
    pub system: String,
    pub user: String,
}

const SYSTEM_PROMPT: &str = "Sei un allenatore di scacchi che spiega in italiano le mosse di una partita.
Ricevi i dati di una mossa già analizzata da Stockfish e dal programma: valutazioni, varianti e fatti sulla posizione.

Regole obbligatorie:
- Usa solo le mosse, le varianti e i fatti presenti nei dati. Non inventare mosse, non calcolare varianti tue e non cambiare le valutazioni.
- Scrivi le mosse in notazione algebrica esattamente come compaiono nei dati (per esempio Nxd4). Lettere dei pezzi: K re, Q donna, R torre, B alfiere, N cavallo; senza lettera è un pedone.
- Non affermare nulla che non sia nei dati: se una minaccia, una casa o un pezzo non sono citati, non parlarne.
- Ogni fatto dice se riguarda la posizione prima o dopo la mossa: non confondere i due momenti.
- Descrivi le valutazioni con le parole dei dati (equilibrio, vantaggio netto, vantaggio decisivo...), senza scrivere i numeri.
- Non ricopiare intere varianti: cita al massimo le due o tre mosse più importanti.
- Scrivi un solo paragrafo discorsivo di 4-5 frasi, al massimo 100 parole, senza titoli, elenchi, grassetto o simboli di formattazione.
- Scrivi in forma impersonale: non rivolgerti a chi legge e non dare del tu (niente «hai sbagliato», «devi», «il tuo piano»). Scrivi per esempio «è una mossa sbagliata», «il Bianco perde un pezzo», «conviene arroccare».
Struttura del paragrafo, nell'ordine: (1) il giudizio sulla mossa e il motivo concreto, citando la risposta dell'avversario indicata nei dati; (2) se è un errore, che cosa andava giocato invece e perché; se è una buona mossa, che cosa ottiene; (3) il piano consigliato da qui in avanti, legato ai punti di forza e alle debolezze dopo la mossa.
Esempio di stile (posizione diversa, non copiarne il contenuto): «14. Bd3 è un errore: lascia senza difesa il cavallo in e4, e dopo 14... Qd5 il Nero lo attacca e il Bianco perde un pezzo. Era meglio 14. Nc3, che difende il cavallo e mantiene l'equilibrio. Da qui il piano del Bianco è completare lo sviluppo e arroccare, perché il re al centro è la sua debolezza principale, mentre il Nero può sfruttare la colonna d semiaperta.»";

pub(crate) const LEVEL_BEGINNER: &str = "Livello del giocatore: principiante. Usa parole semplici e spiega in breve i termini tecnici (per esempio cosa vuol dire inchiodatura o pedone passato).";
pub(crate) const LEVEL_ADVANCED: &str =
    "Livello del giocatore: avanzato. Puoi usare il linguaggio tecnico degli scacchi senza spiegarlo.";

fn annotation_label(annotation: &str) -> &'static str {
    match annotation {
        "??" => "errore grave",
        "?" => "errore",
        "?!" => "imprecisione",
        "!" => "grande mossa: è l'unica che mantiene la valutazione",
        "!!" => "mossa brillante: un sacrificio corretto",
        "!?" => "mossa interessante: un sacrificio",
        _ => "mossa normale, senza errori rilevanti",
    }
}

fn format_clock(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

fn side_summary(color: Color, strengths: &[String], weaknesses: &[String]) -> String {
    let s = if strengths.is_empty() {
        "nessuno in particolare".to_string()
    } else {
        strengths.join("; ")
    };
    let w = if weaknesses.is_empty() {
        "nessuna in particolare".to_string()
    } else {
        weaknesses.join("; ")
    };
    format!(
        "{}: punti di forza: {s}. Debolezze: {w}.",
        color_name(color)
    )
}

pub fn build_prompt(req: &CoachMoveRequest) -> Result<Prompt, String> {
    let before = parse_position(&req.fen)?;
    let played = parse_move(&before, &req.move_uci)?;
    let mover = before.turn();
    let opponent = !mover;
    let mut after = before.clone();
    after.play_unchecked(played);

    let user_color = match req.game.user_color.as_deref() {
        Some("white") => Some(Color::White),
        Some("black") => Some(Color::Black),
        _ => None,
    };
    // Il punto di vista della spiegazione: il giocatore se noto, altrimenti chi ha mosso.
    let student = user_color.unwrap_or(mover);
    let student_moved = student == mover;

    let best = req.best_lines.first();
    let second = req.best_lines.get(1);
    let reply = req.reply_line.as_ref();
    let played_san = numbered_san(&before, played);
    let best_first = best
        .map(|l| parse_line_moves(&before, &l.uci_moves))
        .and_then(|m| m.first().copied());
    let played_is_best = best_first == Some(played);
    let best_san = best_first.map(|m| numbered_san(&before, m));
    let is_error = matches!(req.annotation.as_str(), "??" | "?" | "?!");
    let is_good = matches!(req.annotation.as_str(), "!" | "!!" | "!?");

    let facts = move_facts(&MoveInput {
        before: &before,
        played,
        best_line: best.map(|l| l.uci_moves.as_slice()),
        best_score: best.map(|l| l.score),
        reply_line: reply.map(|l| l.uci_moves.as_slice()),
        reply_score: reply.map(|l| l.score),
        annotation: &req.annotation,
    });

    let mut u = String::new();

    // Partita
    u.push_str("PARTITA\n");
    // Senza nome (per esempio con i servizi cloud, che non lo ricevono) resta solo l'Elo.
    let player = |name: &Option<String>, elo: &Option<i32>| -> String {
        let name = name.clone().filter(|n| !n.is_empty() && n != "?");
        let elo = elo.filter(|e| *e > 0);
        match (name, elo) {
            (Some(n), Some(e)) => format!("{n} ({e})"),
            (Some(n), None) => n,
            (None, Some(e)) => format!("Elo {e}"),
            (None, None) => "?".into(),
        }
    };
    let (white, black) = (
        player(&req.game.white, &req.game.white_elo),
        player(&req.game.black, &req.game.black_elo),
    );
    if white != "?" || black != "?" {
        u.push_str(&format!("Bianco: {white}. Nero: {black}.\n"));
    }
    match (&req.game.opening, &req.game.eco) {
        (Some(o), Some(e)) if !o.is_empty() && !e.is_empty() => {
            u.push_str(&format!("Apertura: {o} ({e}).\n"))
        }
        (Some(o), _) if !o.is_empty() => u.push_str(&format!("Apertura: {o}.\n")),
        (_, Some(e)) if !e.is_empty() => u.push_str(&format!("Apertura: codice ECO {e}.\n")),
        _ => {}
    }
    u.push_str(&format!(
        "Il giocatore che studia la partita ha il {}.\n",
        color_name(student)
    ));
    u.push_str(&format!(
        "Fase della partita: {}.\n\n",
        phase(before.board(), before.fullmoves().get())
    ));

    // Mossa
    u.push_str("MOSSA DA SPIEGARE\n");
    let who = if student_moved {
        format!("giocata dal {} (il giocatore)", color_name(mover))
    } else {
        format!("giocata dal {} (l'avversario)", color_name(mover))
    };
    u.push_str(&format!(
        "{played_san}, {who}: {}.\n",
        describe_move(&before, played)
    ));
    if req.book {
        let opening = match (&req.game.opening, &req.game.eco) {
            (Some(o), Some(e)) if !o.is_empty() && !e.is_empty() => format!(" ({o}, {e})"),
            (Some(o), _) if !o.is_empty() => format!(" ({o})"),
            _ => String::new(),
        };
        u.push_str(&format!(
            "Mossa di teoria: segue le linee note dell'apertura{opening}.\n"
        ));
    } else {
        u.push_str(&format!(
            "Giudizio di Stockfish: {}.\n",
            annotation_label(&req.annotation)
        ));
    }
    if let Some(kind) = &facts.error_kind {
        u.push_str(&format!(
            "Tipo di errore (calcolato dal programma): {kind}.\n"
        ));
    }
    if let Some(clock) = req.clock_seconds {
        u.push_str(&format!(
            "Tempo rimasto al {} dopo la mossa: {}.\n",
            color_name(mover),
            format_clock(clock)
        ));
    }
    u.push('\n');

    // Valutazioni, dal punto di vista del giocatore.
    u.push_str(&format!(
        "VALUTAZIONI DI STOCKFISH (dal punto di vista del {s}, il giocatore)\n",
        s = color_name(student)
    ));
    if let Some(b) = best {
        u.push_str(&format!(
            "Prima della mossa, con il gioco migliore: {}.\n",
            format_score(&b.score, student)
        ));
    }
    match reply {
        Some(r) => u.push_str(&format!(
            "Dopo la mossa giocata: {}.\n",
            format_score(&r.score, student)
        )),
        None if after.is_checkmate() => u.push_str("Dopo la mossa giocata: scacco matto.\n"),
        None => {}
    }
    u.push('\n');

    // Linee
    if let Some(b) = best {
        if played_is_best {
            u.push_str(&format!(
                "MOSSA MIGLIORE SECONDO STOCKFISH: {played_san}, cioè proprio la mossa giocata.\n"
            ));
        } else if let Some(s) = &best_san {
            u.push_str(&format!("MOSSA MIGLIORE SECONDO STOCKFISH: {s}.\n"));
        }
        u.push_str(&format!(
            "Variante principale: {}.\n",
            line_san(&before, &b.uci_moves, facts.best_plies.clamp(4, 8))
        ));
        if let Some(s) = second {
            if !played_is_best || matches!(req.annotation.as_str(), "!" | "!!") {
                u.push_str(&format!(
                    "Seconda scelta del motore: {} (valutazione {}).\n",
                    line_san(&before, &s.uci_moves, 3),
                    format_score(&s.score, student)
                ));
            }
        }
        u.push('\n');
    }
    if let Some(r) = reply {
        if !r.uci_moves.is_empty() {
            u.push_str(&format!(
                "VARIANTE DI STOCKFISH DOPO LA MOSSA GIOCATA (risponde il {})\n{}.\n\n",
                color_name(opponent),
                line_san(&after, &r.uci_moves, facts.reply_plies.clamp(4, 8))
            ));
        }
    }

    // Fatti tattici
    if !facts.tactical.is_empty() {
        u.push_str("FATTI TATTICI (calcolati dal programma)\n");
        for f in &facts.tactical {
            u.push_str(&format!("- {f}.\n"));
        }
        u.push('\n');
    }

    // Posizione prima della mossa
    u.push_str(&format!(
        "POSIZIONE PRIMA DELLA MOSSA (muove il {})\nFEN: {}\n{}\n(lettere maiuscole = Bianco, minuscole = Nero)\n",
        color_name(mover),
        req.fen,
        ascii_board(before.board())
    ));
    u.push_str(&format!(
        "Pezzi del Bianco: {}.\nPezzi del Nero: {}.\n",
        piece_list(before.board(), Color::White),
        piece_list(before.board(), Color::Black)
    ));
    u.push_str(&format!(
        "Materiale: Bianco {}, Nero {}.\n\n",
        material(before.board(), Color::White),
        material(before.board(), Color::Black)
    ));

    // Forze e debolezze dopo la mossa: è la posizione sulla scacchiera, da cui parte il piano.
    u.push_str("PUNTI DI FORZA E DEBOLEZZE DOPO LA MOSSA GIOCATA (calcolati dal programma)\n");
    for c in [Color::White, Color::Black] {
        let (s, w) = strengths_weaknesses(&after, c);
        u.push_str(&side_summary(c, &s, &w));
        u.push('\n');
    }
    u.push('\n');

    // Compito
    u.push_str("COMPITO\n");
    let label = annotation_label(&req.annotation);
    let explain = if req.book && !is_error {
        format!("Spiega in breve che {played_san} è una mossa di teoria e qual è la sua idea, usando solo i fatti forniti (sviluppo, centro, struttura dei pedoni, sicurezza del re).")
    } else if is_error {
        match &best_san {
            Some(b) => format!(
                "Spiega perché {played_san} è un {label}: che cosa concede secondo la variante di Stockfish dopo la mossa giocata, e perché {b} era migliore."
            ),
            None => format!("Spiega perché {played_san} è un {label}."),
        }
    } else if is_good {
        format!("Spiega perché {played_san} è una buona mossa e che cosa ottiene.")
    } else if played_is_best {
        format!("Spiega in breve l'idea di {played_san}, che è la mossa migliore.")
    } else {
        match &best_san {
            Some(b) => format!(
                "Commenta in breve {played_san}: è una mossa accettabile; accenna al fatto che Stockfish preferiva {b}."
            ),
            None => format!("Commenta in breve {played_san}."),
        }
    };
    u.push_str(&explain);
    u.push(' ');
    let s = color_name(student);
    let plan = if !student_moved && is_error {
        format!("Poi indica come il {s} può approfittarne: parti dalla variante di Stockfish dopo la mossa giocata e dai punti di forza e debolezze dopo la mossa.")
    } else {
        format!("Poi indica quale piano conviene al {s} da qui in avanti, in base ai punti di forza e alle debolezze di entrambi dopo la mossa.")
    };
    u.push_str(&plan);

    let level = if req.level == "advanced" {
        LEVEL_ADVANCED
    } else {
        LEVEL_BEGINNER
    };
    Ok(Prompt {
        system: format!("{SYSTEM_PROMPT}\n{level}"),
        user: u,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coach::types::{CoachGameInfo, CoachLine, CoachScore};

    fn request(white: Option<&str>, black: Option<&str>) -> CoachMoveRequest {
        let line = |uci: &[&str], cp: i32| CoachLine {
            uci_moves: uci.iter().map(|m| m.to_string()).collect(),
            score: CoachScore {
                cp: Some(cp),
                mate: None,
            },
        };
        CoachMoveRequest {
            fen: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".into(),
            move_uci: "e2e4".into(),
            best_lines: vec![line(&["e2e4", "e7e5"], 30)],
            reply_line: Some(line(&["e7e5"], 30)),
            annotation: String::new(),
            book: true,
            clock_seconds: None,
            game: CoachGameInfo {
                white: white.map(str::to_string),
                black: black.map(str::to_string),
                white_elo: Some(1200),
                black_elo: Some(1250),
                user_color: Some("white".into()),
                ..Default::default()
            },
            level: "beginner".into(),
        }
    }

    #[test]
    fn names_only_when_present() {
        let with = build_prompt(&request(Some("Luigik28"), Some("Rivale"))).unwrap();
        assert!(with
            .user
            .contains("Bianco: Luigik28 (1200). Nero: Rivale (1250)."));
        // Senza nomi (servizi cloud) restano gli Elo e nessun nome compare nel prompt.
        let without = build_prompt(&request(None, None)).unwrap();
        assert!(without.user.contains("Bianco: Elo 1200. Nero: Elo 1250."));
        assert!(!without.user.contains("Luigik28"));
    }
}
