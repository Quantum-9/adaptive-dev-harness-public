use std::iter::repeat_n;

use proptest::collection;
use proptest::prop_oneof;
use proptest::strategy::{Just, Strategy};
use proptest::test_runner::{Config, RngAlgorithm, TestCaseError, TestRng, TestRunner};

use crate::supervisor::Decision::{Expired, Pending, Timely};
use crate::supervisor::{Decision, Event, Probe};
use crate::timeout_policy::Deadline::{self, Command, Inactivity, Wall};

#[cfg(target_os = "linux")]
#[path = "supervisor_admission_tests.rs"]
mod admission;
#[path = "supervisor_burst_tests.rs"]
mod burst;
#[path = "supervisor_cause_tests.rs"]
mod cause;
#[path = "supervisor_family_tests.rs"]
mod family;
#[path = "supervisor_reading_tests.rs"]
mod reading;
#[path = "supervisor_shutdown_tests.rs"]
mod shutdown;
#[path = "supervisor_transcript_tests.rs"]
mod transcript;
#[path = "supervisor_writer_tests.rs"]
mod writer;

const PROPERTY_CASES: u32 = 1024;
const PROPERTY_SEED: [u8; 32] = [17; 32];
const SIMULATION_SEEDS: u64 = 256;
const TEN_SECONDS: u64 = 10_000_000_000;

#[derive(Clone, Copy, Debug)]
struct Step {
    at: u64,
    event: Event,
}

#[derive(Debug)]
struct Schedule {
    wall: u64,
    steps: Vec<Step>,
}

impl Schedule {
    fn new(wall: u64, steps: &[(Event, u64)]) -> Self {
        let steps = steps.iter().map(|&(event, at)| Step { at, event });
        Self {
            wall,
            steps: steps.collect(),
        }
    }

    fn observed(&self) -> Vec<Decision> {
        let mut probe = Probe::new(self.wall);
        self.steps
            .iter()
            .map(|step| probe.step(step.event, step.at))
            .collect()
    }

    fn expected(&self) -> Vec<Decision> {
        (1..=self.steps.len())
            .map(|length| self.expected_after(length))
            .collect()
    }

    fn expected_after(&self, length: usize) -> Decision {
        (0..length)
            .find_map(|index| self.cause_at(index))
            .unwrap_or(Pending)
    }

    fn cause_at(&self, index: usize) -> Option<Decision> {
        let step = self.steps.get(index)?;
        self.due_limit(index, step.at)
            .map(Expired)
            .or_else(|| event_cause(*step))
    }

    fn due_limit(&self, index: usize, at: u64) -> Option<Deadline> {
        [Wall, Command, Inactivity]
            .into_iter()
            .filter_map(|kind| self.limit_before(index, kind).map(|ns| (ns, kind)))
            .filter(|(ns, _)| *ns <= at)
            .min_by_key(|(ns, _)| *ns)
            .map(|(_, kind)| kind)
    }

    fn limit_before(&self, index: usize, kind: Deadline) -> Option<u64> {
        if kind == Wall {
            return Some(self.wall);
        }
        self.steps
            .iter()
            .take(index)
            .rev()
            .find_map(|step| match step.event {
                Event::Limit(installed, ns) => (installed == kind).then_some(ns),
                Event::EngineExit(_)
                | Event::JudgeRejected
                | Event::Poll
                | Event::WriteReturned
                | Event::Confirm => None,
            })
    }

    fn divergence(&self) -> Option<String> {
        let expected = self.expected();
        let observed = self.observed();
        let first = expected.iter().zip(&observed).position(|(e, o)| e != o)?;
        let steps: Vec<String> = self
            .steps
            .iter()
            .zip(expected.iter().zip(&observed))
            .enumerate()
            .map(|(index, (step, (rule, probe)))| {
                format!("{index}: {step:?} expected {rule:?} observed {probe:?}")
            })
            .collect();
        Some(format!(
            "wall {} first divergence at step {first}\n{}",
            self.wall,
            steps.join("\n")
        ))
    }
}

