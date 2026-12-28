use std::collections::BTreeSet;

use serde_json::Value;

use crate::scan::{blank, token_len};

type Token<'a> = (usize, &'a str);
type Insertion = (usize, String);

fn planted_name(place: usize) -> String {
    format!("judge_probe_{place}_")
}

fn offset(source: &str, position: &Value) -> Option<usize> {
    let index = |key| {
        let number = position.get(key)?.as_u64()?;
        usize::try_from(number).ok()?.checked_sub(1)
    };
    let mut lines = source.split_inclusive('\n');
    let before: usize = lines.by_ref().take(index("line")?).map(str::len).sum();
    let line = lines.next()?.trim_end_matches(['\r', '\n']);
    let mut columns = line.char_indices().map(|(at, _)| at).chain([line.len()]);
    Some(before + columns.nth(index("column")?)?)
}

fn spanned<'a>(source: &'a str, mutant: &Value) -> Option<Token<'a>> {
    let span = mutant.get("span")?;
    let start = offset(source, span.get("start")?)?;
    let end = offset(source, span.get("end")?)?;
    let text = source.get(start..end).filter(|text| !text.is_empty())?;
    Some((start, text))
}

fn tokens((start, text): Token) -> Option<Vec<Token>> {
    let mut found = Vec::new();
    let mut at = start;
    let mut tail = text;
    while !tail.is_empty() {
        let (word, rest) = tail
            .split_at_checked(token_len(tail))
            .filter(|(word, _)| !word.is_empty())?;
        let comment = word.starts_with("//") || word.starts_with("/*");
        if !comment && !word.chars().all(blank) {
            found.push((at, word));
        }
        at += word.len();
        tail = rest;
    }
    Some(found)
}

fn after_attributes<'a, 'b>(mut tokens: &'b [Token<'a>]) -> Option<&'b [Token<'a>]> {
    while let [(_, "#"), (_, "["), ..] = tokens {
        let mut depth = 0;
        let close = tokens.iter().skip(1).position(|(_, word)| {
            match *word {
                "[" => depth += 1,
                "]" => depth -= 1,
                _ => {}
            }
            depth == 0
        })?;
        tokens = tokens.get(close + 2..)?;
    }
    Some(tokens)
}

fn in_arm(name: &str, arm: Token) -> Option<Insertion> {
    let tokens = tokens(arm)?;
    let pattern = match after_attributes(&tokens)? {
        [(_, "|"), pattern @ ..] | pattern => pattern,
    };
    let (start, _) = pattern.first()?;
    Some((*start, format!("{name}::X | ")))
}

fn in_field(name: &str, field: Token) -> Option<Insertion> {
    let tokens = tokens(field)?;
    let field = match after_attributes(&tokens)? {
        [field @ .., (_, ",")] | field => field,
    };
    let (start, word) = field.last()?;
    let joint = if field.len() == 1 { ":" } else { " +" };
    Some((start + word.len(), format!("{joint} {name}")))
}

fn insertion(source: &str, place: usize, mutant: &Value) -> Result<Insertion, String> {
    let text = |key| mutant.get(key).and_then(Value::as_str).unwrap_or_default();
    let insert: fn(&str, Token) -> Option<Insertion> = match text("genre") {
        "FnValue" => |name, (start, _)| Some((start, format!("{name}; "))),
        "BinaryOperator" => |name, (start, operator)| {
            let joint = match operator {
                "&&" | "||" => operator,
                _ => "+",
            };
            Some((start + operator.len(), format!(" {name} {joint}")))
        },
        "UnaryOperator" => {
            |name, (start, operator)| Some((start + operator.len(), format!("{name} + ")))
        }
        "MatchArm" => in_arm,
        "MatchArmGuard" => |name, (start, _)| Some((start, format!("{name} && "))),
        "StructField" => in_field,
        genre => return Err(format!("unknown kind of mutant: {genre}")),
    };
    spanned(source, mutant)
        .and_then(|span| insert(&planted_name(place), span))
        .ok_or_else(|| format!("no place for mutant {}", text("name")))
}

pub fn plant(source: &str, mutants: &[(usize, &Value)]) -> Result<String, String> {
    let mut insertions = mutants
        .iter()
        .map(|(place, mutant)| insertion(source, *place, mutant))
        .collect::<Result<Vec<_>, _>>()?;
    insertions.sort_by_key(|(at, _)| *at);
    let mut planted = source.to_owned();
    for (at, text) in insertions.iter().rev() {
        planted.insert_str(*at, text);
    }
    Ok(planted)
}

#[must_use]
pub fn named(output: &str) -> BTreeSet<usize> {
    output
        .split(|c: char| c != '_' && !c.is_alphanumeric())
        .filter_map(|word| {
            let digits = word.strip_prefix("judge_probe_")?.strip_suffix('_')?;
            let place = digits.parse().ok()?;
            (planted_name(place) == word).then_some(place)
        })
        .collect()
}
