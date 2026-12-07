//! Base di conoscenza della Lezione: testi brevi in italiano su strutture di pedoni, squilibri,
//! finali, temi tattici e aspetti della diagnosi (principi generali, scritti per il fork), più le
//! **note personali** del giocatore in una cartella di file `.md`/`.txt`.
//!
//! È la parte "RAG" della Lezione: il codice sceglie i testi per chiave (niente ricerca
//! semantica) e li passa all'AI come fatti, insieme ai numeri delle partite. Per le aperture non
//! ci sono testi già pronti (decisione ancora aperta): valgono le note personali, il nome, l'ECO,
//! la teoria dell'elenco dell'app e la struttura riconosciuta dal codice.

use std::path::Path;

/// Testo della base di conoscenza.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Knowledge {
    pub title: &'static str,
    pub text: &'static str,
}

const fn k(title: &'static str, text: &'static str) -> Knowledge {
    Knowledge { title, text }
}

/// Testo per una chiave "famiglia:argomento" (per esempio "structure:iqp", "theme:fork");
/// il lato (`:own`, `:opp`) si ignora.
pub fn lookup(family: &str, arg: &str) -> Option<Knowledge> {
    let arg = base(arg);
    Some(match (family, arg) {
        ("structure", "iqp") => k(
            "Pedone isolato di donna",
            "Un pedone sulla colonna d senza pedoni amici sulle colonne c ed e. Chi lo ha ottiene spazio, case avanzate per i cavalli accanto al pedone e colonne semiaperte: deve giocare in modo attivo, attaccare il re e preparare la spinta del pedone al momento giusto, evitando troppi scambi. Chi gioca contro blocca la casa davanti al pedone con un pezzo, meglio un cavallo, cambia i pezzi minori e punta al finale, dove il pedone isolato diventa una debolezza da attaccare.",
        ),
        ("structure", "hanging") => k(
            "Pedoni sospesi",
            "Due pedoni affiancati sulle colonne c e d senza pedoni amici accanto. Danno spazio e controllo del centro e la spinta di uno dei due può aprire il gioco: chi li ha deve tenerli mobili e sostenerli con i pezzi. Chi gioca contro li attacca frontalmente con torri e pezzi minori per costringerne uno ad avanzare, poi blocca il pedone rimasto indietro e lo prende di mira.",
        ),
        ("structure", "carlsbad") => k(
            "Struttura Carlsbad",
            "Nasce dal cambio in d5 del Gambetto di donna: da una parte d4 ed e3 senza pedone c, dall'altra c6 e d5 senza pedone e. Chi ha d4 ed e3 gioca spesso l'attacco di minoranza (b4-b5) per lasciare un pedone debole in c6, oppure prepara la spinta centrale e4 con f3. L'altro lato cerca gioco sul lato di re, usa la casa davanti al pedone e avversario per un cavallo e tiene compatto il lato di donna.",
        ),
        ("structure", "french") => k(
            "Catena francese",
            "Catena di pedoni bloccata d4-e5 contro d5-e6. Chi ha il pedone in e5 ha spazio sul lato di re e attacca lì, con f4-f5 e i pezzi verso il re. Chi ha e6 attacca la catena alla base con c5 e f6, mette pressione su d4 e cerca di cambiare il suo alfiere cattivo, quello di casa chiara. Regola generale: una catena si attacca alla base.",
        ),
        ("structure", "kingsIndian") => k(
            "Catena dell'Est indiano",
            "Catena bloccata d5-e4 contro d6-e5. Chi ha il pedone in d5 ha spazio e gioca sul lato di donna (c4-c5, b4) per aprire colonne verso c7; chi ha d6 attacca sul lato di re con f5, f4 e g5. È una corsa tra due attacchi: conta la velocità, e non bisogna aprire il gioco dove l'avversario è più forte.",
        ),
        ("structure", "maroczy") => k(
            "Morsa di Maroczy",
            "Pedoni c4 ed e4 contro una siciliana senza pedone c. Chi ha la morsa controlla d5 e frena le spinte liberatorie b5 e d5: deve mantenere lo spazio senza fretta e senza allungarsi. L'altro lato gioca con pazienza, cambia qualche pezzo per avere più libertà e prepara le rotture b5, d5 oppure f5.",
        ),
        ("structure", "hedgehog") => k(
            "Riccio",
            "Pedoni su a6, b6, d6 ed e6 contro c4 ed e4. Chi ha il riccio resta compatto dietro la terza traversa e aspetta il momento della rottura b5 o d5, spesso fortissima quando l'avversario si sbilancia. Chi gioca contro ha più spazio ma non deve esagerare: controlla b5 e d5 e migliora i pezzi con calma prima di attaccare.",
        ),
        ("structure", "scheveningen") => k(
            "Siciliana con d6 ed e6 (Scheveningen)",
            "Piccolo centro con pedoni d6 ed e6 contro e4, senza pedone c da una parte e pedone d dall'altra. Chi ha la siciliana ha una posizione solida e la colonna c semiaperta per il controgioco sul lato di donna; le rotture tipiche sono d5 ed e5. Chi ha e4 di solito attacca sul lato di re con f4, g4 e g5, spesso con arrocchi opposti: lì conta chi arriva prima.",
        ),
        ("structure", "boleslavsky") => k(
            "Siciliana con d6 ed e5 (Boleslavsky)",
            "Pedoni d6 ed e5 contro e4: chi li ha controlla d4 e f4, ma lascia la casa d5 debole e il pedone d6 arretrato. Il piano dell'altro lato è occupare d5 con un pezzo, soprattutto un cavallo, e cambiare l'alfiere che difende quella casa. Chi ha la siciliana cerca la spinta d5 per liberarsi e il gioco sulla colonna c.",
        ),
        ("structure", "stonewall") => k(
            "Stonewall",
            "Pedoni d4, e3 e f4 (o d5, e6 e f5): una catena molto solida che controlla la casa e5 (o e4), dove spesso si piazza un cavallo. Chi ha lo Stonewall attacca sul lato di re; i suoi punti deboli sono la casa davanti al pedone e e l'alfiere che corre sulle case dello stesso colore dei pedoni. Chi gioca contro cambia quell'alfiere buono dell'avversario e occupa la casa debole.",
        ),
        ("structure", "openCenter") => k(
            "Centro aperto",
            "Nessun pedone sulle colonne d ed e: il gioco è aperto e conta l'attività dei pezzi. Conta svilupparsi in fretta, occupare le colonne aperte con le torri, tenere il re al sicuro e controllare sempre le tattiche: in queste posizioni un pezzo fuori gioco o un ritardo di sviluppo si pagano subito. La coppia degli alfieri vale di più.",
        ),
        ("imbalance", "bishopPair") => k(
            "Coppia degli alfieri",
            "Due alfieri contro alfiere e cavallo o contro due cavalli. La coppia è più forte nelle posizioni aperte e nei finali: chi la ha apre il gioco, spinge i pedoni per togliere case ai cavalli e non cambia un alfiere senza motivo. Chi gioca contro tiene la posizione chiusa, cerca case stabili per i cavalli e prova a cambiare uno dei due alfieri.",
        ),
        ("imbalance", "oppositeBishops") => k(
            "Alfieri di colore contrario",
            "Un alfiere per parte, su case di colore diverso. Nel finale è molto patto, anche con uno o due pedoni in meno: chi è in svantaggio lo cerca e blocca i pedoni sulle case del proprio alfiere. Nel mediogioco invece favorisce chi attacca, perché l'alfiere che attacca non ha un rivale che difende le stesse case.",
        ),
        ("imbalance", "exchange") => k(
            "Qualità (torre contro pezzo minore)",
            "Una torre contro un alfiere o un cavallo. Chi ha la torre apre colonne e traverse e punta al finale, dove la torre conta di più; chi ha il pezzo minore tiene la posizione chiusa, cerca case forti per il pezzo e un pedone di compenso. Più colonne aperte ci sono, più vale la torre.",
        ),
        ("imbalance", "bishopVsKnight") => k(
            "Alfiere contro cavallo",
            "L'alfiere è più forte nelle posizioni aperte e con pedoni su entrambi i lati; il cavallo nelle posizioni chiuse, con case avanzate stabili e pedoni su un lato solo. Chi ha l'alfiere apre il gioco e mette i suoi pedoni sulle case di colore opposto all'alfiere; chi ha il cavallo blocca i pedoni avversari sulle case del colore dell'alfiere e cerca un avamposto.",
        ),
        ("endgame", "pawnEndgame") => k(
            "Finali di pedoni",
            "Conta ogni tempo: re attivo al centro, opposizione, regola del quadrato e pedone passato lontano. Prima di cambiare l'ultimo pezzo bisogna calcolare se il finale di pedoni è vinto, perché lì gli errori non si recuperano.",
        ),
        ("endgame", "rookEndgame") => k(
            "Finali di torre",
            "La torre va dietro ai pedoni passati, propri e dell'avversario, e deve restare attiva anche a costo di un pedone. Il re si avvicina ai pedoni; conviene conoscere la posizione di Lucena per vincere e quella di Philidor per pattare.",
        ),
        ("endgame", "queenEndgame") => k(
            "Finali di donna",
            "Contano la sicurezza del re e il pedone passato più avanzato. La donna centralizzata e lo scacco perpetuo decidono molte partite: prima di prendere un pedone conviene controllare sempre gli scacchi dell'avversario.",
        ),
        ("endgame", "bishopEndgame") => k(
            "Finali di alfiere",
            "Con alfieri dello stesso colore i pedoni vanno sulle case di colore opposto al proprio alfiere e il re si usa in modo attivo; con alfieri di colore contrario il finale tende alla patta. Un pedone passato lontano tiene impegnato il re avversario.",
        ),
        ("endgame", "knightEndgame") => k(
            "Finali di cavallo",
            "Sono simili ai finali di pedoni: re attivo e pedone passato lontano sono decisivi, perché il cavallo fatica a fermare un pedone sul lato opposto. Bisogna calcolare le forchette e ricordare che il cavallo perde tempi per cambiare lato.",
        ),
        ("endgame", "queenRookEndgame") => k(
            "Finali di donna e torre",
            "Contano la sicurezza del re e la coordinazione dei pezzi pesanti: torri sulle colonne aperte o sulla settima traversa. Prima di attaccare conviene mettere al sicuro il proprio re e controllare le minacce sull'ultima traversa.",
        ),
        ("theme", "fork") => k(
            "Forchetta",
            "Un pezzo attacca due bersagli insieme, spesso il re o la donna e un pezzo non difeso. Vanno cercate le case da cui un cavallo o un pedone colpisce due pezzi, e prima di muovere bisogna controllare se l'avversario ha una forchetta a disposizione.",
        ),
        ("theme", "pin") => k(
            "Inchiodatura",
            "Un pezzo non può muoversi senza scoprire un pezzo più importante dietro di sé, come il re o la donna. Si sfrutta attaccando il pezzo inchiodato con altri pezzi, magari con un pedone; chi subisce l'inchiodatura deve liberarsene prima che arrivi l'attacco.",
        ),
        ("theme", "hangingPiece") => k(
            "Pezzo in presa",
            "Un pezzo attaccato e non difeso, o difeso meno volte di quante è attaccato. Dopo ogni mossa dell'avversario conviene chiedersi che cosa attacca; prima della propria, controllare che il pezzo che si muove e quelli che restano siano difesi.",
        ),
        ("theme", "discoveredAttack") => k(
            "Attacco di scoperta",
            "Muovendo un pezzo se ne libera un altro che attacca: le minacce diventano due. È fortissimo quando il pezzo che si muove dà scacco o cattura: vanno cercati alfieri, torri e donne allineati con il re o la donna avversari.",
        ),
        ("theme", "promotion") => k(
            "Promozione",
            "Un pedone che arriva in fondo diventa donna. Spesso la si prepara deviando l'unico pezzo che controlla la casa di promozione, anche con un sacrificio; contro un pedone passato avanzato dell'avversario serve un pezzo che lo blocchi da davanti.",
        ),
        ("theme", "mate") => k(
            "Matto",
            "Combinazioni che danno scacco matto. Prima di ogni mossa vanno controllati gli scacchi possibili, propri e dell'avversario: i matti in poche mosse nascono da un re con poche case libere e pezzi avversari vicini.",
        ),
        ("theme", "backRankMate") => k(
            "Matto sull'ultima traversa",
            "Il re chiuso dai suoi pedoni sull'ultima traversa viene mattato da una torre o dalla donna. Il rimedio è una casa di fuga per il re al momento giusto o un pezzo che controlla la traversa; per sfruttarlo si deviano i pezzi che la difendono.",
        ),
        ("theme", "materialGain") => k(
            "Guadagno di materiale",
            "Sequenze forzate che vincono materiale: catture con scacco, minacce doppie, pezzi sovraccarichi. Serve l'abitudine a contare attaccanti e difensori e a guardare prima le mosse forzanti: scacchi, catture e minacce.",
        ),
        ("aspect", "unpunished") => k(
            "Punire gli errori dell'avversario",
            "Quando l'avversario sbaglia, la posizione cambia e spesso c'è una mossa che vince materiale o prende l'iniziativa. Dopo ogni sua mossa conviene chiedersi che cosa minaccia, che cosa ha lasciato indifeso e quali pezzi non sono più protetti: le occasioni migliori arrivano subito dopo un suo errore.",
        ),
        ("aspect", "time") => k(
            "Gestione del tempo",
            "In zeitnot si sbaglia molto di più. Conviene giocare rapide le mosse conosciute, investire il tempo nei momenti critici (cambi, sacrifici, piani nuovi) e nelle posizioni semplici scegliere una mossa sicura senza calcolare tutto.",
        ),
        ("aspect", "conversion") => k(
            "Convertire il vantaggio",
            "In vantaggio il primo obiettivo è togliere il controgioco: mettere al sicuro il re, difendere i punti deboli, cambiare i pezzi (non i pedoni) e semplificare verso un finale vinto. Non serve la mossa più bella, serve quella più sicura.",
        ),
        ("aspect", "defense") => k(
            "Difendere le posizioni peggiori",
            "Nelle posizioni peggiori conviene cercare il controgioco attivo e le complicazioni invece della passività, cambiare i pezzi più attivi dell'avversario, creare problemi pratici e puntare ai finali più difficili da vincere, come quelli di torre o con alfieri di colore contrario.",
        ),
        ("aspect", "opening") | ("opening", _) => k(
            "Dopo la teoria",
            "Nelle prime mosse dopo la teoria valgono i principi: sviluppo dei pezzi, controllo del centro, re al sicuro, niente mosse ripetute con lo stesso pezzo. Conviene studiare la teoria fino al punto di uscita e capire le idee della struttura che nasce.",
        ),
        _ => return None,
    })
}

