use std::collections::HashSet;

use tetris_p6::board::Board;
use tetris_p6::game::{ActivePiece, Game};
use tetris_p6::piece::{PieceKind, PieceKind::*, Rotation};
use tetris_p6::randomizer::FixedPieces;
use tetris_p6::resources::{Offset, Resources};
use tetris_p6::testing::{game_with_pieces, load_resources, play, sorted};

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

#[test]
fn o_piece_cells_never_move_when_rotated() {
    let mut game = game_with_pieces(&[O]);
    let start = sorted(game.current_cells().unwrap());
    for input in ["C", "C", "C", "C", "W", "W", "W", "W"] {
        play(&mut game, input);
        assert_eq!(
            sorted(game.current_cells().unwrap()),
            start,
            "after {input}"
        );
    }
}

fn game_with_cells(res: &Resources, filled: &[Offset], piece: ActivePiece) -> Game {
    let mut board = Board::new(10, 20);
    for &(c, r) in filled {
        board.fill(c, r);
    }
    let mut game = Game::with_board(
        res.clone(),
        Box::new(FixedPieces::new(vec![piece.kind])),
        board,
    );
    game.set_current_piece(piece);
    game
}

#[test]
fn the_first_kick_that_fits_is_used() {
    let res = load_resources();
    let origin = (4, 10);
    let mut cases = 0;
    for kind in PieceKind::ALL {
        for from in Rotation::ALL {
            for (input, to) in [("C", from.clockwise()), ("W", from.counter_clockwise())] {
                let start: HashSet<Offset> = translate(res.cells(kind, from), origin)
                    .into_iter()
                    .collect();
                let kicks = res.kick_offsets(kind, from, to);
                let target = |k: usize| -> Vec<Offset> {
                    translate(
                        res.cells(kind, to),
                        (origin.0 + kicks[k].0, origin.1 + kicks[k].1),
                    )
                };

                for k in 0..kicks.len() {
                    let goal: HashSet<Offset> = target(k).into_iter().collect();
                    let blockers: Option<Vec<Offset>> = (0..k)
                        .map(|j| {
                            target(j)
                                .into_iter()
                                .find(|c| !start.contains(c) && !goal.contains(c))
                        })
                        .collect();
                    let Some(blockers) = blockers else {
                        continue; // an earlier test always fits when k does
                    };

                    let start_piece = ActivePiece {
                        kind,
                        col: origin.0,
                        row: origin.1,
                        rotation: from,
                    };
                    let mut game = game_with_cells(&res, &blockers, start_piece);
                    play(&mut game, input);

                    let piece = game.current_piece().unwrap();
                    assert_eq!(
                        (piece.rotation, sorted(game.current_cells().unwrap())),
                        (to, target(k)),
                        "{kind:?} {from:?}->{to:?}: expected kick test {} (blocked: {blockers:?})",
                        k + 1
                    );
                    cases += 1;
                }

                let blockers: Option<Vec<Offset>> = (0..kicks.len())
                    .map(|j| target(j).into_iter().find(|c| !start.contains(c)))
                    .collect();
                if let Some(blockers) = blockers {
                    let before = ActivePiece {
                        kind,
                        col: origin.0,
                        row: origin.1,
                        rotation: from,
                    };
                    let mut game = game_with_cells(&res, &blockers, before);
                    play(&mut game, input);
                    assert_eq!(
                        game.current_piece().unwrap(),
                        before,
                        "{kind:?} {from:?}->{to:?} all blocked"
                    );
                }
            }
        }
    }
    // Some kick tests are unreachable because an earlier one always fits.
    assert!(cases > 200, "only {cases} kick cases ran");
}

/// From the staff `multi-player/better-seq-bot` case (tick 1130): J goes R->2
/// at the top of the stack. Tests 0-2 are blocked, and tests 3 and 4 (+2 up)
/// would put cells in row 22, above the playfield, so the rotation fails.
#[test]
fn kicks_cannot_lift_a_piece_above_the_spawn_rows() {
    let res = load_resources();
    let start = ActivePiece {
        kind: J,
        col: 4,
        row: 20,
        rotation: Right,
    };
    let mut game = game_with_cells(&res, &[(4, 18), (5, 19), (6, 19)], start);
    play(&mut game, "C");
    assert_eq!(game.current_piece(), Some(start));
}
