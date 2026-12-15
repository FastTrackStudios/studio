use std::{cell::RefCell, rc::Rc, time::Duration};

use time::{Clock, Seconds};

use crate::{Conditions, Delay, Executor, Link, Loss, ManualClock, Seed, Sent, run_seeds, seeds};

const MS: Duration = Duration::from_millis(1);

time_conformance::suite!(ManualClock::new);

#[test]
fn the_manual_clock_moves_only_when_told_and_never_back() {
    let clock = ManualClock::new();
    let shared = clock.clone();
    assert_eq!(shared.elapsed(), Seconds(0.0));
    clock.advance(Duration::from_millis(1_500));
    assert_eq!(shared.elapsed(), Seconds(1.5), "a clone reads the same time");
    clock.advance_to(Duration::from_secs(1));
    assert_eq!(clock.now(), Duration::from_millis(1_500), "advance_to never goes back");
}

#[test]
fn one_seed_gives_one_sequence_and_another_seed_another() {
    let draw = |seed: Seed| {
        let mut rng = seed.rng();
        (0..8).map(|_| rng.next_u64()).collect::<Vec<_>>()
    };
    assert_eq!(draw(Seed(7)), draw(Seed(7)));
    let (mut a, mut b) = (Seed(1).rng(), Seed(2).rng());
    assert_ne!((a.next_u64(), a.next_u64()), (b.next_u64(), b.next_u64()));
    assert_ne!(Seed(1).fork(1), Seed(1).fork(2), "forked streams differ");
}

#[test]
fn below_stays_below_and_reaches_every_value() {
    let mut rng = Seed(3).rng();
    let mut seen = [false; 5];
    for _ in 0..1_000 {
        seen[rng.index(5)] = true;
    }
    assert_eq!(seen, [true; 5]);
}

#[test]
fn the_environment_chooses_the_seeds() {
    assert_eq!(seeds(4, None, None), 0..4, "the test's own count");
    assert_eq!(seeds(4, Some("17"), None), 17..18, "SEED alone re-runs that case");
    assert_eq!(seeds(4, None, Some("100")), 0..100, "ITERATIONS explores more");
    assert_eq!(seeds(4, Some("17"), Some("3")), 17..20, "or more from a seed");
}

#[test]
#[should_panic(expected = "is not a whole number")]
fn a_seed_that_isnt_a_number_is_refused() {
    let _ = seeds(4, Some("seventeen"), None);
}

#[test]
#[should_panic(expected = "failed at SEED=2")]
fn a_failure_names_its_seed() {
    run_seeds(0..5, |seed| assert_ne!(seed, Seed(2), "two is the bad one"));
}

crate::test! {
    iterations = 4;
    fn the_macro_runs_once_per_seed(seed) {
        assert!(seed.0 < 4 || std::env::var("SEED").is_ok() || std::env::var("ITERATIONS").is_ok());
    }
}

/// The order three ready tasks ran in, under `seed`.
fn order(seed: Seed) -> Vec<u32> {
    let executor = Executor::new(seed);
    let ran = Rc::new(RefCell::new(Vec::new()));
    for n in 0..3 {
        let ran = ran.clone();
        drop(executor.spawn(async move { ran.borrow_mut().push(n) }));
    }
    executor.run_until_parked();
    ran.take()
}

#[test]
fn the_seed_chooses_the_order_ready_tasks_run_in() {
    assert_eq!(order(Seed(5)), order(Seed(5)), "the same seed, the same order");
    let orders: std::collections::HashSet<Vec<u32>> = (0..64).map(|n| order(Seed(n))).collect();
    assert!(orders.len() > 1, "different seeds try different orders: {orders:?}");
}

#[test]
fn sleepers_wake_when_the_clock_reaches_them_and_not_before() {
    let executor = Executor::new(Seed(0));
    let woke = Rc::new(RefCell::new(Vec::new()));
    for ms in [30_u32, 10, 20] {
        let (exec, woke) = (executor.clone(), woke.clone());
        drop(executor.spawn(async move {
            exec.sleep(ms * MS).await;
            woke.borrow_mut().push((ms, exec.clock().now()));
        }));
    }
    executor.advance_clock(15 * MS);
    assert_eq!(*woke.borrow(), [(10, 10 * MS)], "only the first, at its own time");
    executor.advance_clock(100 * MS);
    assert_eq!(*woke.borrow(), [(10, 10 * MS), (20, 20 * MS), (30, 30 * MS)]);
    assert_eq!(executor.clock().now(), 115 * MS);
    assert_eq!(executor.pending_tasks(), 0);
}

