//! Checks stop once a cell reaches row 20.

use proptest::prelude::*;

use tetris_p6::game::{Game, StepResult};
use tetris_p6::input::Action;
use tetris_p6::randomizer::seven_bag;
use tetris_p6::testing::load_resources;

fn action_strategy() -> impl Strategy<Value = char> {
    prop::sample::select(vec![
        'E', 'E', 'E', 'E', 'L', 'L', 'R', 'R', 'D', 'D', 'C', 'W', 'H',
    ])
}

fn new_game() -> Game {
    let res = load_resources();
    let seed = res.config.random_seed;
    Game::new(res, Box::new(seven_bag(seed)))
}

fn reached_spawn_rows(game: &Game) -> bool {
    (20..32).any(|row| (0..10).any(|col| game.board().is_filled(col, row)))
}

fn piece_fits(game: &Game) -> bool {
    match game.current_cells() {
        Some(cells) => cells
            .iter()
            .all(|&(c, r)| (0..10).contains(&c) && r >= 0 && !game.board().is_filled(c, r)),
        None => true,
    }
}

fn check_output_shape(game: &Game) -> Result<(), TestCaseError> {
    let out = game.render();
    prop_assert_eq!(out.len(), 22 * 11);
    for line in out.lines() {
        prop_assert_eq!(line.len(), 10);
        prop_assert!(line.chars().all(|c| c == 'o' || c == '.'));
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn random_play_keeps_invariants(inputs in prop::collection::vec(action_strategy(), 0..1500)) {
        let mut game = new_game();
        let mut locks = 0usize;
        let mut cleared = 0usize;
        prop_assert!(piece_fits(&game));

        for c in inputs {
            let action = Action::from_char(c).unwrap();
            let was_topped_out = game.is_topped_out();
            let result = game.step(action);
            check_output_shape(&game)?;

            if was_topped_out {
                prop_assert_eq!(result, StepResult::default(), "a step after top-out did something");
                continue;
            }
            if reached_spawn_rows(&game) {
                break;
            }

            if result.locked {
                locks += 1;
            }
            cleared += result.lines_cleared;
            prop_assert!(result.lines_cleared <= 4);
            prop_assert!(result.lines_cleared == 0 || result.locked, "lines cleared without a lock");

            prop_assert_eq!(game.board().filled_count() + 10 * cleared, 4 * locks);

            for row in 0..20 {
                prop_assert!(
                    !(0..10).all(|col| game.board().is_filled(col, row)),
                    "row {} is full after a step", row
                );
            }

            prop_assert!(piece_fits(&game), "falling piece overlaps or is off the board");
        }
    }

}
