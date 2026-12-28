use super::Dice;
use crate::{Packet, Sorter};

fn packet(n: u64) -> Packet {
    Packet {
        clock: n * 240,
        places: vec![],
        samples: vec![n as f32; 480],
    }
}

fn heard(ready: &[Packet]) -> Vec<u64> {
    ready.iter().map(|packet| packet.clock / 240).collect()
}

#[test]
fn whichever_copy_comes_first_is_heard_once_and_in_order() {
    let mut dice = Dice(3);
    let (mut sorter, mut ready) = (Sorter::default(), Vec::new());
    sorter.in_order(packet(0), &mut ready);
    // Those alone come up to four late, one in three never; the stream's ten behind.
    let mut alone: Vec<(u64, u64)> = (1..500).filter(|n| n % 3 != 0).map(|n| (n * 5 + dice.roll() % 20, n)).collect();
    alone.sort_unstable();
    let mut alone = alone.into_iter().peekable();
    let mut most = 0;
    for n in 1..500 {
        while let Some((_, early)) = alone.next_if(|(at, _)| *at <= (n + 10) * 5) {
            sorter.alone(packet(early), &mut ready);
        }
        most = most.max(ready.len() as u64 - n);
        sorter.in_order(packet(n), &mut ready);
    }
    assert_eq!(heard(&ready), (0..500).collect::<Vec<_>>());
    assert!(most >= 2, "those alone were heard ahead of the stream's: {most}");
}

#[test]
fn what_home_never_sent_holds_nothing_up() {
    let (mut sorter, mut ready) = (Sorter::default(), Vec::new());
    // Before the stream's first there's nothing to tell what's missing.
    sorter.alone(packet(5), &mut ready);
    assert!(ready.is_empty());
    sorter.in_order(packet(4), &mut ready);
    assert_eq!(heard(&ready), [4, 5]);
    // Home lost 6: the stream goes from 5 to 7.
    sorter.alone(packet(7), &mut ready);
    sorter.alone(packet(9), &mut ready);
    assert_eq!(heard(&ready), [4, 5]);
    for n in [5, 7, 8] {
        sorter.in_order(packet(n), &mut ready);
    }
    assert_eq!(heard(&ready), [4, 5, 7, 8, 9]);
    // Its clock begins again only on another line, with another sorter.
    sorter.in_order(packet(1), &mut ready);
    assert_eq!(ready.len(), 5);
}

#[test]
fn a_flood_before_its_turn_is_not_all_kept() {
    let (mut sorter, mut ready) = (Sorter::default(), Vec::new());
    sorter.in_order(packet(0), &mut ready);
    (2..5_000).for_each(|n| sorter.alone(packet(n), &mut ready));
    sorter.in_order(packet(1), &mut ready);
    assert!(ready.len() < 1_000, "{}", ready.len());
}
