use judge::mutants::{Survey, key, survey, triage};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const VERSION: &str = "27.1.0";
const END: &str = "2026-12-14T10:00:00Z";
const LISTS: [&str; 4] = ["caught", "missed", "timeout", "unviable"];
const FILES: [&str; 6] = [
    "mutants.json",
    "outcomes.json",
    "caught.txt",
    "missed.txt",
    "timeout.txt",
    "unviable.txt",
];

static NEXT: AtomicUsize = AtomicUsize::new(0);

type RemoveTree = fn(&Path) -> io::Result<()>;

#[derive(Clone, Copy)]
enum DirectoryCreation {
    Exclusive,
    WithParents,
}

impl DirectoryCreation {
    fn run(self, path: &Path) -> io::Result<()> {
        match self {
            Self::Exclusive => fs::create_dir(path),
            Self::WithParents => fs::create_dir_all(path),
        }
    }
}

struct Scratch<R: Fn(&Path) -> io::Result<()> = RemoveTree>(PathBuf, R, RefCell<Option<String>>);

impl Scratch {
    fn new() -> io::Result<Self> {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("judge-mutants-{}-{n}", std::process::id()));
        Self::at_with(dir, DirectoryCreation::run, |path| fs::remove_dir_all(path))
    }
}

impl<R: Fn(&Path) -> io::Result<()>> Scratch<R> {
    fn at_with(
        dir: PathBuf,
        create: impl Fn(DirectoryCreation, &Path) -> io::Result<()>,
        remove_tree: R,
    ) -> io::Result<Self> {
        create(DirectoryCreation::Exclusive, &dir)?;
        Ok(Self(dir, remove_tree, RefCell::new(None)))
    }
}

impl<R: Fn(&Path) -> io::Result<()>> Drop for Scratch<R> {
    fn drop(&mut self) {
        let cleanup = (self.1)(&self.0);
        let setup = self.2.take().map_or_default(|error| format!("{error}; "));
        if std::thread::panicking() {
            if let Err(error) = cleanup {
                use std::io::Write as _;

                let path = self.0.display();
                if let Err(report_error) = writeln!(
                    io::stderr().lock(),
                    "{setup}failed to remove scratch root {path}: {error}"
                ) {
                    drop(writeln!(
                        io::stdout().lock(),
                        "{setup}failed to remove scratch root {path}: {error}; stderr: {report_error}"
                    ));
                }
            }
        } else {
            assert!(
                cleanup.is_ok(),
                "{setup}failed to remove scratch root {}: {cleanup:?}",
                self.0.display()
            );
        }
    }
}

#[test]
fn scratch_does_not_adopt_an_existing_root() {
    use std::cell::Cell;
    use std::collections::BTreeSet;

    let root = PathBuf::from("modeled-scratch");
    let expected_entries = BTreeSet::from([root.clone(), root.join("original-data")]);
    let entries = RefCell::new(expected_entries.clone());
    let cleanup_requested = Cell::new(false);
    let observed = Scratch::at_with(
        root,
        |creation, path| {
            let mut entries = entries.borrow_mut();
            match creation {
                DirectoryCreation::Exclusive if entries.contains(path) => {
                    Err(io::ErrorKind::AlreadyExists.into())
                }
                DirectoryCreation::Exclusive | DirectoryCreation::WithParents => {
                    entries.insert(path.to_owned());
                    Ok(())
                }
            }
        },
        |_| {
            cleanup_requested.set(true);
            Ok(())
        },
    )
    .map(drop)
    .map_err(|error| error.kind());

    assert_eq!(
        observed,
        Err(io::ErrorKind::AlreadyExists),
        "judge scratch must reject a root it did not acquire"
    );
    assert_eq!(entries.into_inner(), expected_entries);
    assert!(
        !cleanup_requested.get(),
        "unowned judge scratch requested cleanup"
    );
}

#[test]
fn scratch_refuses_a_real_folder_that_already_exists() -> io::Result<()> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?;
    let root = std::env::temp_dir().join(format!(
        "adh-judge-existing-{}-{}",
        std::process::id(),
        now.as_nanos()
    ));
    let original = root.join("original-data");
    fs::create_dir(&root)?;
    fs::write(&original, b"original")?;
    let cleanup_requested = std::cell::Cell::new(false);
    let observed = Scratch::at_with(root.clone(), DirectoryCreation::run, |_| {
        cleanup_requested.set(true);
        Ok(())
    })
    .map(drop)
    .map_err(|error| error.kind());
    let entries = fs::read_dir(&root)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    let contents = fs::read(&original)?;
    let removal = fs::remove_file(&original).and_then(|()| fs::remove_dir(&root));

    assert_eq!(
        observed,
        Err(io::ErrorKind::AlreadyExists),
        "judge scratch must refuse a real folder that already exists"
    );
    assert!(
        !cleanup_requested.get(),
        "unowned judge scratch requested cleanup"
    );
    assert_eq!(entries, [original]);
    assert_eq!(contents, b"original");
    removal
}

#[test]
fn scratch_removes_its_owned_root_after_use() -> io::Result<()> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?;
    let parent = std::env::temp_dir().join(format!(
        "adh-judge-contract-{}-{}",
        std::process::id(),
        now.as_nanos()
    ));
    DirectoryCreation::Exclusive.run(&parent)?;
    let root = parent.join("scratch");
    let scratch = Scratch::at_with(root.clone(), DirectoryCreation::run, |path| {
        fs::remove_dir_all(path)
    })?;
    let payload_dir = root.join("nested").join("child");
    let payload = payload_dir.join("payload");
    let contents = DirectoryCreation::WithParents
        .run(&payload_dir)
        .and_then(|()| fs::write(&payload, b"owned"))
        .and_then(|()| fs::read(&payload));
    drop(scratch);
    let residual = fs::symlink_metadata(root)
        .map(|_| ())
        .map_err(|error| error.kind());
    let parent_cleanup = fs::remove_dir(&parent);
    assert_eq!(contents?.as_slice(), b"owned");
    assert_eq!(
        residual,
        Err(io::ErrorKind::NotFound),
        "owned judge scratch was not removed"
    );
    parent_cleanup
}

fn config(cases: u32, seed: u64) -> Config {
    Config {
        cases,
        rng_seed: RngSeed::Fixed(seed),
        failure_persistence: None,
        max_shrink_iters: 200,
        ..Config::default()
    }
}

fn name(id: &str) -> String {
    format!("crates/judge/src/{id}.rs:10:5: replace {id} -> bool with true")
}

fn phase(which: &str, status: Value) -> Value {
    let mut v = json!({"phase": which, "duration": 1.5, "argv": ["cargo"]});
    if let Some(o) = v.as_object_mut() {
        o.insert("process_status".to_string(), status);
    }
    v
}

fn failed_test(code: i64) -> Value {
    json!([
        phase("Build", json!("Success")),
        phase("Test", json!({"Failure": code}))
    ])
}

struct Mutant {
    name: String,
    summary: &'static str,
    phases: Option<Value>,
}

