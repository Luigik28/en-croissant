//! Prompt della Lezione: l'AI spiega un argomento partendo dalla base di conoscenza (testi del
//! fork e note personali), dai numeri delle partite e da esempi con la linea migliore di
//! Stockfish. Come nella Diagnosi: niente FEN, niente nomi, nessuna mossa che non sia nei dati.
//! La firma è un hash del prompt: la lezione salvata vale finché i fatti non cambiano.

use super::explain::{date_it, facts, numbered, one_decimal, title, title_of, training};
use super::knowledge::{self, Knowledge};
use super::lesson::{LessonGroup, OpeningLesson};
use super::report::{StudyAspect, StudyExample};
use crate::coach::prompt::Prompt;

const SYSTEM_LESSON: &str = "Sei un allenatore di scacchi che scrive una breve lezione in italiano.
Ricevi un argomento (tema tattico, struttura di pedoni, squilibrio di materiale, tipo di finale o aspetto del gioco), il testo della base di conoscenza con le idee generali, eventuali note personali del giocatore, i numeri delle sue partite calcolati dal programma e alcuni esempi con la mossa giocata e la linea migliore secondo Stockfish.

Regole obbligatorie:
- Usa solo le idee della base di conoscenza e delle note, i numeri e le mosse presenti nei dati. Non inventare mosse, varianti, partite o nomi e non valutare posizioni.
- Scrivi le mosse esattamente come compaiono nei dati (notazione algebrica, per esempio Nxd4).
- Scrivi due paragrafi discorsivi, in tutto al massimo 180 parole, senza titoli, elenchi, grassetto o simboli di formattazione.
- Scrivi in forma impersonale, con un tono incoraggiante ma concreto: non rivolgerti a chi legge e non dare del tu (niente «hai sbagliato», «devi», «le tue partite»). Scrivi per esempio «è una mossa sbagliata», «nelle partite analizzate», «conviene allenare».
- Quando la base di conoscenza descrive i due lati (chi ha la struttura e chi gioca contro), usa solo le idee del lato del giocatore indicato nei dati.
Primo paragrafo: le idee chiave dell'argomento prese dalla base di conoscenza, legate a quello che succede nelle partite analizzate, con i numeri principali. Secondo paragrafo: che cosa fare di diverso, partendo da uno degli esempi, e due o tre regole pratiche da ricordare durante la partita.";

const SYSTEM_OPENING: &str = "Sei un allenatore di scacchi che spiega in italiano un'apertura del repertorio di un giocatore.
Ricevi il nome e il codice ECO dell'apertura, i risultati del giocatore calcolati dal programma, i punti in cui esce dalla teoria con le mosse giocate e quelle di teoria (dall'elenco delle aperture del programma), la struttura di pedoni che nasce più spesso con le sue idee generali ed eventuali note personali.

Regole obbligatorie:
- Usa solo le mosse, i nomi e i fatti presenti nei dati: non citare a memoria altre varianti, mosse o partite e non valutare posizioni.
- Le mosse di teoria vengono da un elenco di linee con un nome: una mossa giocata che non è nell'elenco non è per forza un errore. Per giudicarla usa solo il giudizio di Stockfish riportato nei dati.
- Scrivi le mosse esattamente come compaiono nei dati (notazione algebrica).
- Scrivi due paragrafi discorsivi, in tutto al massimo 180 parole, senza titoli, elenchi, grassetto o simboli di formattazione.
- Scrivi in forma impersonale, con un tono incoraggiante ma concreto: non rivolgerti a chi legge e non dare del tu (niente «hai sbagliato», «devi», «le tue partite»). Scrivi per esempio «è una mossa sbagliata», «nelle partite analizzate», «conviene allenare».
Primo paragrafo: com'è andata l'apertura, con i numeri, e dove esce dalla teoria, confrontando le mosse giocate con quelle di teoria. Secondo paragrafo: che cosa studiare, usando la struttura e le note se ci sono, e gli esercizi consigliati dei dati.";

