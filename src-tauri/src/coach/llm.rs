//! Client minimale per un server LLM compatibile con l'API OpenAI: locale (LM Studio, Ollama)
//! o su cloud (Google Gemini, Groq, OpenRouter, Mistral...).

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

use log::warn;
use reqwest::header::{HeaderMap, RETRY_AFTER};
use reqwest::StatusCode;
use serde_json::{json, Value};

use super::types::{CoachError, CoachSettings};

/// Server e modelli che hanno rifiutato `reasoning_effort`: dopo il primo rifiuto non si invia
/// più, così ogni spiegazione non costa due richieste (contano nei limiti dei piani gratuiti).
fn no_reasoning_effort() -> &'static Mutex<HashSet<String>> {
    static SET: once_cell::sync::Lazy<Mutex<HashSet<String>>> =
        once_cell::sync::Lazy::new(Default::default);
    &SET
}

/// Un rifiuto di `reasoning_effort`: 400 (OpenAI, Groq, Google) o 422 (Mistral) con un messaggio
/// che parla di "reasoning" o di "thinking" (Google).
fn rejects_reasoning_effort(status: StatusCode, text: &str) -> bool {
    let lower = text.to_lowercase();
    matches!(
        status,
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY
    ) && (lower.contains("reasoning") || lower.contains("thinking"))
}

fn base_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

fn client(timeout: Duration) -> Result<reqwest::Client, CoachError> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(timeout)
        .build()
        .map_err(|e| CoachError::BadResponse(e.to_string()))
}

fn map_err(e: reqwest::Error, base: &str) -> CoachError {
    if e.is_timeout() {
        CoachError::Timeout(base.to_string())
    } else {
        CoachError::Unreachable(base.to_string())
    }
}

/// Aggiunge la chiave, se c'è, come `Authorization: Bearer`.
fn with_key(req: reqwest::RequestBuilder, api_key: Option<&str>) -> reqwest::RequestBuilder {
    match api_key.map(str::trim).filter(|k| !k.is_empty()) {
        Some(key) => req.bearer_auth(key),
        None => req,
    }
}

/// Messaggio d'errore dal corpo della risposta: `{"error": "..."}`, `{"error": {"message": "..."}}`
/// (anche dentro un array, come fa Google), `{"detail": "..."}` (Mistral) o `{"message": "..."}`.
fn server_error(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let v = if v.is_array() { v[0].clone() } else { v };
    let text = |x: &Value| x.as_str().map(str::to_string);
    match v.get("error") {
        Some(e) => text(e).or_else(|| e.get("message").and_then(text)),
        None => v
            .get("detail")
            .and_then(text)
            .or_else(|| v.get("message").and_then(text)),
    }
}

/// Secondi da attendere dopo un 429: intestazione `Retry-After`, oppure `retryDelay` nel corpo
/// (formato di Google, per esempio "30s").
fn retry_seconds(headers: &HeaderMap, body: &str) -> Option<u32> {
    let from_header = headers
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<f64>().ok());
    let from_body = || {
        let i = body.find("\"retryDelay\"")?;
        let rest = &body[i + "\"retryDelay\"".len()..];
        let start = rest.find('"')? + 1;
        let end = start + rest[start..].find('"')?;
        rest[start..end].trim_end_matches('s').parse::<f64>().ok()
    };
    from_header
        .or_else(from_body)
        .map(|s| s.max(1.0).ceil() as u32)
}

/// Errore del Coach per una risposta HTTP non riuscita.
fn http_error(status: StatusCode, headers: &HeaderMap, body: &str) -> CoachError {
    let message = server_error(body).unwrap_or_else(|| format!("HTTP {status}"));
    // Google risponde 400 (non 401) a una chiave non valida.
    let key_problem =
        status == StatusCode::BAD_REQUEST && message.to_lowercase().contains("api key");
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => CoachError::Unauthorized(message),
        _ if key_problem => CoachError::Unauthorized(message),
        StatusCode::TOO_MANY_REQUESTS => CoachError::RateLimited(retry_seconds(headers, body)),
        _ => CoachError::Server(message),
    }
}