fn event_cause(step: Step) -> Option<Decision> {
    match step.event {
        Event::Limit(kind, ns) => (kind != Wall && ns <= step.at).then_some(Expired(kind)),
        Event::EngineExit(0) | Event::Poll | Event::WriteReturned => None,
        Event::EngineExit(code) => Some(Decision::EngineExit(code)),
        Event::JudgeRejected => Some(Decision::JudgeRejected),
        Event::Confirm => Some(Timely(step.at)),
    }
}

fn assert_decisions(wall: u64, table: &[(Event, u64, Decision)]) {
    let steps: Vec<(Event, u64)> = table.iter().map(|&(event, at, _)| (event, at)).collect();
    let decisions: Vec<Decision> = table.iter().map(|&(_, _, decision)| decision).collect();
    let schedule = Schedule::new(wall, &steps);
    assert_eq!(schedule.expected(), decisions, "test rule for {schedule:?}");
    assert_eq!(schedule.observed(), decisions, "probe for {schedule:?}");
}

fn blocked_write(failure: Event, before: u64, lead: u64, late: u64, delay: u64) -> Vec<Schedule> {
    let wall = before + lead;
    let expiry = wall + late;
    let returned = expiry + delay;
    let failure_first = [
        (Event::Poll, 0),
        (failure, before),
        (Event::Poll, expiry),
        (Event::WriteReturned, returned),
        (Event::Confirm, returned),
    ];
    let expiry_first = [
        (Event::Poll, 0),
        (Event::Poll, expiry),
        (failure, expiry),
        (Event::WriteReturned, returned),
        (Event::Confirm, returned),
    ];
    vec![
        Schedule::new(wall, &failure_first),
        Schedule::new(wall, &expiry_first),
    ]
}

fn events() -> impl Strategy<Value = Event> {
    let kinds = prop_oneof![Just(Wall), Just(Command), Just(Inactivity)];
    prop_oneof![
        6 => (kinds, 0_u64..=16).prop_map(|(kind, ns)| Event::Limit(kind, ns)),
        4 => Just(Event::Poll),
        1 => (1..=u32::MAX).prop_map(Event::EngineExit),
        1 => Just(Event::JudgeRejected),
        1 => Just(Event::WriteReturned),
        1 => Just(Event::Confirm),
    ]
}

fn anchored(event: Event, origin: u64, wall: u64) -> Event {
    if let Event::Limit(kind, ns) = event {
        let base = if kind == Wall { wall } else { origin };
        Event::Limit(kind, base + ns)
    } else {
        event
    }
}

fn schedules() -> impl Strategy<Value = Schedule> {
    let origins = prop_oneof![Just(0_u64), Just(TEN_SECONDS)];
    let moves = collection::vec((events(), 0_u64..=3), 1..=16);
    (origins, 1_u64..=12, moves).prop_map(|(origin, budget, moves)| {
        let wall = origin + budget;
        let mut at = origin;
        let mut steps = Vec::new();
        for (event, elapsed) in moves {
            at += elapsed;
            steps.push((anchored(event, origin, wall), at));
        }
        Schedule::new(wall, &steps)
    })
}

fn delayed_writes(failures: impl Strategy<Value = Event>) -> impl Strategy<Value = Vec<Schedule>> {
    let before = prop_oneof![0_u64..=3, 0..=TEN_SECONDS];
    let lead = prop_oneof![1_u64..=3, 1..=TEN_SECONDS];
    let late = prop_oneof![0_u64..=3, 0..=TEN_SECONDS];
    let delay = prop_oneof![0_u64..=3, 0..=TEN_SECONDS];
    (failures, before, lead, late, delay).prop_map(|(failure, before, lead, late, delay)| {
        blocked_write(failure, before, lead, late, delay)
    })
}

