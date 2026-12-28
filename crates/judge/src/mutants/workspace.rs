use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File};
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::{Result, json};

#[derive(Debug)]
pub(super) struct Refusal {
    pub reason: String,
    pub logs: Vec<String>,
}

impl fmt::Display for Refusal {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.reason)
    }
}

impl std::error::Error for Refusal {}

pub(super) fn refuse<T>(reason: impl Into<String>, logs: &[&str]) -> Result<T> {
    Err(Box::new(Refusal {
        reason: reason.into(),
        logs: logs.iter().map(|log| (*log).to_owned()).collect(),
    }))
}

pub(super) fn tool(words: &[&str], log: &str, out: Option<&str>) -> Result<i32> {
    let log = File::create(log)?;
    let out = out.map_or_else(|| log.try_clone(), File::create)?;
    let status = Command::new("sh")
        .args([
            "-c",
            "exec 3>&2 2>/dev/null; (exec \"$@\" 2>&3 3>&-); exit",
            "sh",
        ])
        .args(words)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(log)
        .status()?;
    Ok(status.code().unwrap_or(-1))
}

pub(super) type Users = BTreeMap<String, BTreeSet<String>>;

fn list<'a>(value: &'a Value, name: &str) -> Result<&'a Vec<Value>> {
    let list = value.get(name).and_then(Value::as_array);
    Ok(list.ok_or_else(|| format!("cargo metadata: no {name}"))?)
}

fn reaching<'a>(package: &'a str, users: &BTreeMap<&'a str, Vec<&'a str>>) -> BTreeSet<&'a str> {
    let mut found = BTreeSet::new();
    let mut open = vec![package];
    while let Some(id) = open.pop() {
        if found.insert(id) {
            open.extend(users.get(id).into_iter().flatten());
        }
    }
    found.remove(package);
    found
}

fn read(metadata: &Value) -> Result<Users> {
    let mut members = BTreeSet::new();
    for member in list(metadata, "workspace_members")? {
        members.insert(member.as_str().ok_or("cargo metadata: invalid member")?);
    }
    let mut names = BTreeMap::new();
    for package in list(metadata, "packages")? {
        let id = json::string(package, "id")?;
        if members.contains(id) {
            names.insert(id, json::string(package, "name")?);
        }
    }
    let resolve = metadata
        .get("resolve")
        .ok_or("cargo metadata: no resolve")?;
    let mut users = BTreeMap::<&str, Vec<&str>>::new();
    for node in list(resolve, "nodes")? {
        let id = json::string(node, "id")?;
        for dependency in list(node, "deps")? {
            let used = json::string(dependency, "pkg")?;
            users.entry(used).or_default().push(id);
        }
    }
    Ok(names
        .iter()
        .map(|(id, name)| {
            let users = reaching(id, &users)
                .into_iter()
                .filter_map(|user| names.get(user).map(|name| (*name).to_owned()))
                .collect();
            ((*name).to_owned(), users)
        })
        .collect())
}

pub(super) fn users(folder: &str) -> Result<Users> {
    let out = format!("{folder}/metadata.json");
    let log = format!("{folder}/metadata.log");
    let words = ["cargo", "metadata", "--locked", "--format-version", "1"];
    let status = tool(&words, &log, Some(&out))?;
    let metadata = fs::read(&out)?;
    match json::parse(&metadata).and_then(|metadata| read(&metadata)) {
        Ok(users) if status == 0 => Ok(users),
        _ => refuse("could not read the packages", &[&log]),
    }
}
