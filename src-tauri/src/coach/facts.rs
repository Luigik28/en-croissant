//! Fatti deterministici su una posizione, calcolati dal codice e non dall'LLM:
//! materiale, pezzi in presa, inchiodature, struttura pedonale, sicurezza del re,
//! fase della partita e tipo di errore. L'LLM riceve solo questi fatti già pronti.

use shakmaty::{
    attacks, fen::Fen, san::SanPlus, uci::UciMove, Bitboard, Board, CastlingMode, Chess, Color,
    File, Move, Piece, Position, Rank, Role, Square,
};

use super::types::CoachScore;

/// Come nel report di En Croissant: il matto vale ±1000 e le valutazioni sono limitate a ±1000.
pub const CP_CEILING: i32 = 1000;

// ---------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------

pub fn parse_position(fen: &str) -> Result<Chess, String> {
    let fen: Fen = fen.parse().map_err(|_| format!("FEN non valida: {fen}"))?;
    let setup = fen.into_setup();
    let mode = CastlingMode::detect(&setup);
    setup
        .position(mode)
        .map_err(|_| "posizione non valida".to_string())
}

pub fn parse_move(pos: &Chess, uci: &str) -> Result<Move, String> {
    let parsed =
        UciMove::from_ascii(uci.as_bytes()).map_err(|_| format!("mossa UCI non valida: {uci}"))?;
    parsed
        .to_move(pos)
        .map_err(|_| format!("mossa illegale nella posizione: {uci}"))
}

pub fn san(pos: &Chess, m: Move) -> String {
    SanPlus::from_move(pos.clone(), m).to_string()
}

/// Linea in notazione algebrica con i numeri di mossa, per esempio `21... Rfe8 22. Bxg7 Nf2+`.
pub fn line_san(pos: &Chess, uci_moves: &[String], max_plies: usize) -> String {
    let mut p = pos.clone();
    let mut out: Vec<String> = Vec::new();
    for (i, uci) in uci_moves.iter().take(max_plies).enumerate() {
        let Ok(m) = parse_move(&p, uci) else { break };
        let number = p.fullmoves().get();
        let san = SanPlus::from_move_and_play_unchecked(&mut p, m).to_string();
        if p.turn() == Color::Black {
            // Ha appena mosso il Bianco.
            out.push(format!("{number}. {san}"));
        } else if i == 0 {
            out.push(format!("{number}... {san}"));
        } else {
            out.push(san);
        }
    }
    out.join(" ")
}

/// Mossa in notazione algebrica con numero, per esempio `21... Bxf2+` o `22. Kh1`.
pub fn numbered_san(pos: &Chess, m: Move) -> String {
    let number = pos.fullmoves().get();
    let san = san(pos, m);
    match pos.turn() {
        Color::White => format!("{number}. {san}"),
        Color::Black => format!("{number}... {san}"),
    }
}

// ---------------------------------------------------------------------------
// Nomi in italiano
// ---------------------------------------------------------------------------

pub fn color_name(color: Color) -> &'static str {
    match color {
        Color::White => "Bianco",
        Color::Black => "Nero",
    }
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Pawn => "pedone",
        Role::Knight => "cavallo",
        Role::Bishop => "alfiere",
        Role::Rook => "torre",
        Role::Queen => "donna",
        Role::King => "re",
    }
}

fn role_plural(role: Role) -> &'static str {
    match role {
        Role::Pawn => "pedoni",
        Role::Knight => "cavalli",
        Role::Bishop => "alfieri",
        Role::Rook => "torri",
        Role::Queen => "donne",
        Role::King => "re",
    }
}

fn role_title(role: Role, plural: bool) -> &'static str {
    match (role, plural) {
        (Role::Pawn, false) => "Pedone",
        (Role::Pawn, true) => "Pedoni",
        (Role::Knight, false) => "Cavallo",
        (Role::Knight, true) => "Cavalli",
        (Role::Bishop, false) => "Alfiere",
        (Role::Bishop, true) => "Alfieri",
        (Role::Rook, false) => "Torre",
        (Role::Rook, true) => "Torri",
        (Role::Queen, false) => "Donna",
        (Role::Queen, true) => "Donne",
        (Role::King, _) => "Re",
    }
}

/// "il cavallo", "l'alfiere", "la torre"...
fn with_article(role: Role) -> &'static str {
    match role {
        Role::Pawn => "il pedone",
        Role::Knight => "il cavallo",
        Role::Bishop => "l'alfiere",
        Role::Rook => "la torre",
        Role::Queen => "la donna",
        Role::King => "il re",
    }
}

/// "un pedone", "un alfiere", "una torre", "la donna"...
pub(crate) fn with_indefinite(role: Role) -> &'static str {
    match role {
        Role::Pawn => "un pedone",
        Role::Knight => "un cavallo",
        Role::Bishop => "un alfiere",
        Role::Rook => "una torre",
        Role::Queen => "la donna",
        Role::King => "il re",
    }
}