impl Mutant {
    fn new(id: &str, summary: &'static str, phases: Option<Value>) -> Self {
        Self {
            name: name(id),
            summary,
            phases,
        }
    }

    fn caught(id: &str) -> Self {
        Self::new(id, "CaughtMutant", Some(failed_test(100)))
    }

    fn caught_with(id: &str, phases: Option<Value>) -> Self {
        Self::new(id, "CaughtMutant", phases)
    }

    fn missed(id: &str) -> Self {
        let phases = json!([
            phase("Build", json!("Success")),
            phase("Test", json!("Success"))
        ]);
        Self::new(id, "MissedMutant", Some(phases))
    }

    fn timeout(id: &str) -> Self {
        let phases = json!([
            phase("Build", json!("Success")),
            phase("Test", json!("Timeout"))
        ]);
        Self::new(id, "Timeout", Some(phases))
    }

    fn unviable(id: &str) -> Self {
        let phases = json!([phase("Build", json!({"Failure": 1}))]);
        Self::new(id, "Unviable", Some(phases))
    }

    fn outcome(&self) -> Value {
        let mut v = json!({"scenario": {"Mutant": {"name": self.name}}, "summary": self.summary});
        if let (Some(p), Some(o)) = (&self.phases, v.as_object_mut()) {
            o.insert("phase_results".to_string(), p.clone());
        }
        v
    }

    fn list(&self) -> &'static str {
        match self.summary {
            "CaughtMutant" => "caught",
            "MissedMutant" => "missed",
            "Timeout" => "timeout",
            _ => "unviable",
        }
    }
}

struct Out {
    inventory: Value,
    outcomes: Value,
    lists: BTreeMap<&'static str, Vec<String>>,
    status: u8,
    pinned: &'static str,
}

impl Out {
    fn new(mutants: &[Mutant]) -> Self {
        let inventory = Value::Array(mutants.iter().map(|m| json!({"name": m.name})).collect());
        let mut results = vec![json!({"scenario": "Baseline", "summary": "Success"})];
        results.extend(mutants.iter().map(Mutant::outcome));
        let mut lists: BTreeMap<&'static str, Vec<String>> =
            LISTS.iter().map(|k| (*k, Vec::new())).collect();
        for m in mutants {
            lists.entry(m.list()).or_default().push(m.name.clone());
        }
        let count = |k: &str| lists.get(k).map_or(0, Vec::len);
        let outcomes = json!({
            "cargo_mutants_version": VERSION,
            "end_time": END,
            "total_mutants": mutants.len(),
            "caught": count("caught"),
            "missed": count("missed"),
            "timeout": count("timeout"),
            "unviable": count("unviable"),
            "success": 0,
            "outcomes": results,
        });
        let status = if count("timeout") > 0 {
            3
        } else {
            u8::from(count("missed") > 0) * 2
        };
        Self {
            inventory,
            outcomes,
            lists,
            status,
            pinned: VERSION,
        }
    }

    fn write(&self, dir: &Path) -> io::Result<()> {
        fs::write(dir.join("mutants.json"), self.inventory.to_string())?;
        fs::write(dir.join("outcomes.json"), self.outcomes.to_string())?;
        for (kind, names) in &self.lists {
            let mut text = names.join("\n");
            if !text.is_empty() {
                text.push('\n');
            }
            fs::write(dir.join(format!("{kind}.txt")), text)?;
        }
        Ok(())
    }

    fn set_count(&mut self, key: &str, value: usize) {
        if let Some(o) = self.outcomes.as_object_mut() {
            o.insert(key.to_string(), json!(value));
        }
    }

    fn set(&mut self, key: &str, value: Value) {
        if let Some(o) = self.outcomes.as_object_mut() {
            o.insert(key.to_string(), value);
        }
    }

    fn unset(&mut self, key: &str) {
        if let Some(o) = self.outcomes.as_object_mut() {
            o.remove(key);
        }
    }

    fn results(&mut self) -> Option<&mut Vec<Value>> {
        self.outcomes
            .get_mut("outcomes")
            .and_then(Value::as_array_mut)
    }
}

fn judge(
    out: &Out,
    tweak: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<Result<Survey, String>> {
    let scratch = Scratch::new()?;
    out.write(&scratch.0)
        .and_then(|()| tweak(&scratch.0))
        .inspect_err(|error| *scratch.2.borrow_mut() = Some(error.to_string()))?;
    Ok(survey(&scratch.0, out.status, out.pinned))
}

fn panic_text<T>(body: impl FnOnce() -> T) -> String {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(body))
        .err()
        .and_then(|payload| payload.downcast::<String>().ok())
        .map_or_default(|text| *text)
}

#[test]
fn scratch_reports_both_setup_and_removal_failures() {
    let setup = "synthetic setup failure";
    let report = panic_text(|| {
        judge(&Out::new(&[]), |dir| {
            fs::remove_dir_all(dir)?;
            Err(io::Error::other(setup))
        })
    });
    for failure in [setup, "failed to remove scratch root", "NotFound"] {
        assert!(
            report.contains(failure),
            "judge scratch must report both failures; missing {failure}: {report}"
        );
    }
}

#[test]
fn scratch_reports_a_removal_failure_alone() {
    let removal = "synthetic scratch cleanup failure";
    let report = panic_text(|| {
        Scratch::at_with(
            PathBuf::from("modeled-scratch"),
            |_, _| Ok(()),
            |_| Err(io::Error::other(removal)),
        )
        .map(drop)
    });
    for text in ["modeled-scratch", removal] {
        assert!(report.contains(text), "missing {text}: {report}");
    }
}

fn accepted(out: &Out) -> io::Result<Survey> {
    judge(out, |_| Ok(()))?.map_err(|e| io::Error::other(format!("survey rejected: {e}")))
}

