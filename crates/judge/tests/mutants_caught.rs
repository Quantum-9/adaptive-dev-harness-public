use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use judge::{Result, mutants::survey};
use serde_json::{Value, json};

static NEXT: AtomicUsize = AtomicUsize::new(0);
const VERSION: &str = "27.1.0";
const MUTANT: &str = "crates/judge/src/example.rs:10:5: replace example -> bool with true";

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn assert_unproven(phases: &Value) -> Result<()> {
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "judge-mutants-caught-{}-{next}",
        std::process::id()
    ));
    fs::create_dir(&dir)?;
    let scratch = Scratch(dir);
    let outcomes = json!({
        "cargo_mutants_version": VERSION,
        "end_time": "2026-12-14T10:00:00Z",
        "total_mutants": 1,
        "caught": 1,
        "missed": 0,
        "timeout": 0,
        "unviable": 0,
        "success": 0,
        "outcomes": [
            {"scenario": "Baseline", "summary": "Success"},
            {
                "scenario": {"Mutant": {"name": MUTANT}},
                "summary": "CaughtMutant",
                "phase_results": phases
            }
        ]
    });
    fs::write(
        scratch.0.join("mutants.json"),
        json!([{"name": MUTANT}]).to_string(),
    )?;
    fs::write(scratch.0.join("outcomes.json"), outcomes.to_string())?;
    fs::write(scratch.0.join("caught.txt"), format!("{MUTANT}\n"))?;
    for file in ["missed.txt", "timeout.txt", "unviable.txt"] {
        fs::write(scratch.0.join(file), "")?;
    }

    let result = survey(&scratch.0, 0, VERSION)?;
    assert_eq!(
        (result.counts, result.missed, result.unproven),
        (
            BTreeMap::from([
                ("caught", 1),
                ("missed", 0),
                ("timeout", 0),
                ("unviable", 0)
            ]),
            vec![],
            vec![MUTANT.to_owned()]
        )
    );
    Ok(())
}

#[test]
fn earlier_failure_followed_by_passing_test_is_unproven() -> Result<()> {
    assert_unproven(&json!([
        {"phase": "Test", "process_status": {"Failure": 100}},
        {"phase": "Test", "process_status": "Success"}
    ]))
}

#[test]
fn failure_with_an_extra_field_is_unproven() -> Result<()> {
    assert_unproven(&json!([
        {"phase": "Test", "process_status": {"Failure": 100, "extra": true}}
    ]))
}

#[test]
fn failure_with_a_text_code_is_unproven() -> Result<()> {
    assert_unproven(&json!([
        {"phase": "Test", "process_status": {"Failure": "100"}}
    ]))
}
