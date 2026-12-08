use proptest::prelude::*;

use tetris_p6::multiplayer::{Exchange, GarbageBlock, GarbageQueue, exchange};

const QT: u32 = 10;

fn queue(blocks: &[(usize, u32)]) -> GarbageQueue {
    let mut q = GarbageQueue::new();
    for &(rows, timer) in blocks {
        q.push(rows, timer);
    }
    q
}

fn blocks(q: &GarbageQueue) -> Vec<(usize, u32)> {
    q.blocks().iter().map(|b| (b.rows, b.timer)).collect()
}

#[test]
fn clearing_n_lines_sends_n_minus_one_as_one_block() {
    for (lines, sent) in [(2, 1), (3, 2), (4, 3)] {
        let mut qs = [GarbageQueue::new(), GarbageQueue::new()];
        let ex = exchange(&mut qs, [lines, 0], QT);
        assert_eq!(ex.sent, [sent, 0], "{lines} lines");
        assert_eq!(blocks(&qs[1]), vec![(sent, QT)], "{lines} lines");
        assert!(qs[0].blocks().is_empty());
    }
}

#[test]
fn sending_cancels_your_own_pending_garbage_first() {
    let mut qs = [queue(&[(3, 6)]), GarbageQueue::new()];
    let ex = exchange(&mut qs, [2, 0], QT);
    assert_eq!(ex, Exchange { sent: [0, 0], cancelled: [1, 0] });
    assert_eq!(blocks(&qs[0]), vec![(2, 6)]);
    assert!(qs[1].blocks().is_empty());
}

#[test]
fn garbage_received_this_tick_cannot_be_cancelled_this_tick() {
    let mut qs = [GarbageQueue::new(), GarbageQueue::new()];
    let ex = exchange(&mut qs, [3, 4], QT);
    assert_eq!(ex, Exchange { sent: [2, 3], cancelled: [0, 0] });
    assert_eq!(blocks(&qs[0]), vec![(3, QT)]);
    assert_eq!(blocks(&qs[1]), vec![(2, QT)]);
}

fn any_queue() -> impl Strategy<Value = GarbageQueue> {
    prop::collection::vec((1usize..4, 0u32..=QT), 0..4).prop_map(|bs| queue(&bs))
}

proptest! {
    #[test]
    fn exchange_conserves_rows(q0 in any_queue(), q1 in any_queue(), l0 in 0usize..5, l1 in 0usize..5) {
        let before = [q0.total_rows(), q1.total_rows()];
        let mut qs = [q0, q1];
        let ex = exchange(&mut qs, [l0, l1], QT);
        for (p, lines) in [l0, l1].into_iter().enumerate() {
            prop_assert_eq!(ex.sent[p] + ex.cancelled[p], lines.saturating_sub(1));
            prop_assert!(ex.cancelled[p] <= before[p]);
        }
        prop_assert_eq!(qs[0].total_rows(), before[0] - ex.cancelled[0] + ex.sent[1]);
        prop_assert_eq!(qs[1].total_rows(), before[1] - ex.cancelled[1] + ex.sent[0]);
        for q in &qs {
            prop_assert!(q.blocks().iter().all(|b: &GarbageBlock| b.rows > 0 && b.timer <= QT));
        }
    }
}
