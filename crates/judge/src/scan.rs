use crate::{
    Result,
    cover::{self, group},
    history::{blob, patch},
};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use toml::de::DeTable;

pub type Hits = Vec<(usize, &'static str)>;
pub(crate) type SourceHits = Vec<(usize, &'static str, String)>;
type Spans<'a> = Vec<(usize, usize, &'static str, Place<'a>, Extent<'a>)>;

#[derive(Clone, Default, Eq, Ord, PartialEq, PartialOrd)]
struct Place<'a> {
    column: usize,
    tokens: Vec<&'a str>,
    head: Vec<&'a str>,
    conditions: Vec<&'a str>,
}

#[derive(Default)]
struct Extent<'a> {
    item: Vec<&'a str>,
    copies: usize,
}

fn hunk_range(field: Option<&str>, sign: char) -> Result<Range<usize>> {
    let range = field.and_then(|s| s.strip_prefix(sign)).ok_or("bad hunk")?;
    let (first, len) = range.split_once(',').unwrap_or((range, "1"));
    let len = len.parse::<usize>()?;
    let start = first.parse::<usize>()? + usize::from(len == 0);
    Ok(start..start.checked_add(len).ok_or("invalid hunk length")?)
}

fn changed_lines(
    p: &str,
    c: &str,
    path: &str,
) -> Result<(BTreeSet<usize>, BTreeMap<usize, usize>)> {
    let bytes = patch(&["-U0"], p, c, &[&format!(":(literal){path}")])?;
    let diff = String::from_utf8_lossy(&bytes);
    let mut added = BTreeSet::new();
    let mut unchanged_from = BTreeMap::from([(1, 1)]);
    for hunk in diff.lines().filter(|s| s.starts_with("@@ ")) {
        let mut fields = hunk.split_whitespace().skip(1);
        let old = hunk_range(fields.next(), '-')?;
        let new = hunk_range(fields.next(), '+')?;
        unchanged_from.insert(new.end, old.end);
        added.extend(new);
    }
    Ok((added, unchanged_from))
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
                .is_some_and(|s| !s.trim().is_empty())
    {
        return None;
    }
    if shell && body.starts_with("shellcheck") {
        Some("shellcheck-directive")
    } else {
        Some("comment")
    }
}

enum LineEnd<'a> {
    Code,
    Quoted,
    Comment(&'a str),
}

fn line_end(line: &str, syntax: Syntax) -> LineEnd<'_> {
    let shell = matches!(syntax, Syntax::Shell | Syntax::Justfile);
    let mut quote = None;
    let mut escaped = false;
    let mut boundary = true;
    for (i, c) in line.char_indices() {
        let (before, rest) = line.split_at_checked(i).unwrap_or_default();
        if escaped {
            escaped = false;
        } else if c == '\\' && (quote == Some('"') || shell && quote.is_none())
            || syntax == Syntax::Yaml && quote == Some('\'') && rest.starts_with("''")
        {
            escaped = true;
        } else if quote == Some(c) {
            quote = None;
        } else if quote.is_none() {
            let before = before.trim_end();
            let opens = shell
                || syntax == Syntax::Toml
                || before.is_empty()
                || before.ends_with([':', '-', '[', '{', ',']);
            if opens && matches!(c, '\'' | '"') {
                quote = Some(c);
            } else if c == '#' && (syntax == Syntax::Toml || boundary) {
                return LineEnd::Comment(rest.strip_prefix('#').unwrap_or(rest));
            }
        }
        boundary = c.is_whitespace() || ";|&()<>".contains(c);
    }
    if escaped || quote.is_some() {
        LineEnd::Quoted
    } else {
        LineEnd::Code
    }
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

#[derive(Clone, Copy)]
pub(crate) struct Token<'a> {
    pub(crate) text: &'a str,
    line: usize,
    column: usize,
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