/// Pulisce la risposta: un solo paragrafo, niente ragionamento, niente formattazione markdown
/// e niente graffe, che nel PGN chiudono il commento.
pub fn clean_text(text: &str) -> String {
    let mut t = text.to_string();
    while let (Some(a), Some(b)) = (t.find("<think>"), t.find("</think>")) {
        if b < a {
            break;
        }
        t.replace_range(a..b + "</think>".len(), "");
    }
    let t = t.replace("**", "").replace('{', "(").replace('}', ")");
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    t.trim_matches(|c| c == '"' || c == '«' || c == '»')
        .trim()
        .to_string()
}

/// Risposta del modello al prompt. Per l'AI integrata (fork) prima si assicura che il suo server
/// sia acceso; finché la richiesta è in corso il server non si chiude per inattività.
pub async fn chat(
    settings: &CoachSettings,
    system: &str,
    user: &str,
) -> Result<String, CoachError> {
    if !super::local::is_builtin(&settings.url) {
        return chat_at(settings, system, user).await;
    }
    let (lease, model) = super::local::lease().await?;
    let builtin = CoachSettings {
        url: lease.base.clone(),
        model,
        api_key: Some(lease.key.clone()),
        reasoning_effort: None,
        ..settings.clone()
    };
    let ask = || async {
        chat_at(&builtin, system, user).await.map_err(|e| match e {
            // Il server è sul computer: "non risponde" vuol dire che si è chiuso.
            CoachError::Unreachable(_) => {
                CoachError::Server("l'AI integrata si è chiusa durante la risposta".to_string())
            }
            e => e,
        })
    };
    // Un modello piccolo sbaglia più spesso: se la risposta cita mosse, case o numeri che non
    // sono nei dati, o gira in tondo, si riprova una volta e si tiene la migliore.
    let first = ask().await?;
    let first_bad = super::check::badness(user, &first);
    if first_bad == 0.0 {
        return Ok(first);
    }
    warn!(
        "AI integrata: risposta da rifare ({:?})",
        super::check::check(user, &first)
    );
    match ask().await {
        Ok(second) if super::check::badness(user, &second) < first_bad => Ok(second),
        _ => Ok(first),
    }
}

async fn chat_at(settings: &CoachSettings, system: &str, user: &str) -> Result<String, CoachError> {
    let base = base_url(&settings.url);
    if settings.model.trim().is_empty() {
        return Err(CoachError::InvalidInput(
            "nessun modello selezionato".to_string(),
        ));
    }
    let mut body = json!({
        "model": settings.model.trim(),
        "temperature": settings.temperature,
        "max_tokens": settings.max_tokens,
        "stream": false,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user },
        ],
    });
    // Ragionamento spento: "none" (Gemma in LM Studio, Nemotron su OpenRouter), serve velocità.
    let memo_key = format!("{base}|{}", settings.model.trim());
    if let Some(effort) = &settings.reasoning_effort {
        if !no_reasoning_effort().lock().unwrap().contains(&memo_key) {
            body["reasoning_effort"] = json!(effort);
        }
    }
    let http = client(Duration::from_secs(180))?;
    let send = |body: &Value| {
        with_key(
            http.post(format!("{base}/chat/completions")),
            settings.api_key.as_deref(),
        )
        .json(body)
        .send()
    };
    let mut resp = send(&body).await.map_err(|e| map_err(e, &base))?;
    // Un servizio che non conosce `reasoning_effort` (o il valore inviato) lo rifiuta: si riprova
    // senza e non lo si invia più a quel modello.
    let status = resp.status();
    if matches!(
        status,
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY
    ) && body.get("reasoning_effort").is_some()
    {
        let text = resp.text().await.unwrap_or_default();
        if !rejects_reasoning_effort(status, &text) {
            return Err(CoachError::Server(
                server_error(&text).unwrap_or_else(|| format!("HTTP {}", status.as_u16())),
            ));
        }
        warn!("{memo_key}: reasoning_effort rifiutato, non si invia più");
        no_reasoning_effort().lock().unwrap().insert(memo_key);
        if let Some(obj) = body.as_object_mut() {
            obj.remove("reasoning_effort");
        }
        resp = send(&body).await.map_err(|e| map_err(e, &base))?;
    }
    let status = resp.status();
    let headers = resp.headers().clone();
    let text = resp.text().await.map_err(|e| map_err(e, &base))?;
    if !status.is_success() {
        return Err(http_error(status, &headers, &text));
    }
    parse_completion(&text)
}