fn assert_property(strategy: &impl Strategy<Value = Vec<Schedule>>) {
    let config = Config {
        cases: PROPERTY_CASES,
        failure_persistence: None,
        ..Config::default()
    };
    let random = TestRng::from_seed(RngAlgorithm::ChaCha, &PROPERTY_SEED);
    let report = TestRunner::new_with_rng(config, random)
        .run(strategy, |schedules| {
            schedules
                .iter()
                .find_map(Schedule::divergence)
                .map_or(Ok(()), |report| Err(TestCaseError::fail(report)))
        })
        .map_or_else(
            |error| format!("property seed {PROPERTY_SEED:?}\n{error}"),
            |()| String::new(),
        );
    assert!(report.is_empty(), "{report}");
}

struct SplitMix(u64);

impl SplitMix {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (mixed ^ (mixed >> 31)) % bound
    }
}

fn interleaving(random: &mut SplitMix, outcome: &[Event]) -> Schedule {
    let wall = 6 + random.below(8);
    let mut program = vec![
        Event::Limit(Command, 4 + random.below(16)),
        Event::Limit(Inactivity, 4 + random.below(8)),
        Event::Limit(Inactivity, 8 + random.below(8)),
    ];
    program.extend_from_slice(outcome);
    let mut worker = program.into_iter();
    let mut supervisor = repeat_n(Event::Poll, 5);
    let mut at = 0;
    let mut steps = Vec::new();
    loop {
        let next = if random.below(2) == 0 {
            worker.next().or_else(|| supervisor.next())
        } else {
            supervisor.next().or_else(|| worker.next())
        };
        let Some(event) = next else {
            return Schedule::new(wall, &steps);
        };
        at += random.below(4);
        steps.push((event, at));
    }
}

fn failure_schedules(random: &mut SplitMix, failure: Event) -> Vec<Schedule> {
    let before = random.below(8);
    let lead = 1 + random.below(8);
    let late = random.below(4);
    let delay = random.below(4);
    let mut schedules = blocked_write(failure, before, lead, late, delay);
    schedules.push(interleaving(random, &[failure, Event::WriteReturned]));
    schedules
}

fn assert_simulation(schedules_for: impl Fn(&mut SplitMix) -> Vec<Schedule>) {
    let report = (0..SIMULATION_SEEDS)
        .find_map(|seed| {
            schedules_for(&mut SplitMix(seed))
                .iter()
                .find_map(Schedule::divergence)
                .map(|report| format!("simulation seed {seed}\n{report}"))
        })
        .unwrap_or_default();
    assert!(report.is_empty(), "{report}");
}

#[test]
fn property_every_prefix_follows_the_first_cause_rule() {
    assert_property(&schedules().prop_map(|schedule| vec![schedule]));
}

#[test]
fn property_engine_exit_survives_its_blocked_write() {
    let failures = (1..=u32::MAX).prop_map(Event::EngineExit);
    assert_property(&delayed_writes(failures));
}

#[test]
fn property_judge_rejection_survives_its_blocked_write() {
    assert_property(&delayed_writes(Just(Event::JudgeRejected)));
}

#[test]
fn property_new_probe_inherits_nothing_from_an_abandoned_one() {
    let runs = (schedules(), 0_usize..=16).prop_map(|(complete, cut)| {
        let abandoned = Schedule {
            wall: complete.wall,
            steps: complete.steps.iter().copied().take(cut).collect(),
        };
        vec![abandoned, complete]
    });
    assert_property(&runs);
}

#[test]
fn simulation_engine_exit_survives_its_blocked_write() {
    assert_simulation(|random| failure_schedules(random, Event::EngineExit(7)));
}

#[test]
fn simulation_judge_rejection_survives_its_blocked_write() {
    assert_simulation(|random| failure_schedules(random, Event::JudgeRejected));
}

#[test]
fn simulation_confirmation_races_expiry() {
    assert_simulation(|random| vec![interleaving(random, &[Event::Confirm])]);
}

