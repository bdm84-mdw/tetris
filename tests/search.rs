//! `Game` is the reference: whatever the search believes about moves, gravity,
//! kicks and line clears must match it.

mod common;


use proptest::prelude::*;

use common::{arbitrary_board, board_after, cells_of, realistic_board};
use tetris_p6::board::Board;
use tetris_p6::game::{ActivePiece, Game};
use tetris_p6::piece::{PieceKind, Rotation};
use tetris_p6::randomizer::FixedPieces;
use tetris_p6::resources::{Offset, Resources};
use tetris_p6::search::{BitBoard, placements};
use tetris_p6::testing::{board_from_text, load_resources, sorted};

fn spawn(kind: PieceKind) -> ActivePiece {
    ActivePiece { kind, col: 4, row: 20, rotation: Rotation::Spawn }
}

fn game_on(resources: &Resources, board: &Board, kind: PieceKind) -> Game {
    Game::with_board(
        resources.clone(),
        Box::new(FixedPieces::new(vec![kind])),
        board.clone(),
    )
}

fn cell_set(resources: &Resources, piece: ActivePiece) -> Vec<Offset> {
    sorted(cells_of(resources, piece))
}

fn any_cells() -> impl Strategy<Value = Vec<Offset>> {
    prop::collection::vec((-2i32..12, -2i32..34), 1..5)
}

proptest! {

    #[test]
    fn bitboard_fits_agrees_with_board(board in arbitrary_board(), cells in any_cells()) {
        prop_assert_eq!(BitBoard::from_board(&board).fits(&cells), board.fits(&cells));
    }

}

fn check_replay(
    resources: &Resources,
    board: &Board,
    kind: PieceKind,
    placement: &tetris_p6::search::Placement,
) -> Result<(), TestCaseError> {
    prop_assert!(!placement.actions.is_empty(), "empty plan for {:?}", placement.piece);
    let mut game = game_on(resources, board, kind);
    let last = placement.actions.len() - 1;
    for (i, &action) in placement.actions.iter().enumerate() {
        let result = game.step(action);
        prop_assert_eq!(
            result.locked,
            i == last,
            "plan for {:?}: action {} of {} ({:?}) locked={}",
            placement.piece, i, last, action, result.locked
        );
    }
    let (expected, _) = board_after(resources, board, placement.piece);
    prop_assert_eq!(game.board(), &expected, "plan for {:?} locked somewhere else", placement.piece);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn every_placement_replays_exactly(board in realistic_board(12), kind in common::any_piece_kind()) {
        let resources = load_resources();
        let found = placements(&resources, &board, spawn(kind));
        prop_assert!(!found.is_empty());
        for placement in &found {
            check_replay(&resources, &board, kind, placement)?;
        }
    }

}

#[test]
fn finds_a_tuck_under_an_overhang() {
    let resources = load_resources();
    let board = board_from_text(
        "
        oooo......
        ..........
        ",
    );
    let found = placements(&resources, &board, spawn(PieceKind::I));
    let target = vec![(0, 0), (1, 0), (2, 0), (3, 0)];
    let tuck = found
        .iter()
        .find(|p| cell_set(&resources, p.piece) == target)
        .expect("no placement slides the I under the roof");

    let mut game = game_on(&resources, &board, PieceKind::I);
    for &action in &tuck.actions {
        game.step(action);
    }
    assert_eq!(game.board(), &board_after(&resources, &board, tuck.piece).0);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

}
