//! Strutture di pedoni e squilibri di materiale di una posizione (Lezione; logica pura, testabile).
//!
//! Le strutture sono quelle classiche del mediogioco (pedone isolato, pedoni sospesi, Carlsbad,
//! catena francese e dell'Est indiano, Maroczy, riccio, siciliana, Stonewall, centro aperto),
//! riconosciute dalla sola posizione dei pedoni sulle colonne c, d, e, f. Ogni struttura ha un
//! "proprietario" (per esempio chi ha il pedone isolato): per il giocatore diventa `:own` o `:opp`.

use shakmaty::{Bitboard, Board, Color, File, Piece, Rank, Role, Square};

/// Struttura riconosciuta e colore che la "possiede", se ha senso.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Structure {
    pub key: &'static str,
    pub owner: Option<Color>,
}

fn pawns(board: &Board, color: Color) -> Bitboard {
    board.by_piece(Piece {
        color,
        role: Role::Pawn,
    })
}

/// Traversa vista da `color` (1 = la sua prima traversa).
fn rank(color: Color, relative: u32) -> Rank {
    let r = Rank::new(relative - 1);
    match color {
        Color::White => r,
        Color::Black => r.flip_vertical(),
    }
}

/// Pedoni di `color` su colonna e traversa relativa.
fn at(board: &Board, color: Color, file: File, relative: u32) -> bool {
    pawns(board, color).contains(Square::from_coords(file, rank(color, relative)))
}

fn on_file(board: &Board, color: Color, file: File) -> bool {
    (pawns(board, color) & Bitboard::from_file(file)).any()
}

fn count_on_file(board: &Board, color: Color, file: File) -> usize {
    (pawns(board, color) & Bitboard::from_file(file)).count()
}

/// Riccio di `y` contro c4+e4 di `x`.
fn hedgehog(b: &Board, x: Color, y: Color) -> bool {
    at(b, x, File::C, 4)
        && at(b, x, File::E, 4)
        && !on_file(b, x, File::D)
        && !on_file(b, y, File::C)
        && at(b, y, File::D, 3)
        && at(b, y, File::E, 3)
        && (at(b, y, File::B, 3) || at(b, y, File::A, 3))
}

/// Maroczy di `x`: c4+e4 senza pedone d, contro una siciliana senza pedone c.
fn maroczy(b: &Board, x: Color, y: Color) -> bool {
    at(b, x, File::C, 4)
        && at(b, x, File::E, 4)
        && !on_file(b, x, File::D)
        && !on_file(b, y, File::C)
        && (at(b, y, File::D, 2) || at(b, y, File::D, 3))
}

/// Siciliana di `y` (senza pedone c) contro e4 di `x` (senza pedone d): Scheveningen d6+e6.
fn scheveningen(b: &Board, x: Color, y: Color) -> bool {
    at(b, x, File::E, 4)
        && !on_file(b, x, File::D)
        && !on_file(b, y, File::C)
        && at(b, y, File::D, 3)
        && at(b, y, File::E, 3)
}

/// Siciliana di `y` con d6+e5 (Boleslavsky): casa d5 debole ma controllo del centro.
fn boleslavsky(b: &Board, x: Color, y: Color) -> bool {
    at(b, x, File::E, 4)
        && !on_file(b, x, File::D)
        && !on_file(b, y, File::C)
        && at(b, y, File::D, 3)
        && at(b, y, File::E, 4)
}

/// Pedone isolato di donna di `x` (d4/d5 senza pedoni c ed e), senza pedone d avversario.
fn iqp(b: &Board, x: Color, y: Color) -> bool {
    count_on_file(b, x, File::D) == 1
        && (at(b, x, File::D, 4) || at(b, x, File::D, 5))
        && !on_file(b, x, File::C)
        && !on_file(b, x, File::E)
        && !on_file(b, y, File::D)
}

