#[cfg(kani)]
mod proofs;

use std::collections::BTreeMap;
use std::io::{self, Write};

use crate::Result;
use crate::history::{self, Listing};

pub type Map = BTreeMap<String, String>;

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum Mode {
    Red,
    Control,
    Availability,
}

pub type Selections = BTreeMap<String, Mode>;

fn valid_field(field: &str) -> bool {
    !field.is_empty()
        && field
            .chars()
            .all(|c| c.is_alphanumeric() || "_-.:#".contains(c))
}

fn valid_component(component: &str) -> bool {
    !component.is_empty()
        && !component.starts_with('-')
        && component
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn valid(pair: &str) -> bool {
    let Some((id, name)) = pair.split_once(' ') else {
        return false;
    };
    valid_field(name)
        && match id.split_once("::bin/") {
            Some((package, target)) => valid_component(package) && valid_component(target),
            None => valid_field(id),
        }
}

fn explained(text: &str) -> Option<&str> {
    text.split_once(" — ")
        .filter(|(_, why)| !why.trim().is_empty())
        .map(|(key, _)| key)
}

pub fn selections(sha: &str, message: &str, errors: &mut Vec<String>) -> Selections {
    let mut result = Selections::new();
    for line in message.lines() {
        let (mode, pair) = if line.starts_with("Red:") {
            (Mode::Red, line.strip_prefix("Red: "))
        } else if line == "Why: control" || line.starts_with("Why: control ") {
            (
                Mode::Control,
                line.strip_prefix("Why: control ").and_then(explained),
            )
        } else if line == "Why: availability" || line.starts_with("Why: availability ") {
            (
                Mode::Availability,
                line.strip_prefix("Why: availability ").and_then(explained),
            )
        } else {
            continue;
        };
        if let Some(key) = pair.filter(|s| valid(s)) {
            if result.insert(key.to_owned(), mode).is_some() {
                errors.push(format!("{sha} conflicting or duplicate selection {key}"));
            }
        } else {
            errors.push(format!("{sha} malformed marker {line}"));
        }
    }
    result
}

pub fn renames(
    message: &str,
    paths: &BTreeMap<String, String>,
    old: &Listing,
    new: &Listing,
) -> Result<Map> {
    let mut result = Map::new();
    for d in history::declarations(message) {
        if d.kind != "test-removed" {
            continue;
        }
        let Some((from, tail)) = d.reason.split_once(" — rename to ") else {
            continue;
        };
        let to = explained(tail)
            .filter(|s| valid(s))
            .ok_or_else(|| format!("invalid rename {from} {tail}"))?;
        if !valid(from)
            || !paths.contains_key(d.path)
            || result.contains_key(from)
            || result.values().any(|s| s == to)
        {
            return Err(format!("ambiguous or invalid rename {from} to {to}").into());
        }
        let present = |list: &Listing, key: &str| list.compiled.contains_key(key);
        if !present(old, from) && !present(new, to) && !present(old, to) && !present(new, from) {
            continue;
        }
        if !present(old, from) || present(old, to) || present(new, from) || !present(new, to) {
            return Err(format!("unmatched rename {from} to {to}").into());
        }
        result.insert(from.to_owned(), to.to_owned());
    }
    Ok(result)
}

pub(crate) fn read_renames(parent: &str, sha: &str, old: &Listing, new: &Listing) -> Result<Map> {
    let message = history::message(sha)?;
    let paths = history::changes(parent, sha);
    renames(&message, paths.as_ref().unwrap_or(&Map::new()), old, new)
        .map_err(|e| paths.err().unwrap_or(e))
}

#[must_use]
pub fn previous<'a>(names: &'a Map, pair: &'a str) -> &'a str {
    names
        .iter()
        .find(|(_, to)| *to == pair)
        .map_or(pair, |(from, _)| from)
}

pub(crate) fn witnessed(base: &str, identity: &str) -> Result<bool> {
    let history = history::git(&["rev-list", "--first-parent", base])?;
    let mut commits = history.lines();
    let mut sha = commits.next().ok_or("base history missing")?;
    let mut current = history::listing("red-first", sha)?;
    let mut key = identity.to_owned();
    loop {
        if current.runnable.contains(&key) {
            writeln!(io::stdout(), "availability witness {sha} {key}")?;
            return Ok(true);
        }
        if !current.compiled.contains_key(&key) {
            return Ok(false);
        }
        let Some(parent) = commits.next() else {
            return Ok(false);
        };
        let prior = history::listing("red-first", parent)?;
        let names = read_renames(parent, sha, &prior, &current)?;
        key = previous(&names, &key).to_owned();
        current = prior;
        sha = parent;
    }
}

fn acceptable(mode: Option<Mode>, added: bool, existing: bool, witness: bool) -> bool {
    match mode {
        Some(Mode::Availability) => added && existing && witness,
        Some(Mode::Control) => added && !existing,
        Some(Mode::Red) => true,
        None => !added,
    }
}

pub struct Transition<'a> {
    pub sha: &'a str,
    pub old: &'a Listing,
    pub new: &'a Listing,
    pub names: &'a Map,
    pub origins: &'a Map,
}

impl Transition<'_> {
    #[must_use]
    pub(crate) fn existing(&self, pair: &str) -> bool {
        self.old.runnable.contains(previous(self.names, pair))
    }

    pub fn classify(
        &self,
        choices: &Selections,
        witnessed: impl Fn(&str) -> Result<bool>,
        errors: &mut Vec<String>,
    ) -> Result<Map> {
        let mut origins = Map::new();
        for pair in self.new.compiled.keys() {
            let prior = previous(self.names, pair);
            let origin = self.origins.get(prior);
            if let Some(key) = origin {
                origins.insert(pair.clone(), key.clone());
            }
            let added = self.new.runnable.contains(pair) && !self.old.runnable.contains(prior);
            let existing = self.old.compiled.contains_key(prior);
            let mode = choices.get(pair).copied();
            let witness = match origin {
                Some(key) if mode == Some(Mode::Availability) && added && existing => {
                    witnessed(key)?
                }
                _ => false,
            };
            let known = mode == Some(Mode::Control) && self.existing(pair);
            if !known && !acceptable(mode, added, existing, witness) {
                errors.push(format!(
                    "{} missing Red: or invalid classification {pair}",
                    self.sha
                ));
            }
        }
        Ok(origins)
    }
}
