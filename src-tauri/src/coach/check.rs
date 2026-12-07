//! Controllo delle risposte dell'AI (fork): segnala mosse, case e numeri che non compaiono nei
//! dati inviati, la notazione italiana dei pezzi (che i dati non usano), la seconda persona (le
//! risposte sono impersonali) e le ripetizioni.
//! Il confronto è con il solo messaggio dei dati, non con il system prompt: così si riconosce
//! anche un modello che ricopia l'esempio di stile.
//!
//! Serve per l'AI integrata (un modello piccolo sbaglia più spesso) e per valutare i modelli.

use std::collections::HashSet;

use lazy_regex::{regex, Regex};

/// Mosse in SAN con il pezzo o con una cattura di pedone (una spinta di pedone come "e4" non si
/// distingue da una casa e conta come casa).
fn san_re() -> &'static Regex {
    regex!(
        r"(?:O-O-O|O-O|\b[KQRBN][a-h]?[1-8]?x?[a-h][1-8](?:=[QRBN])?|\b[a-h]x[a-h][1-8](?:=[QRBN])?)[+#]?"
    )
}

fn square_re() -> &'static Regex {
    regex!(r"[a-h][1-8]")
}

/// Notazione italiana: C cavallo, A alfiere, D donna, T torre (R vale anche come torre inglese).
fn italian_re() -> &'static Regex {
    regex!(r"\b[CADT][a-h]?[1-8]?x?[a-h][1-8]\b")
}

/// Numeri con decimali e percentuali (gli interi, come i numeri delle mosse, non si controllano).
fn number_re() -> &'static Regex {
    regex!(r"\d+[.,]\d+\s?%?|\d+\s?%")
}

/// Temi tattici e strutturali: si possono nominare solo se compaiono nei dati. Gemma 12B non lo
/// fa mai (oltre 1.000 menzioni controllate), un modello piccolo li aggiunge a caso ("crea
/// un'inchiodatura" dove non c'è). Stessa tabella di `THEMES` in scripts/ai-locale/aitools.py.
fn themes() -> &'static [(&'static str, Regex)] {
    static THEMES: once_cell::sync::Lazy<Vec<(&'static str, Regex)>> =
        once_cell::sync::Lazy::new(|| {
            [
                ("inchiodatura", r"inchiod"),
                ("forchetta", r"forchett"),
                ("di scoperta", r"di scoperta"),
                ("matto", r"\bmatt[oi]\b"),
                ("pedone passato", r"pedon[ei] passat"),
                ("pedone isolato", r"pedon[ei] isolat"),
                ("pedoni sospesi", r"pedoni sospesi"),
                ("doppio attacco", r"doppio attacco"),
                ("infilata", r"infilat"),
                ("traversa", r"traversa"),
                ("in presa", r"in presa"),
                ("arrocco", r"arrocc"),
                ("colonna aperta", r"colonn[ae] (?:[a-h] )?(?:semi)?apert"),
                ("avamposto", r"avampost"),
                ("coppia degli alfieri", r"coppia degli alfieri"),
                ("alfieri di colore contrario", r"colore contrario"),
                ("qualità", r"\bqualità\b"),
            ]
            .into_iter()
            .map(|(name, rx)| (name, Regex::new(&format!("(?i){rx}")).unwrap()))
            .collect()
        });
    &THEMES
}

/// Seconda persona: le risposte sono impersonali ("è una mossa sbagliata", non "hai sbagliato").
/// Stessa espressione di `SECOND_PERSON` in scripts/ai-locale/aitools.py ("sei" manca perché è
/// anche un numero).
fn second_person_re() -> &'static Regex {
    regex!(r"(?i)\b(tu|tuo|tua|tuoi|tue|te|ti|hai|devi|puoi|dovresti|potresti|avresti|eri|avevi)\b")
}

fn normalize_number(s: &str) -> String {
    s.replace(',', ".").replace(' ', "")
}

/// Case isolate: non fanno parte di una parola o di una mossa (per esempio "in e4", non "Nxe4").
fn lone_squares(text: &str) -> Vec<String> {
    let b = text.as_bytes();
    square_re()
        .find_iter(text)
        .filter(|m| {
            let before = m.start().checked_sub(1).map(|i| b[i]);
            let after = b.get(m.end()).copied();
            !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == b'x' || c == b'=')
                && !after.is_some_and(|c| c.is_ascii_alphanumeric())
        })
        .map(|m| m.as_str().to_string())
        .collect()
}

