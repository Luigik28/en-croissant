//! Client minimale per un server LLM compatibile con l'API OpenAI (LM Studio, Ollama...).

use std::time::Duration;

use serde_json::{json, Value};

use super::types::{CoachError, CoachSettings};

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

/// Messaggio d'errore dal corpo della risposta: LM Studio usa `{"error": "..."}` o `{"error": {"message": "..."}}`.
fn server_error(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let e = v.get("error")?;
    e.as_str()
        .map(str::to_string)
        .or_else(|| e.get("message").and_then(Value::as_str).map(str::to_string))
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

pub async fn chat(
    settings: &CoachSettings,
    system: &str,
    user: &str,
) -> Result<String, CoachError> {
    let base = base_url(&settings.url);
    let body = json!({
        "model": settings.model,
        "temperature": settings.temperature,
        "max_tokens": settings.max_tokens,
        // Gemma 4 ha il "thinking" attivo di default: per spiegare una mossa serve velocità.
        "reasoning_effort": "none",
        "stream": false,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user },
        ],
    });
    let resp = client(Duration::from_secs(180))?
        .post(format!("{base}/chat/completions"))
        .json(&body)
        .send()
        .await
        .map_err(|e| map_err(e, &base))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| map_err(e, &base))?;
    if !status.is_success() {
        return Err(CoachError::Server(
            server_error(&text).unwrap_or_else(|| format!("HTTP {status}")),
        ));
    }
    let v: Value = serde_json::from_str(&text)
        .map_err(|_| CoachError::BadResponse("risposta non in formato JSON".to_string()))?;
    let content = v["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or_default();
    let cleaned = clean_text(content);
    if cleaned.is_empty() {
        return Err(CoachError::BadResponse(
            "il modello ha restituito una risposta vuota".to_string(),
        ));
    }
    Ok(cleaned)
}

/// Modelli disponibili sul server (`GET /models`), utile anche per verificare che sia acceso.
pub async fn list_models(url: &str) -> Result<Vec<String>, CoachError> {
    let base = base_url(url);
    let resp = client(Duration::from_secs(10))?
        .get(format!("{base}/models"))
        .send()
        .await
        .map_err(|e| map_err(e, &base))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| map_err(e, &base))?;
    if !status.is_success() {
        return Err(CoachError::Server(
            server_error(&text).unwrap_or_else(|| format!("HTTP {status}")),
        ));
    }
    let v: Value = serde_json::from_str(&text)
        .map_err(|_| CoachError::BadResponse("risposta non in formato JSON".to_string()))?;
    Ok(v["data"]
        .as_array()
        .map(|models| {
            models
                .iter()
                .filter_map(|m| m["id"].as_str().map(str::to_string))
                // I modelli di embedding non servono per le spiegazioni.
                .filter(|id| !id.contains("embed"))
                .collect()
        })
        .unwrap_or_default())
}
