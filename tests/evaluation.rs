//! Choices are only checked where any sensible weights agree, so retuning the
//! weights shouldn't break these tests.

mod common;

use common::board_after;
use tetris_p6::board::Board;
use tetris_p6::game::ActivePiece;
use tetris_p6::piece::{PieceKind, Rotation};
use tetris_p6::search::{BitBoard, SearchConfig, best_placement, features};
use tetris_p6::testing::{board_from_text, load_resources};

fn choose(picture: &str, kind: PieceKind) -> (Board, usize) {
    let resources = load_resources();
    let board = board_from_text(picture);
    let spawn = ActivePiece { kind, col: 4, row: 20, rotation: Rotation::Spawn };
    let best = best_placement(&resources, &board, spawn, &SearchConfig { depth: 1, threads: 1 })
        .expect("a placement exists");
    board_after(&resources, &board, best.piece)
}

#[test]
fn takes_a_four_line_clear() {
    let (after, cleared) = choose(&"ooooooooo.\n".repeat(4), PieceKind::I);
    assert_eq!(cleared, 4);
    assert_eq!(after, Board::new(10, 20));
}

#[test]
fn does_not_leave_a_hole_when_it_does_not_have_to() {
    let (after, _) = choose("ooooo.....", PieceKind::O);
    assert_eq!(features(&BitBoard::from_board(&after)).holes, 0);
}

