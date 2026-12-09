use tetris_p6::game::ActivePiece;
use tetris_p6::piece::{PieceKind::*, Rotation};
use tetris_p6::testing::{game_with_pieces, play};

fn e(n: usize) -> String {
    "E".repeat(n)
}

fn row(game: &tetris_p6::game::Game) -> i32 {
    game.current_piece().unwrap().row
}

#[test]
fn a_resting_piece_locks_after_exactly_15_frames() {
    let mut game = game_with_pieces(&[L, S]);
    game.set_current_piece(ActivePiece {
        kind: L,
        col: 4,
        row: 0,
        rotation: Rotation::Spawn,
    });
    play(&mut game, &e(14));
    assert_eq!(game.board().filled_count(), 0, "locked too early");
    let result = game.step(tetris_p6::input::Action::Nothing);
    assert!(result.locked, "did not lock on frame 15");
    assert_eq!(game.board().filled_count(), 4);
}

#[test]
fn from_spawn_on_an_empty_board_the_piece_locks_on_frame_415() {
    let mut game = game_with_pieces(&[L, S]);
    play(&mut game, &e(414));
    assert_eq!(game.board().filled_count(), 0, "locked too early");
    assert_eq!(row(&game), 0);
    play(&mut game, "E");
    assert_eq!(game.board().filled_count(), 4);
    assert!(game.board().is_filled(3, 0));
    assert!(game.board().is_filled(4, 0));
    assert!(game.board().is_filled(5, 0));
    assert!(game.board().is_filled(5, 1));
}

