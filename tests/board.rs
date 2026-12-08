use tetris_p6::board::Board;
use tetris_p6::testing::{
    assert_picture, board_from_text, render_board,
};

/// Rows 0..22 (height + 2) are the whole playfield; see the staff
/// `multi-player/better-seq-bot` case.
#[test]
fn does_not_fit_above_the_spawn_rows() {
    let board = Board::new(10, 20);
    assert!(board.fits(&[(4, 21)]));
    assert!(!board.fits(&[(4, 22)]));
    assert!(!board.fits(&[(4, 21), (4, 22)]));
    assert!(!board.fits(&[(4, Board::STORED_ROWS as i32 + 5)]));
}

#[test]
fn clears_four_rows() {
    let mut board = board_from_text(
        "
        ......o...
        oooooooooo
        oooooooooo
        oooooooooo
        oooooooooo
        ",
    );
    assert_eq!(board.clear_full_rows(), 4);
    assert_picture(&render_board(&board), "......o...");
}

#[test]
fn clears_rows_that_are_not_next_to_each_other() {
    let mut board = board_from_text(
        "
        .......oo.
        oooooooooo
        o.o.o.o.o.
        oooooooooo
        ",
    );
    assert_eq!(board.clear_full_rows(), 2);
    assert_picture(
        &render_board(&board),
        "
        .......oo.
        o.o.o.o.o.
        ",
    );
}

#[test]
fn clears_a_high_row_and_moves_everything_above_it() {
    let mut picture = String::from("....o.....\n"); // row 19
    picture.push_str("oooooooooo\n"); // row 18
    picture.push_str(&"....o.....\n".repeat(18)); // rows 17..=0
    let mut board = board_from_text(&picture);
    assert_eq!(board.clear_full_rows(), 1);
    assert_picture(&render_board(&board), &"....o.....\n".repeat(19));
}