/// Pedoni sospesi di `x`: c4+d4 senza pedoni b ed e, senza pedoni c e d avversari.
fn hanging(b: &Board, x: Color, y: Color) -> bool {
    at(b, x, File::C, 4)
        && at(b, x, File::D, 4)
        && !on_file(b, x, File::B)
        && !on_file(b, x, File::E)
        && !on_file(b, y, File::C)
        && !on_file(b, y, File::D)
}

/// Carlsbad: `x` ha d4 ed e2/e3 senza pedone c (attacco di minoranza), `y` ha d5 e c6/c7 senza
/// pedone e.
fn carlsbad(b: &Board, x: Color, y: Color) -> bool {
    at(b, x, File::D, 4)
        && !on_file(b, x, File::C)
        && (at(b, x, File::E, 2) || at(b, x, File::E, 3))
        && at(b, y, File::D, 4)
        && (at(b, y, File::C, 2) || at(b, y, File::C, 3))
        && !on_file(b, y, File::E)
}

/// Catena francese: `x` ha d4+e5, `y` ha d5+e6.
fn french(b: &Board, x: Color, y: Color) -> bool {
    at(b, x, File::D, 4) && at(b, x, File::E, 5) && at(b, y, File::D, 4) && at(b, y, File::E, 3)
}

/// Catena dell'Est indiano: `x` ha d5+e4, `y` ha d6+e5.
fn kings_indian(b: &Board, x: Color, y: Color) -> bool {
    at(b, x, File::D, 5) && at(b, x, File::E, 4) && at(b, y, File::D, 3) && at(b, y, File::E, 4)
}

/// Stonewall di `x`: d4, e3, f4.
fn stonewall(b: &Board, x: Color, _y: Color) -> bool {
    at(b, x, File::D, 4) && at(b, x, File::E, 3) && at(b, x, File::F, 4)
}

type Pattern = fn(&Board, Color, Color) -> bool;

/// In ordine: le prime sono le più specifiche. Il secondo valore dice se la struttura appartiene
/// a `y` (riccio e siciliane) invece che a `x`.
const PATTERNS: [(&str, Pattern, bool); 10] = [
    ("hedgehog", hedgehog, true),
    ("maroczy", maroczy, false),
    ("scheveningen", scheveningen, true),
    ("boleslavsky", boleslavsky, true),
    ("iqp", iqp, false),
    ("hanging", hanging, false),
    ("carlsbad", carlsbad, false),
    ("french", french, false),
    ("kingsIndian", kings_indian, false),
    ("stonewall", stonewall, false),
];

/// Struttura di pedoni della posizione, se è una di quelle riconosciute.
pub fn pawn_structure(board: &Board) -> Option<Structure> {
    for (key, pattern, owned_by_y) in PATTERNS {
        for x in [Color::White, Color::Black] {
            if pattern(board, x, !x) {
                return Some(Structure {
                    key,
                    owner: Some(if owned_by_y { !x } else { x }),
                });
            }
        }
    }
    let center = Bitboard::from_file(File::D) | Bitboard::from_file(File::E);
    (board.pawns() & center).is_empty().then_some(Structure {
        key: "openCenter",
        owner: None,
    })
}

/// Chiave della struttura per il giocatore `me`: "iqp:own", "iqp:opp" o "openCenter".
pub fn structure_key(s: Structure, me: Color) -> String {
    match s.owner {
        Some(c) if c == me => format!("{}:own", s.key),
        Some(_) => format!("{}:opp", s.key),
        None => s.key.to_string(),
    }
}

fn count(board: &Board, color: Color, role: Role) -> usize {
    board.by_piece(Piece { color, role }).count()
}

