use crate::scan::{Marks, comment, marks};
use std::mem::take;

#[derive(PartialEq)]
enum Close {
    Nothing,
    Group,
    Substitution,
}

enum Context {
    Code {
        close: Close,
        cases: usize,
        command: bool,
        word: String,
    },
    Double,
    Parameter {
        quoted: bool,
        single: bool,
    },
    Arithmetic(usize),
}

struct Document {
    marker: String,
    tabs: bool,
    plain: bool,
}

struct Shell<'f> {
    found: &'f mut Marks,
    line: usize,
    certain: bool,
    contexts: Vec<Context>,
    documents: Vec<Document>,
}

fn code(close: Close) -> Context {
    Context::Code {
        close,
        cases: 0,
        command: true,
        word: String::new(),
    }
}

fn two(rest: &str) -> usize {
    rest.chars().take(2).map(char::len_utf8).sum()
}

fn end_word(cases: &mut usize, command: &mut bool, word: &mut String) {
    let word = take(word);
    if word.is_empty() || !*command {
        return;
    }
    match word.as_str() {
        "case" => *cases += 1,
        "esac" => *cases = cases.saturating_sub(1),
        "if" | "then" | "else" | "elif" | "do" | "while" | "until" | "{" | "!" => return,
        _ => {}
    }
    *command = false;
}

fn marker(rest: &str) -> Option<(String, usize, bool)> {
    let mut marker = String::new();
    let mut quote = None;
    let mut chars = rest.char_indices();
    let end = loop {
        let Some((i, c)) = chars.next() else {
            break rest.len();
        };
        match quote {
            Some(open) if open == c => quote = None,
            None if matches!(c, '\'' | '"') => quote = Some(c),
            None if c.is_whitespace() || ";|&()<>".contains(c) => break i,
            _ if c == '\\' && quote != Some('\'') => marker.extend(chars.next().map(|(_, c)| c)),
            _ => marker.push(c),
        }
    };
    let raw = rest.get(..end)?;
    let whole = ['\'', '"']
        .into_iter()
        .find_map(|q| raw.strip_prefix(q)?.strip_suffix(q))
        .unwrap_or(raw);
    let plain = whole == marker
        && marker
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_');
    (!marker.is_empty()).then_some((marker, end, plain))
}

