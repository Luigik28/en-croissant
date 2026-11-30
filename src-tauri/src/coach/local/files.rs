//! File dell'AI integrata (fork): il programma che fa girare il modello (`llama-server` di
//! llama.cpp, licenza MIT) e il modello (GGUF). Per ognuno indirizzo, impronta SHA-256 e
//! dimensione: cambiare versione o fonte vuol dire cambiare questa tabella.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

pub struct Asset {
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

pub struct Runtime {
    pub asset: Asset,
    /// Cartella dentro l'archivio, che diventa la cartella del programma.
    pub folder: &'static str,
    pub binary: &'static str,
}

pub struct Model {
    pub asset: Asset,
    /// Nome mostrato e usato come nome del modello nelle richieste al server.
    pub id: &'static str,
    /// Finestra di contesto in token: i prompt del piano di studi arrivano a circa 3.000 token.
    pub context: u32,
    /// Argomenti propri del modello per `llama-server`.
    pub args: &'static [&'static str],
}

/// `llama-server` per Mac Apple Silicon (build ufficiale di llama.cpp, con Metal).
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const RUNTIME: Option<Runtime> = Some(Runtime {
    asset: Asset {
        file: "llama-b12849-bin-macos-arm64.tar.gz",
        url: "https://github.com/ggml-org/llama.cpp/releases/download/b12849/llama-b12849-bin-macos-arm64.tar.gz",
        sha256: "18f169094dfda0605d59c5952551acb3ea8fbf3925a8b029e2d00f6cff4148e0",
        size: 16_966_023,
    },
    folder: "llama-b12849",
    binary: "llama-server",
});

/// Sugli altri sistemi l'AI integrata per ora non c'è (llama.cpp ha anche le versioni per
/// Windows e Linux: basta aggiungerle qui).
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub const RUNTIME: Option<Runtime> = None;

/// Modello specializzato nelle spiegazioni del Coach e del piano di studi: Qwen 3.5 2B
/// (licenza Apache 2.0) allenato con LoRA sulle risposte di Gemma 4 12B, quantizzato a circa
/// 4 bit (IQ4_XS, scripts/ai-locale/). Pubblicato in una Release di questo fork. Rispetto a
/// scacchi-v1 (0,8B, 547 MB) pesa più del doppio ma ha un quarto dei problemi. Cambiando
/// modello, il file vecchio si elimina al prossimo scaricamento (`remove_stale`).
pub const MODEL: Model = Model {
    asset: Asset {
        file: "scacchi-v2-IQ4_XS.gguf",
        url: "https://github.com/Luigik28/en-croissant/releases/download/ai-scacchi-v2/scacchi-v2-IQ4_XS.gguf",
        sha256: "27b7ccf0bb1de0ccf026703774e0af79115085aa537469bf724da3a1c056da6f",
        size: 1_240_274_080,
    },
    id: "scacchi-v2",
    context: 8192,
    // Qwen 3.5 ragiona prima di rispondere: per le spiegazioni serve velocità.
    args: &["--reasoning-budget", "0"],
};

pub fn runtime_dir(ai: &Path, runtime: &Runtime) -> PathBuf {
    ai.join("runtime").join(runtime.folder)
}

pub fn runtime_binary(ai: &Path, runtime: &Runtime) -> PathBuf {
    runtime_dir(ai, runtime).join(runtime.binary)
}

pub fn model_path(ai: &Path, model: &Model) -> PathBuf {
    ai.join("models").join(model.asset.file)
}

/// File che segna un'installazione verificata: contiene l'impronta del file scaricato, così lo
/// stato non deve rileggere centinaia di MB a ogni apertura della pagina.
fn marker(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".sha256");
    path.with_file_name(name)
}

fn verified(path: &Path, sha256: &str) -> bool {
    path.exists()
        && std::fs::read_to_string(marker(path))
            .map(|s| s.trim() == sha256)
            .unwrap_or(false)
}

pub fn runtime_installed(ai: &Path, runtime: &Runtime) -> bool {
    let dir = runtime_dir(ai, runtime);
    runtime_binary(ai, runtime).exists() && verified(&dir, runtime.asset.sha256)
}

pub fn model_installed(ai: &Path, model: &Model) -> bool {
    verified(&model_path(ai, model), model.asset.sha256)
}

/// Spazio occupato dalla cartella, in byte (i collegamenti simbolici non contano).
pub fn disk_usage(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => disk_usage(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

/// Richiesta di annullamento dello scaricamento in corso.
pub static CANCEL: AtomicBool = AtomicBool::new(false);

/// Scarica `asset` in `dest` scrivendo su disco man mano (il file non passa tutto dalla
/// memoria), controlla dimensione e impronta e solo alla fine rinomina il file. `progress`
/// riceve i byte arrivati.
pub async fn download(
    asset: &Asset,
    dest: &Path,
    mut progress: impl FnMut(u64),
) -> Result<(), String> {
    if let Some(dir) = dest.parent() {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|e| e.to_string())?;
    }
    let part = dest.with_extension("part");
    let resp = reqwest::Client::new()
        .get(asset.url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("scaricamento non riuscito ({}): {e}", asset.file))?;
    let mut file = tokio::fs::File::create(&part)
        .await
        .map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut received: u64 = 0;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        if CANCEL.load(Ordering::Relaxed) {
            drop(file);
            let _ = tokio::fs::remove_file(&part).await;
            return Err("annullato".to_string());
        }
        let chunk = chunk.map_err(|e| format!("connessione interrotta: {e}"))?;
        hasher.update(&chunk);
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
        received += chunk.len() as u64;
        progress(received);
    }
    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);
    let digest = hex(&hasher.finalize());
    if received != asset.size || digest != asset.sha256 {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(format!(
            "il file scaricato non è quello atteso ({}): impronta {digest}, {received} byte",
            asset.file
        ));
    }
    tokio::fs::rename(&part, dest)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Segna come verificata l'installazione di `path` (file del modello o cartella del programma).
