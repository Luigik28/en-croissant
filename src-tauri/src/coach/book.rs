//! Mosse "da libro": quelle che seguono la teoria delle aperture.
//!
//! La fonte è l'elenco delle aperture già incluso nell'app (`src-tauri/data/*.tsv`, circa 3.600
//! posizioni con nome ed ECO). Una mossa è da libro se la posizione che raggiunge è nell'elenco,
//! oppure se è una mossa intermedia prima dell'ultima posizione dell'elenco raggiunta dalla linea:
//! molte mosse di teoria non hanno un nome proprio.

use shakmaty::fen::Fen;

use crate::opening::is_book_position;

/// Indice dell'ultima posizione di `fens` che compare nell'elenco delle aperture, 0 se nessuna.
/// `fens[0]` è la posizione iniziale della linea e `fens[i]` quella dopo la mossa i:
/// le mosse da 1 a questo indice sono da libro. Le FEN non valide contano come fuori dal libro.
pub fn last_book_index(fens: &[String]) -> u32 {
    fens.iter()
        .enumerate()
        .skip(1)
        .filter(|(_, fen)| {
            fen.parse::<Fen>()
                .map(|f| is_book_position(&f.into_setup()))
                .unwrap_or(false)
        })
        .map(|(i, _)| i as u32)
        .last()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::{san::San, Chess, EnPassantMode, Position};

    /// FEN della posizione iniziale e di quella dopo ogni mossa della linea.
    fn fens(moves: &str) -> Vec<String> {
        let mut pos = Chess::default();
        let mut out = vec![Fen::from_position(&pos, EnPassantMode::Legal).to_string()];
        for token in moves.split_whitespace() {
            let san: San = token.parse().expect("san");
            let m = san.to_move(&pos).expect("mossa legale");
            pos.play_unchecked(m);
            out.push(Fen::from_position(&pos, EnPassantMode::Legal).to_string());
        }
        out
    }

    #[test]
    fn ruy_lopez_is_book() {
        assert_eq!(last_book_index(&fens("e4 e5 Nf3 Nc6 Bb5")), 5);
    }

    #[test]
    fn book_ends_where_the_game_leaves_theory() {
        // 3... Qh4 non è teoria: il libro finisce con 3. Bc4.
        assert_eq!(last_book_index(&fens("e4 e5 Nf3 Nc6 Bc4 Qh4 Nxh4")), 5);
    }

    #[test]
    fn transposition_is_recognized() {
        // Stessa posizione di 1. d4 d5 2. Nf3, con contatori diversi.
        let line = fens("Nf3 d5 d4");
        assert_eq!(last_book_index(&line), 3);
    }

    #[test]
    fn only_named_moves_are_book() {
        // 1. h4 è l'apertura Kádas; il resto no.
        assert_eq!(last_book_index(&fens("h4 h5 Rh3 Rh6")), 1);
    }

    #[test]
    fn nothing_is_book_without_theory() {
        assert_eq!(last_book_index(&fens("")), 0);
        assert_eq!(last_book_index(&[]), 0);
        assert_eq!(last_book_index(&["non una fen".to_string()]), 0);
    }
}