#[test]
fn confirmation_is_timely_only_strictly_before_the_deadline() {
    let last = TEN_SECONDS - 1;
    let next = TEN_SECONDS + 1;
    for (at, decision) in [
        (last, Timely(last)),
        (TEN_SECONDS, Expired(Wall)),
        (next, Expired(Wall)),
    ] {
        assert_decisions(TEN_SECONDS, &[(Event::Confirm, at, decision)]);
    }
}

#[test]
fn failure_wins_only_when_first_observed_before_the_deadline() {
    for (failure, latched) in [
        (Event::EngineExit(7), Decision::EngineExit(7)),
        (Event::JudgeRejected, Decision::JudgeRejected),
    ] {
        let last_instant = [
            (failure, 9, latched),
            (Event::Poll, 10, latched),
            (Event::WriteReturned, 11, latched),
        ];
        assert_decisions(10, &last_instant);
        assert_decisions(10, &[(failure, 10, Expired(Wall))]);
        assert_decisions(10, &[(failure, 11, Expired(Wall))]);
    }
}

#[test]
fn first_failure_is_never_replaced() {
    let steps = [
        (Event::JudgeRejected, 1, Decision::JudgeRejected),
        (Event::EngineExit(7), 2, Decision::JudgeRejected),
        (Event::Limit(Command, 0), 3, Decision::JudgeRejected),
        (Event::Confirm, 4, Decision::JudgeRejected),
    ];
    assert_decisions(10, &steps);
}

#[test]
fn timely_confirmation_is_irrevocable() {
    let steps = [
        (Event::Confirm, 9, Timely(9)),
        (Event::Poll, 10, Timely(9)),
        (Event::EngineExit(7), 11, Timely(9)),
        (Event::JudgeRejected, 12, Timely(9)),
        (Event::Limit(Command, 1), 13, Timely(9)),
        (Event::Confirm, 14, Timely(9)),
    ];
    assert_decisions(10, &steps);
}

#[test]
fn tied_limits_expire_wall_then_command_then_inactivity() {
    let all_tied = [
        (Event::Limit(Inactivity, 10), 0, Pending),
        (Event::Limit(Command, 10), 0, Pending),
        (Event::Poll, 10, Expired(Wall)),
    ];
    assert_decisions(10, &all_tied);
    let wall_later = [
        (Event::Limit(Inactivity, 8), 0, Pending),
        (Event::Limit(Command, 8), 0, Pending),
        (Event::Poll, 8, Expired(Command)),
    ];
    assert_decisions(10, &wall_later);
}

#[test]
fn late_poll_records_the_earliest_limit() {
    let steps = [
        (Event::Limit(Command, 7), 0, Pending),
        (Event::Limit(Inactivity, 5), 0, Pending),
        (Event::Poll, 20, Expired(Inactivity)),
        (Event::Poll, 21, Expired(Inactivity)),
    ];
    assert_decisions(10, &steps);
}

#[test]
fn limit_is_replaceable_only_before_it_expires() {
    let replaced = [
        (Event::Limit(Inactivity, 5), 0, Pending),
        (Event::Limit(Inactivity, 9), 4, Pending),
        (Event::Poll, 5, Pending),
        (Event::Poll, 9, Expired(Inactivity)),
    ];
    assert_decisions(10, &replaced);
    let too_late = [
        (Event::Limit(Inactivity, 5), 0, Pending),
        (Event::Limit(Inactivity, 9), 5, Expired(Inactivity)),
    ];
    assert_decisions(10, &too_late);
}

#[test]
fn new_limit_already_due_expires_immediately() {
    for kind in [Command, Inactivity] {
        assert_decisions(10, &[(Event::Limit(kind, 3), 3, Expired(kind))]);
        assert_decisions(10, &[(Event::Limit(kind, 2), 3, Expired(kind))]);
    }
}