/// "dal cavallo", "dall'alfiere", "dalla torre"...
fn with_da(role: Role) -> &'static str {
    match role {
        Role::Pawn => "dal pedone",
        Role::Knight => "dal cavallo",
        Role::Bishop => "dall'alfiere",
        Role::Rook => "dalla torre",
        Role::Queen => "dalla donna",
        Role::King => "dal re",
    }
}

/// Desinenza dell'aggettivo: "attaccato" / "attaccata".
pub(crate) fn ending(role: Role) -> char {
    match role {
        Role::Rook | Role::Queen => 'a',
        _ => 'o',
    }
}

/// "il cavallo in d4"
pub(crate) fn piece_at_sq(role: Role, sq: Square) -> String {
    format!("{} in {}", with_article(role), sq)
}

/// "il cavallo del Nero in d4"
fn owned_piece_at_sq(role: Role, sq: Square, owner: Color) -> String {
    format!("{} del {} in {}", with_article(role), color_name(owner), sq)
}

// ---------------------------------------------------------------------------
// Valutazioni
// ---------------------------------------------------------------------------

/// Centipedoni dal punto di vista di `pov`; matto = ±1000; limitati a ±1000.
pub fn pov_cp(score: &CoachScore, pov: Color) -> i32 {
    let white = match (score.mate, score.cp) {
        (Some(m), _) => CP_CEILING * m.signum(),
        (None, Some(cp)) => cp.clamp(-CP_CEILING, CP_CEILING),
        (None, None) => 0,
    };
    match pov {
        Color::White => white,
        Color::Black => -white,
    }
}

/// Probabilità di vittoria (0-100) con la stessa formula del report di En Croissant.
pub fn win_chance(cp: i32) -> f64 {
    50.0 + 50.0 * (2.0 / (1.0 + (-0.00368208 * cp as f64).exp()) - 1.0)
}

/// Matto a favore di `color`, in N mosse.
pub fn mate_for(score: &CoachScore, color: Color) -> Option<i32> {
    let m = score.mate?;
    let winner = if m > 0 { Color::White } else { Color::Black };
    (m != 0 && winner == color).then(|| m.abs())
}

/// Valutazione leggibile dal punto di vista di `pov`, per esempio
/// `+1.50, vantaggio netto per il Nero` oppure `matto in 3 per il Bianco`.
pub fn format_score(score: &CoachScore, pov: Color) -> String {
    if let Some(m) = score.mate {
        if m != 0 {
            let winner = if m > 0 { Color::White } else { Color::Black };
            return format!("matto in {} per il {}", m.abs(), color_name(winner));
        }
    }
    let cp = pov_cp(score, pov);
    let leader = if cp >= 0 { pov } else { !pov };
    let abs = cp.abs();
    let label = if abs < 40 {
        "equilibrio".to_string()
    } else if abs < 100 {
        format!("leggero vantaggio per il {}", color_name(leader))
    } else if abs < 250 {
        format!("vantaggio netto per il {}", color_name(leader))
    } else {
        format!("vantaggio decisivo per il {}", color_name(leader))
    };
    format!("{:+.2}, {}", cp as f64 / 100.0, label)
}

// ---------------------------------------------------------------------------
// Materiale e pezzi
// ---------------------------------------------------------------------------

pub fn value(role: Role) -> i32 {
    match role {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 0,
    }
}

/// Valore usato per confrontare attaccanti: il re è il "più caro" perché non può catturare pezzi difesi.
fn attacker_rank(role: Role) -> i32 {
    if role == Role::King {
        100
    } else {
        value(role)
    }
}

pub fn material(board: &Board, color: Color) -> i32 {
    board
        .by_color(color)
        .into_iter()
        .filter_map(|sq| board.role_at(sq))
        .map(value)
        .sum()
}

pub fn ascii_board(board: &Board) -> String {
    let mut s = String::new();
    for rank in Rank::ALL.iter().rev() {
        s.push(rank.char());
        s.push(' ');
        for file in File::ALL {
            let sq = Square::from_coords(file, *rank);
            s.push(board.piece_at(sq).map(|p| p.char()).unwrap_or('.'));
            s.push(' ');
        }
        s.push('\n');
    }
    s.push_str("  a b c d e f g h");
    s
}

pub fn piece_list(board: &Board, color: Color) -> String {
    let order = [
        Role::King,
        Role::Queen,
        Role::Rook,
        Role::Bishop,
        Role::Knight,
        Role::Pawn,
    ];
    let mut parts = Vec::new();
    for role in order {
        let squares: Vec<String> = board
            .by_piece(Piece { color, role })
            .into_iter()
            .map(|sq| sq.to_string())
            .collect();
        if squares.is_empty() {
            continue;
        }
        parts.push(format!(
            "{} {}",
            role_title(role, squares.len() > 1),
            squares.join(", ")
        ));
    }
    parts.join("; ")
}

// ---------------------------------------------------------------------------
// Tattica statica
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Hanging {
    pub square: Square,
    pub role: Role,
    pub undefended: bool,
    pub cheapest_attacker: Role,
}

