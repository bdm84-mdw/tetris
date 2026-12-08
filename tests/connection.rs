//! How a line is handled depends on the connection's state.

use tetris_p6::connection::{ConnState, Route, route};
use tetris_p6::input::Action;

const MALFORMED: [&str; 8] = [
    "",
    "HELLO",
    "register alice",
    "REGISTER",
    "MATCHMAKE",
    "LEADERBOARD extra",
    "INPUT X",
    "INPUT",
];

#[test]
fn idle_routes_control_commands() {
    assert_eq!(
        route(ConnState::Idle, "REGISTER alice"),
        Route::Register("alice".into())
    );
    assert_eq!(route(ConnState::Idle, "LEADERBOARD"), Route::Leaderboard);
    assert_eq!(
        route(ConnState::Idle, "MATCHMAKE alice"),
        Route::Matchmake("alice".into())
    );
}

#[test]
fn outside_a_game_malformed_lines_get_err() {
    for state in [ConnState::Idle, ConnState::Queued] {
        for line in MALFORMED {
            assert_eq!(route(state, line), Route::ReplyErr, "{state:?} {line:?}");
        }
    }
}

#[test]
fn outside_a_game_input_gets_err() {
    for state in [ConnState::Idle, ConnState::Queued] {
        assert_eq!(route(state, "INPUT L"), Route::ReplyErr, "{state:?}");
    }
}

#[test]
fn queued_can_still_register_and_read_the_leaderboard() {
    assert_eq!(
        route(ConnState::Queued, "REGISTER bob"),
        Route::Register("bob".into())
    );
    assert_eq!(route(ConnState::Queued, "LEADERBOARD"), Route::Leaderboard);
}

#[test]
fn queued_cannot_matchmake_again() {
    assert_eq!(route(ConnState::Queued, "MATCHMAKE alice"), Route::ReplyErr);
}

#[test]
fn playing_routes_valid_input() {
    assert_eq!(
        route(ConnState::Playing, "INPUT H"),
        Route::Input(Action::HardDrop)
    );
    assert_eq!(
        route(ConnState::Playing, "INPUT E\r"),
        Route::Input(Action::Nothing)
    );
}

#[test]
fn playing_ignores_everything_else() {
    for line in MALFORMED
        .into_iter()
        .chain(["LEADERBOARD", "REGISTER zed", "MATCHMAKE alice"])
    {
        assert_eq!(route(ConnState::Playing, line), Route::Ignore, "{line:?}");
    }
}
