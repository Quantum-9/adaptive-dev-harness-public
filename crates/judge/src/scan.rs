use crate::{
    Result,
    history::{blob, patch},
};
use std::collections::{BTreeMap, BTreeSet};
use toml::de::DeTable;

pub type Hits = Vec<(usize, &'static str)>;
pub(crate) type SourceHits = Vec<(usize, &'static str, String)>;

fn added_lines(p: &str, c: &str, path: &str) -> Result<BTreeSet<usize>> {
    let bytes = patch(&["-U0"], p, c, &[&format!(":(literal){path}")])?;
    let diff = String::from_utf8_lossy(&bytes);
    let mut added = BTreeSet::new();
    for hunk in diff.lines().filter(|s| s.starts_with("@@ ")) {
        let range = hunk.split_whitespace().nth(2);
        let range = range.and_then(|s| s.strip_prefix('+')).ok_or("bad hunk")?;
        let (first, len) = range.split_once(',').unwrap_or((range, "1"));
        let first = first.parse::<usize>()?;
        added.extend(
            first
                ..first
                    .checked_add(len.parse()?)
                    .ok_or("invalid hunk length")?,
        );
    }
    Ok(added)
}

fn lint_lines(manifest: &str) -> Result<BTreeMap<String, (String, usize)>> {
    let root = DeTable::parse(manifest)?;
    let root = root.get_ref();
    let mut values = BTreeMap::new();
    for (prefix, table) in [
        ("member", root.get("lints")),
        (
            "workspace",
            root.get("workspace").and_then(|v| v.get_ref().get("lints")),
        ),
    ] {
        let Some(table) = table else { continue };
        for (group, lints) in table.get_ref().as_table().ok_or("invalid lint group")? {
            let (group, lints) = (group.get_ref(), lints.get_ref());
            if group == "workspace" && lints.is_bool() {
                continue;
            }
            for (name, v) in lints.as_table().ok_or("invalid lint table")? {
                let level = v
                    .get_ref()
                    .get("level")
                    .unwrap_or(v)
                    .get_ref()
                    .as_str()
                    .ok_or("unsupported lint syntax")?;
                if !matches!(level, "allow" | "warn" | "deny" | "forbid" | "expect") {
                    return Err("unsupported lint level".into());
                }
                let before = manifest
                    .get(..name.span().start)
                    .ok_or("missing lint location")?;
                values.insert(
                    format!("{prefix}.{group}.{}", name.get_ref()),
                    (level.to_owned(), before.matches('\n').count()),
                );
            }
        }
    }
    Ok(values)
}

pub fn lint_levels(manifest: &str) -> Result<BTreeMap<String, String>> {
    Ok(lint_lines(manifest)?
        .into_iter()
        .map(|(key, (level, _))| (key, level))
        .collect())
}

fn lint_changes(old: &str, new: &str, hits: &mut SourceHits) -> Result<()> {
    let before = lint_lines(old)?;
    let after = lint_lines(new)?;
    for key in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
        let left = before.get(key);
        let right = after.get(key);
        let [was, is] = [left, right].map(|v| v.map(|(level, _)| level.as_str()));
        if was != is && (is == Some("allow") || matches!(was, Some("deny" | "forbid"))) {
            let (text, place) = right.map_or((old, left), |v| (new, Some(v)));
            let index = place.ok_or("missing lint location")?.1;
            let source = text.lines().nth(index).ok_or("missing lint location")?;
            hits.push((index + 1, "lint-level", source.to_owned()));
        }
    }
    Ok(())
}

fn comment(text: &str, rust: bool, shell: bool) -> Option<&'static str> {
    let body = text.trim_start();
    if body.starts_with("EXTERNAL: https://")
        || rust
            && body
                .strip_prefix("SAFETY: ")
                .is_some_and(|s| s.contains(|c: char| c.is_ascii_alphanumeric()))
    {
        return None;
    }
    if shell && body.starts_with("shellcheck") {
        Some("shellcheck-directive")
    } else {
        Some("comment")
    }
}

fn marks(line: &str, shell: bool) -> impl Iterator<Item = &'static str> {
    let starts_word = |before: &str| {
        let last = before.chars().next_back();
        last.is_none_or(|c| c.is_whitespace() || ";|&()<>`".contains(c))
    };
    line.match_indices('#')
        .filter_map(|(i, _)| line.split_at_checked(i))
        .filter(move |(before, _)| !shell || starts_word(before))
        .filter_map(move |(_, mark)| comment(mark.get(1..)?, false, shell))
}

