use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};

use crate::{
    Result, events,
    history::{self, History, Listing},
    identity::{self, Map, Mode, Selections, Transition},
    json,
};

const REPORT: &str = "target/red-first/report.json";

fn report(os: &str, head: &str, results: &Map) -> Result<()> {
    let line = json!({"os":os,"head":head,"results":results}).to_string();
    fs::write(REPORT, format!("{line}\n"))?;
    if let Some(file) = env::var_os("GITHUB_OUTPUT").filter(|s| !s.is_empty()) {
        writeln!(
            OpenOptions::new().create(true).append(true).open(file)?,
            "{os}={line}"
        )?;
    }
    Ok(())
}

fn keys(range: &History, errors: &mut Vec<String>) -> Result<BTreeMap<String, Mode>> {
    let mut expected = BTreeMap::new();
    for sha in &range.commits {
        let message = history::message(sha)?;
        for (pair, mode) in identity::selections(sha, &message, errors) {
            expected.insert(format!("{sha} {pair}"), mode);
        }
    }
    Ok(expected)
}

fn misplaced(modes: &BTreeMap<String, Mode>, reports: [(&str, &str); 3]) -> Vec<String> {
    let mut errors = Vec::new();
    for (os, data) in reports {
        let value = json::parse(data.as_bytes()).unwrap_or(Value::Null);
        let outcome = |key: &str| value.get("results")?.get(key)?.as_str();
        for (key, mode) in modes {
            if *mode != Mode::Control && outcome(key) == Some("existing") {
                errors.push(format!("{os} missing or failed {key}"));
            }
        }
    }
    errors
}

pub fn combine(expected: &BTreeSet<String>, head: &str, reports: [(&str, &str); 3]) -> Vec<String> {
    let mut errors = Vec::new();
    let mut passed = BTreeSet::new();
    for (os, data) in reports {
        let value = json::parse(data.as_bytes()).unwrap_or(Value::Null);
        let Some(rows) = value.get("results").and_then(Value::as_object) else {
            errors.push(format!("{head} {os} missing or invalid report"));
            continue;
        };
        if value.get("head").and_then(Value::as_str) != Some(head)
            || value.get("os").and_then(Value::as_str) != Some(os)
            || value.as_object().is_none_or(|v| v.len() != 3)
            || rows.len() != expected.len()
        {
            errors.push(format!("{head} {os} inconsistent report"));
        }
        for key in expected {
            match rows.get(key).and_then(Value::as_str) {
                Some("pass") => {
                    passed.insert(key);
                }
                Some("not compiled" | "existing") => {}
                _ => errors.push(format!("{os} missing or failed {key}")),
            }
        }
    }
    for key in expected {
        if !passed.contains(key) {
            errors.push(format!("{key} no applicable runner passed"));
        }
    }
    errors
}

struct Selection {
    intro: String,
    original: String,
    current: String,
    compiled: bool,
    existing: bool,
}

fn introduction(
    change: &Transition<'_>,
    choices: &Selections,
    pending: &mut Vec<Selection>,
    errors: &mut Vec<String>,
) -> Result<()> {
    let Transition { sha, new, .. } = *change;
    if choices.is_empty() {
        return Ok(());
    }
    history::with_clone(sha, |dir| {
        for (pair, mode) in choices {
            let compiled = new.compiled.contains_key(pair);
            if compiled && let Err(e) = events::check(dir, sha, new, pair, *mode == Mode::Red) {
                errors.push(format!("{sha} invalid introduction {pair}: {e}"));
            }
            pending.push(Selection {
                intro: sha.to_owned(),
                original: pair.clone(),
                current: pair.clone(),
                compiled,
                existing: *mode == Mode::Control && change.existing(pair),
            });
        }
        Ok(())
    })
}