/// Argomento senza il lato: "iqp:own" → "iqp".
pub fn base(arg: &str) -> &str {
    arg.split(':').next().unwrap_or(arg)
}

/// Lato dell'argomento per il giocatore: Some(true) se è suo, Some(false) se dell'avversario.
pub fn side(arg: &str) -> Option<bool> {
    match arg.rsplit(':').next() {
        Some("own") if arg.contains(':') => Some(true),
        Some("opp") if arg.contains(':') => Some(false),
        _ => None,
    }
}

/// Titolo di un gruppo della Lezione, con il lato: "Pedone isolato di donna (del giocatore)".
pub fn group_title(family: &str, arg: &str) -> String {
    let title = lookup(family, arg)
        .map_or(base(arg), |k| k.title)
        .to_string();
    match (family, side(arg)) {
        ("imbalance", Some(true)) if base(arg) == "exchange" => {
            format!("{title}: la torre è del giocatore")
        }
        ("imbalance", Some(false)) if base(arg) == "exchange" => {
            format!("{title}: il pezzo minore è del giocatore")
        }
        ("imbalance", Some(true)) if base(arg) == "bishopVsKnight" => {
            format!("{title}: l'alfiere è del giocatore")
        }
        ("imbalance", Some(false)) if base(arg) == "bishopVsKnight" => {
            format!("{title}: il cavallo è del giocatore")
        }
        (_, Some(true)) => format!("{title} (del giocatore)"),
        (_, Some(false)) => format!("{title} (dell'avversario)"),
        _ => title,
    }
}

