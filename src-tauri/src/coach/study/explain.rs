//! Spiegazione dell'AI di un punto debole (Diagnosi punto 5).
//!
//! Come per il Coach: all'AI vanno solo fatti già calcolati (numeri dell'aspetto ed esempi dalle
//! partite, con la mossa giocata e la migliore secondo Stockfish), mai posizioni da valutare.
//! Gli esercizi consigliati li sceglie il codice; l'AI spiega il problema e perché quegli
//! esercizi aiutano.

use super::report::{StudyAspect, StudyExample};
use crate::coach::prompt::Prompt;

const SYSTEM_PROMPT: &str = "Sei un allenatore di scacchi che spiega in italiano i punti deboli di un giocatore.
Ricevi un punto debole trovato dal programma nelle partite del giocatore: numeri calcolati da Stockfish e dal programma, alcuni esempi e gli esercizi consigliati.

Regole obbligatorie:
- Usa solo i numeri, le mosse e i fatti presenti nei dati. Non inventare mosse, varianti o partite e non valutare posizioni.
- Scrivi le mosse esattamente come compaiono nei dati (notazione algebrica, per esempio Nxd4).
- Scrivi un solo paragrafo discorsivo di 4-6 frasi, al massimo 120 parole, senza titoli, elenchi, grassetto o simboli di formattazione.
- Scrivi in forma impersonale, con un tono incoraggiante ma concreto: non rivolgerti a chi legge e non dare del tu (niente «hai sbagliato», «devi», «le tue partite»). Scrivi per esempio «è una mossa sbagliata», «nelle partite analizzate», «conviene allenare».
Struttura, nell'ordine: (1) che cosa succede nelle partite, con i numeri principali; (2) perché costa punti, citando uno degli esempi; (3) come allenarsi, usando gli esercizi consigliati dei dati.";

/// Nome italiano di un tema tattico (chiavi dei puzzle di Lichess).
pub fn theme_it(key: &str) -> &str {
    match key {
        "fork" => "forchetta",
        "pin" => "inchiodatura",
        "hangingPiece" => "pezzo in presa",
        "discoveredAttack" => "attacco di scoperta",
        "promotion" => "promozione",
        "mate" => "matto",
        "backRankMate" => "matto sull'ultima traversa",
        "materialGain" => "guadagno di materiale",
        other => other,
    }
}

fn endgame_it(key: &str) -> &str {
    match key {
        "pawnEndgame" => "finali di pedoni",
        "rookEndgame" => "finali di torre",
        "queenEndgame" => "finali di donna",
        "bishopEndgame" => "finali di alfiere",
        "knightEndgame" => "finali di cavallo",
        "queenRookEndgame" => "finali di donna e torre",
        other => other,
    }
}

pub(super) fn phase_it(key: &str) -> &str {
    match key {
        "opening" => "apertura",
        "endgame" => "finale",
        _ => "mediogioco",
    }
}

/// Titolo dell'aspetto, in italiano (per il prompt).
pub fn title(a: &StudyAspect) -> String {
    title_of(&a.family, a.arg.as_deref())
}

/// Titolo di un aspetto da famiglia e argomento.
pub fn title_of(family: &str, arg: Option<&str>) -> String {
    let arg = arg.unwrap_or("");
    match family {
        "missed" => format!("occasioni tattiche mancate: {}", theme_it(arg)),
        "allowed" => format!("tattiche concesse all'avversario: {}", theme_it(arg)),
        "unpunished" => "errori dell'avversario non puniti".into(),
        "time" => "errori in zeitnot (meno del 10% del tempo iniziale)".into(),
        "conversion" => "conversione del vantaggio (errori in posizione di vantaggio)".into(),
        "defense" => "difesa nelle posizioni peggiori".into(),
        "phase" => format!("errori nella fase di {}", phase_it(arg)),
        "endgame" => endgame_it(arg).to_string(),
        "opening" => format!("le prime mosse dopo l'uscita dalla teoria nell'apertura {arg}"),
        other => other.to_string(),
    }
}