/// Hash FNV-1a del prompt, come firma dei dati.
pub fn signature(p: &Prompt) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in p.system.bytes().chain(p.user.bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Linea numerata dalla semimossa `ply`: "12... Nc7+ 13. Kf1 Nxa8".
fn numbered_line(ply: u32, sans: &[String]) -> String {
    let mut out = Vec::new();
    for (i, san) in sans.iter().enumerate() {
        let p = ply + i as u32;
        if i == 0 || p % 2 == 1 {
            out.push(numbered(p, san));
        } else {
            out.push(san.clone());
        }
    }
    out.join(" ")
}

fn knowledge_block(u: &mut String, k: Option<Knowledge>, note: Option<&str>) {
    if let Some(k) = k {
        u.push_str(&format!("BASE DI CONOSCENZA ({})\n{}\n\n", k.title, k.text));
    }
    if let Some(n) = note {
        u.push_str(&format!("NOTE PERSONALI DEL GIOCATORE\n{n}\n\n"));
    }
}

/// Esempi con la linea migliore dell'archivio delle analisi, se c'è.
fn examples_block(u: &mut String, examples: &[StudyExample], lines: &[Option<Vec<String>>]) {
    if examples.is_empty() {
        return;
    }
    u.push_str("ESEMPI DALLE PARTITE\n");
    for (i, e) in examples.iter().enumerate() {
        let mut s = format!("{}. ", i + 1);
        match &e.date {
            Some(d) => s.push_str(&format!("Partita del {}", date_it(d))),
            None => s.push_str("Partita"),
        }
        if let Some(o) = &e.opening {
            s.push_str(&format!(" ({o})"));
        }
        s.push_str(&format!(
            ": mossa giocata {}, con {:.0} punti di probabilità di vittoria persi",
            numbered(e.ply, &e.san),
            e.loss
        ));
        match lines
            .get(i)
            .and_then(|l| l.as_ref())
            .filter(|l| !l.is_empty())
        {
            Some(line) => s.push_str(&format!(
                "; linea migliore secondo Stockfish: {}",
                numbered_line(e.ply, line)
            )),
            None => {
                if let Some(best) = &e.best_san {
                    s.push_str(&format!(
                        "; la mossa migliore era {}",
                        numbered(e.ply, best)
                    ));
                }
            }
        }
        s.push('.');
        u.push_str(&s);
        u.push('\n');
    }
    u.push('\n');
}

/// Testo della base di conoscenza per un aspetto della diagnosi.
pub fn aspect_knowledge(a: &StudyAspect) -> Option<Knowledge> {
    let arg = a.arg.as_deref().unwrap_or("");
    match a.family.as_str() {
        "missed" | "allowed" => knowledge::lookup("theme", arg),
        "endgame" => knowledge::lookup("endgame", arg),
        "unpunished" | "time" | "conversion" | "defense" | "opening" => {
            knowledge::lookup("aspect", &a.family)
        }
        _ => None,
    }
}

/// Lezione su un punto debole della diagnosi.
pub fn aspect_prompt(a: &StudyAspect, games: u32, lines: &[Option<Vec<String>>]) -> Prompt {
    let mut u = format!("ARGOMENTO DELLA LEZIONE: {}.\n\n", title(a));
    knowledge_block(&mut u, aspect_knowledge(a), None);
    // Numeri dell'aspetto (senza gli esempi: qui hanno la linea migliore).
    let mut no_examples = a.clone();
    no_examples.examples.clear();
    u.push_str(&facts(&no_examples, games));
    examples_block(&mut u, &a.examples, lines);
    u.push_str("ESERCIZI CONSIGLIATI (scelti dal programma)\n");
    for t in training(a) {
        u.push_str(&format!("- {t}\n"));
    }
    u.push_str("\nCOMPITO\nTieni la lezione seguendo la struttura indicata.");
    Prompt {
        system: SYSTEM_LESSON.to_string(),
        user: u,
    }
}

/// Da che parte sta il giocatore, quando l'argomento ha due lati.
fn side_hint(family: &str, arg: &str) -> Option<&'static str> {
    let own = knowledge::side(arg)?;
    Some(match (family, knowledge::base(arg), own) {
        ("structure", _, true) => "Nelle partite del giocatore questa struttura è sua: valgono le idee di chi la ha, non quelle di chi gioca contro.",
        ("structure", _, false) => "Nelle partite del giocatore questa struttura è dell'avversario: valgono le idee di chi gioca contro.",
        (_, "bishopPair", true) => "Il giocatore ha la coppia degli alfieri: valgono le idee di chi la ha.",
        (_, "bishopPair", false) => "La coppia degli alfieri ce l'ha l'avversario: valgono le idee di chi gioca contro.",
        (_, "exchange", true) => "Il giocatore ha la torre contro il pezzo minore dell'avversario.",
        (_, "exchange", false) => "Il giocatore ha il pezzo minore contro la torre dell'avversario.",
        (_, "bishopVsKnight", true) => "Il giocatore ha l'alfiere, l'avversario il cavallo.",
        (_, "bishopVsKnight", false) => "Il giocatore ha il cavallo, l'avversario l'alfiere.",
        _ => return None,
    })
}

