use tetris_p6::piece::PieceKind::*;
use tetris_p6::testing::{
    assert_picture, game_with_board, play, render_board,
};

#[test]
fn stops_on_an_overhang_instead_of_falling_into_the_gap() {
    let mut game = game_with_board(
        "
        ....o.....
        ..........
        ..........
        ",
        &[L, S],
    );
    play(&mut game, "H");
    assert_picture(
        &render_board(game.board()),
        "
        .....o....
        ...ooo....
        ....o.....
        ..........
        ..........
        ",
    );
}