fn rejected_after(out: &Out, tweak: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<String> {
    match judge(out, tweak)? {
        Ok(_) => Err(io::Error::other("survey accepted a bad run")),
        Err(message) => Ok(message),
    }
}

fn rejected(out: &Out) -> io::Result<String> {
    rejected_after(out, |_| Ok(()))
}

fn mentions(message: &str, words: &[&str]) -> bool {
    words.iter().any(|w| message.contains(w))
}

type Shape = (BTreeMap<&'static str, usize>, Vec<String>, Vec<String>);

type Base = (BTreeMap<&'static str, usize>, Vec<String>);

fn base(s: &Survey) -> Base {
    (s.counts.clone(), s.missed.clone())
}

fn shape(s: &Survey) -> Shape {
    (s.counts.clone(), s.missed.clone(), s.unproven.clone())
}

fn counts(
    caught: usize,
    missed: usize,
    timeout: usize,
    unviable: usize,
) -> BTreeMap<&'static str, usize> {
    BTreeMap::from([
        ("caught", caught),
        ("missed", missed),
        ("timeout", timeout),
        ("unviable", unviable),
    ])
}

fn names(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| name(id)).collect()
}

fn edit_file(dir: &Path, file: &str, from: &str, to: &str) -> io::Result<()> {
    let path = dir.join(file);
    let text = fs::read_to_string(&path)?;
    fs::write(path, text.replacen(from, to, 1))
}

#[test]
fn exit_0_run_with_caught_and_unviable_mutants_is_consistent() {
    let out = Out::new(&[
        Mutant::caught("a"),
        Mutant::unviable("b"),
        Mutant::caught("c"),
    ]);
    assert_eq!(out.status, 0);
    let survey = accepted(&out).unwrap();
    assert_eq!(base(&survey), (counts(2, 0, 0, 1), vec![]));
}

#[test]
fn exit_2_run_is_consistent_and_lists_its_misses() {
    let out = Out::new(&[
        Mutant::missed("a"),
        Mutant::caught("b"),
        Mutant::missed("c"),
    ]);
    assert_eq!(out.status, 2);
    let survey = accepted(&out).unwrap();
    assert_eq!(base(&survey), (counts(1, 2, 0, 0), names(&["a", "c"])));
}

#[test]
fn exit_3_run_with_a_miss_counts_the_timeout_and_still_lists_the_miss() {
    let out = Out::new(&[
        Mutant::timeout("a"),
        Mutant::missed("b"),
        Mutant::caught("c"),
        Mutant::unviable("d"),
    ]);
    assert_eq!(out.status, 3);
    let survey = accepted(&out).unwrap();
    assert_eq!(base(&survey), (counts(1, 1, 1, 1), names(&["b"])));
}

#[test]
fn exit_3_run_with_timeouts_only_has_no_misses() {
    let out = Out::new(&[
        Mutant::timeout("a"),
        Mutant::timeout("b"),
        Mutant::caught("c"),
    ]);
    let survey = accepted(&out).unwrap();
    assert_eq!(base(&survey), (counts(1, 0, 2, 0), vec![]));
}

#[test]
fn missed_follows_the_order_of_missed_txt() {
    let mut out = Out::new(&[
        Mutant::missed("a"),
        Mutant::missed("b"),
        Mutant::missed("c"),
    ]);
    if let Some(list) = out.lists.get_mut("missed") {
        list.reverse();
    }
    let survey = accepted(&out).unwrap();
    assert_eq!(survey.missed, names(&["c", "b", "a"]));
}

#[test]
fn exit_0_with_a_miss_is_rejected() {
    let mut out = Out::new(&[Mutant::missed("a"), Mutant::caught("b")]);
    out.status = 0;
    assert!(rejected(&out).unwrap().contains("exit status"));
}

#[test]
fn exit_0_with_a_timeout_is_rejected() {
    let mut out = Out::new(&[Mutant::timeout("a"), Mutant::caught("b")]);
    out.status = 0;
    assert!(rejected(&out).unwrap().contains("exit status"));
}

#[test]
fn exit_2_with_a_timeout_is_rejected() {
    let mut out = Out::new(&[Mutant::timeout("a"), Mutant::missed("b")]);
    out.status = 2;
    assert!(rejected(&out).unwrap().contains("exit status"));
}

#[test]
fn exit_2_without_a_miss_is_rejected() {
    let mut out = Out::new(&[Mutant::caught("a"), Mutant::unviable("b")]);
    out.status = 2;
    assert!(rejected(&out).unwrap().contains("exit status"));
}

#[test]
fn exit_3_without_a_timeout_is_rejected() {
    let mut out = Out::new(&[Mutant::missed("a"), Mutant::caught("b")]);
    out.status = 3;
    assert!(rejected(&out).unwrap().contains("exit status"));
}

#[test]
fn exit_3_with_neither_timeout_nor_miss_is_rejected() {
    let mut out = Out::new(&[Mutant::caught("a")]);
    out.status = 3;
    assert!(rejected(&out).unwrap().contains("exit status"));
}

#[test]
fn outcome_count_that_differs_from_the_result_lists_is_rejected() {
    for key in LISTS {
        let mut out = Out::new(&[Mutant::caught("a"), Mutant::missed("b")]);
        let real = out.lists.get(key).map_or(0, Vec::len);
        out.set_count(key, real + 1);
        let message = rejected(&out).unwrap();
        assert!(
            mentions(&message, &[key, "outcomes.json"]),
            "{key}: {message}"
        );
    }
}

#[test]
fn outcome_count_one_too_low_is_rejected() {
    let mut out = Out::new(&[
        Mutant::caught("a"),
        Mutant::caught("b"),
        Mutant::missed("c"),
    ]);
    out.set_count("caught", 1);
    assert!(mentions(
        &rejected(&out).unwrap(),
        &["caught", "outcomes.json"]
    ));
}

#[test]
fn total_mutants_that_differs_from_the_inventory_is_rejected() {
    let mut out = Out::new(&[Mutant::caught("a"), Mutant::caught("b")]);
    out.set_count("total_mutants", 3);
    let message = rejected(&out).unwrap();
    assert!(mentions(
        &message,
        &["total_mutants", "mutants.json", "outcomes.json"]
    ));
}

#[test]
fn inventoried_mutant_without_a_result_is_rejected() {
    let mut out = Out::new(&[
        Mutant::caught("a"),
        Mutant::caught("b"),
        Mutant::caught("c"),
    ]);
    if let Some(results) = out.results() {
        results.pop();
    }
    let message = rejected(&out).unwrap();
    assert!(mentions(&message, &["outcomes.json", "mutants.json"]));
}

#[test]
fn result_for_a_mutant_outside_the_inventory_is_rejected() {
    let mut out = Out::new(&[Mutant::caught("a")]);
    let stranger = Mutant::caught("z");
    if let Some(results) = out.results() {
        results.push(stranger.outcome());
    }
    out.set_count("caught", 2);
    out.set_count("total_mutants", 2);
    if let Some(list) = out.lists.get_mut("caught") {
        list.push(stranger.name);
    }
    let message = rejected(&out).unwrap();
    assert!(mentions(&message, &["outcomes.json", "mutants.json"]));
}

#[test]
fn two_results_for_one_mutant_are_rejected() {
    let mut out = Out::new(&[Mutant::caught("a")]);
    let again = Mutant::caught("a");
    if let Some(results) = out.results() {
        results.push(again.outcome());
    }
    let message = rejected(&out).unwrap();
    assert!(mentions(&message, &["outcomes.json", "caught"]));
}

#[test]
fn list_holding_a_mutant_the_outcomes_put_elsewhere_is_rejected() {
    let mut out = Out::new(&[Mutant::caught("a"), Mutant::missed("b")]);
    out.lists.insert("caught", names(&["b"]));
    out.lists.insert("missed", names(&["a"]));
    let message = rejected(&out).unwrap();
    assert!(mentions(
        &message,
        &["caught.txt", "missed.txt", "caught", "missed"]
    ));
}

#[test]
fn list_naming_a_mutant_outside_the_inventory_is_rejected() {
    let mut out = Out::new(&[Mutant::caught("a"), Mutant::caught("b")]);
    out.lists.insert("caught", names(&["a", "zzz"]));
    assert!(mentions(
        &rejected(&out).unwrap(),
        &["caught.txt", "caught"]
    ));
}

#[test]
fn list_with_one_name_repeated_is_rejected() {
    let mut out = Out::new(&[Mutant::missed("a"), Mutant::missed("b")]);
    out.lists.insert("missed", names(&["a", "a"]));
    assert!(mentions(
        &rejected(&out).unwrap(),
        &["missed.txt", "missed"]
    ));
}

#[test]
fn each_missing_file_is_rejected_by_name() {
    for file in FILES {
        let out = Out::new(&[Mutant::caught("a"), Mutant::missed("b")]);
        let message = rejected_after(&out, |dir| fs::remove_file(dir.join(file))).unwrap();
        assert!(message.contains(file), "{file}: {message}");
    }
}

#[test]
fn missing_folder_is_rejected() {
    let scratch = Scratch::new().unwrap();
    let result = survey(&scratch.0.join("absent"), 0, VERSION);
    assert!(result.is_err());
}

#[test]
fn empty_folder_is_rejected() {
    let scratch = Scratch::new().unwrap();
    assert!(survey(&scratch.0, 0, VERSION).is_err());
}

#[test]
fn malformed_or_cut_off_json_is_rejected_by_file_name() {
    for file in ["outcomes.json", "mutants.json"] {
        for text in ["", "{", "[", "not json", "{\"caught\":"] {
            let out = Out::new(&[Mutant::caught("a")]);
            let message = rejected_after(&out, |dir| fs::write(dir.join(file), text)).unwrap();
            assert!(message.contains(file), "{file} {text:?}: {message}");
        }
    }
}

#[test]
fn inventory_that_is_not_a_list_of_named_objects_is_rejected() {
    for text in [
        "{}",
        "\"a\"",
        "[1]",
        "[{}]",
        "[{\"nom\":\"x\"}]",
        "[{\"name\":7}]",
    ] {
        let out = Out::new(&[Mutant::caught("a")]);
        let message =
            rejected_after(&out, |dir| fs::write(dir.join("mutants.json"), text)).unwrap();
        assert!(message.contains("mutants.json"), "{text}: {message}");
    }
}

#[test]
fn outcomes_that_are_not_an_object_are_rejected() {
    for text in ["[]", "null", "\"x\"", "1"] {
        let out = Out::new(&[Mutant::caught("a")]);
        let message =
            rejected_after(&out, |dir| fs::write(dir.join("outcomes.json"), text)).unwrap();
        assert!(message.contains("outcomes.json"), "{text}: {message}");
    }
}

#[test]
fn outcomes_missing_a_required_field_are_rejected() {
    let required = [
        "cargo_mutants_version",
        "end_time",
        "outcomes",
        "caught",
        "missed",
        "timeout",
        "unviable",
    ];
    for field in required {
        let mut out = Out::new(&[Mutant::caught("a"), Mutant::missed("b")]);
        out.unset(field);
        let message = rejected(&out).unwrap();
        assert!(
            mentions(&message, &[field, "outcomes.json"]),
            "{field}: {message}"
        );
    }
}

#[test]
fn other_tool_version_in_outcomes_is_rejected() {
    for version in ["27.0.0", "27.1.1", "26.1.0", "27.1", ""] {
        let mut out = Out::new(&[Mutant::caught("a")]);
        out.set("cargo_mutants_version", json!(version));
        let message = rejected(&out).unwrap();
        assert!(
            mentions(&message, &["version", "outcomes.json"]),
            "{version}: {message}"
        );
    }
}

#[test]
fn pinned_version_that_differs_from_the_outcomes_is_rejected() {
    let mut out = Out::new(&[Mutant::caught("a")]);
    out.pinned = "27.0.0";
    assert!(mentions(
        &rejected(&out).unwrap(),
        &["version", "outcomes.json"]
    ));
}

#[test]
fn null_end_time_is_rejected() {
    let mut out = Out::new(&[Mutant::caught("a")]);
    out.set("end_time", Value::Null);
    assert!(mentions(
        &rejected(&out).unwrap(),
        &["end_time", "outcomes.json"]
    ));
}

#[test]
fn baseline_that_did_not_succeed_is_rejected_for_every_exit() {
    for summary in ["Failure", "Timeout"] {
        for mutants in [
            vec![Mutant::caught("a")],
            vec![Mutant::missed("a")],
            vec![Mutant::timeout("a")],
        ] {
            let mut out = Out::new(&mutants);
            if let Some(first) = out.results().and_then(|r| r.first_mut()) {
                *first = json!({"scenario": "Baseline", "summary": summary});
            }
            let message = rejected(&out).unwrap();
            assert!(
                mentions(&message, &["baseline", "Baseline", "outcomes.json"]),
                "{message}"
            );
        }
    }
}

#[test]
fn outcomes_without_a_baseline_result_are_rejected() {
    let mut out = Out::new(&[Mutant::caught("a"), Mutant::caught("b")]);
    if let Some(results) = out.results() {
        results.remove(0);
    }
    let message = rejected(&out).unwrap();
    assert!(mentions(
        &message,
        &["baseline", "Baseline", "outcomes.json"]
    ));
}

#[test]
fn duplicate_key_in_outcomes_json_is_rejected() {
    let out = Out::new(&[Mutant::caught("a")]);
    let from = format!("\"end_time\":\"{END}\"");
    let to = format!("\"end_time\":\"{END}\",\"end_time\":\"2026-12-15T10:00:00Z\"");
    let message = rejected_after(&out, |dir| edit_file(dir, "outcomes.json", &from, &to)).unwrap();
    assert!(message.contains("outcomes.json"), "{message}");
}

#[test]
fn duplicate_key_inside_a_phase_result_is_rejected() {
    let out = Out::new(&[Mutant::caught("a")]);
    let from = "\"duration\":1.5";
    let to = "\"duration\":1.5,\"duration\":2.5";
    let message = rejected_after(&out, |dir| edit_file(dir, "outcomes.json", from, to)).unwrap();
    assert!(message.contains("outcomes.json"), "{message}");
}

#[test]
fn duplicate_key_in_the_inventory_is_rejected() {
    let out = Out::new(&[Mutant::caught("a")]);
    let one = format!("\"name\":\"{}\"", name("a"));
    let twice = format!("{one},{one}");
    let message = rejected_after(&out, |dir| edit_file(dir, "mutants.json", &one, &twice)).unwrap();
    assert!(message.contains("mutants.json"), "{message}");
}

fn unproven_of(phases: Option<Value>) -> io::Result<Vec<String>> {
    let out = Out::new(&[Mutant::caught("ok"), Mutant::caught_with("bad", phases)]);
    Ok(accepted(&out)?.unproven)
}

#[test]
fn caught_mutant_whose_test_failed_with_code_100_is_proven() {
    let out = Out::new(&[Mutant::caught("a"), Mutant::caught("b")]);
    let survey = accepted(&out).unwrap();
    assert_eq!(shape(&survey), (counts(2, 0, 0, 0), vec![], vec![]));
}

#[test]
fn caught_mutant_with_nextest_code_4_is_unproven() {
    assert_eq!(unproven_of(Some(failed_test(4))).unwrap(), names(&["bad"]));
}

#[test]
fn caught_mutant_with_nextest_code_101_is_unproven() {
    assert_eq!(
        unproven_of(Some(failed_test(101))).unwrap(),
        names(&["bad"])
    );
}

#[test]
fn caught_mutant_with_any_other_failure_code_is_unproven() {
    for code in [1, 2, 99, 102, 255] {
        assert_eq!(
            unproven_of(Some(failed_test(code))).unwrap(),
            names(&["bad"]),
            "{code}"
        );
    }
}

#[test]
fn caught_mutant_whose_test_phase_has_another_status_is_unproven() {
    for status in ["Success", "Timeout"] {
        let phases = json!([
            phase("Build", json!("Success")),
            phase("Test", json!(status))
        ]);
        assert_eq!(
            unproven_of(Some(phases)).unwrap(),
            names(&["bad"]),
            "{status}"
        );
    }
}

#[test]
fn caught_mutant_whose_last_phase_is_not_test_is_unproven() {
    let only_build = json!([phase("Build", json!({"Failure": 100}))]);
    let build_last = json!([
        phase("Test", json!({"Failure": 100})),
        phase("Build", json!("Success"))
    ]);
    for phases in [only_build, build_last] {
        assert_eq!(unproven_of(Some(phases)).unwrap(), names(&["bad"]));
    }
}

#[test]
fn caught_mutant_without_phase_results_is_unproven() {
    assert_eq!(unproven_of(None).unwrap(), names(&["bad"]));
}

#[test]
fn caught_mutant_with_empty_phase_results_is_unproven() {
    assert_eq!(unproven_of(Some(json!([]))).unwrap(), names(&["bad"]));
}

#[test]
fn several_unproven_mutants_come_in_outcomes_json_order() {
    let mut out = Out::new(&[
        Mutant::caught_with("a", Some(failed_test(4))),
        Mutant::caught("b"),
        Mutant::caught_with("c", None),
        Mutant::caught_with("d", Some(failed_test(101))),
    ]);
    if let Some(results) = out.results()
        && let Some(rest) = results.get_mut(1..)
    {
        rest.reverse();
    }
    let survey = accepted(&out).unwrap();
    assert_eq!(survey.unproven, names(&["d", "c", "a"]));
}

#[test]
fn unproven_run_is_still_consistent_and_keeps_its_survivors() {
    let out = Out::new(&[
        Mutant::caught_with("a", Some(failed_test(4))),
        Mutant::missed("b"),
        Mutant::caught("c"),
    ]);
    assert_eq!(out.status, 2);
    let survey = accepted(&out).unwrap();
    let expected = (counts(2, 1, 0, 0), names(&["b"]), names(&["a"]));
    assert_eq!(shape(&survey), expected);
}

#[test]
fn missed_timeout_and_unviable_mutants_are_never_unproven() {
    let out = Out::new(&[
        Mutant::missed("a"),
        Mutant::timeout("b"),
        Mutant::unviable("c"),
    ]);
    assert_eq!(accepted(&out).unwrap().unproven, Vec::<String>::new());
}

fn fate(code: u8, id: &str) -> Mutant {
    match code {
        0..=2 => Mutant::caught(id),
        3 | 4 => Mutant::missed(id),
        5 => Mutant::timeout(id),
        6 => Mutant::unviable(id),
        7 => Mutant::caught_with(id, Some(failed_test(4))),
        8 => Mutant::caught_with(id, Some(failed_test(101))),
        _ => Mutant::caught_with(id, None),
    }
}

fn run_of(codes: &[u8]) -> Vec<Mutant> {
    codes
        .iter()
        .enumerate()
        .map(|(i, c)| fate(*c, &format!("m{i}")))
        .collect()
}

fn reference_shape(codes: &[u8]) -> Shape {
    let id = |i: usize| name(&format!("m{i}"));
    let pick = |want: fn(u8) -> bool| -> Vec<String> {
        codes
            .iter()
            .enumerate()
            .filter(|(_, c)| want(**c))
            .map(|(i, _)| id(i))
            .collect()
    };
    let number = |want: fn(u8) -> bool| pick(want).len();
    let caught = number(|c| c <= 2 || c >= 7);
    let timeouts = number(|c| c == 5);
    let unviable = number(|c| c == 6);
    let missed = pick(|c| c == 3 || c == 4);
    (
        counts(caught, missed.len(), timeouts, unviable),
        missed,
        pick(|c| c >= 7),
    )
}

proptest! {
    #![proptest_config(config(60, 11))]

    #[test]
    fn random_consistent_runs_match_a_reference_that_counts_results(
        codes in prop::collection::vec(0..7u8, 1..6),
    ) {
        let out = Out::new(&run_of(&codes));
        let survey = accepted(&out).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let (counted, missed, _) = reference_shape(&codes);
        prop_assert_eq!(base(&survey), (counted, missed));
    }

    #[test]
    fn random_runs_name_exactly_the_caught_mutants_without_a_failed_test(
        codes in prop::collection::vec(0..10u8, 1..6),
    ) {
        let out = Out::new(&run_of(&codes));
        let survey = accepted(&out).map_err(|e| TestCaseError::fail(e.to_string()))?;
        prop_assert_eq!(survey.unproven, reference_shape(&codes).2);
    }
}

enum Damage {
    Edited,
    Removed(&'static str),
    Garbled,
}

fn shift_status(out: &mut Out, pick: usize) {
    let others: Vec<u8> = [0, 2, 3].into_iter().filter(|s| *s != out.status).collect();
    out.status = others.get(pick % 2).copied().unwrap_or(0);
}

fn drop_a_name(out: &mut Out, pick: usize) {
    let full: Vec<&'static str> = LISTS
        .into_iter()
        .filter(|k| out.lists.get(k).is_some_and(|l| !l.is_empty()))
        .collect();
    let chosen = full
        .get(pick % full.len().max(1))
        .copied()
        .unwrap_or("caught");
    if let Some(list) = out.lists.get_mut(chosen) {
        list.pop();
    }
}

fn swap_a_summary(out: &mut Out, pick: usize) {
    let all = ["CaughtMutant", "MissedMutant", "Timeout", "Unviable"];
    if let Some(results) = out.results() {
        let at = 1 + pick % (results.len() - 1).max(1);
        if let Some(entry) = results.get_mut(at).and_then(Value::as_object_mut) {
            let old = entry
                .get("summary")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let new = all
                .iter()
                .find(|s| **s != old)
                .copied()
                .unwrap_or("Timeout");
            entry.insert("summary".to_string(), json!(new));
        }
    }
}

fn lose_a_result(out: &mut Out, pick: usize) {
    if let Some(results) = out.results() {
        let at = 1 + pick % (results.len() - 1).max(1);
        if at < results.len() {
            results.remove(at);
        }
    }
}

fn fail_baseline(out: &mut Out) {
    if let Some(first) = out.results().and_then(|r| r.first_mut()) {
        *first = json!({"scenario": "Baseline", "summary": "Failure"});
    }
}

fn edit(out: &mut Out, alt: u8, pick: usize) {
    let key = LISTS.get(pick % 4).copied().unwrap_or("caught");
    match alt {
        0 => out.set_count(key, out.lists.get(key).map_or(0, Vec::len) + 1),
        1 => shift_status(out, pick),
        2 => drop_a_name(out, pick),
        3 => out.lists.entry(key).or_default().push("zzz".to_string()),
        4 => out.set("cargo_mutants_version", json!("27.0.0")),
        5 => out.set("end_time", Value::Null),
        6 => fail_baseline(out),
        7 => lose_a_result(out, pick),
        _ => swap_a_summary(out, pick),
    }
}

fn alter(out: &mut Out, alt: u8, pick: usize) -> Damage {
    match alt {
        8 => Damage::Removed(
            FILES
                .get(pick % FILES.len())
                .copied()
                .unwrap_or("outcomes.json"),
        ),
        10 => Damage::Garbled,
        _ => {
            edit(out, alt, pick);
            Damage::Edited
        }
    }
}

fn damaged_verdict(out: &Out, damage: &Damage) -> io::Result<Result<Survey, String>> {
    judge(out, |dir| match damage {
        Damage::Edited => Ok(()),
        Damage::Removed(file) => fs::remove_file(dir.join(file)),
        Damage::Garbled => fs::write(dir.join("outcomes.json"), "{"),
    })
}

proptest! {
    #![proptest_config(config(60, 12))]

    #[test]
    fn one_altered_field_in_a_random_run_is_rejected(
        codes in prop::collection::vec(0..7u8, 1..6),
        alt in 0..11u8,
        pick in 0..8usize,
    ) {
        let mut out = Out::new(&run_of(&codes));
        let damage = alter(&mut out, alt, pick);
        let verdict = damaged_verdict(&out, &damage).map_err(|e| TestCaseError::fail(e.to_string()))?;
        prop_assert!(verdict.is_err(), "alteration {alt} was accepted");
    }
}

const SPEC_LINE: &str = "crates/harness/src/cli.rs:41:9: replace Cli::verbose -> bool with false";

#[test]
fn key_drops_only_line_and_column_from_the_specs_example() {
    assert_eq!(
        key(SPEC_LINE),
        "crates/harness/src/cli.rs: replace Cli::verbose -> bool with false"
    );
}

#[test]
fn key_keeps_colons_inside_the_mutant_name() {
    let line = "crates/a/src/b.rs:7:3: replace a::b::c -> Result<(), E> with Ok(())";
    assert_eq!(
        key(line),
        "crates/a/src/b.rs: replace a::b::c -> Result<(), E> with Ok(())"
    );
}

#[test]
fn key_keeps_digits_inside_the_mutant_name() {
    let line = "src/a.rs:12:4: replace f -> u8 with 42";
    assert_eq!(key(line), "src/a.rs: replace f -> u8 with 42");
}

#[test]
fn key_keeps_spaces_inside_the_path() {
    assert_eq!(
        key("dir with space/a b.rs:1:2: replace f with 1"),
        "dir with space/a b.rs: replace f with 1"
    );
}

#[test]
fn key_keeps_colons_and_digits_inside_the_path() {
    assert_eq!(
        key("src/a:1.rs:4:5: replace f with 1"),
        "src/a:1.rs: replace f with 1"
    );
    assert_eq!(
        key("c:12/x.rs:3:4: replace f with 1"),
        "c:12/x.rs: replace f with 1"
    );
    assert_eq!(
        key("a:b:c/x.rs:30:41: replace f with 1"),
        "a:b:c/x.rs: replace f with 1"
    );
}

#[test]
fn key_removes_numbers_of_any_width_and_leading_zeros() {
    assert_eq!(key("a.rs:7:0: f"), "a.rs: f");
    assert_eq!(key("a.rs:007:0012: f"), "a.rs: f");
    assert_eq!(key("a.rs:12345:678: f"), "a.rs: f");
}

#[test]
fn key_keeps_extra_spaces_after_the_location() {
    assert_eq!(key("a.rs:1:2:  f"), "a.rs:  f");
}

#[test]
fn line_without_line_and_column_stays_as_it_is() {
    let near = [
        "",
        "plain text",
        "crates/x.rs: replace f with true",
        "a.rs:41: foo",
        "a.rs:41:9 foo",
        "a.rs:41:9:foo",
        "a.rs:41:9:",
        "a.rs:x:9: foo",
        "a.rs:41:y: foo",
        "a.rs::9: foo",
        "a.rs:41:: foo",
        "a.rs:4 1:9: foo",
        "a.rs 41:9: foo",
        "a.rs:41:9; foo",
    ];
    for line in near {
        assert_eq!(key(line), line);
    }
}

#[test]
fn key_of_a_key_is_the_key() {
    for line in [
        SPEC_LINE,
        "a:1.rs:4:5: replace f with 1",
        "a.rs:1:2:  f",
        "plain",
        "",
    ] {
        assert_eq!(key(&key(line)), key(line));
    }
}

static PIECES: [char; 12] = ['a', 'b', '1', '2', '7', ':', ':', ' ', '/', '.', '-', '>'];

fn text(low: usize, high: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(PIECES.as_slice()), low..high)
        .prop_map(|chars| chars.into_iter().collect())
}

fn path_text() -> impl Strategy<Value = String> {
    ("[a-z]", text(0, 10)).prop_map(|(head, tail)| format!("{head}{tail}"))
}

fn digits(s: &str) -> Option<&str> {
    let tail = s.trim_start_matches(|c: char| c.is_ascii_digit());
    (tail.len() < s.len()).then_some(tail)
}

fn after_location(rest: &str) -> Option<&str> {
    let first = digits(rest.strip_prefix(':')?)?;
    let second = digits(first.strip_prefix(':')?)?;
    second.strip_prefix(": ")
}

fn has_location(line: &str) -> bool {
    line.match_indices(':')
        .any(|(at, _)| line.get(at..).and_then(after_location).is_some())
}

proptest! {
    #![proptest_config(config(300, 21))]

    #[test]
    fn key_of_a_random_line_removes_exactly_the_location(
        path in path_text(),
        row in "[0-9]{1,5}",
        column in "[0-9]{1,4}",
        description in text(0, 12),
    ) {
        let expected = format!("{path}: {description}");
        prop_assume!(!has_location(&expected));
        let line = format!("{path}:{row}:{column}: {description}");
        prop_assert_eq!(key(&line), expected);
    }

    #[test]
    fn key_applied_twice_changes_nothing_on_random_lines(
        path in path_text(),
        row in "[0-9]{1,5}",
        column in "[0-9]{1,4}",
        description in text(0, 12),
    ) {
        prop_assume!(!has_location(&format!("{path}: {description}")));
        let once = key(&format!("{path}:{row}:{column}: {description}"));
        prop_assert_eq!(key(&once), once);
    }

    #[test]
    fn random_line_without_a_location_stays_as_it_is(line in text(0, 16)) {
        prop_assume!(!has_location(&line));
        prop_assert_eq!(key(&line), line);
    }
}

const S1: &str = "crates/judge/src/a.rs:10:5: replace f -> bool with true";
const K1: &str = "crates/judge/src/a.rs: replace f -> bool with true";
const S1B: &str = "crates/judge/src/a.rs:44:9: replace f -> bool with true";
const S2: &str = "crates/judge/src/b.rs:20:3: replace g -> u8 with 0";
const K2: &str = "crates/judge/src/b.rs: replace g -> u8 with 0";
const S3: &str = "crates/judge/src/c.rs:30:7: replace h -> () with ()";
const K3: &str = "crates/judge/src/c.rs: replace h -> () with ()";

type Triaged = Result<(Vec<String>, usize), String>;

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

fn run_triage(text: &str, missed: &[&str]) -> Triaged {
    triage(text, &strings(missed))
}

fn complaint(text: &str, missed: &[&str]) -> Option<String> {
    run_triage(text, missed).err()
}

fn names_line(message: &str, n: usize) -> bool {
    message
        .strip_prefix("triage line ")
        .and_then(|rest| rest.strip_prefix(&n.to_string()))
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
}

fn lines_of(items: &[String]) -> String {
    let mut text = items.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    text
}

fn entries(pairs: &[(&str, &str)]) -> String {
    let items: Vec<String> = pairs.iter().map(|(k, r)| format!("{k}\t{r}")).collect();
    lines_of(&items)
}

#[test]
fn empty_triage_text_leaves_every_survivor_untriaged_in_missed_order() {
    assert_eq!(
        run_triage("", &[S3, S1, S2]),
        Ok((strings(&[K3, K1, K2]), 0))
    );
}

#[test]
fn triaged_survivor_is_counted_and_the_others_keep_missed_order() {
    let text = entries(&[(K2, "equivalent: log volume")]);
    assert_eq!(
        run_triage(&text, &[S3, S2, S1]),
        Ok((strings(&[K3, K1]), 1))
    );
}

#[test]
fn every_survivor_triaged_leaves_none_untriaged() {
    let text = entries(&[(K1, "r1"), (K2, "r2")]);
    assert_eq!(run_triage(&text, &[S1, S2]), Ok((vec![], 2)));
}

#[test]
fn triage_still_matches_after_the_survivors_line_and_column_move() {
    let text = entries(&[(K1, "equivalent")]);
    let moved = "crates/judge/src/a.rs:999:41: replace f -> bool with true";
    assert_eq!(run_triage(&text, &[moved]), Ok((vec![], 1)));
}

#[test]
fn triage_text_without_a_final_newline_reads_the_same() {
    let with = entries(&[(K1, "r1"), (K2, "r2")]);
    let without = with.trim_end_matches('\n');
    assert_eq!(
        run_triage(without, &[S1, S2, S3]),
        run_triage(&with, &[S1, S2, S3])
    );
    assert_eq!(run_triage(without, &[S1, S2, S3]), Ok((strings(&[K3]), 2)));
}

#[test]
fn reason_may_hold_spaces_colons_and_punctuation() {
    let text = entries(&[(
        K1,
        "equivalent: verbose only changes log volume, which tests do not observe",
    )]);
    assert_eq!(run_triage(&text, &[S1]), Ok((vec![], 1)));
}

#[test]
fn stale_triage_line_is_not_an_error_and_is_not_counted() {
    let text = entries(&[
        (K1, "r1"),
        ("crates/judge/src/gone.rs: replace x with 1", "r2"),
    ]);
    assert_eq!(run_triage(&text, &[S1, S2]), Ok((strings(&[K2]), 1)));
}

#[test]
fn triage_lines_without_any_survivors_are_stale() {
    let text = entries(&[(K1, "r1"), (K2, "r2")]);
    assert_eq!(run_triage(&text, &[]), Ok((vec![], 0)));
}

#[test]
fn triage_key_is_compared_literally() {
    let near = [
        format!("{K1} "),
        format!(" {K1}"),
        K1.to_uppercase(),
        K1.replace("bool", "u8"),
        K1.trim_end_matches("true").to_string(),
        K1.replace("src/a.rs", "a.rs"),
        K1.replace("rs: ", "rs:"),
    ];
    for key in near {
        let text = entries(&[(&key, "r")]);
        assert_eq!(run_triage(&text, &[S1]), Ok((strings(&[K1]), 0)), "{key:?}");
    }
}

#[test]
fn line_without_a_tab_is_malformed_at_its_line_number() {
    let text = format!("{K1}\tr1\n{K2}\tr2\n{K3} no tab\n");
    let message = complaint(&text, &[S1, S2, S3]).expect("accepted");
    assert!(names_line(&message, 3), "{message}");
}

#[test]
fn first_line_without_a_tab_is_malformed_at_line_1() {
    let message = complaint("just words\n", &[S1]).expect("accepted");
    assert!(names_line(&message, 1), "{message}");
}

#[test]
fn line_with_two_tabs_is_malformed_at_its_line_number() {
    let text = format!("{K1}\tr1\n{K2}\tr2\n{K3}\tr3\textra\n");
    let message = complaint(&text, &[S1, S2, S3]).expect("accepted");
    assert!(names_line(&message, 3), "{message}");
}

#[test]
fn line_with_an_empty_key_is_malformed_at_its_line_number() {
    let text = format!("{K1}\tr1\n\treason\n");
    let message = complaint(&text, &[S1]).expect("accepted");
    assert!(names_line(&message, 2), "{message}");
}

#[test]
fn line_with_a_blank_reason_is_malformed_at_its_line_number() {
    for reason in ["", " ", "   "] {
        let text = format!("{K1}\tr1\n{K2}\t{reason}\n");
        let message = complaint(&text, &[S1, S2]).expect("accepted");
        assert!(names_line(&message, 2), "{reason:?}: {message}");
    }
}

#[test]
fn line_whose_key_repeats_an_earlier_line_is_malformed_at_the_repeat() {
    let text = format!("{K1}\tr1\n{K2}\tr2\n{K1}\tanother reason\n");
    let message = complaint(&text, &[S1, S2]).expect("accepted");
    assert!(names_line(&message, 3), "{message}");
}

#[test]
fn repeated_full_line_key_is_malformed_at_the_repeat() {
    let text = format!("{S1}\tr1\n{S1}\tr2\n");
    let message = complaint(&text, &[S1, S1B]).expect("accepted");
    assert!(names_line(&message, 2), "{message}");
}

#[test]
fn malformed_line_is_an_error_even_without_survivors() {
    let message = complaint(&format!("{K1}\n"), &[]).expect("accepted");
    assert!(names_line(&message, 1), "{message}");
}

#[test]
fn key_matching_two_survivors_is_ambiguous_and_names_line_and_locations() {
    let text = entries(&[(K2, "r2"), (K1, "r1")]);
    let message = complaint(&text, &[S1, S2, S1B]).expect("accepted");
    assert!(names_line(&message, 2), "{message}");
    assert!(
        message.contains("10:5") && message.contains("44:9"),
        "{message}"
    );
}

#[test]
fn full_lines_disambiguate_a_collision() {
    let text = entries(&[(S1, "r1"), (S1B, "r2")]);
    assert_eq!(run_triage(&text, &[S1, S1B]), Ok((vec![], 2)));
}

#[test]
fn full_lines_disambiguate_a_collision_beside_other_survivors() {
    let text = entries(&[(S1B, "r2"), (K3, "r3"), (S1, "r1")]);
    assert_eq!(
        run_triage(&text, &[S1, S2, S1B, S3]),
        Ok((strings(&[K2]), 3))
    );
}

#[test]
fn one_full_line_triages_only_its_own_survivor() {
    let text = entries(&[(S1B, "r")]);
    assert_eq!(run_triage(&text, &[S1, S1B]), Ok((strings(&[K1]), 1)));
}

#[test]
fn colliding_survivors_without_any_triage_are_both_untriaged() {
    assert_eq!(
        run_triage("", &[S1, S2, S1B]),
        Ok((strings(&[K1, K2, K1]), 0))
    );
}

#[test]
fn full_line_and_key_line_for_the_same_survivor_overlap_and_are_rejected() {
    let text = entries(&[(K2, "r2"), (S2, "r1")]);
    let message = complaint(&text, &[S1, S2]).expect("accepted");
    assert!(message.contains('1') && message.contains('2'), "{message}");
}

#[derive(Debug)]
struct Surv {
    full: String,
    key: String,
}

fn surv(file: usize, func: usize, row: usize, column: usize) -> Surv {
    let file = if file.is_multiple_of(2) { "a" } else { "b" };
    let func = if func.is_multiple_of(2) { "f" } else { "g" };
    Surv {
        full: format!(
            "crates/judge/src/{file}.rs:{row}:{column}: replace {func} -> bool with true"
        ),
        key: format!("crates/judge/src/{file}.rs: replace {func} -> bool with true"),
    }
}

fn survivors() -> impl Strategy<Value = Vec<Surv>> {
    prop::collection::vec((0..2usize, 0..2usize, 1..4usize, 1..3usize), 0..6).prop_map(|raw| {
        let mut all: Vec<Surv> = Vec::new();
        for (a, b, c, d) in raw {
            let s = surv(a, b, c, d);
            if all.iter().all(|t| t.full != s.full) {
                all.push(s);
            }
        }
        all
    })
}

const STALE: [&str; 3] = [
    "crates/judge/src/c.rs: replace h -> bool with true",
    "crates/judge/src/a.rs: replace f -> bool with false",
    "crates/judge/src/a.rs:99:9: replace f -> bool with true",
];

fn pick_line(all: &[Surv], kind: u8, which: usize) -> (String, Option<String>) {
    let chosen = all.get(which % all.len().max(1));
    let stale = || {
        let k = STALE.get(which % 3).copied().unwrap_or("x");
        (format!("{k}\tr"), Some(k.to_string()))
    };
    match (kind, chosen) {
        (0..=14, Some(s)) => (format!("{}\tr", s.key), Some(s.key.clone())),
        (15..=24, Some(s)) => (format!("{}\tr", s.full), Some(s.full.clone())),
        (38, _) => ("no tab here".to_string(), None),
        (39, _) => (
            format!("{}\t  ", STALE.first().copied().unwrap_or("x")),
            None,
        ),
        _ => stale(),
    }
}

fn build_lines(all: &[Surv], picks: &[(u8, usize)]) -> Vec<(String, Option<String>)> {
    let mut built: Vec<(String, Option<String>)> = Vec::new();
    for (kind, which) in picks {
        let line = match (kind, built.last()) {
            (36 | 37, Some(last)) => last.clone(),
            _ => pick_line(all, *kind, *which),
        };
        let repeats = line.1.is_some() && built.iter().any(|b| b.1 == line.1);
        if !repeats || matches!(kind, 36 | 37) {
            built.push(line);
        }
    }
    built
}

fn reference(all: &[Surv], keys: &[Option<String>]) -> Triaged {
    let mut seen: Vec<&String> = Vec::new();
    for key in keys {
        let key = key.as_ref().ok_or("malformed")?;
        if seen.contains(&key) {
            return Err("duplicate".to_string());
        }
        seen.push(key);
    }
    let hits = |s: &Surv| {
        seen.iter()
            .filter(|k| ***k == s.full || ***k == s.key)
            .count()
    };
    let covers = |k: &String| all.iter().filter(|s| *k == s.full || *k == s.key).count();
    if seen.iter().any(|k| covers(k) > 1) || all.iter().any(|s| hits(s) > 1) {
        return Err("ambiguous or overlapping".to_string());
    }
    let untriaged = all
        .iter()
        .filter(|s| hits(s) == 0)
        .map(|s| s.key.clone())
        .collect();
    Ok((untriaged, all.iter().filter(|s| hits(s) == 1).count()))
}

proptest! {
    #![proptest_config(config(400, 31))]

    #[test]
    fn random_triage_matches_a_reference_that_counts_matches(
        all in survivors(),
        picks in prop::collection::vec((0..40u8, 0..8usize), 0..6),
    ) {
        let built = build_lines(&all, &picks);
        let text = lines_of(&built.iter().map(|(l, _)| l.clone()).collect::<Vec<_>>());
        let keys: Vec<Option<String>> = built.into_iter().map(|(_, k)| k).collect();
        let missed: Vec<String> = all.iter().map(|s| s.full.clone()).collect();
        let actual = triage(&text, &missed);
        let expected = reference(&all, &keys);
        prop_assert_eq!(actual.is_ok(), expected.is_ok(), "{:?} vs {:?}", actual, expected);
        if let (Ok(a), Ok(e)) = (actual, expected) {
            prop_assert_eq!(a, e);
        }
    }

    #[test]
    fn one_key_line_never_covers_two_survivors(
        all in survivors(),
        which in 0..8usize,
    ) {
        let Some(chosen) = all.get(which % all.len().max(1)) else {
            return Ok(());
        };
        let sharing = all.iter().filter(|s| s.key == chosen.key).count();
        let missed: Vec<String> = all.iter().map(|s| s.full.clone()).collect();
        let result = triage(&format!("{}\tr\n", chosen.key), &missed);
        if sharing >= 2 {
            prop_assert!(result.is_err(), "{} survivors share {}", sharing, chosen.key);
        } else {
            let left: Vec<String> =
                all.iter().filter(|s| s.key != chosen.key).map(|s| s.key.clone()).collect();
            prop_assert_eq!(result, Ok((left, 1)));
        }
    }
}
