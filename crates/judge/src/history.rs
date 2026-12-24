use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{Result, json};

fn run_git(args: &[&str]) -> Result<Output> {
    let mut command = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(name);
        }
    }
    Ok(command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_GRAFT_FILE", "/dev/null/none")
        .args(["-c", "core.attributesFile=/dev/null"])
        .args(["-c", "core.quotePath=false"])
        .args(["-c", "diff.suppressBlankEmpty=false"])
        .args(args)
        .output()?)
}

fn git_bytes(args: &[&str]) -> Result<Vec<u8>> {
    let result = run_git(args)?;
    if !result.status.success() {
        return Err(format!("git failed: {}", args.first().ok_or("missing command")?).into());
    }
    Ok(result.stdout)
}

pub(crate) fn git(args: &[&str]) -> Result<String> {
    Ok(String::from_utf8(git_bytes(args)?)?)
}

pub(crate) fn revision(name: &str) -> Result<Option<String>> {
    if name.is_empty() || name.starts_with('-') {
        return Ok(None);
    }
    let find = |object: &str| {
        run_git(&[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            object,
        ])
    };
    let found = find(&format!("{name}^{{commit}}"))?;
    let failed = Err(format!("git failed: rev-parse {name}").into());
    match found.status.code() {
        Some(0) => Ok(Some(String::from_utf8(found.stdout)?.trim().to_owned())),
        Some(1) => {
            let named = find(name)?;
            let id = String::from_utf8(named.stdout)?;
            let missing =
                named.status.success() && !find(&format!("{}^{{}}", id.trim()))?.status.success();
            if missing { failed } else { Ok(None) }
        }
        _ => failed,
    }
}

pub(crate) struct History {
    pub base: String,
    pub start: String,
    pub commits: Vec<String>,
}

impl History {
    pub fn read(check: &str, args: &[String]) -> Result<Self> {
        let bad = || format!("{check}: expected one base revision");
        let [name] = args else {
            return Err(bad().into());
        };
        let base = revision(name)
            .map_err(|e| format!("{check}: {e}"))?
            .ok_or_else(bad)?;
        let start = git(&["merge-base", &base, "HEAD"])?.trim().to_owned();
        let mut commits = Vec::new();
        let lines = git(&[
            "rev-list",
            "--reverse",
            "--parents",
            &format!("{start}..HEAD"),
        ])?;
        for line in lines.lines() {
            let fields: Vec<_> = line.split_whitespace().collect();
            let [sha, parent] = fields.as_slice() else {
                return Err(format!("{check}: merge or ambiguous history {line}").into());
            };
            if *parent != commits.last().unwrap_or(&start) {
                return Err(format!("{check}: ambiguous history {line}").into());
            }
            commits.push((*sha).to_string());
        }
        Ok(Self {
            base,
            start,
            commits,
        })
    }
}

pub(crate) fn changes(parent: &str, sha: &str) -> Result<BTreeMap<String, String>> {
    let raw = git(&[
        "diff-tree",
        "-r",
        "-z",
        "--no-renames",
        "--ignore-submodules=none",
        "--name-status",
        parent,
        sha,
        "--",
    ])?;
    let mut fields = raw.split_terminator('\0');
    let mut paths = BTreeMap::new();
    while let Some(status) = fields.next() {
        let path = fields.next().ok_or("missing diff path")?;
        if path.contains(['\n', '\r']) || !matches!(status, "A" | "D" | "M" | "T") {
            return Err("unsupported Git change".into());
        }
        paths.insert(path.to_owned(), status.to_owned());
    }
    Ok(paths)
}

pub(crate) fn patch(options: &[&str], old: &str, new: &str, pathspecs: &[&str]) -> Result<Vec<u8>> {
    let fixed = [
        "diff-tree",
        "-r",
        "-p",
        "--no-renames",
        "--ignore-submodules=none",
        "--no-ext-diff",
        "--no-textconv",
        "--text",
        "--no-color",
        "--inter-hunk-context=0",
        "--diff-algorithm=myers",
        "--indent-heuristic",
    ];
    git_bytes(&[&fixed, options, &[old, new, "--"], pathspecs].concat())
}

pub(crate) fn message(sha: &str) -> Result<String> {
    let bytes = git_bytes(&["cat-file", "commit", sha])?;
    let commit = String::from_utf8_lossy(&bytes);
    let (_, message) = commit.split_once("\n\n").ok_or("commit without message")?;
    Ok(message.to_owned())
}

pub(crate) fn blob(sha: &str, path: &str) -> Result<Vec<u8>> {
    git_bytes(&["cat-file", "blob", &format!("{sha}:{path}")])
}

pub struct Declaration<'a> {
    pub kind: &'a str,
    pub path: &'a str,
    pub reason: &'a str,
}