#[test]
fn wall_limit_is_never_extended() {
    let steps = [
        (Event::Limit(Wall, 20), 0, Pending),
        (Event::Poll, 9, Pending),
        (Event::Poll, 10, Expired(Wall)),
    ];
    assert_decisions(10, &steps);
}

#[test]
fn write_return_without_a_write_only_checks_limits() {
    let steps = [
        (Event::WriteReturned, 9, Pending),
        (Event::WriteReturned, 10, Expired(Wall)),
    ];
    assert_decisions(10, &steps);
}

#[test]
fn zero_engine_exit_is_not_a_failure() {
    let steps = [
        (Event::EngineExit(0), 1, Pending),
        (Event::Confirm, 2, Timely(2)),
    ];
    assert_decisions(10, &steps);
}

#[derive(Debug, PartialEq, Eq)]
struct StoreSnapshot {
    attempts: Vec<(String, String, String, String, String)>,
    deadlines: Vec<(i64, String, i64)>,
    proposals: Vec<(String, String, String, String)>,
    attestations: Vec<(String, String, i64, i64)>,
    paired_attestations: Vec<(String, String, i64, i64)>,
    observations: Vec<(String, String)>,
}

impl StoreSnapshot {
    fn read(path: &std::path::Path) -> Self {
        let store = rusqlite::Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )
        .unwrap_or_else(|error| panic!("reopen {path:?} without creation: {error}"));
        Self {
            attempts: rows(
                &store,
                "SELECT id, task, worktree, engine, state FROM attempts ORDER BY id",
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            ),
            deadlines: rows(
                &store,
                "SELECT slot, epoch, deadline_ns FROM run_epoch ORDER BY slot",
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            ),
            proposals: rows(
                &store,
                "SELECT id, epoch, revision, result FROM attempt_proposals ORDER BY id, epoch",
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            ),
            attestations: rows(
                &store,
                "SELECT id, epoch, confirmed_ns, deadline_ns FROM attempt_attestations \
                 ORDER BY id, epoch",
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            ),
            paired_attestations: rows(
                &store,
                "SELECT a.id, a.epoch, a.confirmed_ns, a.deadline_ns \
                 FROM attempt_attestations a \
                 JOIN attempt_proposals p \
                 ON p.id = a.id AND p.epoch = a.epoch AND p.commit_id = a.commit_id \
                 JOIN attempts t ON t.id = a.id \
                 JOIN run_epoch e ON e.epoch = a.epoch AND e.deadline_ns = a.deadline_ns \
                 ORDER BY a.id, a.epoch",
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            ),
            observations: rows(
                &store,
                "SELECT id, reason FROM attempt_observations ORDER BY id, reason",
                |row| Ok((row.get(0)?, row.get(1)?)),
            ),
        }
    }

    fn expected(state: &str, confirmed_ns: Option<u64>, observation: Option<&str>) -> Self {
        let deadline = nanos(TEN_SECONDS);
        let attestations: Vec<(String, String, i64, i64)> = confirmed_ns
            .map(|confirmed| {
                (
                    "offline-m0".to_owned(),
                    "epoch".to_owned(),
                    nanos(confirmed),
                    deadline,
                )
            })
            .into_iter()
            .collect();
        Self {
            attempts: vec![(
                "offline-m0".to_owned(),
                "task".to_owned(),
                "worktree".to_owned(),
                "engine".to_owned(),
                state.to_owned(),
            )],
            deadlines: vec![(1, "epoch".to_owned(), deadline)],
            proposals: vec![(
                "offline-m0".to_owned(),
                "epoch".to_owned(),
                "revision".to_owned(),
                "accepted".to_owned(),
            )],
            paired_attestations: attestations.clone(),
            attestations,
            observations: observation
                .map(|reason| ("offline-m0".to_owned(), reason.to_owned()))
                .into_iter()
                .collect(),
        }
    }
}