fn blank(c: char) -> bool {
    matches!(
        c,
        '\t'..='\r' | ' ' | '\u{85}' | '\u{200E}' | '\u{200F}' | '\u{2028}' | '\u{2029}'
    )
}

fn part_of_name(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric() || !c.is_ascii() && !blank(c)
}

fn name_len(s: &str) -> usize {
    if s.starts_with(|c: char| c.is_ascii_digit()) {
        return 0;
    }
    s.find(|c| !part_of_name(c)).unwrap_or(s.len())
}

fn raw_or_plain_name_len(s: &str) -> usize {
    match s.strip_prefix("r#").map_or(0, name_len) {
        0 => name_len(s),
        len => len + 2,
    }
}

struct Token<'a> {
    text: &'a str,
    line: usize,
}

fn literal_len(s: &str) -> Option<usize> {
    let body = s.strip_prefix(['b', 'c']).unwrap_or(s);
    if let Some(raw) = body.strip_prefix('r') {
        let open = raw.trim_start_matches('#');
        let inner = open.strip_prefix('"')?;
        let close = format!("\"{}", "#".repeat(raw.len() - open.len()));
        let end = inner.find(&close).map_or(inner.len(), |i| i + close.len());
        return Some(s.len() - inner.len() + end);
    }
    let quote = body.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let inner = body.strip_prefix(quote)?;
    let mut escaped = false;
    let close = inner.find(|c| {
        let closes = !escaped && c == quote;
        escaped = !escaped && c == '\\';
        closes
    });
    if quote == '\'' {
        let value = inner.get(..close?)?;
        if !value.starts_with('\\') && value.chars().count() != 1 {
            return None;
        }
    }
    Some(s.len() - inner.len() + close.map_or(inner.len(), |i| i + 1))
}

fn token_len(s: &str) -> usize {
    if s.starts_with("//") {
        return s.find('\n').unwrap_or(s.len());
    }
    if let Some(body) = s.strip_prefix("/*") {
        let mut rest = body.as_bytes();
        let mut depth = 1;
        while depth > 0 {
            let (step, tail) = match rest {
                [b'/', b'*', tail @ ..] => (1, tail),
                [b'*', b'/', tail @ ..] => (-1, tail),
                [_, tail @ ..] => (0, tail),
                [] => break,
            };
            depth += step;
            rest = tail;
        }
        return s.len() - rest.len();
    }
    if let Some(len) = literal_len(s) {
        return len + s.get(len..).map_or(0, name_len);
    }
    if s.starts_with("::") {
        return 2;
    }
    if let Some(name) = s.strip_prefix('\'') {
        return 1 + raw_or_plain_name_len(name);
    }
    match raw_or_plain_name_len(s) {
        0 => match s.find(|c| !part_of_name(c)) {
            Some(0) => s.chars().next().map_or(0, char::len_utf8),
            end => end.unwrap_or(s.len()),
        },
        len => len,
    }
}

fn opens_attribute(after_bang: &str) -> Result<bool> {
    let mut tail = after_bang;
    while !tail.is_empty() {
        let (word, rest) = split_token(tail)?;
        let doc = word.starts_with("//!")
            || word.starts_with("/*!")
            || word.starts_with("///") && !word.starts_with("////")
            || word.starts_with("/**") && !word.starts_with("/***") && !word.starts_with("/**/");
        let comment = word.starts_with("//") || word.starts_with("/*");
        if !word.chars().all(blank) && (doc || !comment) {
            return Ok(word == "[");
        }
        tail = rest;
    }
    Ok(false)
}

fn split_token(s: &str) -> Result<(&str, &str)> {
    Ok(s.split_at_checked(token_len(s))
        .ok_or("invalid token boundary")?)
}

fn names_clippy(rest: &[Token]) -> bool {
    let (open, close) = match rest.first().map(|t| t.text) {
        Some("(") => ("(", ")"),
        Some("[") => ("[", "]"),
        Some("{") => ("{", "}"),
        _ => return false,
    };
    let mut depth = 0;
    let end = rest.iter().position(|t| {
        depth += i32::from(t.text == open) - i32::from(t.text == close);
        depth == 0
    });
    let group = rest.get(..end.unwrap_or(rest.len())).unwrap_or_default();
    group
        .iter()
        .enumerate()
        .any(|(i, t)| t.text == "clippy" && group.get(i + 1).is_none_or(|next| next.text != "::"))
}

