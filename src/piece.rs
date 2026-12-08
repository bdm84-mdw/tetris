#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PieceKind {
    I,
    J,
    L,
    O,
    S,
    Z,
    T,
}

impl PieceKind {
    /// Bag fill order required by the README (the order of tetrominoes.json).
    pub const ALL: [PieceKind; 7] = [
        PieceKind::I,
        PieceKind::J,
        PieceKind::L,
        PieceKind::O,
        PieceKind::S,
        PieceKind::T,
        PieceKind::Z,
    ];

    pub fn json_key(self) -> &'static str {
        match self {
            PieceKind::I => "i",
            PieceKind::J => "j",
            PieceKind::L => "l",
            PieceKind::O => "o",
            PieceKind::S => "s",
            PieceKind::Z => "z",
            PieceKind::T => "t",
        }
    }
}

/// SRS rotation state. `Spawn` is "0", then "R", "2", "L" going clockwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rotation {
    Spawn,
    Right,
    Two,
    Left,
}

impl Rotation {
    pub const ALL: [Rotation; 4] = [
        Rotation::Spawn,
        Rotation::Right,
        Rotation::Two,
        Rotation::Left,
    ];

    /// Index into `states` in tetrominoes.json.
    pub fn index(self) -> usize {
        match self {
            Rotation::Spawn => 0,
            Rotation::Right => 1,
            Rotation::Two => 2,
            Rotation::Left => 3,
        }
    }

    pub fn clockwise(self) -> Rotation {
        Rotation::ALL[(self.index() + 1) % 4]
    }

    pub fn counter_clockwise(self) -> Rotation {
        Rotation::ALL[(self.index() + 3) % 4]
    }
}