fn suppression(tokens: &[Token], prev: &str) -> Option<(&'static str, usize)> {
    let word = tokens.first()?;
    let rest = tokens.get(1..)?;
    let next = rest.first().map(|t| t.text);
    let call = || group(rest, "(", ")");
    let kind =
        match word.text {
            "allow" | "expect" if next == Some("(") && !matches!(prev, "." | ":" | "::") => {
                return Some((
                    if word.text == "allow" {
                        "allow"
                    } else {
                        "expect"
                    },
                    call().len() + 1,
                ));
            }
            "cfg" | "cfg_attr" if next == Some("(") => {
                let body = call();
                if body.iter().enumerate().any(|(i, t)| {
                    t.text == "clippy" && body.get(i + 1).is_none_or(|n| n.text != "::")
                }) {
                    return Some(("cfg-clippy", body.len() + 1));
                }
                return None;
            }
            "rustfmt_skip" => return Some(("rustfmt-skip", 1)),
            "rustfmt" => "rustfmt-skip",
            "mutants" => "mutants-skip",
            _ => return None,
        };
    (next == Some("::") && rest.get(1)?.text == "skip").then_some((kind, 3))
}

fn suppressions<'a>(tokens: &[Token<'a>], hits: &mut Spans<'a>) {
    let texts = |range: Range<usize>| -> Vec<&'a str> {
        let tokens = tokens.get(range).unwrap_or_default();
        tokens.iter().map(|t| t.text).collect()
    };
    let runs = cover::runs(tokens);
    let mut prev = "";
    for (i, token) in tokens.iter().enumerate() {
        let found = suppression(tokens.get(i..).unwrap_or_default(), prev);
        prev = token.text;
        let Some((kind, len)) = found else { continue };
        let own = runs.iter().find_map(|run| {
            let scope = run.attributes.iter().find(|range| range.contains(&i))?;
            Some((scope.clone(), run))
        });
        let (scope, head, reach) = own.map_or((i..i + len, 0..0, 0..0), |(scope, run)| {
            (scope, run.head.clone(), run.reach.clone())
        });
        let line = |index: usize| tokens.get(index).map_or(token.line, |t| t.line);
        let item = texts(head.start..reach.end);
        let head = texts(head);
        let copies = tokens
            .windows(head.len().max(1))
            .filter(|w| w.iter().map(|t| t.text).eq(head.iter().copied()))
            .count();
        let place = Place {
            column: token.column,
            tokens: texts(scope),
            head,
            conditions: cover::conditions(tokens, &runs, i),
        };
        let end = line(i + len - 1);
        hits.push((token.line, end, kind, place, Extent { item, copies }));
    }
}

fn rust_hits(text: &str) -> Result<Spans<'_>> {
    let mut hits = Spans::new();
    let mut tokens = Vec::new();
    let mut line = 1;
    let mut column = 0;
    let mut tail = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    if let Some(rest) = tail.strip_prefix("#!")
        && !opens_attribute(rest)?
    {
        hits.push((1, 1, "comment", Place::default(), Extent::default()));
        tail = tail.trim_start_matches(|c| c != '\n');
    }
    while !tail.is_empty() {
        let (word, rest) = split_token(tail)?;
        if let Some(body) = word.strip_prefix("//").or_else(|| word.strip_prefix("/*")) {
            let first = body.lines().next().unwrap_or_default();
            if let Some(kind) = comment(first, true, false) {
                hits.push((line, line, kind, Place::default(), Extent::default()));
            }
        } else if !word.chars().all(blank) {
            let raw = word.strip_prefix("r#").filter(|s| name_len(s) > 0);
            tokens.push(Token {
                text: raw.unwrap_or(word),
                line,
                column,
            });
        }
        line += word.matches('\n').count();
        column = word
            .rfind('\n')
            .map_or(column + word.len(), |i| word.len() - i - 1);
        tail = rest;
    }
    suppressions(&tokens, &mut hits);
    Ok(hits)
}

