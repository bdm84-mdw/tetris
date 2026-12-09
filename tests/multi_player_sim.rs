//! Fixture: a well in column 9 plus a vertical I placed over it clears 4 rows
//! (sends 3) on a hard drop.

mod common;

use rand::{Rng, SeedableRng};
use rand_xoshiro::Xoshiro128PlusPlus;

use tetris_p6::testing::load_resources;

/// Worked out independently of the code under test.
fn holes(n: usize) -> Vec<usize> {
    let mut rng = Xoshiro128PlusPlus::from_seed(load_resources().config.random_seed);
    (0..n).map(|_| rng.next_u32() as usize % 10).collect()
}

#[test]
fn the_config_seed_gives_holes_7_then_9() {
    assert_eq!(holes(2), vec![7, 9]);
}