fn suppression(tokens: &[Token], prev: &str) -> Option<&'static str> {
    let (word, rest) = tokens.split_first()?;
    let next = rest.first().map(|t| t.text);
    let call = next == Some("(");
    let lint = call && !matches!(prev, "." | ":" | "::");
    let skip = next == Some("::") && rest.get(1).is_some_and(|t| t.text == "skip");
    match word.text {
        "allow" if lint => Some("allow"),
        "expect" if lint => Some("expect"),
        "cfg" | "cfg_attr" if call && names_clippy(rest) => Some("cfg-clippy"),
        "cfg_select" if next == Some("!") && names_clippy(rest.get(1..)?) => Some("cfg-clippy"),
        "rustfmt_skip" => Some("rustfmt-skip"),
        "rustfmt" if skip => Some("rustfmt-skip"),
        "mutants" if skip => Some("mutants-skip"),
        _ => None,
    }
}

fn rust_hits(text: &str) -> Result<Hits> {
    let mut hits = Hits::new();
    let mut tokens = Vec::new();
    let mut line = 1;
    let mut tail = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    if let Some(rest) = tail.strip_prefix("#!")
        && !opens_attribute(rest)?
    {
        hits.push((1, "comment"));
        tail = tail.trim_start_matches(|c| c != '\n');
    }
    while !tail.is_empty() {
        let (word, rest) = split_token(tail)?;
        if let Some(body) = word.strip_prefix("//").or_else(|| word.strip_prefix("/*")) {
            let first = body.lines().next().unwrap_or_default();
            hits.extend(comment(first, true, false).map(|kind| (line, kind)));
        } else if !word.chars().all(blank) {
            let raw = word.strip_prefix("r#").filter(|s| name_len(s) > 0);
            tokens.push(Token {
                text: raw.unwrap_or(word),
                line,
            });
        }
        line += word.matches('\n').count();
        tail = rest;
    }
    let mut prev = "";
    for (i, token) in tokens.iter().enumerate() {
        let found = suppression(tokens.get(i..).unwrap_or_default(), prev);
        hits.extend(found.map(|kind| (token.line, kind)));
        prev = token.text;
    }
    Ok(hits)
}

enum Syntax {
    Rust,
    Shell,
    Other,
}

fn syntax(path: &str) -> Option<Syntax> {
    let extension = std::path::Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "rs" => Some(Syntax::Rust),
        "sh" => Some(Syntax::Shell),
        _ if path.starts_with(".githooks/") => Some(Syntax::Shell),
        "toml" | "yml" | "yaml" => Some(Syntax::Other),
        "txt" if path.starts_with(".config/") => Some(Syntax::Other),
        _ => matches!(path, "justfile" | ".gitattributes" | ".gitignore").then_some(Syntax::Other),
    }
}

pub fn hits(path: &str, text: &str, added: &BTreeSet<usize>) -> Result<Hits> {
    let shell = match syntax(path) {
        None => return Ok(Hits::new()),
        Some(Syntax::Rust) => return rust_hits(text),
        Some(Syntax::Shell) => true,
        Some(Syntax::Other) => false,
    };
    let text = text.replace('\0', "");
    let exempt = path.starts_with(".githooks/") && text.lines().next() == Some("#!/bin/sh");
    let mut found = BTreeSet::new();
    for (i, line) in text.lines().enumerate().skip(usize::from(exempt)) {
        found.extend(marks(line, shell).map(|kind| (i + 1, kind)));
    }
    let (mut counted, older): (Hits, Hits) = found
        .into_iter()
        .partition(|(line, kind)| *kind != "comment" || added.contains(line));
    counted.extend(older.first());
    Ok(counted)
}

fn text_of(sha: &str, path: &str) -> Result<String> {
    Ok(String::from_utf8_lossy(&blob(sha, path)?).into_owned())
}

pub(crate) fn content(parent: &str, sha: &str, path: &str, status: &str) -> Result<SourceHits> {
    let mut sourced = SourceHits::new();
    if syntax(path).is_none() {
        return Ok(sourced);
    }
    let text = if status == "D" {
        String::new()
    } else {
        text_of(sha, path)?
    };
    for (line, kind) in hits(path, &text, &added_lines(parent, sha, path)?)? {
        let source = text.lines().nth(line - 1).ok_or("missing finding line")?;
        sourced.push((line, kind, source.to_owned()));
    }
    if path.rsplit('/').next() == Some("Cargo.toml") {
        let old = if status == "A" {
            String::new()
        } else {
            text_of(parent, path)?
        };
        lint_changes(&old, &text, &mut sourced)?;
    }
    Ok(sourced)
}