fn family_it(family: &str) -> &'static str {
    match family {
        "structure" => "struttura di pedoni del mediogioco",
        "imbalance" => "squilibrio di materiale",
        _ => "tipo di finale",
    }
}

/// Lezione su un gruppo di partite (struttura, squilibrio o finale).
pub fn group_prompt(
    g: &LessonGroup,
    total: u32,
    overall: f64,
    lines: &[Option<Vec<String>>],
) -> Prompt {
    let mut u = format!(
        "ARGOMENTO DELLA LEZIONE: {} ({}).\n\n",
        g.title,
        family_it(&g.family)
    );
    if let Some(hint) = side_hint(&g.family, &g.arg) {
        u.push_str(&format!("LATO DEL GIOCATORE: {hint}\n\n"));
    }
    knowledge_block(
        &mut u,
        knowledge::lookup(&g.family, &g.arg),
        g.note.as_deref(),
    );
    u.push_str(&format!(
        "DATI (calcolati dal programma su {total} partite del giocatore)\n"
    ));
    u.push_str(&format!(
        "- Partite con questo argomento: {} ({} vinte, {} patte, {} perse): {:.0}% dei punti, contro il {:.0}% di media.\n",
        g.games, g.wins, g.draws, g.losses, g.score, overall
    ));
    let rate = if g.moves > 0 {
        100.0 * g.errors as f64 / g.moves as f64
    } else {
        0.0
    };
    u.push_str(&format!(
        "- Mosse in queste posizioni: {}; imprecisioni o errori: {} ({:.0}%)",
        g.moves, g.errors, rate
    ));
    match g.baseline {
        Some(b) => u.push_str(&format!(
            ", contro il {:.0}% nelle altre posizioni.\n",
            100.0 * b
        )),
        None => u.push_str(".\n"),
    }
    u.push_str(&format!(
        "- Probabilità di vittoria persa in questi errori: in media {} punti a partita (100 punti equivalgono a una partita intera).\n\n",
        one_decimal(g.cost / g.games.max(1) as f64)
    ));
    examples_block(&mut u, &g.examples, lines);
    u.push_str("ESERCIZI CONSIGLIATI (scelti dal programma)\n");
    u.push_str("- Riprendere gli esempi dalla posizione prima della mossa sbagliata, nella sezione Esercizio del piano di studi.\n");
    u.push_str(
        "- Rigiocare contro Stockfish le posizioni degli esempi applicando le idee della lezione.\n",
    );
    u.push_str("\nCOMPITO\nTieni la lezione seguendo la struttura indicata.");
    Prompt {
        system: SYSTEM_LESSON.to_string(),
        user: u,
    }
}