#[must_use]
pub fn declarations(message: &str) -> Vec<Declaration<'_>> {
    message
        .lines()
        .filter_map(|line| {
            let (kind, tail) = line.strip_prefix("Audit: ")?.split_once(' ')?;
            let (path, reason) = tail.split_once(" — ")?;
            (!reason.trim().is_empty()).then_some(Declaration { kind, path, reason })
        })
        .collect()
}

pub(crate) fn with_clone<T>(sha: &str, work: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let dir = std::env::temp_dir().join(format!("j{}-{nonce:x}", std::process::id()));
    fs::create_dir(&dir)?;
    let result = (|| {
        let path = dir.to_str().ok_or("invalid temporary path")?;
        git(&[
            "clone",
            "--template=",
            "--no-checkout",
            "--shared",
            "--quiet",
            ".",
            path,
        ])?;
        for (command, mode) in [("checkout", "--detach"), ("reset", "--hard")] {
            let done = run_git(&["-C", path, command, "--quiet", mode, sha])?;
            if !done.status.success() {
                return Err("git failed: checkout".into());
            }
        }
        work(&dir)
    })();
    fs::remove_dir_all(&dir)?;
    result
}

pub(crate) fn cargo(dir: &Path, args: &[&str]) -> Result<Output> {
    let target = std::env::current_dir()?.join("target/history");
    let out = Command::new("sh")
        .args(["-c", "exec cargo \"$@\"", "cargo"])
        .args(args)
        .current_dir(dir)
        .env("CARGO_TARGET_DIR", target)
        .env("NEXTEST_EXPERIMENTAL_LIBTEST_JSON", "1")
        .output()?;
    Ok(out)
}

#[derive(Default)]
pub struct Listing {
    pub suites: BTreeMap<String, serde_json::Value>,
    pub compiled: BTreeMap<String, bool>,
    pub runnable: BTreeSet<String>,
}

pub fn decode(json: &[u8], full: bool) -> Result<Listing> {
    let value = json::parse(json)?;
    let suites = value
        .get("rust-suites")
        .and_then(serde_json::Value::as_object)
        .ok_or("missing suites")?;
    let mut result = Listing::default();
    let mut ids = BTreeSet::new();
    for suite in suites.values() {
        let id = json::string(suite, "binary-id")?;
        if id.is_empty() || !ids.insert(id) {
            return Err("missing or duplicate binary ID".into());
        }
        match json::string(suite, "status")? {
            "listed" => {}
            "skipped-default-filter" if !full => continue,
            _ => return Err("invalid suite status".into()),
        }
        let mut metadata = suite.clone();
        if let Some(fields) = metadata.as_object_mut() {
            fields.remove("testcases");
        }
        result.suites.insert(id.to_owned(), metadata);
        let tests = suite
            .get("testcases")
            .and_then(serde_json::Value::as_object)
            .ok_or("missing cases")?;
        for (name, case) in tests {
            let pair = format!("{id} {name}");
            let ignored = case
                .get("ignored")
                .and_then(serde_json::Value::as_bool)
                .ok_or("invalid ignored")?;
            if name.is_empty() || result.compiled.insert(pair.clone(), ignored).is_some() {
                return Err("missing or duplicate test identity".into());
            }
            match case
                .pointer("/filter-match/status")
                .and_then(serde_json::Value::as_str)
            {
                Some("matches") if !ignored => {
                    result.runnable.insert(pair);
                }
                Some("matches" | "mismatch") => {}
                _ => return Err("invalid filter status".into()),
            }
        }
    }
    Ok(result)
}

pub(crate) fn listing(check: &str, sha: &str) -> Result<Listing> {
    let log = PathBuf::from("target")
        .join(check)
        .join(format!("{sha}.log"));
    with_clone(sha, |dir| {
        let mut args = vec![
            "nextest",
            "list",
            "--locked",
            "--workspace",
            "--message-format",
            "json",
        ];
        let mut lists = Vec::new();
        for full in [false, true] {
            if full {
                args.extend(["--ignore-default-filter", "--run-ignored", "all"]);
            }
            let out = cargo(dir, &args)?;
            fs::write(&log, &out.stderr)?;
            if !out.status.success() {
                return Err(format!("cargo nextest list {}", out.status).into());
            }
            lists.push(decode(&out.stdout, full)?);
        }
        let mut all = lists.pop().ok_or("no inventory")?;
        let normal = lists.pop().ok_or("no default listing")?;
        if normal
            .compiled
            .iter()
            .any(|(pair, v)| all.compiled.get(pair) != Some(v))
        {
            return Err("inconsistent inventory".into());
        }
        all.runnable = normal.runnable;
        Ok(all)
    })
    .map_err(|e| format!("{check}: test-list-failed {sha} ({e}) {}", log.display()).into())
}
