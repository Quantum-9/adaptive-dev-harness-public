use crate::{scan::comment, shell};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Syntax {
    Shell,
    Justfile,
    Toml,
    Yaml,
    Other,
}

pub(crate) struct Found {
    syntax: Syntax,
    pub(crate) lines: BTreeSet<(usize, &'static str)>,
}

impl Found {
    pub(crate) fn comment(&mut self, line: usize, body: &str) {
        let kind = comment(body, false, self.syntax == Syntax::Shell);
        self.lines.extend(kind.map(|kind| (line, kind)));
    }

    pub(crate) fn line(&mut self, number: usize, line: &str) {
        if let (Some(body), _) = line_end(line, self.syntax, None) {
            self.comment(number, body);
        }
    }

    fn each_line(&mut self, first: usize, text: &str) {
        for (i, line) in text.lines().enumerate() {
            self.line(first + i, line);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Quote {
    mark: char,
    value: bool,
}

pub(crate) fn quoted(rest: &str, close: &str, escapes: bool) -> Option<usize> {
    let mut at = close.len();
    loop {
        let tail = rest.get(at..)?;
        if tail.starts_with(close) {
            return Some(at + close.len());
        }
        let mut chars = tail.chars();
        let next = chars.next()?;
        at += next.len_utf8();
        if escapes && next == '\\' {
            at += chars.next()?.len_utf8();
        }
    }
}

fn line_end(line: &str, syntax: Syntax, open: Option<Quote>) -> (Option<&str>, Option<Quote>) {
    let shell = matches!(syntax, Syntax::Shell | Syntax::Justfile);
    let mut quote = open;
    let mut escaped = false;
    let mut boundary = true;
    for (i, c) in line.char_indices() {
        let (before, rest) = line.split_at_checked(i).unwrap_or_default();
        let mark = quote.map(|q| q.mark);
        if escaped {
            escaped = false;
        } else if c == '\\' && (mark == Some('"') || shell && mark.is_none())
            || syntax == Syntax::Yaml && mark == Some('\'') && rest.starts_with("''")
        {
            escaped = true;
        } else if mark == Some(c) {
            quote = None;
        } else if mark.is_none() {
            let text = before.trim_end();
            let opens = shell
                || syntax == Syntax::Toml
                || text.is_empty()
                || text.ends_with([':', '-', '[', '{', ',']);
            if opens && matches!(c, '\'' | '"') {
                let value = text.ends_with(':') && text.len() < before.len();
                quote = Some(Quote { mark: c, value });
            } else if c == '#' && (syntax == Syntax::Toml || boundary) {
                return (Some(rest.strip_prefix('#').unwrap_or(rest)), None);
            }
        }
        boundary = c.is_whitespace() || ";|&()<>".contains(c);
    }
    (None, quote)
}

fn strings(text: &str, first: usize, found: &mut Found, lines: bool) -> (usize, bool) {
    let toml = found.syntax == Syntax::Toml;
    let mut certain = true;
    let (mut line, mut at) = (first, 0);
    let mut boundary = true;
    while let Some((c, rest)) = text
        .get(at..)
        .and_then(|rest| Some((rest.chars().next()?, rest)))
    {
        let mut len = c.len_utf8();
        if matches!(c, '\'' | '"') || c == '`' && !toml {
            let triple = rest.get(..3).filter(|s| s.chars().all(|q| q == c));
            let close = triple.or(rest.get(..1)).unwrap_or_default();
            let end = quoted(rest, close, c == '"').filter(|end| {
                !toml || triple.is_some() || !rest.get(..*end).is_some_and(|s| s.contains('\n'))
            });
            let Some(end) = end else {
                return (text.len(), false);
            };
            if c == '`' {
                let command = rest.get(close.len()..end - close.len());
                certain &= shell::scan(command.unwrap_or_default(), line, false, found);
            }
            let more = rest.get(end..).unwrap_or_default().chars();
            len = end
                + more
                    .take(2)
                    .take_while(|q| toml && triple.is_some() && *q == c)
                    .count();
        } else if c == '#' && (toml || boundary) {
            let comment = rest.lines().next().unwrap_or_default();
            found.comment(line, comment.get(1..).unwrap_or_default());
            len = comment.len();
        }
        boundary = c.is_whitespace() || ";|&()<>".contains(c);
        line += rest.get(..len).unwrap_or_default().matches('\n').count();
        at += len;
        if c == '\n' && !lines {
            break;
        }
    }
    (at, certain)
}

fn indented(text: &str) -> bool {
    text.starts_with([' ', '\t'])
}

fn recipe(text: &str) -> usize {
    let script = text.trim_start().starts_with("#!");
    let mut len = 0;
    for line in text.split_inclusive('\n') {
        if !(indented(line) || script && line.trim().is_empty()) {
            break;
        }
        len += line.len();
        if !script && !line.trim_end_matches('\n').ends_with('\\') {
            break;
        }
    }
    len
}

fn heads_a_recipe(line: &str) -> bool {
    let mut at = 0;
    while let Some(rest) = line.get(at..).filter(|rest| !rest.is_empty()) {
        if rest.starts_with('#') {
            return false;
        }
        if rest.starts_with(':') && !rest.starts_with(":=") {
            return true;
        }
        let mark = rest.get(..1).filter(|s| matches!(*s, "'" | "\"" | "`"));
        at += mark
            .and_then(|mark| quoted(rest, mark, mark == "\""))
            .or(rest.chars().next().map(char::len_utf8))
            .unwrap_or(1);
    }
    false
}

fn justfile(text: &str, found: &mut Found) {
    let mut inside = false;
    let (mut line, mut rest) = (1, text);
    while !rest.is_empty() {
        let (len, certain) = if inside && indented(rest) {
            let len = recipe(rest);
            let unit = rest.get(..len).unwrap_or_default();
            let first = unit.lines().next().unwrap_or_default().trim_start();
            let other = first.starts_with("#!") && !first.contains("sh");
            (len, !other && shell::scan(unit, line, false, found))
        } else {
            let (len, certain) = strings(rest, line, found, false);
            let unit = rest.get(..len).unwrap_or_default();
            if !indented(unit) && !unit.trim().is_empty() {
                inside = heads_a_recipe(unit);
            }
            (len, certain && !indented(unit))
        };
        let (unit, tail) = rest.split_at_checked(len).unwrap_or((rest, ""));
        if !certain {
            found.each_line(line, unit);
        }
        line += unit.matches('\n').count();
        rest = tail;
    }
}

fn block_scalar(line: &str) -> Option<usize> {
    let line = line.trim_end();
    let header = line.rsplit([' ', '\t']).next()?;
    let flags = header.strip_prefix(['|', '>'])?;
    if !flags
        .bytes()
        .all(|c| matches!(c, b'+' | b'-' | b'0'..=b'9'))
    {
        return None;
    }
    let mut node = line.trim_start();
    while let Some(inner) = node.strip_prefix("- ").map(str::trim_start) {
        if inner == header {
            break;
        }
        node = inner;
    }
    Some(line.len() - node.len())
}

fn yaml(text: &str, found: &mut Found) {
    let mut open = vec![None];
    let mut block = None;
    for (i, line) in text.lines().enumerate() {
        let inside = line.trim().is_empty()
            || block.is_some_and(|n| line.len() - line.trim_start().len() > n);
        if block.is_some() && inside {
            found.line(i + 1, line);
            continue;
        }
        block = None;
        let alone = open == [None];
        let mut next = Vec::new();
        for state in open {
            let (body, quote) = line_end(line, Syntax::Yaml, state);
            if let Some(body) = body {
                found.comment(i + 1, body);
            }
            if state.is_none() && !quote.is_some_and(|q| q.value && alone) {
                next.push(None);
            }
            next.push(quote);
            if alone && quote.is_none() {
                let code = line.len() - body.map_or(0, |body| body.len() + 1);
                block = block_scalar(line.get(..code).unwrap_or_default());
            }
        }
        next.dedup();
        open = next;
    }
    if !open.contains(&None) {
        found.each_line(1, text);
    }
}

pub(crate) fn hits(text: &str, syntax: Syntax) -> BTreeSet<(usize, &'static str)> {
    let text = &text.replace("\r\n", "\n");
    let mut found = Found {
        syntax,
        lines: BTreeSet::new(),
    };
    let certain = match syntax {
        Syntax::Shell => shell::scan(text, 1, true, &mut found),
        Syntax::Toml => strings(text, 1, &mut found, true).1,
        Syntax::Justfile => {
            justfile(text, &mut found);
            true
        }
        Syntax::Yaml => {
            yaml(text, &mut found);
            true
        }
        Syntax::Other => false,
    };
    if !certain {
        found.each_line(1, text);
    }
    found.lines
}