/// Lezione su un'apertura del repertorio.
pub fn opening_prompt(o: &OpeningLesson, total: u32, overall: f64, avg_exit: f64) -> Prompt {
    let color = if o.color == "w" { "Bianco" } else { "Nero" };
    let mut u = format!("APERTURA: {}", o.family);
    if let Some(eco) = &o.eco {
        u.push_str(&format!(" (ECO {eco})"));
    }
    u.push_str(&format!(
        ", nel repertorio del giocatore con il {color}.\n\n"
    ));
    if let Some(n) = &o.note {
        u.push_str(&format!("NOTE PERSONALI DEL GIOCATORE\n{n}\n\n"));
    }
    u.push_str(&format!(
        "DATI (calcolati dal programma: l'apertura compare in {} delle {total} partite del giocatore)\n",
        o.games
    ));
    u.push_str(&format!(
        "- Risultati in questa apertura: {} vinte, {} patte, {} perse: {:.0}% dei punti, contro il {:.0}% di media in tutte le partite.\n",
        o.wins, o.draws, o.losses, o.score, overall
    ));
    u.push_str(&format!(
        "- Di solito la teoria finisce intorno alla mossa {:.0} (nelle altre aperture intorno alla mossa {:.0}); è il giocatore a uscire per primo in {} partite su {}.\n",
        o.avg_exit_move.round(),
        avg_exit.round(),
        o.user_exits,
        o.games
    ));
    u.push_str(&format!(
        "- Nelle prime 10 mosse dopo la teoria: {} imprecisioni o errori, in media {} punti di probabilità di vittoria persi a partita.\n\n",
        o.errors,
        one_decimal(o.cost / o.games.max(1) as f64)
    ));
    if !o.exits.is_empty() {
        u.push_str("PUNTI DI USCITA DALLA TEORIA PIÙ FREQUENTI\n");
        for (i, e) in o.exits.iter().take(2).enumerate() {
            let line = numbered_line(1, &e.line);
            let ply = e.line.len() as u32 + 1;
            let who = if e.by_user {
                "il giocatore"
            } else {
                "l'avversario"
            };
            let played: Vec<String> = e
                .played
                .iter()
                .map(|p| {
                    let verdict = match p.loss {
                        Some(l) if l <= 2.0 => ", secondo Stockfish una buona mossa".to_string(),
                        Some(l) => format!(
                            ", secondo Stockfish perde in media {l:.0} punti di probabilità di vittoria"
                        ),
                        None => String::new(),
                    };
                    format!(
                        "{} ({} partite, {:.0}% dei punti{verdict})",
                        numbered(ply, &p.san),
                        p.games,
                        p.score
                    )
                })
                .collect();
            u.push_str(&format!(
                "{}. Dopo {} ({} partite) esce dalla teoria {}: mosse giocate {}.",
                i + 1,
                if line.is_empty() {
                    "l'inizio".to_string()
                } else {
                    line
                },
                e.games,
                who,
                played.join(", ")
            ));
            if e.theory.is_empty() {
                u.push_str(" L'elenco delle aperture non ha altre mosse in questo punto.\n");
            } else {
                let theory: Vec<String> = e
                    .theory
                    .iter()
                    .map(|t| format!("{} ({})", numbered(ply, &t.san), t.name))
                    .collect();
                u.push_str(&format!(" Mosse di teoria: {}.\n", theory.join(", ")));
            }
        }
        u.push_str("Le mosse di teoria vengono dall'elenco delle aperture con un nome: non sono le uniche mosse buone.\n\n");
    }
    if let (Some(s), Some(t)) = (&o.structure, &o.structure_title) {
        if let Some(k) = knowledge::lookup("structure", s) {
            u.push_str(&format!(
                "STRUTTURA DI PEDONI PIÙ FREQUENTE NEL MEDIOGIOCO: {t}\n{}\n\n",
                k.text
            ));
        }
    }
    u.push_str("ESERCIZI CONSIGLIATI (scelti dal programma)\n");
    u.push_str("- Memorizzare le linee di teoria con il repertorio creato dal piano di studi, nella modalità pratica dell'app (ripetizione dilazionata).\n");
    u.push_str("- Giocare contro Stockfish a forza ridotta dalla fine della linea di teoria, per allenare il mediogioco che ne nasce.\n");
    u.push_str("\nCOMPITO\nSpiega l'apertura seguendo la struttura indicata.");
    Prompt {
        system: SYSTEM_OPENING.to_string(),
        user: u,
    }
}