/// Pezzi di `color` attaccati e non difesi, o attaccati da un pezzo di valore minore.
pub fn hanging_pieces(board: &Board, color: Color) -> Vec<Hanging> {
    let occupied = board.occupied();
    let mut out = Vec::new();
    for sq in board.by_color(color) {
        let Some(role) = board.role_at(sq) else {
            continue;
        };
        if role == Role::King {
            continue;
        }
        let attackers = board.attacks_to(sq, !color, occupied);
        let Some(cheapest) = attackers
            .into_iter()
            .filter_map(|a| board.role_at(a))
            .min_by_key(|r| attacker_rank(*r))
        else {
            continue;
        };
        let defended = board.attacks_to(sq, color, occupied).any();
        if !defended {
            out.push(Hanging {
                square: sq,
                role,
                undefended: true,
                cheapest_attacker: cheapest,
            });
        } else if cheapest != Role::King && value(cheapest) < value(role) {
            out.push(Hanging {
                square: sq,
                role,
                undefended: false,
                cheapest_attacker: cheapest,
            });
        }
    }
    out
}

fn describe_hanging(h: &Hanging, owner: Option<Color>) -> String {
    let piece = match owner {
        Some(c) => owned_piece_at_sq(h.role, h.square, c),
        None => piece_at_sq(h.role, h.square),
    };
    let e = ending(h.role);
    if h.undefended {
        format!("{piece} è attaccat{e} e non è difes{e}")
    } else {
        format!(
            "{piece} è attaccat{e} da {} (pezzo di valore minore)",
            with_indefinite(h.cheapest_attacker)
        )
    }
}

#[derive(Debug, Clone)]
pub struct Pin {
    pub pinned: Square,
    pub pinned_role: Role,
    pub pinner: Square,
    pub pinner_role: Role,
    pub target: Square,
    pub target_role: Role,
}

/// Pezzi di `color` inchiodati al proprio re (assoluta) o alla propria donna (relativa).
pub fn pins(board: &Board, color: Color) -> Vec<Pin> {
    let occupied = board.occupied();
    let targets = board.by_piece(Piece {
        color,
        role: Role::King,
    }) | board.by_piece(Piece {
        color,
        role: Role::Queen,
    });
    let pinners = board.by_color(!color) & board.sliders();
    let mut out = Vec::new();
    for target in targets {
        let target_role = board.role_at(target).unwrap_or(Role::King);
        for pinner in pinners {
            let Some(pinner_role) = board.role_at(pinner) else {
                continue;
            };
            let on_line = match pinner_role {
                Role::Rook => attacks::rook_attacks(pinner, Bitboard::EMPTY).contains(target),
                Role::Bishop => attacks::bishop_attacks(pinner, Bitboard::EMPTY).contains(target),
                Role::Queen => {
                    attacks::rook_attacks(pinner, Bitboard::EMPTY).contains(target)
                        || attacks::bishop_attacks(pinner, Bitboard::EMPTY).contains(target)
                }
                _ => false,
            };
            if !on_line {
                continue;
            }
            // Inchiodatura alla donna: interessa solo se chi inchioda vale meno della donna.
            if target_role == Role::Queen && value(pinner_role) >= value(Role::Queen) {
                continue;
            }
            let between = attacks::between(pinner, target) & occupied;
            if between.count() != 1 {
                continue;
            }
            let Some(pinned) = between.first() else {
                continue;
            };
            if board.color_at(pinned) != Some(color) {
                continue;
            }
            let Some(pinned_role) = board.role_at(pinned) else {
                continue;
            };
            if target_role == Role::Queen && value(pinned_role) >= value(Role::Queen) {
                continue;
            }
            out.push(Pin {
                pinned,
                pinned_role,
                pinner,
                pinner_role,
                target,
                target_role,
            });
        }
    }
    out
}

pub(crate) fn describe_pin(p: &Pin) -> String {
    let kind = if p.target_role == Role::King {
        "al re"
    } else {
        "alla donna"
    };
    format!(
        "{} è inchiodat{} {} in {} {} in {}",
        piece_at_sq(p.pinned_role, p.pinned),
        ending(p.pinned_role),
        kind,
        p.target,
        with_da(p.pinner_role),
        p.pinner
    )
}

pub(crate) fn points(n: i32) -> String {
    if n == 1 {
        "1 punto".to_string()
    } else {
        format!("{n} punti")
    }
}

pub(crate) fn targets_list(targets: &[(Square, Role)]) -> String {
    targets
        .iter()
        .map(|(s, r)| piece_at_sq(*r, *s))
        .collect::<Vec<_>>()
        .join(" e ")
}

/// Bersagli attaccati dal pezzo in `sq` che contano davvero: re, pezzi di valore maggiore o pezzi non difesi.
pub(crate) fn double_attack_targets(board: &Board, sq: Square) -> Vec<(Square, Role)> {
    let Some(piece) = board.piece_at(sq) else {
        return vec![];
    };
    let occupied = board.occupied();
    let enemies = board.attacks_from(sq) & board.by_color(!piece.color);
    let mut out = Vec::new();
    for t in enemies {
        let Some(role) = board.role_at(t) else {
            continue;
        };
        let undefended = board.attacks_to(t, !piece.color, occupied).is_empty();
        if role == Role::King
            || (role != Role::Pawn && value(role) > value(piece.role))
            || (undefended && value(role) >= 3)
        {
            out.push((t, role));
        }
    }
    out
}