impl Shell<'_> {
    fn single(&mut self, rest: &str) -> usize {
        let close = rest.match_indices('\'').nth(1);
        self.certain &= close.is_some();
        close.map_or(rest.len(), |(i, _)| i + 1)
    }

    fn backtick(&mut self, rest: &str, quoted: bool) -> usize {
        let mut body = String::new();
        let mut chars = rest.char_indices().skip(1);
        while let Some((i, c)) = chars.next() {
            if c == '`' {
                self.certain &= scan(&body, self.line, self.found);
                return i + 1;
            }
            body.push(c);
            if c == '\\'
                && let Some((_, next)) = chars.next()
            {
                if matches!(next, '$' | '`' | '\\') || quoted && next == '"' {
                    body.pop();
                }
                body.push(next);
            }
        }
        self.certain = false;
        rest.len()
    }

    fn expansion(&mut self, rest: &str, quoted: bool) -> usize {
        if rest.starts_with('`') {
            return self.backtick(rest, quoted);
        }
        if rest.starts_with("$((") {
            self.contexts.push(Context::Arithmetic(0));
            return 3;
        }
        if rest.starts_with("$(") {
            self.contexts.push(code(Close::Substitution));
            return 2;
        }
        if let Some(body) = rest.strip_prefix("${") {
            let name = body.trim_start_matches(|c: char| c == '_' || c.is_ascii_alphanumeric());
            let operator = if name.len() == body.len() {
                body.get(1..).unwrap_or_default()
            } else {
                name
            };
            self.contexts.push(Context::Parameter {
                quoted,
                single: !quoted || operator.starts_with(['#', '%']),
            });
            return 2;
        }
        self.certain &= quoted || !rest.starts_with("$'");
        1
    }

    fn document(&mut self, rest: &str) -> usize {
        let after = rest.get(2..).unwrap_or_default();
        let tail = after.strip_prefix('-').unwrap_or(after);
        let word = tail.trim_start_matches([' ', '\t']);
        let start = rest.len() - word.len();
        if tail.starts_with('<') {
            return 3;
        }
        let Some((marker, len, plain)) = marker(word) else {
            return start;
        };
        let line = word.get(len..).and_then(|s| s.lines().next());
        self.documents.push(Document {
            marker,
            tabs: tail.len() < after.len(),
            plain: plain && line.unwrap_or_default().trim().is_empty(),
        });
        start + len
    }

    fn bodies(&mut self, rest: &str) -> usize {
        let mut used = 1;
        for document in take(&mut self.documents) {
            let body = rest.get(used..).unwrap_or_default();
            let ends = |line: &str| {
                let line = line.trim_end_matches('\n');
                document.marker
                    == if document.tabs {
                        line.trim_start_matches('\t')
                    } else {
                        line
                    }
            };
            let Some(count) = body.split_inclusive('\n').position(ends) else {
                self.certain = false;
                break;
            };
            let above = rest.get(..used).unwrap_or_default().matches('\n').count();
            for (i, line) in body.split_inclusive('\n').take(count + 1).enumerate() {
                used += line.len();
                if !document.plain && i < count {
                    let number = self.line + above + i;
                    self.found
                        .extend(marks(line, true).map(|kind| (number, kind)));
                }
            }
        }
        used
    }

    fn close(&mut self) {
        let group = matches!(
            self.contexts.last(),
            Some(Context::Code {
                close: Close::Group,
                ..
            })
        );
        self.contexts.pop();
        if group && let Some(Context::Code { command, .. }) = self.contexts.last_mut() {
            *command = true;
        }
    }

    fn code(&mut self, c: char, rest: &str) -> usize {
        let Some(Context::Code {
            close,
            cases,
            command,
            word,
        }) = self.contexts.last_mut()
        else {
            return 1;
        };
        match c {
            '\\' => {
                if !rest.starts_with("\\\n") {
                    word.push(c);
                }
                return two(rest);
            }
            '#' if word.is_empty() => {
                let text = rest.lines().next().unwrap_or_default();
                let kind = comment(text.get(1..).unwrap_or_default(), false, true);
                self.found.extend(kind.map(|kind| (self.line, kind)));
                return text.len();
            }
            '\'' | '"' | '$' | '`' => {
                word.push(c);
                return match c {
                    '\'' => self.single(rest),
                    '"' => {
                        self.contexts.push(Context::Double);
                        1
                    }
                    _ => self.expansion(rest, false),
                };
            }
            _ if !c.is_whitespace() && !";|&()<>".contains(c) => {
                word.push(c);
                return c.len_utf8();
            }
            _ => end_word(cases, command, word),
        }
        match c {
            '<' if rest.starts_with("<<") => return self.document(rest),
            '\n' | ';' | '|' | '&' => *command = true,
            '(' => self.contexts.push(code(Close::Group)),
            ')' if *cases > 0 => *command = true,
            ')' if *close == Close::Nothing => self.certain = false,
            ')' => self.close(),
            _ => {}
        }
        if c == '\n' {
            self.bodies(rest)
        } else {
            c.len_utf8()
        }
    }

    fn step(&mut self, c: char, rest: &str) -> usize {
        let Some(context) = self.contexts.last_mut() else {
            return rest.len();
        };
        let quoted = match context {
            Context::Code { .. } => return self.code(c, rest),
            Context::Double => true,
            Context::Parameter { quoted, .. } => *quoted,
            Context::Arithmetic(_) => false,
        };
        match (context, c) {
            (_, '\\') => return two(rest),
            (_, '$' | '`') => return self.expansion(rest, quoted),
            (Context::Double, '"') | (Context::Parameter { .. }, '}') => self.close(),
            (Context::Double, _) => {}
            (_, '"') => self.contexts.push(Context::Double),
            (Context::Parameter { single: true, .. } | Context::Arithmetic(_), '\'') => {
                return self.single(rest);
            }
            (Context::Parameter { .. }, '\'') => self.certain = false,
            (Context::Arithmetic(depth), '(') => *depth += 1,
            (Context::Arithmetic(0), ')') => {
                self.certain &= rest.starts_with("))");
                self.close();
                return if rest.starts_with("))") { 2 } else { 1 };
            }
            (Context::Arithmetic(depth), ')') => *depth -= 1,
            _ => {}
        }
        c.len_utf8()
    }
}

pub(crate) fn scan(text: &str, line: usize, found: &mut Marks) -> bool {
    let mut shell = Shell {
        found,
        line,
        certain: true,
        contexts: vec![code(Close::Nothing)],
        documents: Vec::new(),
    };
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let len = shell.step(c, rest);
        let (word, tail) = rest.split_at_checked(len).unwrap_or((rest, ""));
        shell.line += word.matches('\n').count();
        rest = tail;
    }
    shell.certain && shell.contexts.len() == 1
}
