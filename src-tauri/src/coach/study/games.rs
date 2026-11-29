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

/// Una partita pronta per l'analisi.
pub struct LoadedGame {
    /// Posizioni dalla iniziale all'ultima: `positions[k]` è prima della mossa k+1.
    pub positions: Vec<Chess>,
    pub fens: Vec<String>,
    pub white: String,
    pub black: String,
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

/// Legge una partita dal database.
pub fn load_game(pool: &Arc<Pool<DuckdbConnectionManager>>, id: i32) -> Result<LoadedGame, String> {
    let conn = pool.get().map_err(|e| e.to_string())?;
    let (fen, movedata, white, black): (Option<String>, Vec<u8>, Option<String>, Option<String>) =
        conn.query_row(
            "SELECT fen, movedata, white, black FROM games WHERE id = ?",
            duckdb::params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map_err(|e| e.to_string())?;
    let fen = fen.filter(|f| !f.trim().is_empty());
    let moves = mainline_moves(&movedata, fen.as_deref())?;
    let positions = positions_from(fen.as_deref(), &moves)?;
    let fens = positions.iter().map(fen_of).collect();
    Ok(LoadedGame {
        positions,
        fens,
        white: white.unwrap_or_default(),
        black: black.unwrap_or_default(),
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
            positions: vec![],
            fens: vec![],
            white: "Luigik28".into(),
            black: "Rivale".into(),
        };
        assert_eq!(g.color_of("luigik28"), Some(Color::White));
        assert_eq!(g.color_of("RIVALE"), Some(Color::Black));
        assert_eq!(g.color_of("altro"), None);
    }
}