const SYSTEM_VERIFY: &str = "Sei un allenatore di scacchi che commenta in italiano i progressi di un giocatore.
Ricevi il confronto calcolato dal programma tra due periodi di partite (prima e dopo una data), l'andamento dei punti deboli con il giudizio statistico del programma e i numeri dell'allenamento con gli esercizi.

Regole obbligatorie:
- Usa solo i numeri e i giudizi presenti nei dati. Un punto debole è migliorato o peggiorato solo se il giudizio del programma lo dice: \"stabile\" e \"pochi dati\" non sono cambiamenti.
- Non citare mosse, varianti o partite e non valutare posizioni.
- Scrivi un solo paragrafo discorsivo di 4-6 frasi, al massimo 130 parole, senza titoli, elenchi, grassetto o simboli di formattazione.
- Scrivi in forma impersonale, con un tono incoraggiante ma onesto: non rivolgerti a chi legge e non dare del tu (niente «hai sbagliato», «devi», «le tue partite»). Scrivi per esempio «è una mossa sbagliata», «nelle partite analizzate», «conviene allenare».
Struttura, nell'ordine: (1) com'è cambiato il gioco in generale tra i due periodi; (2) i punti deboli migliorati e quelli ancora da lavorare; (3) che cosa allenare adesso.";

fn verdict_it(v: &str) -> &'static str {
    match v {
        "better" => "migliorato",
        "worse" => "peggiorato",
        "same" => "stabile",
        _ => "pochi dati per giudicare",
    }
}

fn rate(errors: u32, occasions: u32) -> f64 {
    if occasions == 0 {
        0.0
    } else {
        100.0 * errors as f64 / occasions as f64
    }
}

fn overview_line(o: &super::report::StudyOverview) -> String {
    let decided = o.wins + o.draws + o.losses;
    let score = if decided == 0 {
        0.0
    } else {
        100.0 * (o.wins as f64 + 0.5 * o.draws as f64) / decided as f64
    };
    format!(
        "{:.0}% dei punti, {:.0} errori ogni 100 mosse, {} punti di probabilità di vittoria persi a partita, vantaggio buttato nel {:.0}% delle partite",
        score,
        rate(o.errors, o.moves),
        one_decimal(o.cost / o.games.max(1) as f64),
        rate(o.thrown, o.games)
    )
}

fn period_dates(p: &super::verify::VerifyPeriod) -> String {
    match (&p.from, &p.to) {
        (Some(a), Some(b)) => format!("dal {} al {}", date_it(a), date_it(b)),
        _ => "date sconosciute".into(),
    }
}

