//! Tipi scambiati tra frontend e backend per il Coach (fork).

use serde::{Deserialize, Serialize};
use specta::Type;

/// Valutazione di Stockfish dal punto di vista del Bianco.
/// È valorizzato `cp` (centipedoni) oppure `mate` (matto in N, negativo se subisce il Bianco).
#[derive(Deserialize, Serialize, Debug, Clone, Copy, Type, Default)]
pub struct CoachScore {
    pub cp: Option<i32>,
    pub mate: Option<i32>,
}

/// Una linea del motore: mosse in UCI a partire dalla posizione indicata.
#[derive(Deserialize, Serialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct CoachLine {
    pub uci_moves: Vec<String>,
    pub score: CoachScore,
}

/// Dati della partita utili al contesto della spiegazione.
#[derive(Deserialize, Serialize, Debug, Clone, Type, Default)]
#[serde(rename_all = "camelCase")]
pub struct CoachGameInfo {
    pub white: Option<String>,
    pub black: Option<String>,
    pub white_elo: Option<i32>,
    pub black_elo: Option<i32>,
    pub opening: Option<String>,
    pub eco: Option<String>,
    /// "white" o "black": il colore del giocatore che si sta allenando, se noto.
    pub user_color: Option<String>,
}

/// Tutto quello che serve per spiegare una mossa. I calcoli li ha già fatti Stockfish.
#[derive(Deserialize, Serialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct CoachMoveRequest {
    /// Posizione prima della mossa.
    pub fen: String,
    /// Mossa giocata, in UCI.
    pub move_uci: String,
    /// Linee migliori nella posizione prima della mossa (MultiPV, la prima è la migliore).
    pub best_lines: Vec<CoachLine>,
    /// Linea migliore dopo la mossa giocata (cioè la risposta dell'avversario).
    /// Assente se la mossa chiude la partita.
    pub reply_line: Option<CoachLine>,
    /// Giudizio della mossa con le stesse soglie del report: "??", "?", "?!", "!", "!!", "!?" o "".
    pub annotation: String,
    /// Mossa da libro: segue la teoria delle aperture (elenco delle aperture dell'app).
    #[serde(default)]
    pub book: bool,
    /// Tempo rimasto sull'orologio di chi ha mosso, in secondi.
    pub clock_seconds: Option<f64>,
    pub game: CoachGameInfo,
    /// "beginner" o "advanced".
    pub level: String,
}

/// Impostazioni del server LLM, locale (LM Studio, Ollama) o su cloud: qualsiasi servizio
/// compatibile con l'API OpenAI (`/chat/completions`, `/models`).
#[derive(Deserialize, Serialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct CoachSettings {
    /// Per esempio `http://localhost:1234/v1`.
    pub url: String,
    pub model: String,
    pub temperature: f32,
    pub max_tokens: u32,
    /// Chiave dei servizi cloud, inviata come `Authorization: Bearer`. Assente per i server locali.
    #[serde(default)]
    pub api_key: Option<String>,
    /// `reasoning_effort` da inviare (per esempio "none" per spegnere il thinking di Gemma in
    /// LM Studio). Assente = non inviato: alcuni servizi rifiutano il parametro.
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    /// Se falso i nomi dei giocatori non vengono inviati (servizi cloud): restano colori ed Elo.
    #[serde(default = "default_true")]
    pub share_player_names: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Serialize, Debug, Clone, Type)]
#[serde(rename_all = "camelCase")]
pub struct CoachExplanation {
    pub text: String,
    pub model: String,
    pub elapsed_ms: u32,
    /// Il messaggio inviato al modello, per controllare quali dati ha ricevuto.
    pub prompt: String,
}

/// Errori del Coach, tradotti nel frontend.
#[derive(Serialize, Debug, Clone, Type)]
#[serde(tag = "kind", content = "detail")]
pub enum CoachError {
    /// Server LLM non raggiungibile (LM Studio spento o server non avviato).
    Unreachable(String),
    /// Il server non ha risposto entro il tempo massimo.
    Timeout(String),
    /// Il server ha risposto con un errore (per esempio modello non caricato).
    Server(String),
    /// Chiave API mancante o non valida (HTTP 401/403); il dettaglio è il messaggio del server.
    Unauthorized(String),
    /// Limite di richieste del servizio raggiunto (HTTP 429): secondi da attendere, se noti.
    RateLimited(Option<u32>),
    /// Risposta vuota o non leggibile.
    BadResponse(String),
    /// Dati della posizione non validi.
    InvalidInput(String),
    /// AI integrata non ancora scaricata (o non disponibile su questo sistema, nel dettaglio).
    NotInstalled(String),
}