/// Nome di file confrontabile: minuscole, solo lettere e cifre.
fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Lunghezza massima di una nota passata all'AI.
const MAX_NOTE: usize = 3000;

/// Nota personale per il primo nome che corrisponde a un file `.md` o `.txt` della cartella
/// (per esempio "C50.md", "Italian Game.md", "iqp.md"). Maiuscole, spazi e simboli non contano.
pub fn read_note(dir: &Path, names: &[&str]) -> Option<String> {
    let entries: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().collect();
    for name in names {
        let wanted = normalize(name);
        if wanted.is_empty() {
            continue;
        }
        for e in &entries {
            let path = e.path();
            let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("");
            if !matches!(ext.to_lowercase().as_str(), "md" | "txt") {
                continue;
            }
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if normalize(stem) == wanted {
                let text = std::fs::read_to_string(&path).ok()?;
                let text = text.trim();
                if text.is_empty() {
                    return None;
                }
                return Some(text.chars().take(MAX_NOTE).collect());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_recognized_key_has_a_text() {
        for s in [
            "iqp",
            "hanging",
            "carlsbad",
            "french",
            "kingsIndian",
            "maroczy",
            "hedgehog",
            "scheveningen",
            "boleslavsky",
            "stonewall",
            "openCenter",
        ] {
            assert!(lookup("structure", s).is_some(), "{s}");
        }
        for i in [
            "bishopPair",
            "oppositeBishops",
            "exchange",
            "bishopVsKnight",
        ] {
            assert!(lookup("imbalance", i).is_some(), "{i}");
        }
        for e in [
            "pawnEndgame",
            "rookEndgame",
            "queenEndgame",
            "bishopEndgame",
            "knightEndgame",
            "queenRookEndgame",
        ] {
            assert!(lookup("endgame", e).is_some(), "{e}");
        }
        for t in [
            "fork",
            "pin",
            "hangingPiece",
            "discoveredAttack",
            "promotion",
            "mate",
            "backRankMate",
            "materialGain",
        ] {
            assert!(lookup("theme", t).is_some(), "{t}");
        }
        assert!(lookup("structure", "nonEsiste").is_none());
    }

    #[test]
    fn titles_with_side() {
        assert_eq!(
            group_title("structure", "iqp:own"),
            "Pedone isolato di donna (del giocatore)"
        );
        assert_eq!(
            group_title("imbalance", "exchange:opp"),
            "Qualità (torre contro pezzo minore): il pezzo minore è del giocatore"
        );
        assert_eq!(group_title("structure", "openCenter"), "Centro aperto");
        assert_eq!(group_title("endgame", "rookEndgame"), "Finali di torre");
    }

    #[test]
    fn personal_notes_by_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Italian Game.md"), "  Giocare d3 e c3.  ").unwrap();
        std::fs::write(dir.path().join("C50.txt"), "Nota ECO").unwrap();
        std::fs::write(dir.path().join("vuota.md"), "   ").unwrap();
        assert_eq!(
            read_note(dir.path(), &["italian-game"]).as_deref(),
            Some("Giocare d3 e c3.")
        );
        assert_eq!(
            read_note(dir.path(), &["C99", "c50"]).as_deref(),
            Some("Nota ECO")
        );
        assert_eq!(read_note(dir.path(), &["vuota"]), None);
        assert_eq!(read_note(&dir.path().join("manca"), &["c50"]), None);
    }
}
