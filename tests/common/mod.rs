#![allow(dead_code)] // each test binary uses a different subset

use proptest::prelude::*;

use tetris_p6::board::Board;
use tetris_p6::game::{ActivePiece, Game};
use tetris_p6::piece::PieceKind;
use tetris_p6::randomizer::seven_bag;
use tetris_p6::resources::{Offset, Resources};
use tetris_p6::testing::load_resources;

pub fn resources_with_seed(seed: [u8; 16]) -> Resources {
    let mut resources = load_resources();
    resources.config.random_seed = seed;
    resources
}

pub fn seeds(n: usize) -> Vec<[u8; 16]> {
    let mut out = vec![load_resources().config.random_seed];
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    while out.len() < n {
        let mut seed = [0u8; 16];
        for byte in &mut seed {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *byte = (x >> 32) as u8;
        }
        out.push(seed);
    }
    out
}

pub fn bag_game(resources: Resources) -> Game {
    let seed = resources.config.random_seed;
    Game::new(resources, Box::new(seven_bag(seed)))
}

pub fn cells_of(resources: &Resources, piece: ActivePiece) -> [Offset; 4] {
    resources
        .cells(piece.kind, piece.rotation)
        .map(|(dc, dr)| (piece.col + dc, piece.row + dr))
}

pub fn board_after(resources: &Resources, board: &Board, piece: ActivePiece) -> (Board, usize) {
    let mut after = board.clone();
    for (col, row) in cells_of(resources, piece) {
        after.fill(col, row);
    }
    let cleared = after.clear_full_rows();
    (after, cleared)
}

pub fn playfield(board: &Board) -> Vec<Vec<bool>> {
    (0..20)
        .map(|row| (0..10).map(|col| board.is_filled(col, row)).collect())
        .collect()
}

pub fn any_piece_kind() -> impl Strategy<Value = PieceKind> {
    prop::sample::select(PieceKind::ALL.to_vec())
}

/// Random realistic boards, never with a full row.
pub fn realistic_board(max_height: usize) -> impl Strategy<Value = Board> {
    (
        prop::collection::vec(0..=max_height, 10),
        prop::collection::vec(any::<bool>(), 10 * max_height),
        0usize..10,
    )
        .prop_map(move |(heights, holes, gap)| {
            let mut board = Board::new(10, 20);
            for (col, &height) in heights.iter().enumerate() {
                for row in 0..height {
                    let hole = holes[col * max_height + row] && row + 1 < height;
                    let keep_gap = col == (gap + row) % 10;
                    if !hole && !keep_gap {
                        board.fill(col as i32, row as i32);
                    }
                }
            }
            board
        })
}

pub fn arbitrary_board() -> impl Strategy<Value = Board> {
    (
        prop::collection::vec(any::<bool>(), 200),
        prop::collection::vec(0usize..20, 0..4),
    )
        .prop_map(|(cells, full_rows)| {
            let mut board = Board::new(10, 20);
            for (i, &filled) in cells.iter().enumerate() {
                if filled {
                    board.fill((i % 10) as i32, (i / 10) as i32);
                }
            }
            for row in full_rows {
                for col in 0..10 {
                    board.fill(col, row as i32);
                }
            }
            board
        })
}
