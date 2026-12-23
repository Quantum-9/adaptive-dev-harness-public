#[cfg(kani)]
mod proofs;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Write};

use crate::history::{self, Declaration, History, Listing, blob, git};
use crate::{Result, owners::Owners, scan};

fn adrs(base: &str) -> Result<BTreeSet<String>> {
    let mut ids = BTreeSet::new();
    for rev in [base, "HEAD"] {
        let entries = git(&["ls-tree", "-z", rev, "docs/adr/"])?;
        for entry in entries.split_terminator('\0') {
            let (meta, path) = entry.split_once('\t').ok_or("invalid ADR entry")?;
            if !meta.starts_with("100") {
                continue;
            }
            if let Some((number, slug)) = path
                .strip_prefix("docs/adr/")
                .and_then(|s| s.strip_suffix(".md"))
                .and_then(|s| s.split_once('-'))
                && number.len() == 4
                && number.bytes().all(|b| b.is_ascii_digit())
                && !slug.is_empty()
            {
                ids.insert(format!("ADR-{number}"));
            }
        }
    }
    Ok(ids)
}

#[derive(Debug, Ord, PartialOrd, Eq, PartialEq)]
pub struct Finding {
    pub path: String,
    pub line: usize,
    pub kind: &'static str,
    pub pair: Option<String>,
    pub declared: bool,
}

fn is_test(path: &str) -> bool {
    path.rsplit('/').skip(1).any(|s| s == "tests") && !path.ends_with(".spec.md")
}

fn shadow(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.starts_with(".githooks/")
        || lower.starts_with(".config/")
        || lower.split('/').any(|part| part == ".cargo")
        || matches!(
            lower.rsplit('/').next(),
            Some(
                "clippy.toml"
                    | ".clippy.toml"
                    | "rustfmt.toml"
                    | ".rustfmt.toml"
                    | "rust-toolchain"
                    | "rust-toolchain.toml"
            )
        )
}

fn take<'a>(
    declarations: &mut Vec<Declaration<'a>>,
    matches: impl Fn(&Declaration) -> bool,
) -> Option<Declaration<'a>> {
    let index = declarations.iter().position(matches)?;
    Some(declarations.remove(index))
}

pub struct Review<'a> {
    declarations: Vec<Declaration<'a>>,
    adrs: &'a BTreeSet<String>,
    pub findings: Vec<Finding>,
}

impl<'a> Review<'a> {
    #[must_use]
    pub fn new(message: &'a str, adrs: &'a BTreeSet<String>) -> Self {
        Self {
            declarations: history::declarations(message),
            adrs,
            findings: Vec::new(),
        }
    }

    pub fn report(&mut self, path: &str, line: usize, kind: &'static str) {
        let declaration = take(&mut self.declarations, |d| {
            d.kind == kind
                && d.path == path
                && (kind != "protected-path"
                    || d.reason.split_whitespace().any(|id| self.adrs.contains(id)))
        });
        self.findings.push(Finding {
            path: path.into(),
            line,
            kind,
            pair: None,
            declared: declaration.is_some(),
        });
    }

    pub fn path(&mut self, path: &str, status: &str, protected: bool) {
        if protected {
            self.report(path, 0, "protected-path");
        }
        if shadow(path) {
            self.report(path, 0, "shadow-config");
        }
        if matches!(
            path.rsplit('/').next(),
            Some(".shellcheckrc" | "shellcheckrc")
        ) {
            self.report(path, 0, "shellcheck-rc");
        }
        if status == "D" && is_test(path) {
            self.report(path, 0, "test-file-removed");
        }
    }

    pub fn tests(&mut self, old: &Listing, new: &Listing, paths: &BTreeMap<String, String>) {
        for pair in old
            .compiled
            .keys()
            .chain(new.compiled.keys())
            .collect::<BTreeSet<_>>()
        {
            let kind =
                if new.compiled.get(pair) == Some(&true) && old.compiled.get(pair) != Some(&true) {
                    "test-ignored"
                } else if old.runnable.contains(pair) && !new.runnable.contains(pair) {
                    "test-removed"
                } else {
                    continue;
                };
            let declaration = take(&mut self.declarations, |d| {
                d.kind == kind
                    && paths.contains_key(d.path)
                    && d.reason
                        .split_once(" — ")
                        .is_some_and(|(key, why)| key == pair && !why.trim().is_empty())
            });
            self.findings.push(Finding {
                path: declaration.as_ref().map_or("", |d| d.path).into(),
                line: 0,
                kind,
                pair: Some(pair.clone()),
                declared: declaration.is_some(),
            });
        }
    }
}