fn finish(
    os: &str,
    head: &str,
    list: &Listing,
    pending: &[Selection],
    errors: &mut Vec<String>,
) -> Result<()> {
    let mut results = Map::new();
    history::with_clone(head, |dir| {
        for item in pending {
            let key = format!("{} {}", item.intro, item.original);
            let pair = &item.current;
            let compiled = list.compiled.contains_key(pair);
            if item.compiled != compiled {
                errors.push(format!("{head} compiled only once {key} now {pair}"));
            } else if !compiled {
                writeln!(io::stdout(), "{os} {key} not compiled")?;
                results.insert(key, "not compiled".to_owned());
            } else if let Err(e) = events::check(dir, head, list, pair, false) {
                errors.push(format!("{head} invalid head {key} now {pair}: {e}"));
            } else {
                let outcome = if item.existing { "existing" } else { "pass" };
                results.insert(key, outcome.to_owned());
            }
        }
        Ok(())
    })?;
    if errors.is_empty() {
        report(os, head, &results)?;
    }
    Ok(())
}

fn runner() -> Result<String> {
    let name = env::var("RUNNER_OS").unwrap_or_else(|_| {
        if cfg!(windows) {
            "Windows"
        } else if cfg!(target_os = "macos") {
            "macOS"
        } else {
            "Linux"
        }
        .to_owned()
    });
    if !matches!(name.as_str(), "Linux" | "Windows" | "macOS") {
        return Err("invalid RUNNER_OS".into());
    }
    Ok(name)
}

fn verify(range: &History, head: &str, errors: &mut Vec<String>) -> Result<()> {
    let os = runner()?;
    fs::create_dir_all("target/red-first")?;
    if fs::exists(REPORT)? {
        fs::remove_file(REPORT)?;
    }
    let mut parent = &range.start;
    let mut old = history::listing("red-first", parent)?;
    let mut origins = old
        .compiled
        .keys()
        .map(|s| (s.clone(), s.clone()))
        .collect::<BTreeMap<_, _>>();
    let mut pending = Vec::<Selection>::new();
    for sha in &range.commits {
        let message = history::message(sha)?;
        let choices = identity::selections(sha, &message, errors);
        let new = history::listing("red-first", sha)?;
        let names = identity::read_renames(parent, sha, &old, &new).unwrap_or_else(|e| {
            errors.push(format!("{sha} {e}"));
            Map::new()
        });
        for item in &mut pending {
            if let Some(key) = names.get(&item.current) {
                item.current = key.clone();
            }
        }
        let change = Transition {
            sha,
            old: &old,
            new: &new,
            names: &names,
            origins: &origins,
        };
        let next = change.classify(
            &choices,
            |key| identity::witnessed(&range.start, key),
            errors,
        )?;
        introduction(&change, &choices, &mut pending, errors)?;
        origins = next;
        parent = sha;
        old = new;
    }
    finish(&os, head, &old, &pending, errors)
}

pub(crate) fn run(args: &[String]) -> Result<u8> {
    let combine_args = args.first().is_some_and(|s| s == "--combine");
    let range = History::read(
        "red-first",
        if combine_args {
            args.get(1..).ok_or("missing base")?
        } else {
            args
        },
    )?;
    let head = history::revision("HEAD")?.ok_or("missing HEAD")?;
    let mut errors = Vec::new();
    if combine_args {
        let modes = keys(&range, &mut errors)?;
        let expected = modes.keys().cloned().collect();
        let [linux, windows, macos] = ["RED_LINUX", "RED_WINDOWS", "RED_MACOS"]
            .map(|name| env::var(name).unwrap_or_default());
        let reports = [("Linux", &*linux), ("Windows", &windows), ("macOS", &macos)];
        errors.extend(misplaced(&modes, reports));
        errors.extend(combine(&expected, &head, reports));
    } else if let Err(e) = verify(&range, &head, &mut errors) {
        let msg = e.to_string();
        if !msg.contains("test-list-failed") || msg.contains("git failed:") {
            return Err(e);
        }
        errors.push(msg);
    }
    if errors.is_empty() {
        writeln!(io::stdout(), "pass red-first")?;
        Ok(0)
    } else {
        for message in &errors {
            writeln!(io::stderr(), "red-first: {message}")?;
        }
        writeln!(io::stderr(), "FAIL red-first: {} problems", errors.len())?;
        Ok(1)
    }
}