fn rows<T>(
    store: &rusqlite::Connection,
    sql: &str,
    row: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Vec<T> {
    let mut statement = store
        .prepare(sql)
        .unwrap_or_else(|error| panic!("prepare {sql}: {error}"));
    let collected = statement
        .query_map([], row)
        .unwrap_or_else(|error| panic!("query {sql}: {error}"))
        .collect::<rusqlite::Result<Vec<T>>>();
    collected.unwrap_or_else(|error| panic!("read {sql}: {error}"))
}

fn nanos(value: u64) -> i64 {
    i64::try_from(value).unwrap_or_else(|error| panic!("{value} ns as SQLite integer: {error}"))
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| {
            payload
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
        })
        .unwrap_or_else(|| "non-text panic".to_owned())
}

fn in_scratch<T>(case: &str, check: impl FnOnce(&std::path::Path) -> T) -> T {
    let root = std::env::temp_dir().join(format!(
        "adh-supervisor-clock-{case}-{}",
        std::process::id()
    ));
    if let Err(error) = std::fs::create_dir(&root) {
        panic!("scratch root {root:?} not acquired exclusively, left untouched: {error}");
    }
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(&root)));
    let cleanup = std::fs::remove_dir_all(&root);
    match (outcome, cleanup) {
        (Ok(value), Ok(())) => value,
        (Ok(_), Err(cleanup)) => panic!("cleanup of owned scratch {root:?} failed: {cleanup}"),
        (Err(payload), Ok(())) => std::panic::resume_unwind(payload),
        (Err(payload), Err(cleanup)) => panic!(
            "{}\ncleanup of owned scratch {root:?} also failed: {cleanup}",
            panic_text(&*payload)
        ),
    }
}

fn confirm_in_sqlite(case: &str, confirmed_ns: u64) -> (Decision, StoreSnapshot) {
    in_scratch(case, |root| {
        let path = root.join("attempts.sqlite3");
        let decision = crate::supervisor::sqlite_roundtrip(&path, TEN_SECONDS, confirmed_ns)
            .unwrap_or_else(|error| {
                panic!("sqlite roundtrip confirming at {confirmed_ns} ns: {error}")
            });
        (decision, StoreSnapshot::read(&path))
    })
}

#[test]
fn sqlite_confirmation_one_ns_before_deadline_attests_success_recorded_after_it() {
    let before = TEN_SECONDS - 1;
    assert_eq!(
        confirm_in_sqlite("before", before),
        (
            Timely(before),
            StoreSnapshot::expected("succeeded", Some(before), None)
        )
    );
}

#[test]
fn sqlite_confirmation_at_deadline_keeps_claim_and_records_wall_timeout() {
    assert_eq!(
        confirm_in_sqlite("at", TEN_SECONDS),
        (
            Expired(Wall),
            StoreSnapshot::expected("claimed", None, Some("wall-timeout"))
        )
    );
}

#[test]
fn sqlite_late_timer_confirmation_after_deadline_keeps_claim_and_records_wall_timeout() {
    assert_eq!(
        confirm_in_sqlite("after", TEN_SECONDS + 1),
        (
            Expired(Wall),
            StoreSnapshot::expected("claimed", None, Some("wall-timeout"))
        )
    );
}

#[test]
fn control_timely_confirmation_survives_polls_beyond_sealed_deadline() {
    let before = TEN_SECONDS - 1;
    let steps = [
        (Event::Confirm, before, Timely(before)),
        (Event::Poll, TEN_SECONDS, Timely(before)),
        (Event::Poll, TEN_SECONDS + 1, Timely(before)),
        (Event::Confirm, TEN_SECONDS + 1, Timely(before)),
    ];
    assert_decisions(TEN_SECONDS, &steps);
}

#[test]
fn control_failures_first_observed_at_or_after_sealed_deadline_lose_to_wall_expiry() {
    for failure in [Event::EngineExit(7), Event::JudgeRejected] {
        for at in [TEN_SECONDS, TEN_SECONDS + 1] {
            let steps = [
                (failure, at, Expired(Wall)),
                (Event::WriteReturned, at + 1, Expired(Wall)),
            ];
            assert_decisions(TEN_SECONDS, &steps);
        }
    }
}