fn hash_hits(text: &str, hook: bool, syntax: Syntax) -> Spans<'_> {
    let mut hits = Spans::new();
    let shell = syntax == Syntax::Shell;
    let mut delimiter = None;
    for (i, line) in text.lines().enumerate() {
        if let Some(end) = delimiter {
            if line.trim_start_matches('\t') == end {
                delimiter = None;
            }
            continue;
        }
        if shell
            && let Some((prefix, marker)) = line.rsplit_once("<<")
            && !prefix.ends_with('<')
            && matches!(line_end(prefix, syntax), LineEnd::Code)
        {
            let word = marker.strip_prefix('-').unwrap_or(marker).trim();
            let end = ['\'', '"']
                .into_iter()
                .find_map(|q| word.strip_prefix(q)?.strip_suffix(q))
                .unwrap_or(word);
            if !end.is_empty()
                && end.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                && text
                    .lines()
                    .skip(i + 1)
                    .any(|s| s.trim_start_matches('\t') == end)
            {
                delimiter = Some(end);
            }
        }
        if !(hook && i == 0 && line == "#!/bin/sh")
            && let LineEnd::Comment(body) = line_end(line, syntax)
            && let Some(kind) = comment(body, false, shell)
        {
            hits.push((i + 1, i + 1, kind, Place::default(), Extent::default()));
        }
    }
    hits
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Syntax {
    Rust,
    Shell,
    Justfile,
    Toml,
    Yaml,
    Other,
}

fn syntax(path: &str) -> Option<Syntax> {
    let extension = std::path::Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    Some(match extension.as_str() {
        "rs" => Syntax::Rust,
        _ if path.starts_with(".githooks/") => Syntax::Shell,
        "sh" => Syntax::Shell,
        "toml" => Syntax::Toml,
        "yml" | "yaml" => Syntax::Yaml,
        "txt" if path.starts_with(".config/") => Syntax::Other,
        _ => match path {
            "justfile" => Syntax::Justfile,
            ".gitattributes" | ".gitignore" => Syntax::Other,
            _ => return None,
        },
    })
}

fn spans<'a>(path: &str, text: &'a str) -> Result<Spans<'a>> {
    match syntax(path) {
        None => Ok(Spans::new()),
        Some(Syntax::Rust) => rust_hits(text),
        Some(syntax) => Ok(hash_hits(text, path.starts_with(".githooks/"), syntax)),
    }
}

pub fn hits(path: &str, text: &str, added: &BTreeSet<usize>) -> Result<Hits> {
    Ok(spans(path, text)?
        .into_iter()
        .filter(|(line, end, ..)| added.range(line..=end).next().is_some())
        .map(|(line, _, kind, ..)| (line, kind))
        .collect())
}

fn text_of(sha: &str, path: &str) -> Result<String> {
    Ok(String::from_utf8_lossy(&blob(sha, path)?).into_owned())
}

pub(crate) fn content(parent: &str, sha: &str, path: &str, status: &str) -> Result<SourceHits> {
    let mut sourced = SourceHits::new();
    if syntax(path).is_none() {
        return Ok(sourced);
    }
    let (added, unchanged_from) = changed_lines(parent, sha, path)?;
    let text = if status == "D" {
        String::new()
    } else {
        text_of(sha, path)?
    };
    let (mut counted, unchanged): (Spans, Spans) = spans(path, &text)?
        .into_iter()
        .partition(|(line, end, ..)| added.range(line..=end).next().is_some());
    if !unchanged.is_empty() {
        let parent_text = text_of(parent, path)?;
        let before: BTreeMap<_, _> = spans(path, &parent_text)?
            .into_iter()
            .map(|(line, _, kind, place, extent)| ((line, kind, place), extent))
            .collect();
        let paired = |line: usize| {
            let (new, old) = unchanged_from.range(..=line).next_back()?;
            (!added.contains(&line)).then_some(old + (line - new))
        };
        counted.extend(unchanged.into_iter().filter(|(line, _, kind, place, now)| {
            let was = paired(*line).and_then(|old| before.get(&(old, *kind, place.clone())));
            was.is_none_or(|was| now.copies.max(was.copies) > 1 && now.item != was.item)
        }));
    }
    for (line, _, kind, ..) in counted {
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
