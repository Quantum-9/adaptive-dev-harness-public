#[cfg(kani)]
mod proofs;

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use serde_json::Value;

use crate::history::{blob_bytes, changes, git, patch};
use crate::{Result, json};

const TRIAGE: &str = ".config/mutants-triage.txt";
const LISTS: [(&str, &str); 4] = [
    ("CaughtMutant", "caught"),
    ("MissedMutant", "missed"),
    ("Timeout", "timeout"),
    ("Unviable", "unviable"),
];

pub struct Survey {
    pub counts: BTreeMap<&'static str, usize>,
    pub missed: Vec<String>,
    pub unproven: Vec<String>,
}

fn pinned(pins: &str) -> Result<String> {
    let text = fs::read_to_string(pins)?;
    let mut versions = text.lines().filter_map(|line| {
        let mut fields = line.split(' ').filter(|f| !f.is_empty());
        (fields.next() == Some("cargo-mutants"))
            .then(|| fields.next())
            .flatten()
    });
    let version = versions.next().ok_or("no cargo-mutants pin")?;
    if versions.any(|other| other != version) {
        return Err("cargo-mutants pins disagree".into());
    }
    Ok(version.to_owned())
}

fn lines(path: &Path) -> std::result::Result<Vec<String>, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok(text.lines().map(str::to_owned).collect())
}

fn object(path: &Path) -> std::result::Result<Value, String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    json::parse(&bytes).map_err(|e| format!("malformed {}: {e}", path.display()))
}

fn count(outcomes: &Value, key: &str) -> std::result::Result<usize, String> {
    outcomes
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| format!("outcomes.json: invalid {key}"))
}

fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}

fn test_failed(entry: &Value) -> bool {
    entry
        .get("phase_results")
        .and_then(Value::as_array)
        .and_then(|phases| phases.last())
        .is_some_and(|last| {
            last.get("phase").and_then(Value::as_str) == Some("Test")
                && last.get("process_status") == Some(&serde_json::json!({"Failure": 100}))
        })
}