/// Esercizi consigliati, scelti dal codice secondo l'aspetto.
pub fn training(a: &StudyAspect) -> Vec<String> {
    let arg = a.arg.as_deref().unwrap_or("");
    let review = "Riprendere gli esempi dalla posizione prima della mossa e cercare la mossa migliore prima di guardarla.".to_string();
    match a.family.as_str() {
        "missed" => vec![
            format!("Puzzle a tema «{}» nella sezione Puzzle dell'app.", theme_it(arg)),
            "Prima di ogni mossa, controllare scacchi, catture e minacce.".into(),
            review,
        ],
        "allowed" => vec![
            "Prima di muovere, chiedersi quali pezzi restano senza difesa e che cosa può fare l'avversario dopo la mossa.".into(),
            format!("Puzzle a tema «{}»: servono a riconoscere lo schema anche quando lo usa l'avversario.", theme_it(arg)),
            review,
        ],
        "unpunished" => vec![
            "Dopo ogni mossa dell'avversario, chiedersi che cosa ha cambiato: che cosa minaccia e che cosa ha lasciato indifeso.".into(),
            "Puzzle a tema «pezzo in presa» nella sezione Puzzle dell'app.".into(),
            review,
        ],
        "time" => vec![
            "Giocare più velocemente le mosse di apertura conosciute, per tenere tempo per il mediogioco.".into(),
            "Nelle posizioni semplici, scegliere una mossa sicura senza calcolare tutto.".into(),
            "Ogni tanto giocare a una cadenza più lenta per abituarsi a dividere il tempo.".into(),
        ],
        "conversion" => vec![
            "In vantaggio, cambiare i pezzi e semplificare la posizione.".into(),
            "Prima di ogni mossa, controllare il controgioco dell'avversario: le sue minacce contano più del proprio attacco.".into(),
            "Rigiocare contro il motore le posizioni vinte degli esempi fino a vincerle.".into(),
        ],
        "defense" => vec![
            "Nelle posizioni peggiori, cercare il controgioco attivo e le complicazioni invece di aspettare.".into(),
            "Evitare gli scambi che semplificano a favore dell'avversario.".into(),
            "Rigiocare contro il motore le posizioni degli esempi cercando di resistere.".into(),
        ],
        "phase" if arg == "opening" => vec![
            "Ripassare le aperture del repertorio fino al punto di uscita dalla teoria.".into(),
            "Nelle prime mosse, seguire i principi: sviluppo, centro e sicurezza del re.".into(),
            review,
        ],
        "phase" if arg == "endgame" => vec![
            "Studiare i finali di base: re attivo, pedoni passati, torri dietro ai pedoni.".into(),
            "Rigiocare contro il motore le posizioni di finale degli esempi.".into(),
            review,
        ],
        "phase" => vec![
            "Puzzle misti nella sezione Puzzle dell'app, per allenare la tattica del mediogioco.".into(),
            "Prima di ogni mossa, controllare scacchi, catture e minacce.".into(),
            review,
        ],
        "endgame" => vec![
            format!("Studiare i principi dei {}.", endgame_it(arg)),
            "Rigiocare contro il motore le posizioni degli esempi.".into(),
            review,
        ],
        "opening" => vec![
            format!("Ripassare le linee dell'apertura {arg} e le idee del mediogioco che ne nascono."),
            "Guardare negli esempi dove finisce la teoria e studiare le mosse principali in quel punto.".into(),
            "Usare la modalità pratica di En Croissant per memorizzare le linee del repertorio.".into(),
        ],
        _ => vec![review],
    }
}

/// Versione del prompt nella firma: cambiandola si rigenerano le spiegazioni salvate
/// (2: forma impersonale).
const PROMPT_VERSION: u32 = 2;

/// Firma dei dati: se non cambia, la spiegazione salvata vale ancora.
pub fn signature(a: &StudyAspect, games: u32) -> String {
    let examples: Vec<String> = a
        .examples
        .iter()
        .map(|e| format!("{}#{}#{}", e.db, e.game_id, e.ply))
        .collect();
    format!(
        "v{PROMPT_VERSION}|{games}|{}|{}|{:.0}|{}",
        a.occasions,
        a.errors,
        a.cost,
        examples.join(",")
    )
}

/// Numero con un decimale e la virgola italiana ("0,6").
pub(super) fn one_decimal(x: f64) -> String {
    format!("{x:.1}").replace('.', ",")
}

/// "6. Nf3" o "6... Nf6" dal numero di semimossa.
pub(super) fn numbered(ply: u32, san: &str) -> String {
    let n = ply.div_ceil(2);
    if ply % 2 == 1 {
        format!("{n}. {san}")
    } else {
        format!("{n}... {san}")
    }
}

pub(super) fn date_it(date: &str) -> String {
    let parts: Vec<&str> = date.split('.').collect();
    match parts.as_slice() {
        [y, m, d] => format!("{d}/{m}/{y}"),
        _ => date.to_string(),
    }
}

pub(super) fn example_line(i: usize, e: &StudyExample) -> String {
    let mut s = format!("{}. ", i + 1);
    match &e.date {
        Some(d) => s.push_str(&format!("Partita del {}", date_it(d))),
        None => s.push_str("Partita"),
    }
    if let Some(o) = &e.opening {
        s.push_str(&format!(" ({o})"));
    }
    s.push_str(&format!(": mossa giocata {}", numbered(e.ply, &e.san)));
    if let Some(best) = &e.best_san {
        s.push_str(&format!(
            ", la mossa migliore era {}",
            numbered(e.ply, best)
        ));
    }
    s.push_str(&format!(
        ". Probabilità di vittoria persa: {:.0} punti. Fase: {}. ",
        e.loss,
        phase_it(&e.phase)
    ));
    s.push_str(match e.situation.as_str() {
        "winning" => "Il giocatore era in vantaggio.",
        "losing" => "Il giocatore era in svantaggio.",
        _ => "La posizione era pari.",
    });
    if let Some(c) = e.clock {
        s.push_str(&format!(" Tempo rimasto: {:.0} secondi.", c));
    }
    s
}