pub fn mark_verified(path: &Path, sha256: &str) -> Result<(), String> {
    std::fs::write(marker(path), sha256).map_err(|e| e.to_string())
}

/// Estrae dall'archivio di llama.cpp solo quello che serve al server: il programma, le sue
/// librerie (`.dylib`, anche come collegamenti simbolici) e la licenza.
pub fn extract_runtime(archive: &Path, ai: &Path, runtime: &Runtime) -> Result<(), String> {
    let dir = runtime_dir(ai, runtime);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    let parent = dir.parent().ok_or("cartella non valida")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
    for entry in tar.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path().map_err(|e| e.to_string())?.into_owned();
        if wanted(&path, runtime) {
            // unpack_in rifiuta i percorsi che escono dalla cartella.
            entry.unpack_in(parent).map_err(|e| e.to_string())?;
        }
    }
    if !runtime_binary(ai, runtime).exists() {
        return Err(format!("{} non trovato nell'archivio", runtime.binary));
    }
    Ok(())
}

fn wanted(path: &Path, runtime: &Runtime) -> bool {
    let mut parts = path.components();
    let top = parts
        .next()
        .map(|c| c.as_os_str().to_string_lossy().into_owned());
    let rest: PathBuf = parts.collect();
    if top.as_deref() != Some(runtime.folder) || rest.components().count() != 1 {
        return false;
    }
    let name = rest.to_string_lossy();
    name == runtime.binary || name == "LICENSE" || name.ends_with(".dylib") || name.ends_with(".so")
}

/// Toglie i file di versioni precedenti (altri modelli, altre versioni del programma).
pub fn remove_stale(ai: &Path, model: &Model, runtime: Option<&Runtime>) {
    let keep_model = [
        model.asset.file.to_string(),
        format!("{}.sha256", model.asset.file),
    ];
    remove_others(&ai.join("models"), &keep_model);
    if let Some(runtime) = runtime {
        let keep_runtime = [
            runtime.folder.to_string(),
            format!("{}.sha256", runtime.folder),
        ];
        remove_others(&ai.join("runtime"), &keep_runtime);
    }
}

fn remove_others(dir: &Path, keep: &[String]) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if keep.contains(&name) {
            continue;
        }
        let path = e.path();
        let _ = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RT: Runtime = Runtime {
        asset: Asset {
            file: "x.tar.gz",
            url: "",
            sha256: "",
            size: 0,
        },
        folder: "llama-b1",
        binary: "llama-server",
    };

    #[test]
    fn only_server_files_are_extracted() {
        assert!(wanted(Path::new("llama-b1/llama-server"), &RT));
        assert!(wanted(Path::new("llama-b1/libllama.1.dylib"), &RT));
        assert!(wanted(Path::new("llama-b1/LICENSE"), &RT));
        assert!(!wanted(Path::new("llama-b1/llama-cli"), &RT));
        assert!(!wanted(Path::new("llama-b1/"), &RT));
        assert!(!wanted(Path::new("altro/llama-server"), &RT));
        assert!(!wanted(Path::new("llama-b1/sub/libx.dylib"), &RT));
    }

    #[test]
    fn markers_sit_next_to_the_file() {
        assert_eq!(
            marker(Path::new("/a/models/m.gguf")),
            PathBuf::from("/a/models/m.gguf.sha256")
        );
        assert_eq!(
            marker(Path::new("/a/runtime/llama-b1")),
            PathBuf::from("/a/runtime/llama-b1.sha256")
        );
    }

    #[test]
    fn verified_needs_matching_marker() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("m.gguf");
        assert!(!verified(&f, "abc"));
        std::fs::write(&f, b"x").unwrap();
        assert!(!verified(&f, "abc"));
        mark_verified(&f, "abc").unwrap();
        assert!(verified(&f, "abc"));
        assert!(!verified(&f, "def"));
    }

    #[test]
    fn stale_files_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let models = dir.path().join("models");
        std::fs::create_dir_all(&models).unwrap();
        std::fs::write(models.join(MODEL.asset.file), b"x").unwrap();
        std::fs::write(models.join("vecchio.gguf"), b"x").unwrap();
        remove_stale(dir.path(), &MODEL, None);
        assert!(models.join(MODEL.asset.file).exists());
        assert!(!models.join("vecchio.gguf").exists());
    }

    #[test]
    fn hex_is_lowercase() {
        assert_eq!(hex(&[0, 15, 255]), "000fff");
    }
}
