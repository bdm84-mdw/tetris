
use tetris_p6::piece::PieceKind;
use tetris_p6::randomizer::BagRandomizer;

use PieceKind::*;

const SEED: [u8; 16] = [6, 7, 6, 7, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4];

fn draw_bag(bag: &mut BagRandomizer<PieceKind>, n: usize) -> Vec<PieceKind> {
    (0..n)
        .map(|_| {
            let piece = *bag.cur();
            bag.next();
            piece
        })
        .collect()
}
#[test]
fn fill_order_reproduces_the_official_tests() {
    let mut bag = BagRandomizer::from_parts(PieceKind::ALL.into_iter(), SEED);
    assert_eq!(
        draw_bag(&mut bag, 12),
        vec![L, T, O, I, J, Z, S, J, T, S, O, I]
    );
}

