use crate::scan::Token;
use std::ops::Range;

pub(crate) struct Run {
    pub(crate) attributes: Vec<Range<usize>>,
    pub(crate) reach: Range<usize>,
    pub(crate) head: Range<usize>,
    inner: bool,
}

pub(crate) fn group<'t, 'a>(tokens: &'t [Token<'a>], open: &str, close: &str) -> &'t [Token<'a>] {
    let mut depth = 0;
    for (i, t) in tokens.iter().enumerate() {
        if t.text == open {
            depth += 1;
        } else if t.text == close {
            depth -= 1;
            if depth == 0 {
                return tokens.get(..=i).unwrap_or(tokens);
            }
        }
    }
    tokens
}

fn item(tokens: &[Token]) -> (usize, usize) {
    let mut head = None;
    let (mut depth, mut angles) = (0, 0);
    let mut clause = false;
    let mut prev = "";
    for (i, token) in tokens.iter().enumerate() {
        match token.text {
            ")" | "]" | "}" if depth == 0 => return (head.unwrap_or(i), i),
            ")" | "]" | "}" => depth -= 1,
            "{" if depth == 0 && head.is_none() && !matches!(prev, "<" | ",") => {
                let body = group(tokens.get(i..).unwrap_or_default(), "{", "}");
                return (i + 1, i + body.len());
            }
            "(" | "[" | "{" => depth += 1,
            _ if depth > 0 => {}
            ";" => return (head.unwrap_or(i + 1), i + 1),
            "," if angles == 0 && !clause => return (head.unwrap_or(i + 1), i + 1),
            "=" if angles == 0 && head.is_none() => head = Some(i + 1),
            "where" => clause = true,
            "<" => angles += 1,
            ">" if angles > 0 && !matches!(prev, "-" | "=") => angles -= 1,
            _ => {}
        }
        prev = token.text;
    }
    (head.unwrap_or(tokens.len()), tokens.len())
}

fn rest_of_block(tokens: &[Token]) -> usize {
    let mut depth = 0;
    tokens
        .iter()
        .position(|t| {
            depth += i32::from(t.text == "{") - i32::from(t.text == "}");
            depth < 0
        })
        .unwrap_or(tokens.len())
}

pub(crate) fn runs(tokens: &[Token]) -> Vec<Run> {
    let mut runs = Vec::<Run>::new();
    let mut start = 0;
    while let Some((first, tail)) = tokens.get(start..).and_then(<[_]>::split_first) {
        if first.text != "#" || tail.iter().map(|t| t.text).find(|t| *t != "!") != Some("[") {
            start += 1;
            continue;
        }
        let inner = tail.first().is_some_and(|t| t.text == "!");
        let end = start + 1 + group(tail, "[", "]").len();
        let mut run = runs
            .pop_if(|run| run.reach.end == start && run.inner == inner)
            .unwrap_or(Run {
                attributes: Vec::new(),
                reach: start..end,
                head: 0..0,
                inner,
            });
        run.attributes.push(start..end);
        run.reach.end = end;
        runs.push(run);
        start = end;
    }
    for run in &mut runs {
        let first = run.reach.end;
        let rest = tokens.get(first..).unwrap_or_default();
        let (head, len) = if run.inner {
            (0, rest_of_block(rest))
        } else {
            item(rest)
        };
        run.head = first..first + head;
        run.reach.end += len;
    }
    runs
}

fn conditional(attribute: &[Token]) -> bool {
    attribute
        .iter()
        .map(|t| t.text)
        .take_while(|t| !matches!(*t, "(" | "="))
        .any(|t| matches!(t, "cfg" | "cfg_attr" | "test" | "bench"))
}

pub(crate) fn conditions<'a>(tokens: &[Token<'a>], runs: &[Run], index: usize) -> Vec<&'a str> {
    runs.iter()
        .filter(|run| run.reach.contains(&index))
        .flat_map(|run| &run.attributes)
        .filter_map(|range| tokens.get(range.clone()))
        .filter(|attribute| conditional(attribute))
        .flatten()
        .map(|t| t.text)
        .collect()
}