pub fn build_prompt(a: &StudyAspect, games: u32) -> Prompt {
    let mut u = String::new();
    u.push_str(&format!("PUNTO DEBOLE: {}.\n\n", title(a)));
    u.push_str(&facts(a, games));
    u.push_str("ESERCIZI CONSIGLIATI (scelti dal programma)\n");
    for t in training(a) {
        u.push_str(&format!("- {t}\n"));
    }
    u.push_str("\nCOMPITO\nSpiega questo punto debole seguendo la struttura indicata.");
    Prompt {
        system: SYSTEM_PROMPT.to_string(),
        user: u,
    }
}

/// Numeri ed esempi di un aspetto, in testo (anche per la Lezione).
pub(super) fn facts(a: &StudyAspect, games: u32) -> String {
    let mut u = String::new();
    u.push_str(&format!(
        "DATI (calcolati dal programma su {games} partite del giocatore)\n"
    ));
    let pct = |n: u32, d: u32| {
        if d == 0 {
            0.0
        } else {
            100.0 * n as f64 / d as f64
        }
    };
    match a.family.as_str() {
        "missed" => u.push_str(&format!(
            "- Occasioni: {}; mancate: {} ({:.0}%).\n",
            a.occasions,
            a.errors,
            pct(a.errors, a.occasions)
        )),
        "allowed" => u.push_str(&format!(
            "- Errori che hanno concesso questo tema all'avversario: {} su {} mosse (uno ogni {:.0} mosse).\n",
            a.errors,
            a.occasions,
            a.occasions as f64 / a.errors.max(1) as f64
        )),
        "unpunished" => u.push_str(&format!(
            "- Errori dell'avversario: {}; non puniti: {} ({:.0}%).\n",
            a.occasions,
            a.errors,
            pct(a.errors, a.occasions)
        )),
        _ => {
            u.push_str(&format!(
                "- Mosse: {}; imprecisioni o errori: {} ({:.0}%).\n",
                a.occasions,
                a.errors,
                pct(a.errors, a.occasions)
            ));
            if let Some(b) = a.baseline {
                u.push_str(&format!(
                    "- Per confronto, nelle altre mosse le imprecisioni o gli errori sono il {:.0}%.\n",
                    100.0 * b
                ));
            }
        }
    }
    if let Some(t) = a.thrown_games {
        u.push_str(&format!(
            "- Partite in cui il giocatore ha raggiunto un vantaggio netto (almeno il 75% di probabilità di vittoria) senza vincere: {t} su {games} ({:.0}%).\n",
            pct(t, games)
        ));
    }
    u.push_str(&format!(
        "- Probabilità di vittoria persa per questo motivo: in media {} punti a partita (100 punti equivalgono a una partita intera).\n\n",
        one_decimal(a.cost / games.max(1) as f64)
    ));
    if !a.examples.is_empty() {
        u.push_str("ESEMPI DALLE PARTITE (i più costosi)\n");
        for (i, e) in a.examples.iter().enumerate() {
            u.push_str(&example_line(i, e));
            u.push('\n');
        }
        u.push('\n');
    }
    u
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aspect() -> StudyAspect {
        StudyAspect {
            key: "missed:fork".into(),
            family: "missed".into(),
            arg: Some("fork".into()),
            occasions: 12,
            errors: 7,
            cost: 245.4,
            baseline: None,
            weakness: true,
            examples: vec![StudyExample {
                db: "db".into(),
                game_id: 5,
                ply: 24,
                san: "Rd1".into(),
                best_san: Some("Nc7+".into()),
                loss: 38.2,
                date: Some("2026.11.12".into()),
                opening: Some("Italian Game".into()),
                phase: "middlegame".into(),
                situation: "equal".into(),
                clock: Some(41.0),
            }],
            thrown_games: None,
            explanation: None,
            knowledge: None,
            lesson: None,
        }
    }

    #[test]
    fn prompt_contains_only_computed_facts() {
        let p = build_prompt(&aspect(), 400);
        assert!(p
            .user
            .contains("PUNTO DEBOLE: occasioni tattiche mancate: forchetta."));
        assert!(p.user.contains("Occasioni: 12; mancate: 7 (58%)."));
        assert!(p.user.contains("in media 0,6 punti a partita"));
        assert!(p.user.contains(
            "Partita del 12/11/2026 (Italian Game): mossa giocata 12... Rd1, la mossa migliore era 12... Nc7+"
        ));
        assert!(p.user.contains("Tempo rimasto: 41 secondi."));
        assert!(p.user.contains("Puzzle a tema «forchetta»"));
        // Nessuna FEN né nome di giocatore nel prompt.
        assert!(!p.user.contains("/8/"));
    }

    #[test]
    fn signature_changes_with_the_data() {
        let a = aspect();
        let mut b = a.clone();
        b.errors += 1;
        assert_ne!(signature(&a, 400), signature(&b, 400));
        assert_ne!(signature(&a, 400), signature(&a, 401));
        assert_eq!(signature(&a, 400), signature(&a.clone(), 400));
    }
}