/// Testo della risposta di `/chat/completions`, ripulito.
/// Una risposta vuota con `finish_reason: "length"` vuol dire che il modello ha speso tutti i
/// token ragionando (succede con Gemini: il ragionamento conta nel limite `max_tokens`).
fn parse_completion(text: &str) -> Result<String, CoachError> {
    let v: Value = serde_json::from_str(text)
        .map_err(|_| CoachError::BadResponse("risposta non in formato JSON".to_string()))?;
    let choice = &v["choices"][0];
    let content = choice["message"]["content"].as_str().unwrap_or_default();
    let cut = choice["finish_reason"].as_str() == Some("length");
    let cleaned = clean_text(content);
    if cleaned.is_empty() {
        return Err(CoachError::BadResponse(if cut {
            "il modello ha esaurito i token ragionando, prima di scrivere la risposta".to_string()
        } else {
            "il modello ha restituito una risposta vuota".to_string()
        }));
    }
    if cut {
        warn!("Coach: risposta troncata per il limite di token");
    }
    Ok(cleaned)
}

/// Modelli che non servono per le spiegazioni (embedding, audio, immagini, moderazione).
fn is_chat_model(id: &str) -> bool {
    let id = id.to_lowercase();
    ![
        "embed",
        "tts",
        "whisper",
        "transcribe",
        "audio",
        "imagen",
        "image",
        "veo",
        "guard",
        "moderation",
    ]
    .iter()
    .any(|w| id.contains(w))
}

/// Richiesta GET con la chiave; un errore HTTP diventa un errore del Coach.
async fn get_checked(base: &str, path: &str, api_key: Option<&str>) -> Result<String, CoachError> {
    let resp = with_key(
        client(Duration::from_secs(15))?.get(format!("{base}{path}")),
        api_key,
    )
    .send()
    .await
    .map_err(|e| map_err(e, base))?;
    let status = resp.status();
    let headers = resp.headers().clone();
    let text = resp.text().await.map_err(|e| map_err(e, base))?;
    if !status.is_success() {
        return Err(http_error(status, &headers, &text));
    }
    Ok(text)
}

