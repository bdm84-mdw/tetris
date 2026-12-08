use tetris_p6::piece::PieceKind::*;
use tetris_p6::testing::{
    game_with_pieces, play,
};

#[test]
fn readme_example() {
    // The README's example.
    let mut game = game_with_pieces(&[J, O]);
    play(&mut game, "CCLEEEH");
    let mut expected = String::from("....oo....\n....oo....\n");
    expected.push_str(&"..........\n".repeat(18));
    expected.push_str("..ooo.....\n....o.....\n");
    assert_eq!(game.render(), expected);
}

