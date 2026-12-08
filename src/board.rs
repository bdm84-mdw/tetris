//! Cells are `(col, row)` with row 0 at the floor; up and right are positive,
//! as in tetrominoes.json. Coordinates are `i32` so off-board positions can be
//! computed and then rejected by `fits`.
//!
//! Rows `height` and `height + 1` are the spawn rows (printed, hence 22 output
//! rows). They are also the ceiling: `fits` rejects any cell at row
//! `height + 2` or above, so a wall kick can't lift a piece off the top. The
//! README doesn't say this; the staff `multi-player/better-seq-bot` case only
//! matches with it. Extra stored rows above the ceiling hold garbage that pushed
//! the stack past the top, so the top-out can be detected.

use crate::resources::Offset;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Board {
    width: usize,
    height: usize,
    cells: Vec<Vec<bool>>,
}

impl Board {
    pub const STORED_ROWS: usize = 32;

    /// Panics if `width` is 0 or `height + 2 > STORED_ROWS`.
    pub fn new(width: usize, height: usize) -> Board {
        assert!(width > 0, "board width must be at least 1");
        assert!(
            height + 2 <= Board::STORED_ROWS,
            "board height {height} is too tall for {} stored rows",
            Board::STORED_ROWS
        );
        Board {
            width,
            height,
            cells: vec![vec![false; width]; Board::STORED_ROWS],
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// Out-of-range cells report `false`.
    pub fn is_filled(&self, col: i32, row: i32) -> bool {
        match self.index(col, row) {
            Some((c, r)) => self.cells[r][c],
            None => false,
        }
    }

    /// Rows at or above `STORED_ROWS` are silently dropped.
    pub fn fill(&mut self, col: i32, row: i32) {
        assert!(
            (0..self.width as i32).contains(&col) && row >= 0,
            "cannot fill ({col}, {row}): outside the board"
        );
        if let Some((c, r)) = self.index(col, row) {
            self.cells[r][c] = true;
        }
    }

    /// False if any cell is outside the walls, below the floor, at or above
    /// the ceiling (row `height + 2`), or on a filled cell.
    pub fn fits(&self, cells: &[Offset]) -> bool {
        let ceiling = (self.height + 2) as i32;
        cells.iter().all(|&(col, row)| {
            let inside_walls = (0..self.width as i32).contains(&col);
            let inside_rows = (0..ceiling).contains(&row);
            inside_walls && inside_rows && !self.is_filled(col, row)
        })
    }

    /// Returns the number of rows removed.
    pub fn clear_full_rows(&mut self) -> usize {
        let before = self.cells.len();
        self.cells.retain(|row| !row.iter().all(|&filled| filled));
        let removed = before - self.cells.len();
        self.cells
            .resize(Board::STORED_ROWS, vec![false; self.width]);
        removed
    }

    /// Pushes everything up `rows` rows and fills them with garbage, leaving a
    /// gap at `hole`. Cells pushed into the spawn rows are kept so the caller
    /// can detect the top-out.
    pub fn add_garbage(&mut self, rows: usize, hole: usize) {
        assert!(
            hole < self.width,
            "garbage hole column {hole} is outside a board {} wide",
            self.width
        );
        let rows = rows.min(Board::STORED_ROWS);
        let mut garbage_row = vec![true; self.width];
        garbage_row[hole] = false;
        self.cells.truncate(Board::STORED_ROWS - rows);
        self.cells
            .splice(0..0, std::iter::repeat_n(garbage_row, rows));
    }

    pub fn highest_filled_row(&self) -> Option<usize> {
        (0..Board::STORED_ROWS)
            .rev()
            .find(|&row| self.cells[row].iter().any(|&filled| filled))
    }

    pub fn filled_count(&self) -> usize {
        self.cells
            .iter()
            .flatten()
            .filter(|&&filled| filled)
            .count()
    }

    fn index(&self, col: i32, row: i32) -> Option<(usize, usize)> {
        let in_cols = (0..self.width as i32).contains(&col);
        let in_rows = (0..Board::STORED_ROWS as i32).contains(&row);
        if in_cols && in_rows {
            Some((col as usize, row as usize))
        } else {
            None
        }
    }
}