/// Descrizione di una mossa a parole, per esempio "il cavallo va da f3 a d4 e cattura un pedone, con scacco".
pub fn describe_move(pos: &Chess, m: Move) -> String {
    let mut after = pos.clone();
    after.play_unchecked(m);
    let mut s = match m {
        Move::Castle { king, rook } => {
            if rook.file() > king.file() {
                "arrocco corto".to_string()
            } else {
                "arrocco lungo".to_string()
            }
        }
        _ => {
            let from = m.from().map(|sq| sq.to_string()).unwrap_or_default();
            let mut s = format!("{} va da {} a {}", with_article(m.role()), from, m.to());
            if let Some(captured) = m.capture() {
                s.push_str(&format!(" e cattura {}", with_indefinite(captured)));
            }
            if let Some(promo) = m.promotion() {
                s.push_str(&format!(" e promuove a {}", role_name(promo)));
            }
            s
        }
    };
    if after.is_checkmate() {
        s.push_str(", dando scacco matto");
    } else if after.is_check() {
        s.push_str(", con scacco");
    }
    s
}

/// Differenza di materiale (pov − avversario) in un punto "calmo" della linea: l'ultima posizione,
/// entro `max_plies` semimosse, dopo la quale la linea non continua con una cattura.
/// Così non ci si ferma a metà di uno scambio. Restituisce anche quante semimosse ha usato.
pub(crate) fn settled_material(
    pos: &Chess,
    line: &[Move],
    max_plies: usize,
    pov: Color,
) -> (i32, usize) {
    let diff = |b: &Board| material(b, pov) - material(b, !pov);
    let mut p = pos.clone();
    let mut current = diff(p.board());
    let mut settled = line
        .first()
        .map_or(true, |m| !m.is_capture())
        .then_some((current, 0));
    let n = line.len().min(max_plies);
    for k in 0..n {
        p.play_unchecked(line[k]);
        current = diff(p.board());
        if line.get(k + 1).map_or(true, |m| !m.is_capture()) {
            settled = Some((current, k + 1));
        }
    }
    settled.unwrap_or((current, n))
}

fn number_word(n: usize) -> String {
    match n {
        2 => "due".into(),
        3 => "tre".into(),
        4 => "quattro".into(),
        5 => "cinque".into(),
        n => n.to_string(),
    }
}