fn strip_check(s: &str) -> &str {
    s.trim_end_matches(['+', '#'])
}

/// Le spiegazioni vere hanno almeno 35 parole: sotto le 20 il modello si è fermato o inceppato.
const MIN_WORDS: usize = 20;

/// Lo stesso simbolo 5 volte di fila (per esempio "Bxh7+++++"): il modello si è inceppato.
fn repeated_symbols(answer: &str) -> bool {
    let mut prev = None;
    let mut run = 0;
    for c in answer.chars() {
        if Some(c) == prev {
            run += 1;
        } else {
            prev = Some(c);
            run = 1;
        }
        if run >= 5 && !c.is_alphanumeric() && !c.is_whitespace() {
            return true;
        }
    }
    false
}

/// Problemi della risposta rispetto ai dati, uno per elemento (senza ripetizioni).
pub fn check(data: &str, answer: &str) -> Vec<String> {
    let moves: HashSet<&str> = san_re()
        .find_iter(data)
        .map(|m| strip_check(m.as_str()))
        .collect();
    let squares: HashSet<&str> = square_re().find_iter(data).map(|m| m.as_str()).collect();
    let numbers: HashSet<String> = number_re()
        .find_iter(data)
        .map(|m| normalize_number(m.as_str()))
        .collect();
    let mut issues: Vec<String> = Vec::new();
    let mut push = |s: String| {
        if !issues.contains(&s) {
            issues.push(s);
        }
    };
    for m in italian_re().find_iter(answer) {
        push(format!("notazione italiana: {}", m.as_str()));
    }
    for m in san_re().find_iter(answer) {
        let mv = strip_check(m.as_str());
        if !moves.contains(mv) {
            push(format!("mossa non nei dati: {mv}"));
        }
    }
    for sq in lone_squares(answer) {
        if !squares.contains(sq.as_str()) {
            push(format!("casa non nei dati: {sq}"));
        }
    }
    for m in number_re().find_iter(answer) {
        let n = normalize_number(m.as_str());
        if !numbers.contains(&n) {
            push(format!("numero non nei dati: {}", m.as_str().trim()));
        }
    }
    for (name, rx) in themes() {
        if rx.is_match(answer) && !rx.is_match(data) {
            push(format!("tema non nei dati: {name}"));
        }
    }
    if let Some(m) = second_person_re().find(answer) {
        push(format!("seconda persona: {}", m.as_str().to_lowercase()));
    }
    if repeated_symbols(answer) {
        push("caratteri ripetuti".to_string());
    }
    if answer.split_whitespace().count() < MIN_WORDS {
        push("risposta troppo breve".to_string());
    }
    issues
}

/// Quota di gruppi di 4 parole ripetuti: oltre 0,2 il testo gira in tondo.
pub fn repetition(answer: &str) -> f64 {
    let words: Vec<String> = answer
        .split_whitespace()
        .map(|w| w.to_lowercase())
        .collect();
    if words.len() < 8 {
        return 0.0;
    }
    let grams: Vec<String> = words.windows(4).map(|w| w.join(" ")).collect();
    let unique: HashSet<&String> = grams.iter().collect();
    1.0 - unique.len() as f64 / grams.len() as f64
}

