use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use toml::Table;

#[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Violation {
    Inheritance(String),
    Forbid,
    Size { actual: usize, cap: usize },
    Unlisted(String, String),
    Stale(String, String),
}

#[derive(Debug, Eq, PartialEq)]
pub enum FitnessError {
    Config(usize),
    Unsupported(String),
    Input(String),
}

type Edge = (String, String);
type Checked<T> = Result<T, FitnessError>;

struct Rules {
    cap: usize,
    edges: BTreeSet<Edge>,
}

impl From<std::io::Error> for FitnessError {
    fn from(error: std::io::Error) -> Self {
        Self::Input(error.to_string())
    }
}

fn rules(root: &Path) -> Checked<Rules> {
    let text = fs::read_to_string(root.join(".config/fitness.txt"))?;
    let mut cap = None;
    let mut edges = BTreeSet::new();
    for (index, line) in text.lines().enumerate() {
        let invalid = || FitnessError::Config(index + 1);
        let fields: Vec<_> = line.split(' ').collect();
        if fields
            .iter()
            .any(|s| s.is_empty() || s.contains(char::is_whitespace))
        {
            return Err(invalid());
        }
        match fields.as_slice() {
            ["cap", "harness-os", n] if cap.is_none() && n.bytes().all(|b| b.is_ascii_digit()) => {
                cap = Some(n.parse().ok().filter(|v| *v > 0).ok_or_else(invalid)?);
            }
            ["edge", from, to] if edges.insert(((*from).into(), (*to).into())) => {}
            _ => return Err(invalid()),
        }
    }
    Ok(Rules {
        cap: cap.ok_or(FitnessError::Config(0))?,
        edges,
    })
}

fn metadata(root: &Path) -> Checked<Value> {
    let run = Command::new("cargo")
        .current_dir(root)
        .args([
            "metadata",
            "--locked",
            "--format-version",
            "1",
            "--all-features",
        ])
        .output()?;
    if !run.status.success() {
        return Err(FitnessError::Input(
            String::from_utf8_lossy(&run.stderr).into_owned(),
        ));
    }
    serde_json::from_slice(&run.stdout).map_err(|e| FitnessError::Input(e.to_string()))
}

fn invalid(field: &str) -> FitnessError {
    FitnessError::Input(format!("invalid cargo metadata: {field}"))
}

fn items<'a>(v: &'a Value, key: &str) -> Checked<&'a Vec<Value>> {
    v.get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| invalid(key))
}

fn field<'a>(v: &'a Value, key: &str) -> Checked<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(key))
}

fn by_id<'a>(v: &'a Value, key: &str) -> Checked<BTreeMap<&'a str, &'a Value>> {
    let mut entries = BTreeMap::new();
    for entry in items(v, key)? {
        if entries.insert(field(entry, "id")?, entry).is_some() {
            return Err(invalid(key));
        }
    }
    Ok(entries)
}

struct Member<'a> {
    name: &'a str,
    path: PathBuf,
}

fn members<'a>(root: &Path, data: &'a Value) -> Checked<BTreeMap<&'a str, Member<'a>>> {
    if Path::new(field(data, "workspace_root")?).canonicalize()? != root {
        return Err(invalid("workspace_root"));
    }
    let packages = by_id(data, "packages")?;
    let mut members = BTreeMap::new();
    let mut names = BTreeSet::new();
    for id in items(data, "workspace_members")? {
        let id = id.as_str().ok_or_else(|| invalid("workspace_members"))?;
        let package = packages.get(id).ok_or_else(|| invalid("packages"))?;
        let name = field(package, "name")?;
        let path = Path::new(field(package, "manifest_path")?).canonicalize()?;
        if !path.starts_with(root) || path == root.join("Cargo.toml") || !names.insert(name) {
            return Err(FitnessError::Unsupported(format!(
                "member {name}: {}",
                path.display()
            )));
        }
        members.insert(id, Member { name, path });
    }
    for (id, package) in &packages {
        let source = package.get("source").ok_or_else(|| invalid("source"))?;
        if source.is_null() && !members.contains_key(id) {
            return Err(FitnessError::Unsupported(format!(
                "non-member path package {}: {}",
                field(package, "name")?,
                field(package, "manifest_path")?
            )));
        }
    }
    Ok(members)
}

fn dependencies(data: &Value, members: &BTreeMap<&str, Member>) -> Checked<BTreeSet<Edge>> {
    let nodes = by_id(
        data.get("resolve").ok_or_else(|| invalid("resolve"))?,
        "nodes",
    )?;
    let mut edges = BTreeSet::new();
    for (id, member) in members {
        let node = nodes.get(id).ok_or_else(|| invalid("nodes"))?;
        for dep in items(node, "deps")? {
            let target = field(dep, "pkg")?;
            if !nodes.contains_key(target) {
                return Err(invalid("pkg"));
            }
            if let Some(to) = members.get(target) {
                edges.insert((member.name.into(), to.name.into()));
            }
        }
    }
    Ok(edges)
}

fn manifest(path: &Path) -> Checked<Table> {
    fs::read_to_string(path)?
        .parse()
        .map_err(|e| FitnessError::Input(format!("{}: {e}", path.display())))
}

fn forbids_unsafe(table: &Table) -> bool {
    let setting = table
        .get("workspace")
        .and_then(|v| v.get("lints"))
        .and_then(|v| v.get("rust"))
        .and_then(|v| v.get("unsafe_code"));
    setting.is_some_and(|v| v.get("level").unwrap_or(v).as_str() == Some("forbid"))
}

fn source_size(dir: &Path) -> Checked<usize> {
    let mut count = 0usize;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        let lines = if kind.is_dir() {
            source_size(&path)?
        } else if !kind.is_file() {
            return Err(FitnessError::Unsupported(path.display().to_string()));
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            fs::read_to_string(path)?
                .lines()
                .filter(|s| !s.trim().is_empty())
                .count()
        } else {
            0
        };
        count = count
            .checked_add(lines)
            .ok_or_else(|| FitnessError::Input("line count overflow".into()))?;
    }
    Ok(count)
}

fn check_member(member: &Member, cap: usize) -> Checked<Option<Violation>> {
    let table = manifest(&member.path)?;
    if member.name == "harness-os" {
        let actual = source_size(&member.path.with_file_name("src"))?;
        return Ok((actual > cap).then_some(Violation::Size { actual, cap }));
    }
    let inherits = table
        .get("lints")
        .and_then(toml::Value::as_table)
        .is_some_and(|lints| {
            lints.len() == 1 && lints.get("workspace").and_then(toml::Value::as_bool) == Some(true)
        });
    Ok((!inherits).then(|| Violation::Inheritance(member.name.into())))
}

pub fn check(workspace_root: &Path) -> Result<Vec<Violation>, FitnessError> {
    let root = workspace_root.canonicalize()?;
    let data = metadata(&root)?;
    let members = members(&root, &data)?;
    let edges = dependencies(&data, &members)?;
    let rules = rules(&root)?;
    let mut violations = Vec::new();
    if !forbids_unsafe(&manifest(&root.join("Cargo.toml"))?) {
        violations.push(Violation::Forbid);
    }
    for member in members.values() {
        violations.extend(check_member(member, rules.cap)?);
    }
    for (from, to) in edges.difference(&rules.edges) {
        violations.push(Violation::Unlisted(from.clone(), to.clone()));
    }
    for (from, to) in rules.edges.difference(&edges) {
        violations.push(Violation::Stale(from.clone(), to.clone()));
    }
    violations.sort();
    Ok(violations)
}
