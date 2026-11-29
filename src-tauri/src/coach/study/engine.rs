//! Un processo Stockfish per l'analisi in blocco: 1 thread, poca hash, prime due scelte.
//! Le linee escono come `BestMoves` (stesso formato di report e Coach, punteggi dal punto di
//! vista del Bianco) grazie a `parse_uci_attrs` di `chess.rs`.

use std::path::PathBuf;

use shakmaty::{fen::Fen, Chess, Position};
use vampirc_uci::{parse_one, UciInfoAttribute, UciMessage};

use crate::chess::{parse_uci_attrs, BestMoves};
use crate::engine::{BaseEngine, GoMode};

/// Prime scelte del motore per ogni posizione (come il report).
const MULTIPV: usize = 2;

pub struct Worker {
    engine: BaseEngine,
}

impl Worker {
    pub async fn start(path: PathBuf, hash_mb: u32) -> Result<Self, String> {
        let mut engine = BaseEngine::spawn(path).await.map_err(|e| e.to_string())?;
        engine.init_uci().await.map_err(|e| e.to_string())?;
        for (name, value) in [
            ("Threads", "1".to_string()),
            ("Hash", hash_mb.to_string()),
            ("MultiPV", MULTIPV.to_string()),
        ] {
            engine
                .set_option(name, value)
                .await
                .map_err(|e| e.to_string())?;
        }
        engine.send("isready").await.map_err(|e| e.to_string())?;
        engine
            .wait_for("readyok")
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self { engine })
    }

    /// Chiude il processo del motore.
    pub async fn quit(mut self) {
        let _ = self.engine.quit().await;
    }

    /// Analizza `pos` fino a `depth`. Restituisce le linee complete della profondità più alta
    /// raggiunta (una o due, secondo le mosse legali).
    pub async fn analyze(&mut self, pos: &Chess, depth: u32) -> Result<Vec<BestMoves>, String> {
        let fen = Fen::from_position(pos, shakmaty::EnPassantMode::Legal);
        let wanted = MULTIPV.min(pos.legal_moves().len()).max(1);
        self.engine
            .set_position(&fen.to_string(), &[])
            .await
            .map_err(|e| e.to_string())?;
        self.engine
            .go(&GoMode::Depth(depth))
            .await
            .map_err(|e| e.to_string())?;

        // Ultima linea per ogni multipv, con la sua profondità; `complete` è l'ultimo gruppo in cui
        // tutte le linee avevano la stessa profondità.
        let mut current: Vec<Option<(u32, BestMoves)>> = vec![None; wanted];
        let mut complete: Option<Vec<BestMoves>> = None;
        let reader = self
            .engine
            .reader
            .as_mut()
            .ok_or_else(|| "motore scollegato".to_string())?;
        loop {
            let line = reader
                .next_line()
                .await
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "il motore si è chiuso".to_string())?;
            match parse_one(&line) {
                UciMessage::Info(attrs) => {
                    let mut line_depth = None;
                    let mut multipv = 1usize;
                    for a in &attrs {
                        match a {
                            UciInfoAttribute::Depth(d) => line_depth = Some(*d),
                            UciInfoAttribute::MultiPv(k) => multipv = *k as usize,
                            _ => {}
                        }
                    }
                    let (Some(d), true) = (line_depth, (1..=wanted).contains(&multipv)) else {
                        continue;
                    };
                    // Righe senza variante (per esempio "currmove") vengono scartate qui.
                    let Ok(best) = parse_uci_attrs(attrs, &fen, &[]) else {
                        continue;
                    };
                    current[multipv - 1] = Some((d, best));
                    if multipv == wanted
                        && current
                            .iter()
                            .all(|c| c.as_ref().is_some_and(|(cd, _)| *cd == d))
                    {
                        complete = Some(current.iter().flatten().map(|(_, b)| b.clone()).collect());
                    }
                }
                UciMessage::BestMove { .. } => break,
                _ => {}
            }
        }
        complete
            .or_else(|| {
                let partial: Vec<BestMoves> =
                    current.into_iter().flatten().map(|(_, b)| b).collect();
                (!partial.is_empty()).then_some(partial)
            })
            .ok_or_else(|| "nessuna linea dal motore".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::{fen::Fen, CastlingMode};

    /// Prova con Stockfish vero: `STOCKFISH_PATH=... cargo test real_engine -- --ignored`.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn real_engine() {
        let path = std::env::var("STOCKFISH_PATH").expect("STOCKFISH_PATH");
        let mut w = Worker::start(path.into(), 16).await.unwrap();

        let lines = w.analyze(&Chess::default(), 8).await.unwrap();
        assert_eq!(lines.len(), 2);
        let json = serde_json::to_value(&lines).unwrap();
        assert!(json[0]["score"]["value"]["type"].is_string());
        assert!(json[0]["sanMoves"][0].is_string());
        assert_eq!(json[0]["depth"].as_u64(), Some(8));

        // Una sola mossa legale: una sola linea.
        let fen: Fen = "6rk/8/8/8/8/8/8/r6K w - - 0 1".parse().unwrap(); // scacco: solo Kh2
        let pos: Chess = fen.into_setup().position(CastlingMode::Standard).unwrap();
        assert_eq!(pos.legal_moves().len(), 1);
        let lines = w.analyze(&pos, 6).await.unwrap();
        assert_eq!(lines.len(), 1);
    }
}
