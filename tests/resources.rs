
use tetris_p6::piece::{PieceKind, Rotation};
use tetris_p6::resources::Resources;
use tetris_p6::testing::{load_resources, resources_dir};

#[test]
fn loads_the_provided_resources() {
    if let Err(e) = Resources::load(&resources_dir()) {
        panic!("failed to load provided resources: {e:?}");
    }
}

#[test]
fn readme_example_j_spawn_to_right() {
    let res = load_resources();
    assert_eq!(
        res.kick_offsets(PieceKind::J, Rotation::Spawn, Rotation::Right),
        vec![(0, 0), (-1, 0), (-1, 1), (0, -2), (-1, -2)]
    );
}

#[test]
fn kick_offsets_are_from_minus_to() {
    let res = load_resources();
    assert_eq!(
        res.kick_offsets(PieceKind::I, Rotation::Left, Rotation::Spawn),
        vec![(0, 1), (1, 1), (-2, 1), (1, -1), (-2, 2)]
    );
}

