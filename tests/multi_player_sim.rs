//! Fixture: a well in column 9 plus a vertical I placed over it clears 4 rows
//! (sends 3) on a hard drop.

mod common;

use proptest::prelude::*;
use rand::{Rng, SeedableRng};
use rand_xoshiro::Xoshiro128PlusPlus;

use tetris_p6::game::{ActivePiece, Game};
use tetris_p6::input::Action::{self, *};
use tetris_p6::multiplayer::{GarbageBlock, Match, TickResult};
use tetris_p6::piece::{PieceKind, Rotation};
use tetris_p6::randomizer::FixedPieces;
use tetris_p6::testing::{assert_picture, board_from_text, load_resources, render_board};

const QT: u32 = 10;

/// Worked out independently of the code under test.
fn holes(n: usize) -> Vec<usize> {
    let mut rng = Xoshiro128PlusPlus::from_seed(load_resources().config.random_seed);
    (0..n).map(|_| rng.next_u32() as usize % 10).collect()
}

fn well(rows: usize) -> String {
    "ooooooooo.\n".repeat(rows)
}

fn game(picture: &str, pieces: &[PieceKind]) -> Game {
    Game::with_board(
        load_resources(),
        Box::new(FixedPieces::new(pieces.to_vec())),
        board_from_text(picture),
    )
}

fn aim_i_at_the_well(m: &mut Match, player: usize) {
    m.game_mut(player).set_current_piece(ActivePiece {
        kind: PieceKind::I,
        col: 9,
        row: 20,
        rotation: Rotation::Right,
    });
}

fn tick(m: &mut Match, p1: Action, p2: Action) -> TickResult {
    m.step([p1, p2])
}

fn wait(m: &mut Match, ticks: usize) {
    for _ in 0..ticks {
        tick(m, Nothing, Nothing);
    }
}

fn garbage_row(hole: usize) -> String {
    (0..10).map(|c| if c == hole { '.' } else { 'o' }).collect()
}

#[test]
fn the_config_seed_gives_holes_7_then_9() {
    assert_eq!(holes(2), vec![7, 9]);
}

#[test]
fn blocks_are_applied_oldest_first_each_with_its_own_hole() {
    let mut m = Match::from_games(
        load_resources(),
        [game(&well(8), &[PieceKind::I]), game("", &[PieceKind::O])],
    );
    aim_i_at_the_well(&mut m, 0);
    tick(&mut m, HardDrop, Nothing);
    aim_i_at_the_well(&mut m, 0);
    tick(&mut m, HardDrop, Nothing);
    assert_eq!(
        m.garbage(1).blocks(),
        &[GarbageBlock { rows: 3, timer: QT - 2 }, GarbageBlock { rows: 3, timer: QT - 1 }]
    );
    wait(&mut m, 9); // ticks 3-11: both at 0
    let result = tick(&mut m, Nothing, HardDrop);
    assert_eq!(result.applied, [0, 6]);
    let h = holes(2);
    let (older, newer) = (garbage_row(h[0]), garbage_row(h[1]));
    assert_picture(
        &render_board(m.game(1).board()),
        &format!(
            "....oo....\n....oo....\n{older}\n{older}\n{older}\n{newer}\n{newer}\n{newer}"
        ),
    );
}

fn sender_that_then_tops_out() -> Match {
    let mut picture = "o.........\n".repeat(17);
    picture.push_str(&well(4));
    let mut m = Match::from_games(
        load_resources(),
        [game(&picture, &[PieceKind::I]), game("", &[PieceKind::O])],
    );
    aim_i_at_the_well(&mut m, 0);
    m
}

/// Both frames of that tick still happen, but no garbage moves.
#[test]
fn assumption_the_other_player_gets_no_garbage_on_the_top_out_tick() {
    let mut m = sender_that_then_tops_out();
    let result = tick(&mut m, HardDrop, Nothing); // P1 sends 3
    assert_eq!(result.exchange.sent, [3, 0]);
    wait(&mut m, 9); // P2's garbage is ready
    m.game_mut(0).set_current_piece(ActivePiece {
        kind: PieceKind::I,
        col: 0,
        row: 20,
        rotation: Rotation::Right,
    });
    let result = tick(&mut m, HardDrop, HardDrop); // P1 tops out, P2 locks
    assert!(result.steps[0].topped_out);
    assert!(result.steps[1].locked, "P2's frame on the top-out tick was skipped");
    assert_eq!(result.applied, [0, 0]);
    assert!(m.is_over());
    assert_picture(&render_board(m.game(1).board()), "....oo....\n....oo....");
}

fn one_scripted_input() -> impl Strategy<Value = Vec<Action>> {
    prop::collection::vec((0usize..4, -5i32..=5, 0usize..12), 1..40).prop_map(|pieces| {
        let mut out = Vec::new();
        for (turns, shift, wait) in pieces {
            out.extend(std::iter::repeat_n(RotateClockwise, turns));
            let step = if shift < 0 { Left } else { Right };
            out.extend(std::iter::repeat_n(step, shift.unsigned_abs() as usize));
            out.extend(std::iter::repeat_n(Nothing, wait));
            out.push(HardDrop);
        }
        out
    })
}

fn scripted_inputs() -> impl Strategy<Value = (Vec<Action>, Vec<Action>)> {
    (one_scripted_input(), one_scripted_input()).prop_map(|(mut a, mut b)| {
        let len = a.len().max(b.len());
        a.resize(len, Nothing);
        b.resize(len, Nothing);
        (a, b)
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn garbage_is_conserved((a, b) in scripted_inputs()) {
        let mut m = Match::from_games(
            load_resources(),
            [game(&well(12), &[PieceKind::I]), game(&well(12), &[PieceKind::I])],
        );
        let (mut sent, mut cancelled, mut applied) = ([0usize; 2], [0usize; 2], [0usize; 2]);
        for t in 0..a.len() {
            let was_over = m.is_over();
            let r = m.step([a[t], b[t]]);
            if was_over {
                prop_assert_eq!(r, TickResult::default(), "the match changed after it was over");
            }
            let ended_by_a_lock = r.steps.iter().any(|s| s.topped_out);
            if ended_by_a_lock {
                // A top-out by a player's own lock ends the tick at once:
                // even the other player's clear sends nothing.
                prop_assert_eq!(r.exchange, Default::default());
                prop_assert_eq!(r.applied, [0, 0]);
            }
            for p in 0..2 {
                if !ended_by_a_lock {
                    let lines = r.steps[p].lines_cleared;
                    prop_assert_eq!(r.exchange.sent[p] + r.exchange.cancelled[p], lines.saturating_sub(1));
                }
                sent[p] += r.exchange.sent[p];
                cancelled[p] += r.exchange.cancelled[p];
                applied[p] += r.applied[p];
                prop_assert!(m.garbage(p).blocks().iter().all(|blk| blk.rows > 0 && blk.timer < QT));
            }
        }
        for (p, other) in [(0, 1), (1, 0)] {
            prop_assert_eq!(sent[p], applied[other] + cancelled[other] + m.garbage(other).total_rows());
        }
    }
}