struct Logs {
    summary: File,
    tests: File,
    private: usize,
    declared: usize,
    missing: usize,
}

impl Logs {
    fn public(&mut self, message: &str) -> Result<()> {
        writeln!(self.summary, "{message}")?;
        writeln!(io::stdout(), "{message}")?;
        Ok(())
    }

    fn record(&mut self, sha: &str, f: Finding, source: Option<String>) -> Result<()> {
        let state = if f.declared {
            self.declared += 1;
            "declared"
        } else {
            self.missing += 1;
            "undeclared"
        };
        let location = if f.line == 0 {
            f.path.clone()
        } else {
            format!("{}:{}", f.path, f.line)
        };
        let detail = f.pair.map_or_else(String::new, |s| format!(" {s}"));
        let message = format!("{sha} {state} {} {location}{detail}", f.kind);
        if f.path.is_empty() || is_test(&f.path) {
            self.private += 1;
            writeln!(self.tests, "{message}")?;
            if let Some(line) = source {
                writeln!(self.tests, "{line}")?;
            }
        } else {
            self.public(&message)?;
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<u8> {
        if self.private > 0 {
            self.public(&format!("{} findings in test files", self.private))?;
        }
        self.public(&format!(
            "audit: {} declared, {} undeclared",
            self.declared, self.missing
        ))?;
        if self.missing == 0 {
            self.public("pass audit")?;
            return Ok(0);
        }
        let failure = format!("FAIL audit: {} undeclared findings", self.missing);
        writeln!(self.summary, "{failure}")?;
        writeln!(io::stderr(), "{failure}")?;
        Ok(1)
    }
}

fn owners(sha: &str) -> Result<Owners> {
    Owners::parse(std::str::from_utf8(&blob(sha, ".github/CODEOWNERS")?)?)
}

pub(crate) fn run(args: &[String]) -> Result<u8> {
    let history = History::read("audit", args)?;
    fs::create_dir_all("target/audit")?;
    let mut logs = Logs {
        summary: File::create("target/audit/audit.log")?,
        tests: File::create("target/audit/tests.log")?,
        private: 0,
        declared: 0,
        missing: 0,
    };
    let ids = adrs(&history.base)?;
    let mut parent = history.start;
    let mut old_rules = owners(&parent)?;
    let mut old = history::listing("audit", &parent)?;
    for sha in history.commits {
        let paths = history::changes(&parent, &sha)?;
        let rules = owners(&sha)?;
        let message = history::message(&sha)?;
        let mut review = Review::new(&message, &ids);
        let mut sources = Vec::new();
        for (path, status) in &paths {
            review.path(
                path,
                status,
                old_rules.protects(path) || rules.protects(path),
            );
            let hits = scan::content(&parent, &sha, path, status)
                .map_err(|e| format!("audit: {sha}: {e}"))?;
            sources.resize(review.findings.len(), None);
            for (line, kind, source) in hits {
                review.report(path, line, kind);
                sources.push(Some(source));
            }
        }
        let new = history::listing("audit", &sha)?;
        review.tests(&old, &new, &paths);
        if let Some(drop) = old
            .runnable
            .len()
            .checked_sub(new.runnable.len())
            .filter(|d| *d > 0)
        {
            logs.public(&format!("{sha} runnable test count dropped by {drop}"))?;
        }
        sources.resize(review.findings.len(), None);
        let mut findings: Vec<_> = review.findings.into_iter().zip(sources).collect();
        findings.sort();
        for (finding, source) in findings {
            logs.record(&sha, finding, source)?;
        }
        old = new;
        old_rules = rules;
        parent = sha;
    }
    logs.finish()
}
