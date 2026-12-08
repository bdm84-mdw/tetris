use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    RotateClockwise,
    RotateCounterClockwise,
    Left,
    Right,
    SoftDrop,
    HardDrop,
    Nothing,
}

impl Action {
    pub fn to_char(self) -> char {
        match self {
            Action::RotateClockwise => 'C',
            Action::RotateCounterClockwise => 'W',
            Action::Left => 'L',
            Action::Right => 'R',
            Action::SoftDrop => 'D',
            Action::HardDrop => 'H',
            Action::Nothing => 'E',
        }
    }

    pub fn from_char(c: char) -> Option<Action> {
        match c {
            'C' => Some(Action::RotateClockwise),
            'W' => Some(Action::RotateCounterClockwise),
            'L' => Some(Action::Left),
            'R' => Some(Action::Right),
            'D' => Some(Action::SoftDrop),
            'H' => Some(Action::HardDrop),
            'E' => Some(Action::Nothing),
            _ => None,
        }
    }
}

/// Whitespace is skipped; any other non-action character is an error.
pub fn parse_actions(text: &str) -> Result<Vec<Action>, ParseError> {
    let mut actions = Vec::new();
    for (position, c) in text.chars().enumerate() {
        if c.is_whitespace() {
            continue;
        }
        match Action::from_char(c) {
            Some(action) => actions.push(action),
            None => return Err(ParseError { found: c, position }),
        }
    }
    Ok(actions)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub found: char,
    pub position: usize,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid input character {:?} at position {} (expected one of C W L R D H E)",
            self.found, self.position
        )
    }
}

impl std::error::Error for ParseError {}
