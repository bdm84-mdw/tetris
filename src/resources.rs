use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::piece::{PieceKind, Rotation};

/// (col, row); row 0 is the floor, up and right are positive.
pub type Offset = (i32, i32);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Config {
    pub width: usize,
    pub height: usize,
    pub gravity: u32,
    pub gravity_decrease: u32,
    pub lock_delay: u32,
    pub random_seed: [u8; 16],
    pub garbage_queue_time: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
pub enum KickKind {
    Normal,
    I,
    O,
}

#[derive(Clone, Debug, Deserialize)]
struct TetrominoJson {
    /// Fixed sizes make serde reject wrong state/cell counts.
    states: [[[i32; 2]; 4]; 4],
    wall_kick: KickKind,
}

/// One list per rotation state: "o" = 0, "r" = R, "t" = 2, "l" = L.
#[derive(Clone, Debug, Deserialize)]
struct KickTableJson {
    o: Vec<[i32; 2]>,
    r: Vec<[i32; 2]>,
    t: Vec<[i32; 2]>,
    l: Vec<[i32; 2]>,
}

#[derive(Clone, Debug)]
struct Tetromino {
    states: [[Offset; 4]; 4],
    kick_kind: KickKind,
}

#[derive(Clone, Debug)]
pub struct Resources {
    pub config: Config,
    tetrominoes: HashMap<PieceKind, Tetromino>,
    kick_tables: HashMap<KickKind, [Vec<Offset>; 4]>,
}

impl Resources {
    pub fn load(dir: &Path) -> Result<Resources, ResourceError> {
        let config: Config = read_json(&dir.join("config.json"))?;
        let tetromino_file: HashMap<String, TetrominoJson> =
            read_json(&dir.join("tetrominoes.json"))?;
        let kick_file: HashMap<KickKind, KickTableJson> = read_json(&dir.join("wall_kicks.json"))?;
        Resources::validate(config, tetromino_file, kick_file)
    }

    fn validate(
        config: Config,
        tetromino_file: HashMap<String, TetrominoJson>,
        kick_file: HashMap<KickKind, KickTableJson>,
    ) -> Result<Resources, ResourceError> {

        if config.width == 0 || config.height == 0 {
            return Err(ResourceError::Invalid(
                "config.json: width and height must be at least 1".to_string(),
            ));
        }

        let mut tetrominoes = HashMap::new();
        for kind in PieceKind::ALL {
            let key = kind.json_key();
            let Some(json) = tetromino_file.get(key) else {
                return Err(ResourceError::Invalid(format!(
                    "tetrominoes.json: missing piece {key:?}"
                )));
            };
            if !kick_file.contains_key(&json.wall_kick) {
                return Err(ResourceError::Invalid(format!(
                    "wall_kicks.json: piece {key:?} uses table {:?}, which is missing",
                    json.wall_kick
                )));
            }
            let states = json.states.map(|state| state.map(|[col, row]| (col, row)));
            tetrominoes.insert(
                kind,
                Tetromino {
                    states,
                    kick_kind: json.wall_kick,
                },
            );
        }

        // Kick offsets are computed pairwise, so all lists need equal length.
        let mut kick_tables = HashMap::new();
        for (kind, table) in kick_file {
            let lists = [table.o, table.r, table.t, table.l];
            let len = lists[0].len();
            if lists.iter().any(|list| list.len() != len) {
                return Err(ResourceError::Invalid(format!(
                    "wall_kicks.json: table {kind:?} has lists of different lengths"
                )));
            }
            let lists = lists.map(|list| list.into_iter().map(|[col, row]| (col, row)).collect());
            kick_tables.insert(kind, lists);
        }

        Ok(Resources {
            config,
            tetrominoes,
            kick_tables,
        })
    }

    pub fn cells(&self, kind: PieceKind, rotation: Rotation) -> [Offset; 4] {
        self.tetrominoes[&kind].states[rotation.index()]
    }

    pub fn kick_kind(&self, kind: PieceKind) -> KickKind {
        self.tetrominoes[&kind].kick_kind
    }

    /// Kick translations to try, in order. Tables are in compressed SRS form,
    /// so test `i` is `table[from][i] - table[to][i]`.
    pub fn kick_offsets(&self, kind: PieceKind, from: Rotation, to: Rotation) -> Vec<Offset> {
        let table = &self.kick_tables[&self.kick_kind(kind)];
        let from_list = &table[from.index()];
        let to_list = &table[to.index()];
        from_list
            .iter()
            .zip(to_list)
            .map(|(&(from_col, from_row), &(to_col, to_row))| {
                (from_col - to_col, from_row - to_row)
            })
            .collect()
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, ResourceError> {
    let text = fs::read_to_string(path).map_err(|source| ResourceError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    serde_json::from_str(&text).map_err(|source| ResourceError::Json {
        path: path.to_path_buf(),
        source,
    })
}

#[derive(Debug)]
pub enum ResourceError {
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    Invalid(String),
}

impl fmt::Display for ResourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ResourceError::Io { path, source } => {
                write!(f, "cannot read {}: {source}", path.display())
            }
            ResourceError::Json { path, source } => {
                write!(f, "{} is not valid: {source}", path.display())
            }
            ResourceError::Invalid(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for ResourceError {}
