//! Fork (sezione web): aggiorna il database di un account Lichess o Chess.com con le partite
//! nuove, come il pulsante di download della sezione Utente (`AccountCard.tsx`). Là il lavoro è
//! diviso tra interfaccia e Rust e Chess.com scrive i file dall'interfaccia; qui è tutto in Rust,
//! così la pagina web non ha bisogno di accedere ai file.

use std::path::{Path, PathBuf};

use crate::db::{
    convert_pgn, delete_empty_games, get_games, GameQuery, GameSort, QueryOptions, SortDirection,
};
use crate::fs::download_file;
use crate::progress::update_progress;
use crate::AppState;
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, NaiveTime};
use serde::Deserialize;

/// Nome utente accettabile (niente percorsi): lettere, cifre, `_` e `-`.
fn valid_username(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Data e ora (UTC, in millisecondi) della partita più recente del database, come
/// `getLastGameDate` in `AccountCard.tsx`.
async fn last_game_ms(db: &Path, state: tauri::State<'_, AppState>) -> Option<i64> {
    if !db.exists() {
        return None;
    }
    let query = GameQuery {
        options: Some(QueryOptions {
            skip_count: true,
            page: Some(1),
            page_size: Some(1),
            sort: GameSort::Date,
            direction: SortDirection::Desc,
        }),
        ..Default::default()
    };
    let games = get_games(db.to_path_buf(), query, state).await.ok()?;
    let game = games.data.into_iter().next()?;
    let date = NaiveDate::parse_from_str(game.date.as_deref()?, "%Y.%m.%d").ok()?;
    let time = NaiveTime::parse_from_str(game.time.as_deref()?, "%H:%M:%S").ok()?;
    Some(NaiveDateTime::new(date, time).and_utc().timestamp_millis())
}

#[derive(Deserialize)]
struct Archives {
    archives: Vec<String>,
}

#[derive(Deserialize)]
struct ArchiveGames {
    games: Vec<ArchiveGame>,
}

#[derive(Deserialize)]
struct ArchiveGame {
    pgn: Option<String>,
}

/// Anno e mese di un archivio di Chess.com (l'indirizzo finisce con `/AAAA/MM`).
fn archive_month(url: &str) -> Option<(i32, u32)> {
    let mut parts = url.trim_end_matches('/').rsplit('/');
    let month = parts.next()?.parse().ok()?;
    let year = parts.next()?.parse().ok()?;
    Some((year, month))
}

/// Scarica le partite di Chess.com dal mese dell'ultima partita in poi (come
/// `downloadChessCom`) e le scrive nel PGN.
async fn download_chesscom(
    app: &tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    progress_id: &str,
    username: &str,
    since_ms: Option<i64>,
    pgn: &Path,
) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .user_agent(format!(
            "EnCroissant/{} (https://github.com/franciscoBSalgueiro/en-croissant)",
            app.package_info().version
        ))
        .build()
        .map_err(|e| e.to_string())?;
    let archives: Archives = client
        .get(format!(
            "https://api.chess.com/pub/player/{}/games/archives",
            username.to_lowercase()
        ))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Chess.com: {e}"))?
        .json()
        .await
        .map_err(|e| format!("Chess.com: {e}"))?;
    let since = since_ms
        .and_then(DateTime::from_timestamp_millis)
        .map(|d| (d.year(), d.month()));
    let wanted: Vec<&String> = archives
        .archives
        .iter()
        .filter(|a| match (since, archive_month(a)) {
            (Some(since), Some(month)) => month >= since,
            _ => true,
        })
        .collect();

    let mut text = String::new();
    for (i, archive) in wanted.iter().enumerate() {
        let games: ArchiveGames = client
            .get(archive.as_str())
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| format!("Chess.com: {e}"))?
            .json()
            .await
            .map_err(|e| format!("Chess.com: {e}"))?;
        for game in games.games.into_iter().filter_map(|g| g.pgn) {
            text.push_str(&game);
            text.push_str("\n\n");
        }
        let _ = update_progress(
            &state.progress_state,
            app,
            progress_id.to_string(),
            (i + 1) as f32 / wanted.len() as f32 * 90.0,
            false,
        );
    }
    std::fs::write(pgn, text).map_err(|e| e.to_string())
}

/// Aggiorna il database `<username>_<site>.duckdb` nella cartella dei database con le partite
/// nuove. L'avanzamento si legge con `get_progress("web_update_<site>_<username>")`.
#[tauri::command]
#[specta::specta]
pub async fn web_update_account(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    site: String,
    username: String,
    token: Option<String>,
    db_dir: PathBuf,
) -> Result<(), String> {
    if site != "lichess" && site != "chesscom" {
        return Err(format!("Sito sconosciuto: {site}"));
    }
    if !valid_username(&username) {
        return Err(format!("Nome utente non valido: {username}"));
    }
    if !db_dir.is_dir() {
        return Err(format!(
            "Cartella dei database non trovata: {}",
            db_dir.display()
        ));
    }
    let pgn = db_dir.join(format!("{username}_{site}.pgn"));
    let db = db_dir.join(format!("{username}_{site}.duckdb"));
    let progress_id = format!("web_update_{site}_{username}");
    let _ = update_progress(&state.progress_state, &app, progress_id.clone(), 0.0, false);

    let since = last_game_ms(&db, state.clone()).await;
    if site == "lichess" {
        let mut url = format!(
            "https://lichess.org/api/games/user/{username}?perfType=ultraBullet,bullet,blitz,rapid,classical,correspondence&rated=true&sort=dateAsc"
        );
        if let Some(ms) = since {
            url.push_str(&format!("&since={ms}"));
        }
        download_file(
            progress_id.clone(),
            url,
            pgn.clone(),
            app.clone(),
            state.clone(),
            token.filter(|t| !t.is_empty()),
            Some(false),
            None,
        )
        .await
        .map_err(|e| format!("Lichess: {e}"))?;
    } else {
        download_chesscom(&app, state.clone(), &progress_id, &username, since, &pgn).await?;
    }

    let _ = update_progress(
        &state.progress_state,
        &app,
        progress_id.clone(),
        95.0,
        false,
    );
    let title = format!(
        "{username} {}",
        if site == "lichess" {
            "Lichess"
        } else {
            "Chess.com"
        }
    );
    convert_pgn(
        vec![pgn],
        db.clone(),
        since.map(|ms| (ms / 1000) as i32),
        app.clone(),
        title,
        None,
        state.clone(),
    )
    .await
    .map_err(|e| e.to_string())?;
    delete_empty_games(db, state.clone())
        .await
        .map_err(|e| e.to_string())?;
    let _ = update_progress(&state.progress_state, &app, progress_id, 100.0, true);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usernames_cannot_be_paths() {
        assert!(valid_username("Luigik28"));
        assert!(valid_username("some_player-1"));
        assert!(!valid_username("../x"));
        assert!(!valid_username("a/b"));
        assert!(!valid_username(""));
    }

    #[test]
    fn archive_months_are_parsed() {
        assert_eq!(
            archive_month("https://api.chess.com/pub/player/x/games/2026/11"),
            Some((2026, 11))
        );
        assert_eq!(archive_month("nonsense"), None);
    }
}
