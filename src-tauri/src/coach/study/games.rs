//! Partite dai database DuckDB dell'utente: solo la linea principale, senza varianti.

use std::sync::Arc;

use aix_chess_compression::{Decode, Decoder, EncodedGame};
use duckdb::DuckdbConnectionManager;
use r2d2::Pool;
use shakmaty::{fen::Fen, CastlingMode, Chess, Color, EnPassantMode, Move, Position};

/// Mosse della linea principale dai dati compressi di una partita (`movedata`).
/// `next_move` della libreria salta da sola le varianti, per ogni livello di compressione.
pub fn mainline_moves(bytes: &[u8], fen: Option<&str>) -> Result<Vec<Move>, String> {
    let game = EncodedGame::from_bytes(bytes).map_err(|e| e.to_string())?;
    let mut decoder = Decoder::new_with_initial_fen(&game, fen).map_err(|e| e.to_string())?;
    let mut moves = Vec::new();
    while let Some(m) = decoder.next_move() {
        moves.push(m.map_err(|e| e.to_string())?);
    }
    Ok(moves)
}

/// Una partita pronta per l'analisi e la classificazione.
#[derive(Default)]
pub struct LoadedGame {
    /// Posizioni dalla iniziale all'ultima: `positions[k]` è prima della mossa k+1.
    pub positions: Vec<Chess>,
    pub fens: Vec<String>,
    /// Mosse della linea principale: `moves[k]` porta da `positions[k]` a `positions[k+1]`.
    pub moves: Vec<Move>,
    pub white: String,
    pub black: String,
    /// "1-0", "0-1", "1/2-1/2" o altro se ignoto.
    pub result: String,
    /// "YYYY.MM.DD", se nota.
    pub date: Option<String>,
    pub time_control: String,
    pub white_elo: Option<i32>,
    pub black_elo: Option<i32>,
    /// Tempo rimasto dopo ogni mossa (`clocks[k]` dopo la mossa k+1), dai commenti `[%clk]`.
    pub clocks: Vec<Option<f64>>,
}

impl LoadedGame {
    /// Colore del giocatore, dal nome (senza distinguere maiuscole e minuscole).
    pub fn color_of(&self, player: &str) -> Option<Color> {
        if self.white.eq_ignore_ascii_case(player) {
            Some(Color::White)
        } else if self.black.eq_ignore_ascii_case(player) {
            Some(Color::Black)
        } else {
            None
        }
    }
}

fn start_position(fen: Option<&str>) -> Result<Chess, String> {
    match fen {
        None => Ok(Chess::default()),
        Some(fen) => {
            let setup = fen.parse::<Fen>().map_err(|e| e.to_string())?.into_setup();
            let mode = CastlingMode::detect(&setup);
            setup.position(mode).map_err(|e| e.to_string())
        }
    }
}

/// Posizioni giocando le mosse; si ferma alla prima mossa non legale (dati corrotti).
pub fn positions_from(fen: Option<&str>, moves: &[Move]) -> Result<Vec<Chess>, String> {
    let mut pos = start_position(fen)?;
    let mut positions = vec![pos.clone()];
    for m in moves {
        if !pos.is_legal(*m) {
            break;
        }
        pos.play_unchecked(*m);
        positions.push(pos.clone());
    }
    Ok(positions)
}

pub fn fen_of(pos: &Chess) -> String {
    Fen::from_position(pos, EnPassantMode::Legal).to_string()
}

/// Tempi dell'orologio della linea principale, dai commenti salvati nel database.
/// Se i commenti non si leggono, la partita resta senza tempi (non è un errore).
fn clocks_of(movedata: &[u8], annotations: Option<&[u8]>, fen: Option<&str>) -> Vec<Option<f64>> {
    use crate::db::annotations::{decode_movetext, restore_movetext};
    decode_movetext(movedata, fen)
        .and_then(|bare| restore_movetext(&bare, annotations))
        .map(|text| super::clocks::mainline_clocks(&text))
        .unwrap_or_default()
}

type GameRow = (
    Option<String>,
    Vec<u8>,
    Option<Vec<u8>>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i32>,
    Option<i32>,
);

/// Legge una partita dal database, con le informazioni che servono alla classificazione.
pub fn load_game(pool: &Arc<Pool<DuckdbConnectionManager>>, id: i32) -> Result<LoadedGame, String> {
    let conn = pool.get().map_err(|e| e.to_string())?;
    let (fen, movedata, annotations, white, black, result, tc, date, white_elo, black_elo): GameRow =
        conn.query_row(
            "SELECT fen, movedata, annotations, white, black, result, time_control,
                    strftime(utc_timestamp, '%Y.%m.%d'), white_rating, black_rating
             FROM games WHERE id = ?",
            duckdb::params![id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                ))
            },
        )
        .map_err(|e| e.to_string())?;
    let fen = fen.filter(|f| !f.trim().is_empty());
    let mut moves = mainline_moves(&movedata, fen.as_deref())?;
    let positions = positions_from(fen.as_deref(), &moves)?;
    moves.truncate(positions.len().saturating_sub(1));
    let fens = positions.iter().map(fen_of).collect();
    Ok(LoadedGame {
        positions,
        fens,
        moves,
        white: white.unwrap_or_default(),
        black: black.unwrap_or_default(),
        result: result.unwrap_or_default(),
        date,
        time_control: tc.unwrap_or_default(),
        white_elo,
        black_elo,
        clocks: clocks_of(&movedata, annotations.as_deref(), fen.as_deref()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use aix_chess_compression::{CompressionLevel, Encode, Encoder};
    use shakmaty::san::San;

    fn san(pos: &Chess, s: &str) -> Move {
        s.parse::<San>().unwrap().to_move(pos).unwrap()
    }

    #[test]
    fn mainline_skips_variations() {
        // 1. e4 e5 (1... c5 2. Nf3) 2. Nf3 Nc6
        let mut enc = Encoder::new_with_initial_fen(CompressionLevel::Low, None).unwrap();
        let mut pos = Chess::default();
        let e4 = san(&pos, "e4");
        enc.encode_move(e4).unwrap();
        pos.play_unchecked(e4);
        let e5 = san(&pos, "e5");
        enc.encode_move(e5).unwrap();
        let mut alt = pos.clone();
        pos.play_unchecked(e5);
        enc.encode_start_variation();
        let c5 = san(&alt, "c5");
        enc.encode_move(c5).unwrap();
        alt.play_unchecked(c5);
        enc.encode_move(san(&alt, "Nf3")).unwrap();
        enc.encode_end_variation();
        let nf3 = san(&pos, "Nf3");
        enc.encode_move(nf3).unwrap();
        pos.play_unchecked(nf3);
        enc.encode_move(san(&pos, "Nc6")).unwrap();
        let bytes = enc.finish().into_bytes();

        let moves = mainline_moves(&bytes, None).unwrap();
        let positions = positions_from(None, &moves).unwrap();
        assert_eq!(moves.len(), 4);
        assert_eq!(
            fen_of(positions.last().unwrap()),
            "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3"
        );
    }

    #[test]
    fn player_color_ignores_case() {
        let g = LoadedGame {
            white: "Luigik28".into(),
            black: "Rivale".into(),
            ..Default::default()
        };
        assert_eq!(g.color_of("luigik28"), Some(Color::White));
        assert_eq!(g.color_of("RIVALE"), Some(Color::Black));
        assert_eq!(g.color_of("altro"), None);
    }
}
