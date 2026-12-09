
use tetris_p6::piece::{PieceKind, PieceKind::*, Rotation};
use tetris_p6::resources::Offset;
use tetris_p6::testing::{load_resources, sorted};

use Rotation::{Left, Right, Spawn, Two};

/// SRS shapes from https://tetris.wiki/Super_Rotation_System (x right, y up).
fn wiki_shape(kind: PieceKind, rot: Rotation) -> [Offset; 4] {
    let states: [[Offset; 4]; 4] = match kind {
        I => [
            [(0, 2), (1, 2), (2, 2), (3, 2)],
            [(2, 3), (2, 2), (2, 1), (2, 0)],
            [(0, 1), (1, 1), (2, 1), (3, 1)],
            [(1, 3), (1, 2), (1, 1), (1, 0)],
        ],
        J => [
            [(0, 2), (0, 1), (1, 1), (2, 1)],
            [(1, 2), (2, 2), (1, 1), (1, 0)],
            [(0, 1), (1, 1), (2, 1), (2, 0)],
            [(1, 2), (1, 1), (1, 0), (0, 0)],
        ],
        L => [
            [(2, 2), (0, 1), (1, 1), (2, 1)],
            [(1, 2), (1, 1), (1, 0), (2, 0)],
            [(0, 1), (1, 1), (2, 1), (0, 0)],
            [(0, 2), (1, 2), (1, 1), (1, 0)],
        ],
        O => [[(1, 2), (2, 2), (1, 1), (2, 1)]; 4],
        S => [
            [(1, 2), (2, 2), (0, 1), (1, 1)],
            [(1, 2), (1, 1), (2, 1), (2, 0)],
            [(1, 1), (2, 1), (0, 0), (1, 0)],
            [(0, 2), (0, 1), (1, 1), (1, 0)],
        ],
        Z => [
            [(0, 2), (1, 2), (1, 1), (2, 1)],
            [(2, 2), (2, 1), (1, 1), (1, 0)],
            [(0, 1), (1, 1), (1, 0), (2, 0)],
            [(1, 2), (1, 1), (0, 1), (0, 0)],
        ],
        T => [
            [(0, 1), (1, 1), (2, 1), (1, 2)],
            [(1, 0), (1, 1), (1, 2), (2, 1)],
            [(0, 1), (1, 1), (2, 1), (1, 0)],
            [(1, 0), (1, 1), (1, 2), (0, 1)],
        ],
    };
    states[rot.index()]
}

fn wiki_kicks(kind: PieceKind, from: Rotation, to: Rotation) -> Vec<Offset> {
    let t = |v: &[Offset]| v.to_vec();
    match (kind, from, to) {
        (O, _, _) => t(&[(0, 0)]),
        (I, Spawn, Right) => t(&[(0, 0), (-2, 0), (1, 0), (-2, -1), (1, 2)]),
        (I, Right, Spawn) => t(&[(0, 0), (2, 0), (-1, 0), (2, 1), (-1, -2)]),
        (I, Right, Two) => t(&[(0, 0), (-1, 0), (2, 0), (-1, 2), (2, -1)]),
        (I, Two, Right) => t(&[(0, 0), (1, 0), (-2, 0), (1, -2), (-2, 1)]),
        (I, Two, Left) => t(&[(0, 0), (2, 0), (-1, 0), (2, 1), (-1, -2)]),
        (I, Left, Two) => t(&[(0, 0), (-2, 0), (1, 0), (-2, -1), (1, 2)]),
        (I, Left, Spawn) => t(&[(0, 0), (1, 0), (-2, 0), (1, -2), (-2, 1)]),
        (I, Spawn, Left) => t(&[(0, 0), (-1, 0), (2, 0), (-1, 2), (2, -1)]),
        (_, Spawn, Right) => t(&[(0, 0), (-1, 0), (-1, 1), (0, -2), (-1, -2)]),
        (_, Right, Spawn) => t(&[(0, 0), (1, 0), (1, -1), (0, 2), (1, 2)]),
        (_, Right, Two) => t(&[(0, 0), (1, 0), (1, -1), (0, 2), (1, 2)]),
        (_, Two, Right) => t(&[(0, 0), (-1, 0), (-1, 1), (0, -2), (-1, -2)]),
        (_, Two, Left) => t(&[(0, 0), (1, 0), (1, 1), (0, -2), (1, -2)]),
        (_, Left, Two) => t(&[(0, 0), (-1, 0), (-1, -1), (0, 2), (-1, 2)]),
        (_, Left, Spawn) => t(&[(0, 0), (-1, 0), (-1, -1), (0, 2), (-1, 2)]),
        (_, Spawn, Left) => t(&[(0, 0), (1, 0), (1, 1), (0, -2), (1, -2)]),
        _ => unreachable!("not a 90-degree rotation"),
    }
}

fn translate(cells: [Offset; 4], (dx, dy): Offset) -> Vec<Offset> {
    sorted(cells.map(|(x, y)| (x + dx, y + dy)))
}

fn min_corner(cells: &[Offset]) -> Offset {
    (
        cells.iter().map(|c| c.0).min().unwrap(),
        cells.iter().map(|c| c.1).min().unwrap(),
    )
}

/// Compares resulting cells, not offsets: the JSON's I table uses different
/// ("true rotation") offsets than the wiki.
#[test]
fn kicks_put_pieces_where_the_wiki_says() {
    let res = load_resources();
    let origin = (4, 10);
    for kind in PieceKind::ALL {
        for from in Rotation::ALL {
            for to in [from.clockwise(), from.counter_clockwise()] {
                let ours_from = translate(res.cells(kind, from), origin);
                let wiki_from = sorted(wiki_shape(kind, from));
                let (ox, oy) = min_corner(&ours_from);
                let (wx, wy) = min_corner(&wiki_from);
                let box_pos = (ox - wx, oy - wy);
                assert_eq!(
                    translate(wiki_shape(kind, from), box_pos),
                    ours_from,
                    "{kind:?} {from:?}: shape differs from the wiki"
                );

                let ours = res.kick_offsets(kind, from, to);
                let wiki = wiki_kicks(kind, from, to);
                assert_eq!(ours.len(), wiki.len(), "{kind:?} {from:?}->{to:?}");
                for (k, (o, w)) in ours.iter().zip(&wiki).enumerate() {
                    let ours_cells =
                        translate(res.cells(kind, to), (origin.0 + o.0, origin.1 + o.1));
                    let wiki_cells =
                        translate(wiki_shape(kind, to), (box_pos.0 + w.0, box_pos.1 + w.1));
                    assert_eq!(
                        ours_cells,
                        wiki_cells,
                        "{kind:?} {from:?}->{to:?} kick test {}",
                        k + 1
                    );
                }
            }
        }
    }
}
