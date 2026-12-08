use tetris_p6::game::ActivePiece;
use tetris_p6::piece::{PieceKind::*, Rotation};
use tetris_p6::testing::{game_with_pieces, play, sorted};

fn e(n: usize) -> String {
    "E".repeat(n)
}

fn d(n: usize) -> String {
    "D".repeat(n)
}

fn row(game: &tetris_p6::game::Game) -> i32 {
    game.current_piece().unwrap().row
}

#[test]
fn soft_drop_only_counts_on_the_frame_it_is_pressed() {
    let mut game = game_with_pieces(&[L]);
    play(&mut game, &(d(8) + &e(11)));
    assert_eq!(row(&game), 20);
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

#[test]
fn moving_while_resting_does_not_postpone_the_lock() {
    let mut game = game_with_pieces(&[L, S]);
    game.set_current_piece(ActivePiece {
        kind: L,
        col: 4,
        row: 0,
        rotation: Rotation::Spawn,
    });
    play(&mut game, "RLRLRLRLRLRLRL"); // 14 frames, back at column 4
    assert_eq!(game.board().filled_count(), 0, "locked too early");
    play(&mut game, "E");
    assert_eq!(
        game.board().filled_count(),
        4,
        "moves should not reset the lock delay"
    );
}

#[test]
fn landing_by_gravity_starts_the_lock_delay_from_zero() {
    // Lands on frame 20 (counter reset), so it locks on frame 35, not 15.
    let mut game = game_with_pieces(&[L, S]);
    game.set_current_piece(ActivePiece {
        kind: L,
        col: 4,
        row: 1,
        rotation: Rotation::Spawn,
    });
    play(&mut game, &e(34));
    assert_eq!(game.board().filled_count(), 0);
    assert_eq!(
        sorted(game.current_cells().unwrap()),
        sorted([(3, 0), (4, 0), (5, 0), (5, 1)])
    );
    play(&mut game, "E");
    assert_eq!(game.board().filled_count(), 4);
}

