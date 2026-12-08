use std::time::Instant;
use tetris_p6::input::Action;
use tetris_p6::session::GameSession;
use tetris_p6::testing::load_resources;

fn main() {
    let resources = load_resources();
    let mut ticks = 0u64;
    let start = Instant::now();
    for seed in 0..200 {
        let mut s = GameSession::new(&resources, seed, 2000);
        let mut k = 0u64;
        while !s.is_over() {
            if k % 8 == 7 {
                s.submit(0, Action::HardDrop);
            }
            if k.is_multiple_of(3) {
                s.submit(1, Action::Left);
            }
            s.tick();
            k += 1;
        }
        ticks += k;
    }
    println!(
        "{ticks} ticks, {:.2} us/tick",
        start.elapsed().as_secs_f64() * 1e6 / ticks as f64
    );
}
