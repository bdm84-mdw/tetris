//! Board pictures use the output format (top row first, `o`/`.`). Indentation
//! and blank lines are ignored, and a picture with fewer than 22 lines
//! describes the bottom rows.

use std::path::PathBuf;

use crate::board::Board;
use crate::game::Game;
use crate::input::{Action, parse_actions};
use crate::piece::PieceKind;
use crate::randomizer::FixedPieces;
use crate::resources::{Offset, Resources};

pub const WIDTH: usize = 10;
pub const HEIGHT: usize = 20;
pub const DISPLAY_ROWS: usize = HEIGHT + 2;

pub fn resources_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources")
}

pub fn load_resources() -> Resources {
    match Resources::load(&resources_dir()) {
        Ok(resources) => resources,
        Err(e) => panic!("could not load {}: {e}", resources_dir().display()),
    }
}

pub fn picture_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn board_from_text(text: &str) -> Board {
    let lines = picture_lines(text);
    assert!(
        lines.len() <= DISPLAY_ROWS,
        "board picture has {} lines; at most {DISPLAY_ROWS} are allowed",
        lines.len()
    );
    for (i, line) in lines.iter().enumerate() {
        let chars = line.chars().count();
        assert!(
            chars == WIDTH,
            "board picture line {} is {chars} characters, expected {WIDTH} characters: {line:?}",
            i + 1
        );
        if let Some(bad) = line.chars().find(|&c| c != 'o' && c != '.') {
            panic!(
                "board picture line {} contains {bad:?}; only 'o' and '.' are allowed: {line:?}",
                i + 1
            );
        }
    }

    let mut board = Board::new(WIDTH, HEIGHT);
    for (i, line) in lines.iter().enumerate() {
        let row = (lines.len() - 1 - i) as i32;
        for (col, c) in line.chars().enumerate() {
            if c == 'o' {
                board.fill(col as i32, row);
            }
        }
    }
    board
}

/// Independent of `Game::render` so the two can be checked against each other.
pub fn render_board(board: &Board) -> String {
    let mut out = String::new();
    for row in (0..DISPLAY_ROWS as i32).rev() {
        for col in 0..WIDTH as i32 {
            out.push(if board.is_filled(col, row) { 'o' } else { '.' });
        }
        out.push('\n');
    }
    out
}

/// `expected` may show only the bottom rows; the rest must be empty.
pub fn assert_picture(actual: &str, expected: &str) {
    let actual = picture_lines(actual);
    let expected = picture_lines(expected);
    assert!(
        expected.len() <= actual.len(),
        "expected picture has {} rows but the actual one has only {}",
        expected.len(),
        actual.len()
    );
    let width = actual.first().map(|l| l.chars().count()).unwrap_or(WIDTH);
    let mut padded: Vec<String> = vec![".".repeat(width); actual.len() - expected.len()];
    padded.extend(expected);

    if padded == actual {
        return;
    }

    let mut report = String::from("board pictures differ\n row  expected    actual\n");
    let top = actual.len() - 1;
    for (i, (e, a)) in padded.iter().zip(&actual).enumerate() {
        let marker = if e == a { "" } else { "  <-- differs" };
        report.push_str(&format!("{:>4}  {e:<10}  {a:<10}{marker}\n", top - i));
    }
    panic!("{report}");
}

pub fn actions(inputs: &str) -> Vec<Action> {
    parse_actions(inputs).unwrap_or_else(|e| panic!("bad test input {inputs:?}: {e:?}"))
}

pub fn play(game: &mut Game, inputs: &str) {
    for action in actions(inputs) {
        game.step(action);
    }
}

pub fn game_with_pieces(pieces: &[PieceKind]) -> Game {
    Game::new(
        load_resources(),
        Box::new(FixedPieces::new(pieces.to_vec())),
    )
}

pub fn game_with_board(picture: &str, pieces: &[PieceKind]) -> Game {
    Game::with_board(
        load_resources(),
        Box::new(FixedPieces::new(pieces.to_vec())),
        board_from_text(picture),
    )
}

pub fn sorted(cells: impl IntoIterator<Item = Offset>) -> Vec<Offset> {
    let mut v: Vec<Offset> = cells.into_iter().collect();
    v.sort();
    v
}