/// Commento dell'AI sui progressi (Verifica).
pub fn verify_prompt(v: &super::verify::StudyVerify) -> Prompt {
    let mut u = String::from("CONFRONTO TRA DUE PERIODI (calcolato dal programma)\n");
    u.push_str(&format!(
        "- Prima: {} partite ({}): {}.\n",
        v.before.overview.games,
        period_dates(&v.before),
        overview_line(&v.before.overview)
    ));
    u.push_str(&format!(
        "- Dopo: {} partite ({}): {}.\n\n",
        v.after.overview.games,
        period_dates(&v.after),
        overview_line(&v.after.overview)
    ));
    if !v.aspects.is_empty() {
        u.push_str("PUNTI DEBOLI (tasso di errore prima e dopo, giudizio del programma con un test statistico)\n");
        for a in &v.aspects {
            // Tattiche concesse: errori ogni 100 mosse; le altre: percentuale delle occasioni.
            let (before, after, unit) = if a.family == "allowed" {
                (
                    one_decimal(rate(a.before.errors, a.before.occasions)),
                    one_decimal(rate(a.after.errors, a.after.occasions)),
                    " ogni 100 mosse",
                )
            } else {
                (
                    format!("{:.0}%", rate(a.before.errors, a.before.occasions)),
                    format!("{:.0}%", rate(a.after.errors, a.after.occasions)),
                    "",
                )
            };
            u.push_str(&format!(
                "- {}: {before}{unit} prima, {after}{unit} dopo ({}); probabilità di vittoria persa a partita {} prima, {} dopo.\n",
                title_of(&a.family, a.arg.as_deref()),
                verdict_it(&a.verdict),
                one_decimal(a.before.cost / a.before.games.max(1) as f64),
                one_decimal(a.after.cost / a.after.games.max(1) as f64)
            ));
        }
        u.push('\n');
    }
    let t = &v.training;
    u.push_str(&format!(
        "ALLENAMENTO\n- Esercizi dalle posizioni delle partite: {} fatti su {}, {} tentativi in tutto, {} giusti all'ultimo tentativo, {} da non ripetere per ora.\n",
        t.practiced, t.exercises, t.reviews, t.last_correct, t.learned
    ));
    u.push_str("\nCOMPITO\nCommenta i progressi seguendo la struttura indicata.");
    Prompt {
        system: SYSTEM_VERIFY.to_string(),
        user: u,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coach::study::lesson::{ExitMove, OpeningExit, TheoryChoice};

    fn example() -> StudyExample {
        StudyExample {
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
            clock: None,
        }
    }

    #[test]
    fn group_prompt_uses_knowledge_numbers_and_lines() {
        let g = LessonGroup {
            key: "structure:iqp:own".into(),
            family: "structure".into(),
            arg: "iqp:own".into(),
            title: knowledge::group_title("structure", "iqp:own"),
            games: 12,
            wins: 3,
            draws: 2,
            losses: 7,
            score: 33.3,
            moves: 150,
            errors: 30,
            cost: 240.0,
            baseline: Some(0.12),
            weak: true,
            examples: vec![example()],
            knowledge: None,
            note: Some("Ricordati di non cambiare i cavalli.".into()),
            explanation: None,
        };
        let line = vec!["Nc7+".to_string(), "Kf8".into(), "Nxa8".into()];
        let p = group_prompt(&g, 400, 52.0, &[Some(line)]);
        assert!(p
            .user
            .contains("ARGOMENTO DELLA LEZIONE: Pedone isolato di donna (del giocatore)"));
        assert!(p
            .user
            .contains("BASE DI CONOSCENZA (Pedone isolato di donna)"));
        assert!(p.user.contains("Ricordati di non cambiare i cavalli."));
        assert!(p.user.contains("33% dei punti, contro il 52% di media"));
        assert!(p
            .user
            .contains("30 (20%), contro il 12% nelle altre posizioni"));
        assert!(p.user.contains("in media 20,0 punti a partita"));
        assert!(p
            .user
            .contains("linea migliore secondo Stockfish: 12... Nc7+ 13. Kf8 Nxa8"));
        assert!(!p.user.contains("/8/"));
        let again = group_prompt(&g, 400, 52.0, &[None]);
        assert_ne!(signature(&p), signature(&again));
    }

    #[test]
    fn verify_prompt_uses_verdicts() {
        use crate::coach::study::report::StudyOverview;
        use crate::coach::study::verify::{AspectTrend, StudyVerify, VerifyNumbers, VerifyPeriod};
        let o = |games, wins, errors, moves| StudyOverview {
            games,
            wins,
            draws: 0,
            losses: games - wins,
            thrown: 5,
            moves,
            errors,
            cost: 500.0,
        };
        let n = |occasions, errors| VerifyNumbers {
            occasions,
            errors,
            cost: 100.0,
            games: 50,
        };
        let v = StudyVerify {
            reference: Some("2026.11.01".into()),
            before: VerifyPeriod {
                from: Some("2026.10.01".into()),
                to: Some("2026.10.31".into()),
                overview: o(50, 20, 300, 1500),
            },
            after: VerifyPeriod {
                from: Some("2026.11.01".into()),
                to: Some("2026.11.29".into()),
                overview: o(50, 30, 200, 1500),
            },
            aspects: vec![AspectTrend {
                key: "missed:fork".into(),
                family: "missed".into(),
                arg: Some("fork".into()),
                before: n(40, 20),
                after: n(40, 8),
                verdict: "better".into(),
                weak_before: true,
                weak_after: false,
            }],
            blocks: vec![],
            training: Default::default(),
            explanation: None,
        };
        let p = verify_prompt(&v);
        assert!(p.user.contains("- Prima: 50 partite (dal 01/10/2026 al 31/10/2026): 40% dei punti, 20 errori ogni 100 mosse"));
        assert!(p.user.contains("- Dopo: 50 partite (dal 01/11/2026 al 29/11/2026): 60% dei punti, 13 errori ogni 100 mosse"));
        assert!(p
            .user
            .contains("occasioni tattiche mancate: forchetta: 50% prima, 20% dopo (migliorato)"));
    }

    #[test]
    fn opening_prompt_lists_exits_and_theory() {
        let o = OpeningLesson {
            key: "repertoire:b:French Defense".into(),
            color: "b".into(),
            family: "French Defense".into(),
            eco: Some("C02".into()),
            games: 9,
            wins: 2,
            draws: 1,
            losses: 6,
            score: 27.8,
            avg_exit_move: 4.2,
            user_exits: 7,
            errors: 11,
            cost: 90.0,
            reasons: vec!["lowScore".into()],
            weak: true,
            structure: Some("french:opp".into()),
            structure_title: Some(knowledge::group_title("structure", "french:opp")),
            exits: vec![OpeningExit {
                fen: String::new(),
                line: vec![
                    "e4".into(),
                    "e6".into(),
                    "d4".into(),
                    "d5".into(),
                    "e5".into(),
                ],
                games: 5,
                by_user: true,
                played: vec![ExitMove {
                    san: "Nc6".into(),
                    games: 4,
                    score: 25.0,
                    loss: Some(12.4),
                }],
                theory: vec![TheoryChoice {
                    san: "c5".into(),
                    eco: "C02".into(),
                    name: "French Defense: Advance Variation".into(),
                }],
                example_db: "db".into(),
                example_game: 1,
                example_date: None,
            }],
            note: None,
            explanation: None,
        };
        let p = opening_prompt(&o, 400, 50.0, 5.0);
        assert!(p.user.contains(
            "APERTURA: French Defense (ECO C02), nel repertorio del giocatore con il Nero."
        ));
        assert!(p.user.contains(
            "Dopo 1. e4 e6 2. d4 d5 3. e5 (5 partite) esce dalla teoria il giocatore: mosse giocate 3... Nc6 (4 partite, 25% dei punti, secondo Stockfish perde in media 12 punti di probabilità di vittoria)."
        ));
        assert!(p
            .user
            .contains("Mosse di teoria: 3... c5 (French Defense: Advance Variation)."));
        assert!(p.user.contains(
            "STRUTTURA DI PEDONI PIÙ FREQUENTE NEL MEDIOGIOCO: Catena francese (dell'avversario)"
        ));
        assert!(p
            .user
            .contains("intorno alla mossa 4 (nelle altre aperture intorno alla mossa 5)"));
        assert!(p.user.contains("l'apertura compare in 9 delle 400 partite"));
    }
}
