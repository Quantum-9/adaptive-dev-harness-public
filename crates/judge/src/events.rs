use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::history::{self, Listing};
use crate::{Result, json};

const STATUS: &str = "unexpected status or diagnostic";

pub struct Run<'a> {
    pub code: Option<i32>,
    pub stdout: &'a [u8],
    pub stderr: &'a [u8],
}

fn ended_normally(stderr: &[u8], pair: &str, red: bool) -> bool {
    let accepted = if red {
        ["FAIL", "FAIL + LEAK"]
    } else {
        ["PASS", "LEAK"]
    };
    let text = String::from_utf8_lossy(stderr);
    let end = format!(" {pair}");
    let mut statuses = text
        .lines()
        .filter(|line| line.ends_with(&end))
        .filter_map(|line| line.trim_start_matches(' ').split_once(" ["))
        .map(|(status, _)| status)
        .filter(|s| s.starts_with(char::is_uppercase) && !s.contains(char::is_lowercase))
        .filter(|s| *s != "SLOW")
        .peekable();
    statuses.peek().is_some() && statuses.all(|s| accepted.contains(&s))
}

pub fn validate(run: &Run, suite: &Value, name: &str, red: bool) -> Result<()> {
    let id = json::string(suite, "binary-id")?;
    if run.code != Some(if red { 100 } else { 0 })
        || !ended_normally(run.stderr, &format!("{id} {name}"), red)
    {
        return Err(STATUS.into());
    }
    let events = String::from_utf8_lossy(run.stdout)
        .lines()
        .filter_map(|line| line.get(line.find("{\"type\":")?..))
        .map(|s| json::parse(s.as_bytes()))
        .collect::<Result<Vec<_>>>()?;
    let [start, running, result, end] = events.as_slice() else {
        return Err("missing or extra nextest events".into());
    };
    let expected = if red { "failed" } else { "ok" };
    let package = suite
        .get("package-name")
        .and_then(Value::as_str)
        .unwrap_or_else(|| id.split_once("::").map_or(id, |(p, _)| p));
    let binary = json::string(suite, "binary-name")?;
    let kind = json::string(suite, "kind")?;
    let key = format!("{package}::{binary}${name}");
    for (event, state) in [(start, "started"), (end, expected)] {
        let info = event.get("nextest").ok_or("missing suite metadata")?;
        if event["type"] != "suite"
            || event["event"] != state
            || info["crate"] != package
            || info["test_binary"] != binary
            || info["kind"] != kind
        {
            return Err("wrong nextest suite or outcome".into());
        }
    }
    for (event, state) in [(running, "started"), (result, expected)] {
        if event["type"] != "test"
            || event["name"] != key
            || event["event"] != state
            || event.get("reason").is_some()
        {
            return Err("wrong test, result or termination reason".into());
        }
    }
    if start["test_count"] != 1
        || end["failed"] != u8::from(red)
        || end["passed"] != u8::from(!red)
        || end["ignored"] != 0
    {
        return Err("inconsistent nextest totals".into());
    }
    Ok(())
}

pub fn failed_as_a_test(junit: &str, binary: &str, name: &str) -> Result<()> {
    let ours = |case: &&str| {
        let head = case.split_once('>').map_or("", |(head, _)| head);
        [("name", name), ("classname", binary)]
            .iter()
            .all(|(key, value)| format!(" {head}").contains(&format!(" {key}=\"{value}\"")))
    };
    let mut cases = junit.split("<testcase ").skip(1).filter(ours);
    let (Some(junit), None) = (cases.next(), cases.next()) else {
        return Err("no single result of the test in the JUnit report".into());
    };
    let mut failures = junit.split("<failure ").skip(1);
    let (Some(failure), None) = (failures.next(), failures.next()) else {
        return Err("no single failure in the JUnit report".into());
    };
    let kind = failure
        .split_once("type=\"")
        .and_then(|(_, tail)| tail.split_once('"'))
        .map_or("", |(kind, _)| kind);
    if !matches!(
        kind,
        "test failure with exit code 101" | "test failure with exit code 101 (leaked handles)"
    ) {
        return Err(format!("not a failed test: {kind}").into());
    }
    Ok(())
}

fn junit_config() -> Result<(String, PathBuf)> {
    let folder = std::env::current_dir()?.join("target/red-first");
    let (config, junit) = (folder.join("nextest.toml"), folder.join("junit.xml"));
    let path = Value::from(junit.to_str().ok_or("invalid report path")?);
    fs::write(&config, format!("[profile.default.junit]\npath = {path}\n"))?;
    if fs::exists(&junit)? {
        fs::remove_file(&junit)?;
    }
    Ok((format!("judge:{}", config.display()), junit))
}

pub(crate) fn check(dir: &Path, sha: &str, list: &Listing, pair: &str, red: bool) -> Result<()> {
    if !list.runnable.contains(pair) {
        return Err("not runnable".into());
    }
    let (id, name) = pair.split_once(' ').ok_or("invalid pair")?;
    let filter = format!("binary_id(={id}) & test(={name})");
    let (tool, junit) = junit_config()?;
    let out = history::cargo(
        dir,
        &[
            "nextest",
            "run",
            "--locked",
            "--workspace",
            "--no-fail-fast",
            "--retries",
            "0",
            "-E",
            &filter,
            "--tool-config-file",
            &tool,
            "--message-format",
            "libtest-json-plus",
            "--message-format-version",
            "0.1",
            "--color",
            "never",
            "--status-level",
            "pass",
            "--success-output",
            "never",
            "--failure-output",
            "never",
        ],
    )?;
    let mut log = OpenOptions::new()
        .append(true)
        .open(format!("target/red-first/{sha}.log"))?;
    writeln!(log, "{pair}: {}", out.status)?;
    log.write_all(&out.stdout)?;
    log.write_all(&out.stderr)?;
    let run = Run {
        code: out.status.code(),
        stdout: &out.stdout,
        stderr: &out.stderr,
    };
    validate(&run, list.suites.get(id).ok_or("missing suite")?, name, red).map_err(|e| {
        if e.to_string() == STATUS {
            format!("{STATUS}: {}", out.status).into()
        } else {
            e
        }
    })?;
    if red {
        failed_as_a_test(&fs::read_to_string(&junit).unwrap_or_default(), id, name)?;
    }
    Ok(())
}