/// Modelli disponibili sul server (`GET /models`), utile anche per verificare che sia acceso e
/// che la chiave sia valida. Se l'elenco dei modelli è pubblico (OpenRouter), la chiave si
/// verifica con `key_check_path` (per OpenRouter `/key`).
pub async fn list_models(
    url: &str,
    api_key: Option<&str>,
    key_check_path: Option<&str>,
) -> Result<Vec<String>, CoachError> {
    if super::local::is_builtin(url) {
        return super::local::models();
    }
    let base = base_url(url);
    if let Some(path) = key_check_path {
        get_checked(&base, path, api_key).await?;
    }
    let text = get_checked(&base, "/models", api_key).await?;
    let v: Value = serde_json::from_str(&text)
        .map_err(|_| CoachError::BadResponse("risposta non in formato JSON".to_string()))?;
    let mut models: Vec<String> = v["data"]
        .as_array()
        .map(|models| {
            models
                .iter()
                .filter_map(|m| m["id"].as_str())
                // Google restituisce "models/gemini-...": in chat si usa il nome senza prefisso.
                .map(|id| id.trim_start_matches("models/").to_string())
                .filter(|id| is_chat_model(id))
                .collect()
        })
        .unwrap_or_default();
    models.sort();
    models.dedup();
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn reasoning_effort_rejections_are_recognized() {
        let groq = r#"{"error":{"message":"`reasoning_effort` must be one of low, medium, high"}}"#;
        assert!(rejects_reasoning_effort(StatusCode::BAD_REQUEST, groq));
        let mistral = r#"{"detail":[{"loc":["body","reasoning_effort"],"msg":"Extra inputs are not permitted"}]}"#;
        assert!(rejects_reasoning_effort(
            StatusCode::UNPROCESSABLE_ENTITY,
            mistral
        ));
        let google = r#"{"error":{"message":"Thinking budget 0 is not supported"}}"#;
        assert!(rejects_reasoning_effort(StatusCode::BAD_REQUEST, google));
        // Altri errori restano errori.
        assert!(!rejects_reasoning_effort(
            StatusCode::BAD_REQUEST,
            "model not found"
        ));
        assert!(!rejects_reasoning_effort(
            StatusCode::TOO_MANY_REQUESTS,
            "reasoning"
        ));
    }

    #[test]
    fn retry_after_from_header_or_google_body() {
        let mut h = HeaderMap::new();
        assert_eq!(retry_seconds(&h, ""), None);
        h.insert(RETRY_AFTER, HeaderValue::from_static("12"));
        assert_eq!(retry_seconds(&h, ""), Some(12));
        let google = r#"{"error":{"details":[{"retryDelay": "31.5s"}]}}"#;
        assert_eq!(retry_seconds(&HeaderMap::new(), google), Some(32));
    }

    #[test]
    fn http_errors_are_classified() {
        let h = HeaderMap::new();
        let body = r#"{"error":{"message":"Invalid API key"}}"#;
        assert!(matches!(
            http_error(StatusCode::UNAUTHORIZED, &h, body),
            CoachError::Unauthorized(m) if m == "Invalid API key"
        ));
        assert!(matches!(
            http_error(StatusCode::TOO_MANY_REQUESTS, &h, "{}"),
            CoachError::RateLimited(None)
        ));
        // Google a volte risponde con un array.
        let arr = r#"[{"error":{"message":"model not found"}}]"#;
        assert!(matches!(
            http_error(StatusCode::NOT_FOUND, &h, arr),
            CoachError::Server(m) if m == "model not found"
        ));
        // Risposte reali a una chiave non valida: Mistral (401, "detail") e Google (400).
        assert!(matches!(
            http_error(StatusCode::UNAUTHORIZED, &h, r#"{"detail":"Invalid API Key"}"#),
            CoachError::Unauthorized(m) if m == "Invalid API Key"
        ));
        let google = r#"{"error":{"code":400,"message":"Please pass a valid API key","status":"INVALID_ARGUMENT"}}"#;
        assert!(matches!(
            http_error(StatusCode::BAD_REQUEST, &h, google),
            CoachError::Unauthorized(_)
        ));
        // Un 400 qualsiasi resta un errore del server.
        assert!(matches!(
            http_error(StatusCode::BAD_REQUEST, &h, r#"{"error":"bad"}"#),
            CoachError::Server(_)
        ));
    }

    #[test]
    fn completion_text_and_empty_answers() {
        let ok = r#"{"choices":[{"message":{"content":"<think>x</think> **Bene**: 1. e4."},"finish_reason":"stop"}]}"#;
        assert_eq!(parse_completion(ok).unwrap(), "Bene: 1. e4.");
        // Gemini che ragiona fino al limite: nessun testo, finish_reason "length".
        let cut = r#"{"choices":[{"message":{"role":"assistant"},"finish_reason":"length"}]}"#;
        assert!(matches!(
            parse_completion(cut),
            Err(CoachError::BadResponse(m)) if m.contains("ragionando")
        ));
        let empty = r#"{"choices":[{"message":{"content":""},"finish_reason":"stop"}]}"#;
        assert!(matches!(
            parse_completion(empty),
            Err(CoachError::BadResponse(m)) if m.contains("vuota")
        ));
        assert!(parse_completion("non json").is_err());
    }

    #[test]
    fn non_chat_models_are_filtered() {
        assert!(is_chat_model("gemini-2.5-flash"));
        assert!(is_chat_model("mistral-small-latest"));
        assert!(!is_chat_model("text-embedding-004"));
        assert!(!is_chat_model("whisper-large-v3"));
        assert!(!is_chat_model("meta-llama/llama-guard-4-12b"));
    }
}
