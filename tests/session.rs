//! One game without networking or a clock: input slots, ticking, game end,
//! disconnects and the trace. The Project 5 `Match`, seeded from the game's
//! seed, is the reference for what the game state should be.

use proptest::prelude::*;

use tetris_p6::input::Action::{self, *};
use tetris_p6::multiplayer::Match;
use tetris_p6::protocol::seed_bytes;
use tetris_p6::session::{GameEnd, GameSession};
use tetris_p6::testing::load_resources;

const SEED: u64 = 420;
const LONG: u64 = 18_000;

fn session(max_ticks: u64) -> GameSession {
    GameSession::new(&load_resources(), SEED, max_ticks)
}

fn reference_match(seed: u64) -> Match {
    let mut resources = load_resources();
    resources.config.random_seed = seed_bytes(seed);
    Match::new(resources)
}

/// Ticks until the game ends, with each player's action chosen per tick.
fn play(s: &mut GameSession, mut choose: impl FnMut(u64) -> [Action; 2]) -> GameEnd {
    loop {
        let k = s.ticks_played();
        let [a, b] = choose(k);
        s.submit(0, a);
        s.submit(1, b);
        if let Some(end) = s.tick().end {
            return end;
        }
    }
}

// ---- Input slots -----------------------------------------------------------

/// The README's example: an input applies on the next tick, a late one on the
/// tick after, and an input sent while the slot is full is discarded.
#[test]
fn readme_example() {
    let mut s = session(LONG);
    s.submit(0, Left);
    s.submit(1, HardDrop);
    assert_eq!(s.tick().actions, [Left, HardDrop]);

    // Player 0 too slow for tick 1.
    s.submit(1, HardDrop);
    assert_eq!(s.tick().actions, [Nothing, HardDrop]);

    // The late L lands in tick 2; the H sent after it is discarded.
    s.submit(0, Left);
    s.submit(0, HardDrop);
    assert_eq!(s.tick().actions, [Left, Nothing]);

    s.submit(0, Left);
    assert_eq!(s.tick().actions, [Left, Nothing]);
}

#[test]
fn empty_slots_apply_nothing() {
    let mut s = session(LONG);
    for _ in 0..3 {
        assert_eq!(s.tick().actions, [Nothing, Nothing]);
    }
}

// ---- Game end -----------------------------------------------------------------

#[test]
fn max_ticks_is_a_draw_on_the_last_tick() {
    let mut s = session(5);
    for _ in 0..4 {
        assert_eq!(s.tick().end, None);
        assert!(!s.is_over());
    }
    let last = s.tick();
    assert_eq!(last.tick, 4);
    assert_eq!(last.end, Some(GameEnd::Draw));
    assert!(s.is_over());
    assert_eq!(s.result(), Some(GameEnd::Draw));
    assert_eq!(s.ticks_played(), 5);
}

#[test]
fn top_out_loses() {
    let mut s = session(LONG);
    let end = play(&mut s, |_| [HardDrop, Nothing]);
    assert_eq!(end, GameEnd::Winner(1));
    assert_eq!(s.result(), Some(GameEnd::Winner(1)));
    assert!(s.ticks_played() < 1000, "hard-dropping every tick tops out fast");
}

#[test]
fn both_topping_out_on_the_same_tick_is_a_draw() {
    // Same seed and same actions: the boards stay identical.
    let mut s = session(LONG);
    assert_eq!(play(&mut s, |_| [HardDrop, HardDrop]), GameEnd::Draw);
    assert!(s.ticks_played() < 1000);
}

// ---- Disconnects ------------------------------------------------------------------

#[test]
fn disconnect_loses_and_keeps_completed_ticks() {
    let mut s = session(LONG);
    for _ in 0..3 {
        s.tick();
    }
    s.submit(0, Left); // never applied: the tick didn't happen
    assert_eq!(s.disconnect(0), Some(GameEnd::Winner(1)));
    assert!(s.is_over());
    assert_eq!(s.result(), Some(GameEnd::Winner(1)));
    assert_eq!(s.ticks_played(), 3);
    assert_eq!(s.trace(), format!("{SEED}\nEEE\nEEE\n"));
}

// ---- Trace ----------------------------------------------------------------------

#[test]
fn trace_format() {
    let mut s = GameSession::new(&load_resources(), u64::MAX, 4);
    assert_eq!(s.seed(), u64::MAX);
    for (a, b) in [(Left, Right), (Nothing, HardDrop), (RotateClockwise, Nothing), (SoftDrop, RotateCounterClockwise)] {
        s.submit(0, a);
        s.submit(1, b);
        s.tick();
    }
    assert_eq!(s.trace(), "18446744073709551615\nLECD\nRHEW\n");
    assert_eq!(s.applied(0), [Left, Nothing, RotateClockwise, SoftDrop]);
    assert_eq!(s.applied(1), [Right, HardDrop, Nothing, RotateCounterClockwise]);
}

#[test]
fn trace_includes_the_final_tick() {
    let mut s = session(LONG);
    play(&mut s, |_| [HardDrop, Nothing]);
    let trace = s.trace();
    let lines: Vec<&str> = trace.lines().collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[1].len() as u64, s.ticks_played());
    assert_eq!(lines[2].len() as u64, s.ticks_played());
    assert!(lines[1].ends_with('H'), "the topping-out hard drop is recorded");
}

/// Replaying the trace in the Project 5 simulator ends exactly on its last
/// tick, with the same winner: what the grader's replay will check.
#[test]
fn trace_replays_to_the_same_end() {
    for (seed, choose) in [
        (1, [HardDrop, Nothing]),
        (2, [Nothing, HardDrop]),
        (3, [HardDrop, HardDrop]),
    ] {
        let mut s = GameSession::new(&load_resources(), seed, LONG);
        let end = play(&mut s, |_| choose);
        let mut m = reference_match(seed);
        let n = s.applied(0).len();
        for i in 0..n {
            assert!(!m.is_over(), "seed {seed}: replay ended early at tick {i}");
            m.step([s.applied(0)[i], s.applied(1)[i]]);
        }
        assert!(m.is_over(), "seed {seed}: replay didn't end");
        let topped = [m.game(0).is_topped_out(), m.game(1).is_topped_out()];
        let expected = match topped {
            [true, true] => GameEnd::Draw,
            [true, false] => GameEnd::Winner(1),
            [false, true] => GameEnd::Winner(0),
            [false, false] => unreachable!(),
        };
        assert_eq!(end, expected, "seed {seed}");
    }
}

// ---- Seeding ----------------------------------------------------------------------

fn any_action() -> impl Strategy<Value = Action> {
    prop::sample::select(vec![
        RotateClockwise,
        RotateCounterClockwise,
        Left,
        Right,
        SoftDrop,
        HardDrop,
        Nothing,
    ])
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// The session is the reference match seeded with `seed_bytes(seed)`,
    /// tick for tick.
    #[test]
    fn session_matches_the_seeded_reference(
        seed in any::<u64>(),
        actions in prop::collection::vec((any_action(), any_action()), 1..300),
    ) {
        let mut s = GameSession::new(&load_resources(), seed, LONG);
        let mut m = reference_match(seed);
        for (a, b) in actions {
            if s.is_over() {
                break;
            }
            s.submit(0, a);
            s.submit(1, b);
            let tick = s.tick();
            m.step([a, b]);
            prop_assert_eq!(tick.actions, [a, b]);
            prop_assert_eq!(tick.end.is_some(), m.is_over());
            prop_assert_eq!(s.render(), m.render());
        }
    }
}
