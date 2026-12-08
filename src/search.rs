//! Placement search shared by the bots.
//!
//! The search works on placements (distinct lock positions), not frames: BFS
//! over `(col, row, rotation)` finds reachable positions, each is hard dropped,
//! and landings are deduplicated by cells (BFS order keeps the fewest-move
//! path). The chosen path is [`compile`]d into per-frame actions by replaying
//! it in the real `Game`; paths the engine doesn't follow exactly are dropped,
//! so every returned [`Placement`] is known to work.
//!
//! Scoring uses El-Tetris features and weights. With `depth = 2` it adds an
//! expectimax over the 7 possible next pieces (the bot can't see the next
//! piece). Results don't depend on the thread count.

use std::collections::HashSet;

use crate::board::Board;
use crate::game::{ActivePiece, Game};
use crate::input::Action;
use crate::piece::{PieceKind, Rotation};
use crate::randomizer::FixedPieces;
use crate::resources::{Offset, Resources};

/// [`Board`] as bitmasks: bit `c` of `rows[r]` is cell `(c, r)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BitBoard {
    rows: [u16; Board::STORED_ROWS],
    width: usize,
    height: usize,
}

impl BitBoard {
    /// Panics if the board is wider than 16 columns.
    pub fn from_board(board: &Board) -> BitBoard {
        let width = board.width();
        assert!(width <= 16, "BitBoard supports at most 16 columns, not {width}");
        let mut rows = [0u16; Board::STORED_ROWS];
        for (row, bits) in rows.iter_mut().enumerate() {
            for col in 0..width {
                if board.is_filled(col as i32, row as i32) {
                    *bits |= 1 << col;
                }
            }
        }
        BitBoard {
            rows,
            width,
            height: board.height(),
        }
    }

    fn full_row(&self) -> u16 {
        ((1u32 << self.width) - 1) as u16
    }

    fn is_filled(&self, col: i32, row: i32) -> bool {
        (0..self.width as i32).contains(&col)
            && (0..Board::STORED_ROWS as i32).contains(&row)
            && self.rows[row as usize] & (1 << col) != 0
    }

    /// Must agree with [`Board::fits`].
    pub fn fits(&self, cells: &[Offset]) -> bool {
        let ceiling = (self.height + 2) as i32;
        cells.iter().all(|&(col, row)| {
            (0..self.width as i32).contains(&col)
                && (0..ceiling).contains(&row)
                && !self.is_filled(col, row)
        })
    }

    pub fn fill(&mut self, cells: &[Offset]) {
        for &(col, row) in cells {
            assert!(
                (0..self.width as i32).contains(&col) && row >= 0,
                "cannot fill ({col}, {row}): outside the board"
            );
            if let Some(bits) = self.rows.get_mut(row as usize) {
                *bits |= 1 << col;
            }
        }
    }

    pub fn clear_full_rows(&mut self) -> usize {
        let full = self.full_row();
        let mut kept = 0;
        for row in 0..Board::STORED_ROWS {
            if self.rows[row] != full {
                self.rows[kept] = self.rows[row];
                kept += 1;
            }
        }
        let cleared = Board::STORED_ROWS - kept;
        self.rows[kept..].fill(0);
        cleared
    }

    /// 1 + the highest row with any filled cell, or 0 if empty.
    fn stack_height(&self) -> usize {
        self.rows.iter().rposition(|&bits| bits != 0).map_or(0, |row| row + 1)
    }
}

/// Shapes and kick offsets copied out of `Resources` once per search, so the
/// inner loops index arrays instead of hash maps.
struct Shapes {
    cells: [[[Offset; 4]; 4]; 7],
    /// `kicks[kind][from][0]` for a clockwise turn, `[1]` counter-clockwise.
    kicks: Vec<[[Vec<Offset>; 2]; 4]>,
    spawn_col: i32,
    spawn_row: i32,
}

fn kind_index(kind: PieceKind) -> usize {
    PieceKind::ALL.iter().position(|&k| k == kind).unwrap()
}

impl Shapes {
    fn new(resources: &Resources) -> Shapes {
        let mut cells = [[[(0, 0); 4]; 4]; 7];
        let mut kicks = Vec::with_capacity(7);
        for (k, &kind) in PieceKind::ALL.iter().enumerate() {
            for rotation in Rotation::ALL {
                cells[k][rotation.index()] = resources.cells(kind, rotation);
            }
            kicks.push(Rotation::ALL.map(|from| {
                [
                    resources.kick_offsets(kind, from, from.clockwise()),
                    resources.kick_offsets(kind, from, from.counter_clockwise()),
                ]
            }));
        }
        let config = &resources.config;
        Shapes {
            cells,
            kicks,
            spawn_col: (config.width as i32 - 1) / 2,
            spawn_row: config.height as i32,
        }
    }