/// Squilibri di materiale dal punto di vista di `me`: coppia degli alfieri, alfieri di colore
/// contrario, qualità in più o in meno, alfiere contro cavallo.
pub fn imbalances(board: &Board, me: Color) -> Vec<&'static str> {
    let opp = !me;
    let (b_me, b_opp) = (
        count(board, me, Role::Bishop),
        count(board, opp, Role::Bishop),
    );
    let (n_me, n_opp) = (
        count(board, me, Role::Knight),
        count(board, opp, Role::Knight),
    );
    let (r_me, r_opp) = (count(board, me, Role::Rook), count(board, opp, Role::Rook));
    let mut out = Vec::new();

    if b_me >= 2 && b_opp < 2 {
        out.push("bishopPair:own");
    } else if b_opp >= 2 && b_me < 2 {
        out.push("bishopPair:opp");
    }
    if b_me == 1 && b_opp == 1 {
        let sq = |c: Color| {
            board
                .by_piece(Piece {
                    color: c,
                    role: Role::Bishop,
                })
                .first()
        };
        if let (Some(a), Some(b)) = (sq(me), sq(opp)) {
            if a.is_light() != b.is_light() {
                out.push("oppositeBishops");
            }
        }
    }
    let minors_diff = (b_me + n_me) as i32 - (b_opp + n_opp) as i32;
    let rooks_diff = r_me as i32 - r_opp as i32;
    if rooks_diff == 1 && minors_diff == -1 {
        out.push("exchange:own");
    } else if rooks_diff == -1 && minors_diff == 1 {
        out.push("exchange:opp");
    }
    if b_me + n_me == 1 && b_opp + n_opp == 1 {
        if b_me == 1 && n_opp == 1 {
            out.push("bishopVsKnight:own");
        } else if n_me == 1 && b_opp == 1 {
            out.push("bishopVsKnight:opp");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::{fen::Fen, san::San, CastlingMode, Chess, Position};

    fn board(fen: &str) -> Board {
        let pos: Chess = fen
            .parse::<Fen>()
            .unwrap()
            .into_setup()
            .position(CastlingMode::Standard)
            .unwrap();
        pos.board().clone()
    }

    fn after(moves: &str) -> Board {
        let mut pos = Chess::default();
        for t in moves.split_whitespace() {
            let m = t.parse::<San>().unwrap().to_move(&pos).unwrap();
            pos.play_unchecked(m);
        }
        pos.board().clone()
    }

    fn key(b: &Board, me: Color) -> Option<String> {
        pawn_structure(b).map(|s| structure_key(s, me))
    }

    #[test]
    fn classic_structures_from_real_lines() {
        // Difesa Tarrasch: dopo dxc5 Bxc5 il Nero ha il pedone isolato in d5.
        let tarrasch =
            after("d4 d5 c4 e6 Nc3 c5 cxd5 exd5 Nf3 Nc6 g3 Nf6 Bg2 Be7 O-O O-O dxc5 Bxc5");
        assert_eq!(key(&tarrasch, Color::Black).as_deref(), Some("iqp:own"));
        assert_eq!(key(&tarrasch, Color::White).as_deref(), Some("iqp:opp"));

        // Gambetto di donna rifiutato, variante di cambio: Carlsbad del Bianco.
        let carlsbad = after("d4 d5 c4 e6 Nc3 Nf6 cxd5 exd5 Bg5 c6 e3 Be7");
        assert_eq!(
            key(&carlsbad, Color::White).as_deref(),
            Some("carlsbad:own")
        );

        // Francese, variante di spinta.
        let french = after("e4 e6 d4 d5 e5 c5 c3 Nc6 Nf3 Qb6");
        assert_eq!(key(&french, Color::White).as_deref(), Some("french:own"));

        // Est indiano classico con d5.
        let kid = after("d4 Nf6 c4 g6 Nc3 Bg7 e4 d6 Nf3 O-O Be2 e5 O-O Nc6 d5 Ne7");
        assert_eq!(key(&kid, Color::Black).as_deref(), Some("kingsIndian:opp"));

        // Siciliana Scheveningen.
        let schev = after("e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6 Nc3 e6");
        assert_eq!(
            key(&schev, Color::Black).as_deref(),
            Some("scheveningen:own")
        );

        // Najdorf con e5: Boleslavsky.
        let bol = after("e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6 Nc3 a6 Be2 e5");
        assert_eq!(key(&bol, Color::White).as_deref(), Some("boleslavsky:opp"));

        // Maroczy: c4+e4 contro la Dragone accelerata.
        let maroczy = after("e4 c5 Nf3 Nc6 d4 cxd4 Nxd4 g6 c4 Bg7");
        assert_eq!(key(&maroczy, Color::White).as_deref(), Some("maroczy:own"));
    }

    #[test]
    fn hanging_pawns_hedgehog_stonewall_open_center() {
        // Pedoni sospesi del Nero su c5 e d5.
        let hanging = board("r2q1rk1/p3bppp/5n2/2pp4/8/1P2PN2/PB3PPP/R2Q1RK1 w - - 0 13");
        assert_eq!(key(&hanging, Color::Black).as_deref(), Some("hanging:own"));

        // Riccio del Nero: a6 b6 d6 e6 contro c4 e4.
        let hedgehog = board("r1bqk2r/4bppp/pp1ppn2/8/2P1P3/2N2N2/PP2BPPP/R1BQ1RK1 w kq - 0 10");
        assert_eq!(
            key(&hedgehog, Color::Black).as_deref(),
            Some("hedgehog:own")
        );

        // Stonewall del Nero: d5 e6 f5.
        let stonewall = board("rnbq1rk1/ppp1b1pp/4pn2/3p1p2/2PP4/5NP1/PP2PPBP/RNBQ1RK1 w - - 0 7");
        assert_eq!(
            key(&stonewall, Color::White).as_deref(),
            Some("stonewall:opp")
        );

        // Nessun pedone sulle colonne d ed e.
        let open = board("r1bq1rk1/pp3ppp/2n2n2/2b5/8/2N2N2/PP3PPP/R1BQKB1R w KQ - 0 9");
        assert_eq!(key(&open, Color::White).as_deref(), Some("openCenter"));

        // Posizione iniziale: nessuna struttura riconosciuta.
        assert_eq!(key(&Chess::default().board().clone(), Color::White), None);
    }

    #[test]
    fn material_imbalances() {
        // Il Bianco ha la coppia degli alfieri; il Nero solo un cavallo.
        let b = board("r2qk2r/ppp2ppp/2n5/8/8/2B5/PPP2PPP/R2QKB1R w KQkq - 0 1");
        assert_eq!(imbalances(&b, Color::White), vec!["bishopPair:own"]);
        // Per il Nero: niente alfiere contro cavallo, perché il Bianco ha due pezzi minori.
        assert_eq!(imbalances(&b, Color::Black), vec!["bishopPair:opp"]);

        // Alfieri di colore contrario: d4 (casa scura) contro e6 (casa chiara).
        let ocb = board("6k1/5ppp/4b3/8/3B4/8/5PPP/6K1 w - - 0 1");
        assert_eq!(imbalances(&ocb, Color::White), vec!["oppositeBishops"]);

        // Torre contro alfiere: il Bianco ha la qualità in più.
        let exch = board("6k1/5ppp/4b3/8/8/8/5PPP/3R2K1 w - - 0 1");
        assert_eq!(imbalances(&exch, Color::White), vec!["exchange:own"]);
        assert_eq!(imbalances(&exch, Color::Black), vec!["exchange:opp"]);

        // Alfiere del Bianco contro cavallo del Nero.
        let bn = board("6k1/5ppp/4n3/8/8/2B5/5PPP/6K1 w - - 0 1");
        assert_eq!(imbalances(&bn, Color::White), vec!["bishopVsKnight:own"]);
        assert_eq!(imbalances(&bn, Color::Black), vec!["bishopVsKnight:opp"]);
    }
}
