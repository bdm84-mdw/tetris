use tetris_p6::game::ActivePiece;
use tetris_p6::piece::{PieceKind::*, Rotation};
use tetris_p6::testing::{game_with_board, game_with_pieces, play};

#[test]
fn an_ignored_move_still_uses_up_a_frame() {
    let mut game = game_with_pieces(&[L]);
    play(&mut game, "LLLLL"); // last two hit the wall
    assert_eq!(game.frames_since_drop(), 5);
}

#[test]
fn sliding_off_a_ledge_falls_on_the_next_gravity_step() {
    // Moving doesn't reset gravity, so it falls when the counter reaches 20.
    let mut game = game_with_board(
        "
        ...o......
        ..........
        ..........
        ..........
        ..........
        ",
        &[L],
    );
    game.set_current_piece(ActivePiece {
        kind: L,
        col: 4,
        row: 5,
        rotation: Rotation::Spawn,
    });
    play(&mut game, "EEEEEEEEEE"); // frames 1-10, resting, not yet locked
    play(&mut game, "R"); // frame 11
    play(&mut game, "EEEEEEEE"); // frames 12-19
    assert_eq!(game.current_piece().unwrap().row, 5, "fell too early");
    play(&mut game, "E"); // frame 20
    assert_eq!(
        game.current_piece().unwrap().row,
        4,
        "did not fall at frame 20"
    );
    assert_eq!(
        game.board().filled_count(),
        1,
        "piece should not have locked"
    );
}
