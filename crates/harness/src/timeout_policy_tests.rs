use super::{Budget, Deadline, Event, Policy};
use proptest::strategy::Strategy;
use proptest::test_runner::{Config, RngAlgorithm, TestCaseError, TestRng, TestRunner};
use proptest::{prop_assert, prop_assert_eq};
use std::io;
use std::time::Duration;

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn policy(command: u64, inactivity: u64, wall: u64, grace: u64) -> io::Result<Policy> {
    Policy::parse(&format!(
        "command_ms={command}\ninactivity_ms={inactivity}\nwall_ms={wall}\ngrace_ms={grace}\n"
    ))
}

#[test]
fn silent_engine_latches_inactivity_at_boundary_before_late_activity() -> io::Result<()> {
    let mut budget = Budget::new(policy(70, 20, 100, 5)?);
    assert!(budget.poll(ms(19))?.is_none());
    assert!(
        matches!(
            budget.event(Event::Activity, ms(20))?,
            Some(Deadline::Inactivity)
        ),
        "M0_TIMER_INACTIVITY_NOT_LATCHED_AT_THRESHOLD"
    );
    assert!(matches!(budget.poll(ms(100))?, Some(Deadline::Inactivity)));
    Ok(())
}

#[test]
fn steady_activity_does_not_replenish_wall_budget() -> io::Result<()> {
    let mut budget = Budget::new(policy(30, 20, 70, 5)?);
    for tick in [10, 20, 30, 40, 50, 60] {
        assert!(budget.event(Event::Activity, ms(tick))?.is_none());
    }
    assert!(budget.poll(ms(69))?.is_none());
    assert!(
        matches!(budget.event(Event::Activity, ms(70))?, Some(Deadline::Wall)),
        "M0_TIMER_WALL_WAS_RESET_BY_HEARTBEAT"
    );
    Ok(())
}

#[test]
fn command_expires_despite_activity_and_late_finish() -> io::Result<()> {
    let mut budget = Budget::new(policy(30, 20, 90, 5)?);
    assert!(budget.event(Event::Started, ms(0))?.is_none());
    assert!(budget.event(Event::Activity, ms(10))?.is_none());
    assert!(budget.event(Event::Activity, ms(20))?.is_none());
    assert!(budget.poll(ms(29))?.is_none());
    assert!(
        matches!(
            budget.event(Event::Finished, ms(30))?,
            Some(Deadline::Command)
        ),
        "M0_TIMER_COMMAND_WAS_RESET_OR_LATE_FINISH_ACCEPTED"
    );
    assert!(matches!(budget.poll(ms(90))?, Some(Deadline::Command)));
    Ok(())
}

#[test]
fn finished_command_does_not_expire_or_consume_next_command_budget() -> io::Result<()> {
    let mut budget = Budget::new(policy(30, 60, 120, 5)?);
    assert!(budget.event(Event::Started, ms(0))?.is_none());
    assert!(budget.event(Event::Finished, ms(29))?.is_none());
    assert!(budget.poll(ms(30))?.is_none());
    assert!(budget.event(Event::Started, ms(40))?.is_none());
    assert!(budget.poll(ms(69))?.is_none());
    assert!(matches!(budget.poll(ms(70))?, Some(Deadline::Command)));
    Ok(())
}

#[test]
fn simultaneous_candidates_have_deterministic_precedence() -> io::Result<()> {
    let mut all_tied = Budget::new(policy(30, 30, 30, 5)?);
    assert!(all_tied.event(Event::Started, ms(0))?.is_none());
    assert!(matches!(all_tied.poll(ms(30))?, Some(Deadline::Wall)));
    let mut command_and_idle = Budget::new(policy(30, 30, 60, 5)?);
    assert!(command_and_idle.event(Event::Started, ms(0))?.is_none());
    assert!(matches!(
        command_and_idle.poll(ms(30))?,
        Some(Deadline::Command)
    ));
    Ok(())
}

#[test]
fn delayed_poll_reports_earliest_expiration_not_priority_alone() -> io::Result<()> {
    let mut budget = Budget::new(policy(30, 20, 70, 5)?);
    assert!(budget.event(Event::Started, ms(0))?.is_none());
    assert!(matches!(budget.poll(ms(80))?, Some(Deadline::Inactivity)));
    assert!(matches!(budget.poll(ms(90))?, Some(Deadline::Inactivity)));
    Ok(())
}