fn decision_after_error(at: u64, error: Option<&std::io::Error>) -> Decision {
    let budget = std::time::Duration::from_nanos(TEN_SECONDS);
    let policy = crate::timeout_policy::Policy {
        command: budget,
        inactivity: budget,
        wall: budget,
        grace: std::time::Duration::ZERO,
    };
    let start = std::time::Instant::now();
    let run = super::Lifecycle::with_policy(start, policy).expect("representable wall");
    let mut state = run.state();
    state.clock = super::Clock::Controlled(start + std::time::Duration::from_nanos(at));
    state.failed(error);
    state.observed(start)
}

#[test]
fn an_unresolved_error_latches_its_cause_before_the_deadline_only() {
    let last = TEN_SECONDS - 1;
    let ambiguous = std::io::Error::other("lost");
    let idle = crate::lifecycle::expired(Inactivity);
    for (at, error, decision) in [
        (last, None, Decision::Indeterminate),
        (last, Some(&ambiguous), Decision::Indeterminate),
        (last, Some(&idle), Decision::Indeterminate),
        (TEN_SECONDS, None, Expired(Wall)),
        (TEN_SECONDS, Some(&ambiguous), Expired(Wall)),
        (TEN_SECONDS, Some(&idle), Expired(Wall)),
    ] {
        assert_eq!(
            decision_after_error(at, error),
            decision,
            "rule: the first cause wins at {at} ns for {error:?}"
        );
    }
}

#[test]
fn cleanup_waits_for_an_outstanding_launch() {
    let run = super::Lifecycle::begin().expect("sealed policy");
    run.state().launching = true;
    let launcher = run.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        launcher.state().launching = false;
    });
    let outcome = super::cleanup(
        &run,
        None,
        super::HoldReason::Indeterminate,
        false,
        None,
        super::start_helper,
    );
    assert!(
        matches!(outcome, Ok(false)),
        "rule: cleanup waits for an outstanding launch: {outcome:?}"
    );
    assert!(!run.state().launching);
}

fn supervised(
    wall: std::time::Duration,
    receive: std::sync::mpsc::Receiver<std::io::Result<bool>>,
) -> Result<Option<bool>, std::sync::mpsc::RecvTimeoutError> {
    let policy = crate::timeout_policy::Policy {
        command: wall,
        inactivity: wall,
        wall,
        grace: std::time::Duration::ZERO,
    };
    let run = super::Lifecycle::with_policy(std::time::Instant::now(), policy)
        .expect("representable wall");
    let (send, result) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        send.send(super::supervise(&run, &receive).map(|outcome| outcome.expect("worker result")))
    });
    result.recv_timeout(std::time::Duration::from_secs(10))
}

#[test]
fn supervision_returns_the_result_of_a_timely_worker() {
    for accepted in [true, false] {
        let (send, receive) = std::sync::mpsc::channel();
        send.send(Ok(accepted)).expect("queued worker result");
        assert_eq!(
            supervised(std::time::Duration::from_secs(3600), receive),
            Ok(Some(accepted)),
            "rule: supervision keeps the result of a timely worker"
        );
    }
}

#[test]
fn supervision_stops_waiting_for_a_blocked_worker_at_the_deadline() {
    let (blocked, receive) = std::sync::mpsc::channel();
    assert_eq!(
        supervised(std::time::Duration::from_millis(50), receive),
        Ok(None),
        "rule: a blocked worker cannot hold the run past its deadline"
    );
    drop(blocked);
}

#[test]
fn supervision_takes_no_result_from_a_lost_worker() {
    let (lost, receive) = std::sync::mpsc::channel();
    drop(lost);
    assert_eq!(
        supervised(std::time::Duration::from_secs(3600), receive),
        Ok(None),
        "rule: a lost worker gives no result"
    );
}