/// "il Nero cattura la donna; il Bianco cattura un alfiere e un cavallo"
pub(crate) fn captures_text(pos: &Chess, line: &[Move], plies: usize) -> Option<String> {
    let first = pos.turn();
    let mut by: [Vec<Role>; 2] = [Vec::new(), Vec::new()];
    for (k, m) in line.iter().take(plies).enumerate() {
        if let Some(role) = m.capture() {
            by[k % 2].push(role);
        }
    }
    let mut parts = Vec::new();
    for (idx, color) in [(0, first), (1, !first)] {
        if by[idx].is_empty() {
            continue;
        }
        let mut items = Vec::new();
        for role in [
            Role::Queen,
            Role::Rook,
            Role::Bishop,
            Role::Knight,
            Role::Pawn,
        ] {
            let count = by[idx].iter().filter(|r| **r == role).count();
            match count {
                0 => {}
                1 => items.push(with_indefinite(role).to_string()),
                c => items.push(format!("{} {}", number_word(c), role_plural(role))),
            }
        }
        parts.push(format!(
            "il {} cattura {}",
            color_name(color),
            items.join(" e ")
        ));
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

pub fn parse_line_moves(pos: &Chess, uci_moves: &[String]) -> Vec<Move> {
    let mut p = pos.clone();
    let mut out = Vec::new();
    for uci in uci_moves {
        let Ok(m) = parse_move(&p, uci) else { break };
        p.play_unchecked(m);
        out.push(m);
    }
    out
}

// ---------------------------------------------------------------------------
// Struttura pedonale, re, colonne
// ---------------------------------------------------------------------------

fn file_bb(file: File) -> Bitboard {
    Bitboard::from_file(file)
}

fn adjacent_files(file: File) -> Bitboard {
    let mut bb = Bitboard::EMPTY;
    for d in [-1, 1] {
        if let Some(f) = file.offset(d) {
            bb |= file_bb(f);
        }
    }
    bb
}

/// Caselle davanti al pedone (dal suo punto di vista) sulla sua colonna e su quelle adiacenti.
fn front_span(sq: Square, color: Color) -> Bitboard {
    let files = file_bb(sq.file()) | adjacent_files(sq.file());
    let mut ranks = Bitboard::EMPTY;
    for rank in Rank::ALL {
        let ahead = match color {
            Color::White => rank > sq.rank(),
            Color::Black => rank < sq.rank(),
        };
        if ahead {
            ranks |= Bitboard::from_rank(rank);
        }
    }
    files & ranks
}

pub struct PawnInfo {
    pub isolated: Vec<Square>,
    pub doubled: Vec<File>,
    pub passed: Vec<Square>,
    pub islands: usize,
}

pub fn pawn_info(board: &Board, color: Color) -> PawnInfo {
    let own = board.by_piece(Piece {
        color,
        role: Role::Pawn,
    });
    let theirs = board.by_piece(Piece {
        color: !color,
        role: Role::Pawn,
    });
    let mut isolated = Vec::new();
    let mut passed = Vec::new();
    for sq in own {
        if (own & adjacent_files(sq.file())).is_empty() {
            isolated.push(sq);
        }
        if (theirs & front_span(sq, color)).is_empty() {
            passed.push(sq);
        }
    }
    let doubled = File::ALL
        .into_iter()
        .filter(|f| (own & file_bb(*f)).count() >= 2)
        .collect();
    let mut islands = 0;
    let mut in_island = false;
    for f in File::ALL {
        let has = (own & file_bb(f)).any();
        if has && !in_island {
            islands += 1;
        }
        in_island = has;
    }
    PawnInfo {
        isolated,
        doubled,
        passed,
        islands,
    }
}

fn squares_list(squares: &[Square]) -> String {
    squares
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Fase della partita, semplificata sul modello del "Divider" di Lichess.
pub fn phase(board: &Board, fullmoves: u32) -> &'static str {
    let majors_minors =
        (board.knights() | board.bishops() | board.rooks() | board.queens()).count();
    if majors_minors <= 6 {
        return "finale";
    }
    let white_back = (board.white() & Bitboard::from_rank(Rank::First)).count();
    let black_back = (board.black() & Bitboard::from_rank(Rank::Eighth)).count();
    if majors_minors <= 10 || white_back < 4 || black_back < 4 || fullmoves > 15 {
        "mediogioco"
    } else {
        "apertura"
    }
}

fn king_facts(pos: &Chess, color: Color, phase: &str) -> (Vec<String>, Vec<String>) {
    let board = pos.board();
    let mut strengths = Vec::new();
    let mut weaknesses = Vec::new();
    let Some(ksq) = board.king_of(color) else {
        return (strengths, weaknesses);
    };
    let rel_rank = color.relative_rank(ksq.rank());
    let file = ksq.file();

    if phase == "finale" {
        if rel_rank >= Rank::Third && file >= File::C && file <= File::F {
            strengths.push(format!("re attivo al centro ({ksq})"));
        } else if rel_rank == Rank::First {
            weaknesses.push(format!("re passivo in {ksq} nel finale"));
        }
        return (strengths, weaknesses);
    }

    let own_pawns = board.by_piece(Piece {
        color,
        role: Role::Pawn,
    });
    let their_pawns = board.by_piece(Piece {
        color: !color,
        role: Role::Pawn,
    });
    let castled = rel_rank == Rank::First && (file >= File::G || file <= File::C);
    if castled {
        let side = if file >= File::G { "di re" } else { "di donna" };
        strengths.push(format!("re arroccato sul lato {side} ({ksq})"));
    } else if rel_rank == Rank::First {
        if pos.castles().has_color(color) {
            weaknesses.push(format!("re ancora al centro in {ksq}, non ha arroccato"));
        } else {
            weaknesses.push(format!(
                "re al centro in {ksq} senza più diritto di arrocco"
            ));
        }
    } else {
        weaknesses.push(format!("re esposto in {ksq}"));
    }

    // Scudo di pedoni: pedoni propri sulle colonne del re e adiacenti, una o due traverse davanti.
    let zone_files = file_bb(file) | adjacent_files(file);
    let mut front_ranks = Bitboard::EMPTY;
    for d in [1, 2] {
        let delta = if color == Color::White { d } else { -d };
        if let Some(r) = ksq.rank().offset(delta) {
            front_ranks |= Bitboard::from_rank(r);
        }
    }
    let shield = (own_pawns & zone_files & front_ranks).count();
    let shield_files =
        1 + usize::from(file.offset(-1).is_some()) + usize::from(file.offset(1).is_some());
    if rel_rank == Rank::First && shield + 1 < shield_files {
        weaknesses.push(format!(
            "scudo di pedoni debole davanti al re ({shield} pedoni su {shield_files} colonne)"
        ));
    }
    // Colonne aperte o semiaperte vicino al re.
    for f in File::ALL {
        if !zone_files.contains(Square::from_coords(f, Rank::First)) {
            continue;
        }
        if (own_pawns & file_bb(f)).is_empty() {
            let kind = if (their_pawns & file_bb(f)).any() {
                "semiaperta"
            } else {
                "aperta"
            };
            weaknesses.push(format!("colonna {} {} vicino al re", f.char(), kind));
        }
    }

    // Pezzi avversari che puntano sulla zona del re.
    let zone = attacks::king_attacks(ksq) | Bitboard::from(ksq);
    let attackers = board
        .by_color(!color)
        .into_iter()
        .filter(|sq| board.role_at(*sq) != Some(Role::Pawn))
        .filter(|sq| (board.attacks_from(*sq) & zone).any())
        .count();
    if attackers >= 2 {
        weaknesses.push(format!(
            "{attackers} pezzi avversari attaccano le case intorno al re"
        ));
    }
    (strengths, weaknesses)
}

/// Punti di forza e debolezze di `color` nella posizione, già pronti per il prompt.
pub fn strengths_weaknesses(pos: &Chess, color: Color) -> (Vec<String>, Vec<String>) {
    let board = pos.board();
    let ph = phase(board, pos.fullmoves().get());
    let (mut strengths, mut weaknesses) = king_facts(pos, color, ph);

    let diff = material(board, color) - material(board, !color);
    if diff >= 1 {
        strengths.push(format!("materiale in più (+{diff})"));
    }

    let bishops = board.by_piece(Piece {
        color,
        role: Role::Bishop,
    });
    let their_bishops = board.by_piece(Piece {
        color: !color,
        role: Role::Bishop,
    });
    if bishops.count() >= 2 && their_bishops.count() < 2 {
        strengths.push("coppia degli alfieri".to_string());
    }

    let pawns = pawn_info(board, color);
    if !pawns.passed.is_empty() {
        strengths.push(format!("pedoni passati: {}", squares_list(&pawns.passed)));
    }
    if !pawns.isolated.is_empty() {
        weaknesses.push(format!("pedoni isolati: {}", squares_list(&pawns.isolated)));
    }
    if !pawns.doubled.is_empty() {
        let files: Vec<String> = pawns.doubled.iter().map(|f| f.char().to_string()).collect();
        weaknesses.push(format!(
            "pedoni doppiati sulla colonna {}",
            files.join(", ")
        ));
    }
    if pawns.islands >= 3 {
        weaknesses.push(format!(
            "struttura pedonale divisa in {} isole",
            pawns.islands
        ));
    }

    // Torri su colonne aperte o semiaperte, torri in settima.
    let own_pawns = board.by_piece(Piece {
        color,
        role: Role::Pawn,
    });
    let their_pawns = board.by_piece(Piece {
        color: !color,
        role: Role::Pawn,
    });
    for sq in board.by_piece(Piece {
        color,
        role: Role::Rook,
    }) {
        let f = file_bb(sq.file());
        if (own_pawns & f).is_empty() {
            let kind = if (their_pawns & f).is_empty() {
                "aperta"
            } else {
                "semiaperta"
            };
            strengths.push(format!("torre in {sq} sulla colonna {kind}"));
        }
        if color.relative_rank(sq.rank()) == Rank::Seventh {
            strengths.push(format!("torre in settima traversa ({sq})"));
        }
    }

    // Cavalli in avamposto: protetti da un pedone e non attaccabili da pedoni avversari.
    for sq in board.by_piece(Piece {
        color,
        role: Role::Knight,
    }) {
        let rel = color.relative_rank(sq.rank());
        if rel < Rank::Fourth || rel > Rank::Sixth {
            continue;
        }
        let protected = (attacks::pawn_attacks(!color, sq) & own_pawns).any();
        let attackable = (their_pawns & front_span(sq, color) & adjacent_files(sq.file())).any();
        if protected && !attackable {
            strengths.push(format!("cavallo in avamposto in {sq}"));
        }
    }

    // Sviluppo, solo in apertura.
    if ph == "apertura" {
        let home: [(Role, [Square; 2]); 2] = match color {
            Color::White => [
                (Role::Knight, [Square::B1, Square::G1]),
                (Role::Bishop, [Square::C1, Square::F1]),
            ],
            Color::Black => [
                (Role::Knight, [Square::B8, Square::G8]),
                (Role::Bishop, [Square::C8, Square::F8]),
            ],
        };
        let mut undeveloped = Vec::new();
        for (role, squares) in home {
            for sq in squares {
                if board.piece_at(sq) == Some(Piece { color, role }) {
                    undeveloped.push(format!("{} {}", role_name(role), sq));
                }
            }
        }
        if undeveloped.len() >= 2 {
            weaknesses.push(format!(
                "pezzi minori non ancora sviluppati: {}",
                undeveloped.join(", ")
            ));
        }
    }

    for h in hanging_pieces(board, color) {
        weaknesses.push(describe_hanging(&h, None));
    }
    for p in pins(board, color) {
        weaknesses.push(describe_pin(&p));
    }

    (strengths, weaknesses)
}

// ---------------------------------------------------------------------------
// Analisi della mossa
// ---------------------------------------------------------------------------

pub struct MoveFacts {
    /// Fatti tattici sulla mossa giocata e sulla risposta dell'avversario.
    pub tactical: Vec<String>,
    /// Tipo di errore (solo per ?!, ?, ??), per esempio "pezzo lasciato in presa".
    pub error_kind: Option<String>,
    /// Semimosse della risposta e della variante migliore usate per il bilancio di materiale:
    /// le varianti mostrate all'LLM devono arrivare almeno fin lì.
    pub reply_plies: usize,
    pub best_plies: usize,
}

pub struct MoveInput<'a> {
    pub before: &'a Chess,
    pub played: Move,
    pub best_line: Option<&'a [String]>,
    pub best_score: Option<CoachScore>,
    pub reply_line: Option<&'a [String]>,
    pub reply_score: Option<CoachScore>,
    pub annotation: &'a str,
}

pub fn move_facts(input: &MoveInput) -> MoveFacts {
    let before = input.before;
    let mover = before.turn();
    let opponent = !mover;
    let mut after = before.clone();
    after.play_unchecked(input.played);
    let played_san = numbered_san(before, input.played);
    let mut tactical = Vec::new();
    let mut error_kind = None;

    let best_moves = input
        .best_line
        .map(|l| parse_line_moves(before, l))
        .unwrap_or_default();
    let reply_moves = input
        .reply_line
        .map(|l| parse_line_moves(&after, l))
        .unwrap_or_default();
    let played_is_best = best_moves.first() == Some(&input.played);

    // Pezzi lasciati in presa dalla mossa (non lo erano già prima).
    let hanging_before: Vec<Square> = hanging_pieces(before.board(), mover)
        .iter()
        .map(|h| h.square)
        .collect();
    let new_hanging: Vec<Hanging> = hanging_pieces(after.board(), mover)
        .into_iter()
        .filter(|h| h.square == input.played.to() || !hanging_before.contains(&h.square))
        .collect();
    for h in &new_hanging {
        tactical.push(format!("dopo {played_san} {}", describe_hanging(h, None)));
    }
    // Occasioni nella posizione: pezzi avversari in presa prima della mossa.
    for h in hanging_pieces(before.board(), opponent) {
        tactical.push(format!(
            "prima della mossa {}",
            describe_hanging(&h, Some(opponent))
        ));
    }
    // Minacce create dalla mossa giocata (doppio attacco o attacco a un pezzo importante).
    let targets = double_attack_targets(after.board(), input.played.to());
    if targets.len() >= 2 {
        tactical.push(format!(
            "con {played_san} {} attacca contemporaneamente {} (doppio attacco)",
            piece_at_sq(
                input.played.promotion().unwrap_or(input.played.role()),
                input.played.to()
            ),
            targets_list(&targets)
        ));
    } else if targets.len() == 1 && targets[0].1 != Role::King {
        tactical.push(format!(
            "con {played_san} {} attacca {}",
            piece_at_sq(
                input.played.promotion().unwrap_or(input.played.role()),
                input.played.to()
            ),
            targets_list(&targets)
        ));
    }

    // Risposta dell'avversario.
    let mut reply_creates_fork = false;
    let mut reply_creates_pin = false;
    let mut reply_captures_hanging = None;
    if let Some(reply) = reply_moves.first().copied() {
        let reply_san = numbered_san(&after, reply);
        tactical.push(format!(
            "la risposta migliore del {} è {reply_san}: {}",
            color_name(opponent),
            describe_move(&after, reply)
        ));
        if reply.is_capture() {
            reply_captures_hanging = new_hanging.iter().find(|h| h.square == reply.to()).cloned();
        }
        let mut after_reply = after.clone();
        after_reply.play_unchecked(reply);
        let targets = double_attack_targets(after_reply.board(), reply.to());
        if targets.len() >= 2 {
            reply_creates_fork = true;
            tactical.push(format!(
                "dopo {reply_san} {} attacca contemporaneamente {} (doppio attacco)",
                piece_at_sq(reply.promotion().unwrap_or(reply.role()), reply.to()),
                targets_list(&targets)
            ));
        } else if targets.len() == 1 && targets[0].1 != Role::King {
            tactical.push(format!(
                "dopo {reply_san} {} attacca {}",
                piece_at_sq(reply.promotion().unwrap_or(reply.role()), reply.to()),
                targets_list(&targets)
            ));
        }
        let pins_before: Vec<Square> = pins(after.board(), mover)
            .iter()
            .map(|p| p.pinned)
            .collect();
        for p in pins(after_reply.board(), mover) {
            if !pins_before.contains(&p.pinned) {
                reply_creates_pin = true;
                tactical.push(format!("dopo {reply_san} {}", describe_pin(&p)));
            }
        }
    }

    // Bilancio di materiale lungo le linee (dal punto di vista di chi muove).
    let d0 = material(before.board(), mover) - material(before.board(), opponent);
    let mut played_line = vec![input.played];
    played_line.extend(reply_moves.iter().copied());
    let (played_end, played_plies) = settled_material(before, &played_line, 8, mover);
    let (best_end, best_plies) = settled_material(before, &best_moves, 8, mover);

    let is_error = matches!(input.annotation, "??" | "?" | "?!");
    if is_error {
        let best = input.best_score.unwrap_or_default();
        let reply = input.reply_score.unwrap_or_default();
        let best_san = best_moves.first().map(|m| numbered_san(before, *m));
        error_kind = Some(
            if mate_for(&reply, opponent).is_some() && mate_for(&best, opponent).is_none() {
                "permette all'avversario un matto forzato".to_string()
            } else if mate_for(&best, mover).is_some() && mate_for(&reply, mover).is_none() {
                "non sfrutta un matto forzato".to_string()
            } else if let Some(h) = &reply_captures_hanging {
                format!("lascia in presa {}", piece_at_sq(h.role, h.square))
            } else if reply_creates_fork {
                "permette un doppio attacco (forchetta)".to_string()
            } else if reply_creates_pin {
                "permette un'inchiodatura".to_string()
            } else if best_end - played_end >= 2 && best_end > d0 {
                match &best_san {
                    Some(s) => format!("non sfrutta l'occasione di guadagnare materiale con {s}"),
                    None => "non sfrutta l'occasione di guadagnare materiale".to_string(),
                }
            } else if d0 - played_end >= 2 {
                "perde materiale".to_string()
            } else if phase(before.board(), before.fullmoves().get()) == "finale" {
                "errore di valutazione nel finale".to_string()
            } else {
                "errore posizionale: nessuna perdita immediata di materiale".to_string()
            },
        );
        if d0 - played_end >= 1 {
            let detail = captures_text(before, &played_line, played_plies)
                .map(|c| format!(": {c}"))
                .unwrap_or_default();
            tactical.push(format!(
                "nella variante di Stockfish dopo {played_san}{detail}; in totale il {} perde circa {} di materiale (pedone 1, cavallo e alfiere 3, torre 5, donna 9)",
                color_name(mover),
                points(d0 - played_end)
            ));
        }
        if best_end - d0 >= 1 {
            if let Some(s) = &best_san {
                let detail = captures_text(before, &best_moves, best_plies)
                    .map(|c| format!(": {c}"))
                    .unwrap_or_default();
                tactical.push(format!(
                    "nella variante di Stockfish con {s}{detail}; in totale il {} guadagnerebbe circa {} di materiale",
                    color_name(mover),
                    points(best_end - d0)
                ));
            }
        }
        let wc_before = win_chance(pov_cp(&best, mover));
        let wc_after = win_chance(pov_cp(&reply, mover));
        if wc_before >= 75.0 && wc_after < 60.0 {
            tactical.push(format!(
                "il {} aveva una posizione vinta e con questa mossa la butta via",
                color_name(mover)
            ));
        }
    } else if played_is_best {
        tactical.push(format!(
            "{played_san} è la mossa migliore secondo Stockfish"
        ));
    }

    MoveFacts {
        tactical,
        error_kind,
        reply_plies: played_plies.saturating_sub(1),
        best_plies,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(fen: &str) -> Chess {
        parse_position(fen).unwrap()
    }

    #[test]
    fn hanging_piece_undefended() {
        // Cavallo nero in e5 attaccato dal cavallo in f3 e non difeso.
        let p = pos("rnbqkb1r/pppp1ppp/8/4n3/8/5N2/PPPPPPPP/RNBQKB1R w KQkq - 0 1");
        let h = hanging_pieces(p.board(), Color::Black);
        assert!(h.iter().any(|h| h.square == Square::E5 && h.undefended));
    }

    #[test]
    fn hanging_piece_attacked_by_lower_value() {
        // Donna bianca in d4 difesa ma attaccata da un pedone in e5.
        let p = pos("4k3/8/8/4p3/3Q4/8/3R4/4K3 w - - 0 1");
        let h = hanging_pieces(p.board(), Color::White);
        assert!(h.iter().any(|h| h.square == Square::D4 && !h.undefended));
    }

    #[test]
    fn absolute_pin() {
        // Alfiere in b5 inchioda il cavallo c6 al re e8.
        let p = pos("r1bqkbnr/pppp1ppp/2n5/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R b KQkq - 3 3");
        assert!(p.board().piece_at(Square::C6).is_some());
        let pins = pins(p.board(), Color::Black);
        assert!(pins.is_empty(), "d7 copre ancora il re");
        let p = pos("r1bqkbnr/ppp2ppp/2np4/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 0 4");
        let pins = super::pins(p.board(), Color::Black);
        assert!(pins
            .iter()
            .any(|x| x.pinned == Square::C6 && x.target_role == Role::King));
    }

    #[test]
    fn knight_fork() {
        // Cavallo in c7 attacca re e8 e torre a8.
        let p = pos("r3k3/2N5/8/8/8/8/8/4K3 b - - 0 1");
        let t = double_attack_targets(p.board(), Square::C7);
        assert_eq!(t.len(), 2);
    }

    #[test]
    fn pawn_structure() {
        // Bianco: pedoni a2, c2, c3 (doppiati, isolati) e h5 passato.
        let p = pos("4k3/1p6/8/7P/8/2P5/P1P5/4K3 w - - 0 1");
        let info = pawn_info(p.board(), Color::White);
        assert!(info.doubled.contains(&File::C));
        assert!(info.isolated.contains(&Square::A2));
        assert!(info.passed.contains(&Square::H5));
        assert_eq!(info.islands, 3);
    }

    #[test]
    fn settled_material_waits_for_recapture() {
        // 1. Nxe5 Nxe5: il bilancio finale è pari (cavallo per pedone + cavallo).
        let p = pos("r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3");
        let line = parse_line_moves(&p, &["f3e5".into(), "c6e5".into()]);
        let (m, plies) = settled_material(&p, &line, 8, Color::White);
        assert_eq!(plies, 2);
        assert_eq!(m, -2);
    }

    #[test]
    fn line_numbering() {
        let p = pos("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1");
        let s = line_san(&p, &["e7e5".into(), "g1f3".into(), "b8c6".into()], 8);
        assert_eq!(s, "1... e5 2. Nf3 Nc6");
    }
}