type Results = (BTreeMap<&'static str, Vec<String>>, Vec<String>);

fn results(outcomes: &Value) -> std::result::Result<Results, String> {
    let list = outcomes
        .get("outcomes")
        .and_then(Value::as_array)
        .ok_or("outcomes.json: invalid outcomes")?;
    let mut baselines = 0_usize;
    let mut by_summary = BTreeMap::<&'static str, Vec<String>>::new();
    let mut unproven = Vec::new();
    for entry in list {
        let summary = json::string(entry, "summary").map_err(|e| format!("outcomes.json: {e}"))?;
        let scenario = entry
            .get("scenario")
            .ok_or("outcomes.json: missing scenario")?;
        if scenario.as_str() == Some("Baseline") {
            if summary != "Success" {
                return Err("baseline failed".into());
            }
            baselines = baselines.saturating_add(1);
            continue;
        }
        let name = scenario
            .get("Mutant")
            .and_then(|m| m.get("name"))
            .and_then(Value::as_str)
            .ok_or("outcomes.json: unknown scenario")?;
        let (kind, _) = LISTS
            .iter()
            .find(|(kind, _)| *kind == summary)
            .ok_or_else(|| format!("outcomes.json: unexpected summary {summary}"))?;
        if *kind == "CaughtMutant" && !test_failed(entry) {
            unproven.push(name.to_owned());
        }
        by_summary.entry(kind).or_default().push(name.to_owned());
    }
    if baselines != 1 {
        return Err("outcomes.json: expected one successful baseline".into());
    }
    Ok((by_summary, unproven))
}

fn expected_status(timeouts: usize, misses: usize) -> u8 {
    if timeouts > 0 {
        3
    } else if misses > 0 {
        2
    } else {
        0
    }
}

pub fn survey(out: &Path, status: u8, version: &str) -> std::result::Result<Survey, String> {
    let inventory = object(&out.join("mutants.json"))?;
    let inventory = inventory
        .as_array()
        .ok_or("mutants.json: not an array")?
        .iter()
        .map(|m| {
            json::string(m, "name")
                .map(str::to_owned)
                .map_err(|e| format!("mutants.json: {e}"))
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let outcomes = object(&out.join("outcomes.json"))?;
    if outcomes
        .get("cargo_mutants_version")
        .and_then(Value::as_str)
        != Some(version)
    {
        return Err(format!(
            "outcomes.json: cargo_mutants_version is not {version}"
        ));
    }
    if outcomes.get("end_time").is_none_or(Value::is_null) {
        return Err("outcomes.json: run did not finish".into());
    }
    if count(&outcomes, "total_mutants")? != inventory.len() || count(&outcomes, "success")? != 0 {
        return Err("outcomes.json: totals disagree with mutants.json".into());
    }
    let (mut by_summary, unproven) = results(&outcomes)?;
    if sorted(by_summary.values().flatten().cloned().collect()) != sorted(inventory) {
        return Err("outcomes.json: results do not match mutants.json one to one".into());
    }
    let mut counts = BTreeMap::new();
    let mut missed = Vec::new();
    for (kind, file) in LISTS {
        let names = by_summary.remove(kind).unwrap_or_default();
        let listed = lines(&out.join(format!("{file}.txt")))?;
        if count(&outcomes, file)? != names.len() || sorted(listed.clone()) != sorted(names) {
            return Err(format!("{file}.txt disagrees with outcomes.json"));
        }
        counts.insert(file, listed.len());
        if file == "missed" {
            missed = listed;
        }
    }
    let timeouts = counts.get("timeout").copied().unwrap_or_default();
    let expected = expected_status(timeouts, missed.len());
    if expected != status {
        return Err(format!(
            "exit status {status} contradicts the outcomes (expected {expected})"
        ));
    }
    Ok(Survey {
        counts,
        missed,
        unproven,
    })
}

#[must_use]
pub fn key(line: &str) -> String {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    for (start, _) in line.match_indices(':') {
        let (path, rest) = line.split_at(start);
        let mut parts = rest.splitn(4, ':').skip(1);
        if let (Some(row), Some(col), Some(tail)) = (parts.next(), parts.next(), parts.next())
            && digits(row)
            && digits(col)
            && tail.starts_with(' ')
        {
            return format!("{path}:{tail}");
        }
    }
    line.to_owned()
}

pub fn triage(text: &str, missed: &[String]) -> std::result::Result<(Vec<String>, usize), String> {
    let mut seen = Vec::<&str>::new();
    let mut hits = vec![Vec::<usize>::new(); missed.len()];
    for (index, line) in text.lines().enumerate() {
        let number = index.saturating_add(1);
        let mut fields = line.split('\t');
        let (Some(k), Some(reason), None) = (fields.next(), fields.next(), fields.next()) else {
            return Err(format!("triage line {number} malformed"));
        };
        if k.is_empty() || reason.trim().is_empty() || seen.contains(&k) {
            return Err(format!("triage line {number} malformed"));
        }
        seen.push(k);
        let matches: Vec<usize> = missed
            .iter()
            .enumerate()
            .filter(|(_, m)| m.as_str() == k || key(m) == k)
            .map(|(i, _)| i)
            .collect();
        if matches.len() > 1 {
            let places: Vec<&str> = matches
                .iter()
                .filter_map(|i| missed.get(*i).map(String::as_str))
                .collect();
            return Err(format!(
                "triage line {number} ambiguous: matches {}",
                places.join(", ")
            ));
        }
        for i in matches {
            if let Some(slot) = hits.get_mut(i) {
                slot.push(number);
            }
        }
    }
    let mut untriaged = Vec::new();
    let mut triaged = 0_usize;
    for (survivor, lines) in missed.iter().zip(&hits) {
        match lines.as_slice() {
            [] => untriaged.push(key(survivor)),
            [_] => triaged = triaged.saturating_add(1),
            [first, ..] => {
                return Err(format!(
                    "triage lines overlap from line {first} on {survivor}"
                ));
            }
        }
    }
    Ok((untriaged, triaged))
}

fn fail(reason: &str, log: &Path) -> Result<u8> {
    let mut err = io::stderr();
    writeln!(err, "FAIL mutants: {reason}")?;
    let text = fs::read(log).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let all: Vec<&str> = text.lines().collect();
    writeln!(err, "last 40 lines of {}:", log.display())?;
    for line in all.iter().skip(all.len().saturating_sub(40)) {
        writeln!(err, "{line}")?;
    }
    Ok(1)
}

const PROOFS_ONLY: &[u8] = b"#![cfg(kani)]";

fn holds_only_proofs(sha: &str, path: &str) -> Result<bool> {
    if !git(&["ls-tree", sha, "--", path])?.starts_with("100") {
        return Ok(false);
    }
    let text = blob_bytes(sha, path)?;
    let first = text.split(|byte| *byte == b'\n').next().unwrap_or_default();
    Ok(first.strip_suffix(b"\r").unwrap_or(first) == PROOFS_ONLY)
}

fn judged(base: &str) -> Result<Vec<u8>> {
    let start = git(&["merge-base", "--", base, "HEAD"])?;
    let start = start.trim();
    let mut pathspecs = vec!["*.rs".to_owned()];
    for (path, status) in changes(start, "HEAD")? {
        if status != "D"
            && Path::new(&path).extension().is_some_and(|end| end == "rs")
            && holds_only_proofs("HEAD", &path)?
            && (status == "A" || holds_only_proofs(start, &path)?)
        {
            pathspecs.push(format!(":(top,literal,exclude){path}"));
        }
    }
    let pathspecs: Vec<&str> = pathspecs.iter().map(String::as_str).collect();
    patch(&["-U3", "--full-index"], start, "HEAD", &pathspecs)
}

pub(crate) fn diff(args: &[String]) -> Result<u8> {
    let [base] = args else {
        return Err("mutants: expected one base revision".into());
    };
    let diff = judged(base).map_err(|e| format!("mutants: {e}"))?;
    io::stdout().write_all(&diff)?;
    Ok(0)
}

pub(crate) fn run(args: &[String]) -> Result<u8> {
    let [dir, status, pins] = args else {
        return Err("mutants: expected RUN STATUS PINS".into());
    };
    let dir = Path::new(dir);
    let log = dir.join("mutants.log");
    let status: u8 = match status.parse() {
        Ok(code @ (0 | 2 | 3)) => code,
        Ok(4) => return fail("baseline failed", &log),
        _ => return fail(&format!("could not run (exit {status})"), &log),
    };
    let survey = match survey(&dir.join("mutants.out"), status, &pinned(pins)?) {
        Ok(survey) => survey,
        Err(reason) => return fail(&reason, &log),
    };
    if !survey.unproven.is_empty() {
        let mut out = io::stdout();
        for name in &survey.unproven {
            writeln!(out, "mutants: caught without a failed test: {name}")?;
        }
        let reason = format!(
            "{} mutants caught without a failed test",
            survey.unproven.len()
        );
        return fail(&reason, &log);
    }
    let text = match fs::read_to_string(TRIAGE) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        read => read.map_err(|e| format!("cannot read {TRIAGE}: {e}")),
    };
    let (untriaged, triaged) = match text.and_then(|text| triage(&text, &survey.missed)) {
        Ok(found) => found,
        Err(reason) => {
            writeln!(io::stderr(), "mutants: {reason}")?;
            return Ok(1);
        }
    };
    let n = |k: &str| survey.counts.get(k).copied().unwrap_or_default();
    if untriaged.is_empty() {
        writeln!(
            io::stdout(),
            "pass mutants: {} caught, {} timeouts, {} unviable, {triaged} triaged",
            n("caught"),
            n("timeout"),
            n("unviable")
        )?;
        return Ok(0);
    }
    let mut out = io::stdout();
    for survivor in &untriaged {
        writeln!(out, "mutants: untriaged: {survivor}")?;
    }
    writeln!(
        io::stderr(),
        "FAIL mutants: {} untriaged survivors",
        untriaged.len()
    )?;
    Ok(1)
}