    fn cells_of(&self, piece: ActivePiece) -> [Offset; 4] {
        self.cells[kind_index(piece.kind)][piece.rotation.index()]
            .map(|(dc, dr)| (piece.col + dc, piece.row + dr))
    }

    fn spawn(&self, kind: PieceKind) -> ActivePiece {
        ActivePiece {
            kind,
            col: self.spawn_col,
            row: self.spawn_row,
            rotation: Rotation::Spawn,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Move {
    Left,
    Right,
    Clockwise,
    CounterClockwise,
    /// One row down. Becomes soft drops (`D`) until gravity moves the piece.
    Down,
}

const MOVES: [Move; 5] = [
    Move::Left,
    Move::Right,
    Move::Clockwise,
    Move::CounterClockwise,
    Move::Down,
];

struct Node {
    piece: ActivePiece,
    from: Option<(usize, Move)>,
}

/// Positions outside this box around the board are treated as unreachable.
const COL_PAD: i32 = 4;
const ROW_PAD: i32 = 4;
const BOX_COLS: usize = 16 + 2 * COL_PAD as usize;
const BOX_ROWS: usize = Board::STORED_ROWS + 2 * ROW_PAD as usize;

fn slot(piece: ActivePiece) -> Option<usize> {
    let col = piece.col + COL_PAD;
    let row = piece.row + ROW_PAD;
    if (0..BOX_COLS as i32).contains(&col) && (0..BOX_ROWS as i32).contains(&row) {
        Some(((row as usize * BOX_COLS) + col as usize) * 4 + piece.rotation.index())
    } else {
        None
    }
}

/// `None` if blocked. Rotation must agree with `Game::try_rotate`.
fn apply_move(shapes: &Shapes, board: &BitBoard, piece: ActivePiece, mv: Move) -> Option<ActivePiece> {
    let shifted = |dc: i32, dr: i32| ActivePiece {
        col: piece.col + dc,
        row: piece.row + dr,
        ..piece
    };
    let fits = |p: ActivePiece| board.fits(&shapes.cells_of(p));
    match mv {
        Move::Left => Some(shifted(-1, 0)).filter(|&p| fits(p)),
        Move::Right => Some(shifted(1, 0)).filter(|&p| fits(p)),
        Move::Down => Some(shifted(0, -1)).filter(|&p| fits(p)),
        Move::Clockwise | Move::CounterClockwise => {
            let (to, dir) = if mv == Move::Clockwise {
                (piece.rotation.clockwise(), 0)
            } else {
                (piece.rotation.counter_clockwise(), 1)
            };
            shapes.kicks[kind_index(piece.kind)][piece.rotation.index()][dir]
                .iter()
                .map(|&(dc, dr)| ActivePiece {
                    rotation: to,
                    ..shifted(dc, dr)
                })
                .find(|&p| fits(p))
        }
    }
}

/// BFS order: fewest moves first.
fn reachable(shapes: &Shapes, board: &BitBoard, start: ActivePiece) -> Vec<Node> {
    let mut nodes = Vec::new();
    if !board.fits(&shapes.cells_of(start)) {
        return nodes;
    }
    let mut seen = vec![false; BOX_COLS * BOX_ROWS * 4];
    if let Some(s) = slot(start) {
        seen[s] = true;
    }
    nodes.push(Node { piece: start, from: None });
    let mut next = 0;
    while next < nodes.len() {
        let piece = nodes[next].piece;
        for mv in MOVES {
            let Some(to) = apply_move(shapes, board, piece, mv) else {
                continue;
            };
            let Some(s) = slot(to) else { continue };
            if !seen[s] {
                seen[s] = true;
                nodes.push(Node {
                    piece: to,
                    from: Some((next, mv)),
                });
            }
        }
        next += 1;
    }
    nodes
}

fn landing(shapes: &Shapes, board: &BitBoard, mut piece: ActivePiece) -> ActivePiece {
    loop {
        let below = ActivePiece {
            row: piece.row - 1,
            ..piece
        };
        if !board.fits(&shapes.cells_of(below)) {
            return piece;
        }
        piece = below;
    }
}

/// Same cells = same placement (e.g. the O piece's rotations).
fn cell_key(shapes: &Shapes, piece: ActivePiece) -> [Offset; 4] {
    let mut cells = shapes.cells_of(piece);
    cells.sort_unstable();
    cells
}

struct Candidate {
    landing: ActivePiece,
    node: usize,
}

fn candidates(shapes: &Shapes, board: &BitBoard, start: ActivePiece) -> (Vec<Node>, Vec<Candidate>) {
    let nodes = reachable(shapes, board, start);
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for (index, node) in nodes.iter().enumerate() {
        let land = landing(shapes, board, node.piece);
        if seen.insert(cell_key(shapes, land)) {
            found.push(Candidate {
                landing: land,
                node: index,
            });
        }
    }
    (nodes, found)
}

fn path_to(nodes: &[Node], mut index: usize) -> Vec<Move> {
    let mut moves = Vec::new();
    while let Some((prev, mv)) = nodes[index].from {
        moves.push(mv);
        index = prev;
    }
    moves.reverse();
    moves
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub piece: ActivePiece,
    /// One per frame from spawn (counter 0); locks on the last action, not before.
    pub actions: Vec<Action>,
    /// Piece position before each action, so a bot can detect it's off plan.
    pub expected: Vec<ActivePiece>,
    /// Kept so [`compile`] can redo the actions for a different frame counter.
    pub moves: Vec<Move>,
}

/// Replays `moves` in a real `Game` to produce per-frame actions ending in a
/// hard drop. Each `Move::Down` becomes `D` frames until gravity moves the
/// piece. Returns `None` if the game deviates (early lock, gravity at the
/// wrong moment).
pub fn compile(
    resources: &Resources,
    board: &Board,
    start: ActivePiece,
    frames_since_drop: u32,
    moves: &[Move],
) -> Option<(Vec<Action>, Vec<ActivePiece>)> {
    let mut game = Game::with_board(
        resources.clone(),
        Box::new(FixedPieces::new(vec![start.kind])),
        board.clone(),
    );
    if !board.fits(&cells(resources, start)) {
        return None;
    }
    let shapes = Shapes::new(resources);
    let bits = BitBoard::from_board(board);
    game.set_current_piece(start);
    game.set_frames_since_drop(frames_since_drop);

    let mut actions = Vec::new();
    let mut expected = Vec::new();
    let mut current = start;
    for &mv in moves {
        match mv {
            Move::Down => {
                let target = ActivePiece {
                    row: current.row - 1,
                    ..current
                };
                let mut frames = 0;
                loop {
                    expected.push(current);
                    actions.push(Action::SoftDrop);
                    if game.step(Action::SoftDrop).locked {
                        return None;
                    }
                    let now = game.current_piece()?;
                    if now == target {
                        break;
                    }
                    if now != current {
                        return None;
                    }
                    frames += 1;
                    if frames > resources.config.gravity {
                        return None;
                    }
                }
                current = target;
            }
            _ => {
                let action = match mv {
                    Move::Left => Action::Left,
                    Move::Right => Action::Right,
                    Move::Clockwise => Action::RotateClockwise,
                    _ => Action::RotateCounterClockwise,
                };
                expected.push(current);
                actions.push(action);
                if game.step(action).locked {
                    return None;
                }
                let now = game.current_piece()?;
                // The game must have made exactly this move, and nothing
                // else (no gravity step on the same frame).
                if Some(now) != apply_move(&shapes, &bits, current, mv) {
                    return None;
                }
                current = now;
            }
        }
    }
    expected.push(current);
    actions.push(Action::HardDrop);
    if !game.step(Action::HardDrop).locked {
        return None;
    }
    Some((actions, expected))
}

pub fn drop_position(resources: &Resources, board: &Board, piece: ActivePiece) -> ActivePiece {
    landing(&Shapes::new(resources), &BitBoard::from_board(board), piece)
}

pub fn sorted_cells(resources: &Resources, piece: ActivePiece) -> [Offset; 4] {
    let mut c = cells(resources, piece);
    c.sort_unstable();
    c
}

fn cells(resources: &Resources, piece: ActivePiece) -> [Offset; 4] {
    resources
        .cells(piece.kind, piece.rotation)
        .map(|(dc, dr)| (piece.col + dc, piece.row + dr))
}

fn placement_for(
    resources: &Resources,
    board: &Board,
    start: ActivePiece,
    frames_since_drop: u32,
    nodes: &[Node],
    candidate: &Candidate,
) -> Option<Placement> {
    let moves = path_to(nodes, candidate.node);
    let (actions, expected) = compile(resources, board, start, frames_since_drop, &moves)?;
    Some(Placement {
        piece: candidate.landing,
        actions,
        expected,
        moves,
    })
}

/// Distinct lock spots from counter 0, including spots only reachable by
/// sliding under an overhang.
pub fn placements(resources: &Resources, board: &Board, piece: ActivePiece) -> Vec<Placement> {
    placements_from(resources, board, piece, 0)
}

pub fn placements_from(
    resources: &Resources,
    board: &Board,
    piece: ActivePiece,
    frames_since_drop: u32,
) -> Vec<Placement> {
    let shapes = Shapes::new(resources);
    let bits = BitBoard::from_board(board);
    let (nodes, found) = candidates(&shapes, &bits, piece);
    found
        .iter()
        .filter_map(|c| placement_for(resources, board, piece, frames_since_drop, &nodes, c))
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Features {
    /// Per column: 1 + the highest filled row, or 0 if the column is empty.
    pub column_heights: [u32; 10],
    pub holes: u32,
    pub aggregate_height: u32,
    pub bumpiness: u32,
    pub max_height: u32,
}

/// Panics if the board is wider than 10 columns.
pub fn features(board: &BitBoard) -> Features {
    assert!(board.width <= 10, "features() supports boards up to 10 wide");
    let mut f = Features::default();
    for col in 0..board.width {
        let bit = 1u16 << col;
        f.column_heights[col] = board
            .rows
            .iter()
            .rposition(|&r| r & bit != 0)
            .map_or(0, |row| row as u32 + 1);
    }
    f.holes = count_holes(board);
    f.aggregate_height = f.column_heights.iter().sum();
    f.bumpiness = f.column_heights[..board.width]
        .windows(2)
        .map(|w| w[0].abs_diff(w[1]))
        .sum();
    f.max_height = f.column_heights.iter().copied().max().unwrap_or(0);
    f
}

/// Empty cells with a filled cell somewhere above them.
fn count_holes(board: &BitBoard) -> u32 {
    let full = board.full_row();
    let mut roofed = 0u16;
    let mut holes = 0;
    for &row in board.rows.iter().rev() {
        holes += (roofed & !row & full).count_ones();
        roofed |= row;
    }
    holes
}

const TOP_OUT: f64 = -1.0e9;

// El-Tetris weights (Islam El-Ashi, 2011).
const W_LANDING_HEIGHT: f64 = -4.500_158_825_082_766;
const W_ROWS_CLEARED: f64 = 3.418_126_810_139_269_4;
const W_ROW_TRANSITIONS: f64 = -3.217_888_286_848_775_3;
const W_COLUMN_TRANSITIONS: f64 = -9.348_695_305_445_199;
const W_HOLES: f64 = -7.899_265_427_351_652;
const W_WELLS: f64 = -3.385_597_224_726_362_6;

// Multiplayer terms (hand-tuned).
const W_ATTACK: f64 = 2.0;
const W_CANCEL: f64 = 3.0;
/// Times the square of how far stack + pending garbage is above `SAFE_HEIGHT`.
const W_DANGER: f64 = -1.0;
const SAFE_HEIGHT: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scoring {
    Solo,
    Versus { incoming_rows: usize },
}

fn move_terms(shapes: &Shapes, piece: ActivePiece, lines_cleared: usize, scoring: Scoring) -> f64 {
    let cells = shapes.cells_of(piece);
    // Landing height: the height of the piece's middle.
    let landing_height = cells.iter().map(|&(_, r)| r as f64).sum::<f64>() / 4.0;
    let mut score = W_LANDING_HEIGHT * landing_height + W_ROWS_CLEARED * lines_cleared as f64;
    if let Scoring::Versus { incoming_rows } = scoring {
        let to_send = lines_cleared.saturating_sub(1);
        let cancelled = to_send.min(incoming_rows);
        score += W_CANCEL * cancelled as f64 + W_ATTACK * (to_send - cancelled) as f64;
    }
    score
}

/// Walls count as filled for row transitions, the floor for column
/// transitions. A well `d` deep adds 1 + 2 + ... + d.
fn board_terms(board: &BitBoard, scoring: Scoring) -> f64 {
    let width = board.width;
    let full = board.full_row();
    let height = board.height;
    let walled_full = (1u32 << (width + 2)) - 1;

    let mut row_transitions = 0;
    let mut column_transitions = (!board.rows[0] & full).count_ones();
    let mut well_depth = [0u32; 16];
    let mut wells = 0;
    for row in (0..height).rev() {
        let bits = board.rows[row];
        // Bit 0 and bit width+1 are the walls.
        let walled = ((bits as u32) << 1) | 1 | (1 << (width + 1));
        row_transitions += ((walled ^ (walled >> 1)) & (walled_full >> 1)).count_ones();
        if row + 1 < height {
            column_transitions += (bits ^ board.rows[row + 1]).count_ones();
        }
        let well_cells = !walled & (walled << 1) & (walled >> 1);
        for (col, depth) in well_depth.iter_mut().enumerate().take(width) {
            if well_cells & (1 << (col + 1)) != 0 {
                *depth += 1;
                wells += *depth;
            } else {
                *depth = 0;
            }
        }
    }

    let mut score = W_ROW_TRANSITIONS * row_transitions as f64
        + W_COLUMN_TRANSITIONS * column_transitions as f64
        + W_HOLES * count_holes(board) as f64
        + W_WELLS * wells as f64;
    if let Scoring::Versus { incoming_rows } = scoring {
        let over = (board.stack_height() + incoming_rows).saturating_sub(SAFE_HEIGHT);
        score += W_DANGER * (over * over) as f64;
    }
    score
}

fn lock(shapes: &Shapes, board: &BitBoard, piece: ActivePiece) -> (BitBoard, usize, bool) {
    let cells = shapes.cells_of(piece);
    let topped_out = cells.iter().any(|&(_, r)| r >= board.height as i32);
    let mut after = board.clone();
    after.fill(&cells);
    let cleared = after.clear_full_rows();
    (after, cleared, topped_out)
}

/// Expectimax: average over next-piece kinds of the best placement.
fn value(shapes: &Shapes, board: &BitBoard, depth: usize, scoring: Scoring) -> f64 {
    if depth == 0 {
        return board_terms(board, scoring);
    }
    let mut total = 0.0;
    for kind in PieceKind::ALL {
        let (_, found) = candidates(shapes, board, shapes.spawn(kind));
        let best = found
            .iter()
            .map(|c| score_placement(shapes, board, c.landing, depth - 1, scoring))
            .fold(TOP_OUT, f64::max);
        total += best;
    }
    total / PieceKind::ALL.len() as f64
}

fn score_placement(shapes: &Shapes, board: &BitBoard, piece: ActivePiece, depth: usize, scoring: Scoring) -> f64 {
    let (after, cleared, topped_out) = lock(shapes, board, piece);
    if topped_out {
        return TOP_OUT;
    }
    // Garbage cancelled now is no longer coming.
    let scoring_after = match scoring {
        Scoring::Versus { incoming_rows } => Scoring::Versus {
            incoming_rows: incoming_rows.saturating_sub(cleared.saturating_sub(1)),
        },
        Scoring::Solo => Scoring::Solo,
    };
    move_terms(shapes, piece, cleared, scoring) + value(shapes, &after, depth, scoring_after)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchConfig {
    /// 1 = current piece only; 2 = also every possible next piece.
    pub depth: usize,
    /// 1 = run on the calling thread.
    pub threads: usize,
}

impl Default for SearchConfig {
    fn default() -> SearchConfig {
        SearchConfig {
            depth: 2,
            threads: 4,
        }
    }
}

pub fn best_placement(
    resources: &Resources,
    board: &Board,
    piece: ActivePiece,
    config: &SearchConfig,
) -> Option<Placement> {
    plan(resources, board, piece, 0, config, Scoring::Solo)
}

/// Candidates are scored first (in parallel), then compiled best first; the
/// first that compiles wins.
pub fn plan(
    resources: &Resources,
    board: &Board,
    piece: ActivePiece,
    frames_since_drop: u32,
    config: &SearchConfig,
    scoring: Scoring,
) -> Option<Placement> {
    let shapes = Shapes::new(resources);
    let bits = BitBoard::from_board(board);
    let (nodes, found) = candidates(&shapes, &bits, piece);
    if found.is_empty() {
        return None;
    }
    let depth = config.depth.max(1) - 1;
    let score = |c: &Candidate| score_placement(&shapes, &bits, c.landing, depth, scoring);

    // Each thread scores a contiguous chunk; results are joined in order.
    let threads = config.threads.clamp(1, found.len());
    let scores: Vec<f64> = if threads == 1 {
        found.iter().map(score).collect()
    } else {
        let chunk = found.len().div_ceil(threads);
        std::thread::scope(|scope| {
            let handles: Vec<_> = found
                .chunks(chunk)
                .map(|part| scope.spawn(move || part.iter().map(score).collect::<Vec<f64>>()))
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().expect("search thread panicked"))
                .collect()
        })
    };

    // Best first; a stable sort keeps BFS order among equal scores.
    let mut order: Vec<usize> = (0..found.len()).collect();
    order.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
    order
        .into_iter()
        .find_map(|i| placement_for(resources, board, piece, frames_since_drop, &nodes, &found[i]))
}
