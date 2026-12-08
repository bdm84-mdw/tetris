use std::path::PathBuf;

use tetris_p6::bot::SinglePlayerBot;

pub type MySinglePlayerBot = tetris_p6::bot::SoloBot;

#[test]
fn create_bot_and_get_any_action_test() {
    let config_path: PathBuf = "resources".into();
    let mut bot = MySinglePlayerBot::new(&config_path);
    let m = bot.get_move();
    bot.update_with(m);
}

use tetris_p6::bot::MultiPlayerBot;

pub type MyMultiPlayerBot = tetris_p6::bot::GoodBot;

#[test]
fn create_mut_bot_and_get_any_action_test() {
    let config_path: PathBuf = "resources".into();
    let mut bot = MyMultiPlayerBot::new(&config_path);
    let m = bot.get_move();
    bot.update_with(&[m, tetris_p6::bot::TetrisAction::E]);
}