/// Gravità di una risposta per scegliere tra due tentativi: problemi, più una penalità per le
/// ripetizioni. La seconda persona non conta: scacchi-v2 è allenato su risposte che danno del tu
/// e un secondo tentativo darebbe di nuovo del tu, raddoppiando solo i tempi.
pub fn badness(data: &str, answer: &str) -> f64 {
    let issues = check(data, answer)
        .iter()
        .filter(|i| !i.starts_with("seconda persona"))
        .count();
    issues as f64 + if repetition(answer) > 0.2 { 3.0 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA: &str = "MOSSA DA SPIEGARE\n16. Ne3, il cavallo va da c4 a e3.\n\
        Prima della mossa: -1.49. Dopo: -8.08.\nMOSSA MIGLIORE: 16. Qc2.\n\
        Variante: 16. Qc2 dxc4 17. Qxc4 Qe7. Risposta: 16... Bxf5+ 17. Nxf5 O-O.\n\
        Partite perse: 35%.";

    /// Problemi di contenuto, senza "risposta troppo breve" (le frasi di prova sono brevi).
    fn content(data: &str, answer: &str) -> Vec<String> {
        check(data, answer)
            .into_iter()
            .filter(|i| i != "risposta troppo breve")
            .collect()
    }

    #[test]
    fn faithful_answer_has_no_issues() {
        let a = "16. Ne3 lascia la donna in f5: dopo 16... Bxf5 il Bianco la perde. \
                 Era meglio 16. Qc2, poi dxc4 e Qxc4. Il cavallo in c4 era attaccato. \
                 Il 35 % delle partite è perso, valutazione -1,49.";
        assert_eq!(check(DATA, a), Vec::<String>::new());
    }

    #[test]
    fn invented_moves_squares_and_numbers_are_found() {
        let a = "Era meglio 16. Nd5 e poi Cf3; il pedone in h7 cade e la valutazione è 2,5.";
        let issues = check(DATA, a);
        assert!(issues.contains(&"mossa non nei dati: Nd5".to_string()));
        assert!(issues.contains(&"notazione italiana: Cf3".to_string()));
        assert!(issues.contains(&"casa non nei dati: h7".to_string()));
        assert!(issues.contains(&"numero non nei dati: 2,5".to_string()));
    }

    #[test]
    fn check_signs_and_castling_are_tolerated() {
        assert!(content(DATA, "Dopo 16... Bxf5 e O-O il Nero sta meglio.").is_empty());
        assert!(check(DATA, "Arrocca con O-O-O.").contains(&"mossa non nei dati: O-O-O".into()));
    }

    #[test]
    fn squares_inside_moves_are_not_counted_twice() {
        // "dxc4" contiene c4 (nei dati) e non deve dare "casa non nei dati".
        assert!(lone_squares("dopo dxc4 e Qxc4").is_empty());
        assert_eq!(lone_squares("il pedone in e4."), vec!["e4"]);
    }

    #[test]
    fn stuck_answers_are_found() {
        let stuck = check(DATA, "hai giocato 16. Ne3+++++++++++");
        assert!(stuck.contains(&"caratteri ripetuti".to_string()));
        assert!(stuck.contains(&"risposta troppo breve".to_string()));
        // I puntini di sospensione non contano.
        assert!(!repeated_symbols("e poi... Qc2"));
    }

    #[test]
    fn themes_must_be_in_the_data() {
        let data = "FATTI TATTICI\n- dopo 16... Bxf5 il cavallo è inchiodato alla donna.";
        assert!(content(data, "Il cavallo resta inchiodato e lo perdi.").is_empty());
        let issues = check(data, "Crea una forchetta e poi una minaccia di matto.");
        assert!(issues.contains(&"tema non nei dati: forchetta".to_string()));
        assert!(issues.contains(&"tema non nei dati: matto".to_string()));
        // "matto" come parola intera: "mattone" non conta.
        assert!(content(data, "Un mattone.").is_empty());
    }

    #[test]
    fn second_person_is_found() {
        assert_eq!(
            content(DATA, "Con 16. Ne3 hai lasciato il cavallo."),
            vec!["seconda persona: hai".to_string()]
        );
        assert_eq!(
            content(DATA, "Il tuo piano è chiaro."),
            vec!["seconda persona: tuo".to_string()]
        );
        // Forma impersonale, e "sei" come numero.
        assert!(content(
            DATA,
            "16. Ne3 è una mossa sbagliata: conviene difendere sei pedoni."
        )
        .is_empty());
        // Parole che cominciano con le forme ("tutto", "tiene") non contano.
        assert!(content(DATA, "Tutto il lato di donna tiene.").is_empty());
        // Non fa rifare la risposta.
        let long = "16. Ne3 lascia la donna in f5 e dopo 16... Bxf5 il Bianco la perde: \
                    hai sbagliato perché era meglio 16. Qc2, poi dxc4 e Qxc4 con il cavallo difeso.";
        assert_eq!(badness(DATA, long), 0.0);
    }

    #[test]
    fn repetition_is_measured() {
        assert_eq!(repetition("una frase breve"), 0.0);
        let loop_text = "il bianco ha perso un alfiere ".repeat(6);
        assert!(repetition(&loop_text) > 0.5);
        let normal = "Con questa mossa il Bianco lascia il cavallo senza difesa e il Nero lo \
                      cattura subito, poi la posizione resta difficile ma si può ancora lottare.";
        assert!(repetition(normal) < 0.1);
    }
}