#[test]
fn block_on_jumps_the_clock_to_the_next_sleeper() {
    let executor = Executor::new(Seed(0));
    let exec = executor.clone();
    let (a, b) = (executor.clone(), executor.clone());
    let answer = executor.block_on(async move {
        let slow = exec.spawn(async move {
            a.sleep(Duration::from_secs(60)).await;
            2
        });
        let fast = exec.spawn(async move {
            b.sleep(Duration::from_secs(1)).await;
            40
        });
        slow.await + fast.await
    });
    assert_eq!(answer, 42);
    assert_eq!(executor.clock().now(), Duration::from_secs(60), "a minute of waiting, no real time");
}

#[test]
#[should_panic(expected = "deadlock")]
fn waiting_on_nothing_is_a_deadlock_not_a_hang() {
    let executor = Executor::new(Seed(0));
    executor.block_on(std::future::pending::<()>());
}

#[test]
fn a_link_delivers_after_its_delay_in_arrival_order() {
    let clock = ManualClock::new();
    let delay = Delay::between(MS, 10 * MS).expect("min <= max");
    let mut link = Link::new(clock.clone(), Seed(9), Conditions { delay, loss: Loss::NONE });
    let sent: Vec<Sent> = (0..20).map(|n| link.send(n)).collect();
    assert!(sent.iter().all(|s| matches!(s, Sent::Arrives(at) if (MS..=10 * MS).contains(at))));
    assert_eq!(link.receive(), None, "nothing has arrived at time zero");
    clock.advance(10 * MS);
    let mut arrivals: Vec<(Duration, u32)> = sent
        .iter()
        .zip(0..)
        .map(|(s, n)| (if let Sent::Arrives(at) = s { *at } else { unreachable!() }, n))
        .collect();
    arrivals.sort();
    let order: Vec<u32> = arrivals.into_iter().map(|(_, n)| n).collect();
    assert_eq!(link.receive_all(), order, "in the order they arrived");
}

#[test]
fn a_link_loses_its_share_and_the_seed_says_which() {
    let lost = |seed: Seed| -> Vec<bool> {
        let conditions = Conditions {
            delay: Delay::fixed(Duration::ZERO),
            loss: Loss::percent(20).expect("in range"),
        };
        let mut link = Link::new(ManualClock::new(), seed, conditions);
        (0..1_000).map(|n| link.send(n) == Sent::Lost).collect()
    };
    assert_eq!(lost(Seed(4)), lost(Seed(4)), "the same seed loses the same messages");
    let count = lost(Seed(4)).iter().filter(|l| **l).count();
    assert!((150..250).contains(&count), "about a fifth lost: {count}");
    assert_eq!(Loss::percent(101), None);
    assert_eq!(Delay::between(MS, Duration::ZERO), None);
}

#[test]
fn a_perfect_link_delivers_at_once() {
    let mut link = Link::new(ManualClock::new(), Seed(0), Conditions::PERFECT);
    assert_eq!(link.send("hello"), Sent::Arrives(Duration::ZERO));
    assert_eq!(link.receive(), Some("hello"));
    assert_eq!(link.in_flight(), 0);
}

#[test]
fn a_journey_counts_steps_and_time_on_the_clock_and_holds_them_to_its_budget() {
    use crate::{Budget, Journey};
    let clock = ManualClock::new();
    let budget = Budget {
        steps: 2,
        time: Duration::from_secs(10),
    };
    let mut journey = Journey::new("rig", budget, clock.clone());
    clock.advance(Duration::from_secs(3));
    journey.step("press Plug in and play");
    clock.advance(Duration::from_secs(4));
    journey.step("press Crunch");
    journey.done("heard Crunch");
    let report = journey.finish();
    assert_eq!((report.steps, report.time), (2, Duration::from_secs(7)));
    assert!(
        report
            .line()
            .starts_with("journey rig: 2 steps, 7.0 s (budget 2 steps, 10 s); done: heard Crunch")
    );
}

#[test]
fn a_journey_with_a_step_to_build_or_over_budget_does_not_pass() {
    use crate::{Budget, Journey};
    let clock = ManualClock::new();
    let mut journey = Journey::new(
        "lights",
        Budget {
            steps: 1,
            time: Duration::from_secs(5),
        },
        clock.clone(),
    );
    journey.todo("Bring your song", "gap 3");
    journey.done("the stage follows");
    let report = journey.report();
    assert!(!report.passed(), "a todo step fails it");
    assert_eq!(report.steps, 0, "a todo step isn't counted as taken");
    assert!(report.line().ends_with("; todo: Bring your song (gap 3)"));

    let mut slow = Journey::new(
        "slow",
        Budget {
            steps: 1,
            time: Duration::from_secs(5),
        },
        clock.clone(),
    );
    clock.advance(Duration::from_secs(6));
    slow.step("one press");
    slow.done("done");
    assert!(!slow.report().passed(), "six seconds is past a five-second budget");

    let unfinished = Journey::new(
        "never",
        Budget {
            steps: 1,
            time: Duration::from_secs(5),
        },
        clock,
    );
    assert!(!unfinished.report().passed(), "not reaching done fails it");
}
