//! Bots keep their own copy of the game. These tests check that the copy
//! stays identical to the real game, including when the caller plays
//! something other than the bot's move, and that a multiplayer bot treats
//! `p_actions[0]` as its own action from either seat.

use std::path::Path;

use tetris_p6::bot::{
    BadBot, GoodBot, MultiPlayerBot, SinglePlayerBot, SoloBot, TetrisAction,
};
use tetris_p6::game::Game;
use tetris_p6::input::Action;
use tetris_p6::multiplayer::Match;
use tetris_p6::randomizer::seven_bag;
use tetris_p6::search::SearchConfig;
use tetris_p6::testing::load_resources;

const QUICK: SearchConfig = SearchConfig { depth: 1, threads: 1 };

fn real_game() -> Game {
    let resources = load_resources();
    let seed = resources.config.random_seed;
    Game::new(resources, Box::new(seven_bag(seed)))
}

#[test]
fn new_loads_the_resources_dir_it_is_given() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
    let bot = <SoloBot as SinglePlayerBot>::new(&dir);
    assert_eq!(bot.simulation().render(), real_game().render());
    let bot = <GoodBot as MultiPlayerBot>::new(&dir);
    assert_eq!(bot.simulation().render(), Match::new(load_resources()).render());
}

#[test]
fn solo_bot_tracks_the_real_game() {
    let mut bot = SoloBot::with_resources(load_resources(), QUICK);
    let mut game = real_game();
    let mut lines = 0;
    for frame in 0..3000 {
        let choice = bot.get_move();
        lines += game.step(choice.into()).lines_cleared;
        bot.update_with(choice);
        assert_eq!(bot.simulation().render(), game.render(), "frame {frame}");
    }
    assert!(!game.is_topped_out());
    assert!(lines > 0, "no lines cleared in 3000 frames");
}

/// The caller may play something else; the bot must follow the real game
/// and replan from there.
#[test]
fn solo_bot_replans_when_another_action_is_played() {
    let mut bot = SoloBot::with_resources(load_resources(), QUICK);
    let mut game = real_game();
    let mut lines = 0;
    for frame in 0..3000 {
        let played = if frame % 9 == 0 {
            TetrisAction::E
        } else {
            bot.get_move()
        };
        lines += game.step(played.into()).lines_cleared;
        bot.update_with(played);
        assert_eq!(bot.simulation().render(), game.render(), "frame {frame}");
    }
    assert!(!game.is_topped_out());
    assert!(lines > 0, "no lines cleared in 3000 frames");
}

/// Plays `good-bot` against `bad-bot` without pacing, giving each bot its
/// own action first, and checks after every tick that `good-bot`'s copy has
/// its own board as player 0.
fn check_good_bot_tracks_from_seat(good_seat: usize) {
    let mut good = GoodBot::with_resources(load_resources(), QUICK);
    let mut bad = BadBot;
    let mut real = Match::new(load_resources());
    for tick in 0..400 {
        if real.is_over() {
            break;
        }
        let (g, b) = (good.get_move(), bad.get_move());
        let actions = if good_seat == 0 { [g, b] } else { [b, g] };
        real.step(actions.map(Action::from));
        good.update_with(&[g, b]);
        bad.update_with(&[b, g]);
        let own = good.simulation();
        assert_eq!(
            own.game(0).render(),
            real.game(good_seat).render(),
            "player {}, tick {tick}: own board",
            good_seat + 1
        );
        assert_eq!(
            own.game(1).render(),
            real.game(1 - good_seat).render(),
            "player {}, tick {tick}: opponent's board",
            good_seat + 1
        );
    }
}

#[test]
fn good_bot_tracks_its_own_board_as_player_1() {
    check_good_bot_tracks_from_seat(0);
}

#[test]
fn good_bot_tracks_its_own_board_as_player_2() {
    check_good_bot_tracks_from_seat(1);
}

#[test]
#[should_panic(expected = "needs 2 actions")]
fn multiplayer_update_needs_both_actions() {
    let mut bot = GoodBot::with_resources(load_resources(), QUICK);
    bot.update_with(&[TetrisAction::E]);
}