#[test]
fn invalid_command_order_fails_closed() -> io::Result<()> {
    let mut missing = Budget::new(policy(30, 50, 100, 5)?);
    assert!(missing.event(Event::Finished, ms(5)).is_err());
    let mut overlap = Budget::new(policy(30, 50, 100, 5)?);
    assert!(overlap.event(Event::Started, ms(5))?.is_none());
    assert!(overlap.event(Event::Started, ms(6)).is_err());
    Ok(())
}

#[test]
fn malformed_policy_is_never_a_default() {
    for raw in [
        "",
        "command_ms=30\ninactivity_ms=50\nwall_ms=100\n",
        "command_ms=30\ninactivity_ms=50\nwall_ms=100\ngrace_ms=5\ngrace_ms=6\n",
        "command_ms=NaN\ninactivity_ms=50\nwall_ms=100\ngrace_ms=5\n",
        "command_ms=30\ninactivity_ms=50\nwall_ms=100\ngrace_ms=5\nunreviewed_ms=60\n",
        "command_ms=30\ninactivity_ms=50\nwall_ms=100\ngrace_ms=18446744073709551616\n",
    ] {
        assert!(
            Policy::parse(raw).is_err(),
            "accepted malformed policy {raw:?}"
        );
    }
}

#[test]
fn a_run_is_idle_only_between_commands() -> io::Result<()> {
    let mut budget = Budget::new(policy(30, 50, 100, 5)?);
    assert!(budget.idle());
    assert!(budget.event(Event::Started, ms(5))?.is_none());
    assert!(budget.event(Event::Activity, ms(6))?.is_none());
    assert!(!budget.idle(), "rule: a started command is unfinished");
    assert!(budget.event(Event::Finished, ms(7))?.is_none());
    assert!(budget.idle());
    Ok(())
}

const NAMES: [&str; 4] = ["command_ms", "inactivity_ms", "wall_ms", "grace_ms"];
const DEFAULT_WALL_MS: u64 = 3_600_000;

fn check<T: std::fmt::Debug>(
    strategy: &impl Strategy<Value = T>,
    rule: impl Fn(T) -> Result<(), TestCaseError>,
) {
    let config = Config {
        failure_persistence: None,
        ..Config::default()
    };
    let random = TestRng::from_seed(RngAlgorithm::ChaCha, &[23; 32]);
    let outcome = TestRunner::new_with_rng(config, random).run(strategy, rule);
    assert!(outcome.is_ok(), "{outcome:?}");
}

fn durations() -> impl Strategy<Value = [u64; 4]> {
    NAMES.map(|_| 1..=DEFAULT_WALL_MS)
}

fn lines(values: [u64; 4]) -> Vec<String> {
    NAMES
        .iter()
        .zip(values)
        .map(|(name, value)| format!("{name}={value}\n"))
        .collect()
}

#[test]
fn property_a_policy_holds_exactly_the_four_named_durations() {
    check(&durations(), |values| {
        let parsed = Policy::parse(&lines(values).concat())
            .map_err(|error| TestCaseError::fail(error.to_string()))?;
        let held = [parsed.command, parsed.inactivity, parsed.wall, parsed.grace];
        prop_assert_eq!(held, values.map(ms));
        Ok(())
    });
}

#[test]
fn property_a_policy_with_a_missing_double_unknown_or_unreadable_line_is_refused() {
    let input = (durations(), 0_usize..4, "[a-z]{1,8}");
    check(&input, |(values, index, word)| {
        let valid = lines(values);
        let name = NAMES[index];
        let mut missing = valid.clone();
        let line = missing.remove(index);
        let mut double = valid.clone();
        double.push(line);
        let mut unknown = valid.clone();
        unknown.push(format!("x{word}_ms=1\n"));
        let mut unreadable = valid;
        unreadable[index] = format!("{name}={word}\n");
        for malformed in [missing, double, unknown, unreadable] {
            let text = malformed.concat();
            prop_assert!(Policy::parse(&text).is_err(), "accepted {:?}", text);
        }
        Ok(())
    });
}

#[test]
fn an_earlier_reading_never_clears_an_expired_limit() -> io::Result<()> {
    let mut budget = Budget::new(policy(30, 20, 70, 5)?);
    assert_eq!(budget.poll(ms(70))?, Some(Deadline::Inactivity));
    for earlier in [0, 19, 69] {
        assert!(
            !matches!(budget.poll(ms(earlier)), Ok(None)),
            "rule: the first cause is latched"
        );
    }
    Ok(())
}
