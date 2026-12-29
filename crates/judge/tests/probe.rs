use judge::probe::{named, plant};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::error::Error;
use std::path::Path;
use std::process::{self, Command};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs, panic};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const EXACT: &str = r#"
FnValue
const S: &str = "é漢𝄞"; fn g() -> i32 { ««S.len(); 1»» }
const S: &str = "é漢𝄞"; fn g() -> i32 { @3_; @4_; S.len(); 1 }
FnValue
fn g() -> i32 {~    «let é = 1;~    é»~}~
fn g() -> i32 {~    @3_; let é = 1;~    é~}~
BinaryOperator
a ««&&»» b «||» c
a && @3_ && @4_ && b || @5_ || c
BinaryOperator
a ««<»» b
a < @3_ + @4_ + b
BinaryOperator
a «+=» 1;
a += @3_ + 1;
FnValue BinaryOperator UnaryOperator
«"漢" «==» «!»c»
@3_; "漢" == @4_ + !@5_ + c
UnaryOperator
«-»a
-@3_ + a
MatchArm
match a { «1 => 2,» _ => 0 }
match a { @3_::X | 1 => 2, _ => 0 }
MatchArm
match a { «#[cfg(unix)]#[doc = "]"]1 => 2,» _ => 0 }
match a { #[cfg(unix)]#[doc = "]"]@3_::X | 1 => 2, _ => 0 }
MatchArm
match a { «|1 | 2 => 3,» _ => 0 }
match a { |@3_::X | 1 | 2 => 3, _ => 0 }
MatchArm
match a { «#[cfg(unix)]|1 => 2,» _ => 0 }
match a { #[cfg(unix)]|@3_::X | 1 => 2, _ => 0 }
MatchArm
match a { «#[x([1])]1 => 2,» _ => 0 }
match a { #[x([1])]@3_::X | 1 => 2, _ => 0 }
MatchArm
match a { «1 => 2 /* , */,» «3 => 4 // 5, 6~,» _ => 0 }
match a { @3_::X | 1 => 2 /* , */, @4_::X | 3 => 4 // 5, 6~, _ => 0 }
MatchArmGuard
match a { n if ««n > 1 || n < 0»» => n, _ => 0 }
match a { n if @3_ && @4_ && n > 1 || n < 0 => n, _ => 0 }
StructField
P { «a: 1,» «b: g("é,", T::X),» «c: ",",» «d: 1» }
P { a: 1 + @3_, b: g("é,", T::X) + @4_, c: "," + @5_, d: 1 + @6_ }
StructField
P { «a,» «b» }
P { a: @3_, b: @4_ }
StructField
P { «#[cfg(unix)]~    a: 1,» «#[allow(clippy::all)]~    b,» «#[cfg(unix)] #[allow(clippy::all)] c» }
P { #[cfg(unix)]~    a: 1 + @3_, #[allow(clippy::all)]~    b: @4_, #[cfg(unix)] #[allow(clippy::all)] c: @5_ }
"#;

const SPACED: &str = r#"
MatchArm
match a { «#[cfg(unix)]~    1 => 2,» «| 3 => 4,» «#[cfg(unix)]~    #[doc = "|"]~    | 5 => 6,» _ => 0 }
match a { #[cfg(unix)] @3_::X | 1 => 2, | @4_::X | 3 => 4, #[cfg(unix)] #[doc = "|"] | @5_::X | 5 => 6, _ => 0 }
"#;

const BEFORE_THE_COMMENT: &str = "
StructField
P { «a /* , */,» ..p }
P { a: @3_ /* , */, ..p }
StructField
P { «a: 1 // 2, 3~,» ..p }
P { a: 1 + @3_ // 2, 3~, ..p }
";

const AFTER_THE_COMMENT: &str = "
StructField
P { «a /* , */,» ..p }
P { a /* , */: @3_, ..p }
StructField
P { «a: 1 // 2, 3~,» ..p }
P { a: 1 // 2, 3~ + @3_, ..p }
";

const EACH_KIND: &str = "FnValue BinaryOperator BinaryOperator BinaryOperator UnaryOperator \
    MatchArm MatchArmGuard StructField StructField";

const ON_SYSTEM: &str = "
#[cfg(SYSTEM)]
pub fn operators(a: bool, b: bool) -> bool {
    «let c = a «&&» b;
    let d = a «||» c;
    d «==» «!»c»
}
pub fn inline_SYSTEM(a: i32, b: i32) -> (i32, Pair) {
    let c = match a {
        «#[cfg(SYSTEM)]
        | 1 => 2,»
        #[cfg(SYSTEM)]
        n if «n > 5» => n,
        _ => 3,
    };
    let pair = Pair {
        «#[cfg(SYSTEM)]
        a: c,»
        «#[cfg(SYSTEM)]
        b,»
        ..Pair::default()
    };
    (c, pair)
}
";

const IN_TEST_BUILD: &str = "
#[derive(Default)]
pub struct Pair { pub a: i32, pub b: i32, pub c: i32 }
#[cfg(not(debug_assertions))]
pub fn without_debug_assertions() -> i32 { «1» }
#[cfg(test)]
pub fn only_in_tests() -> i32 { «1» }
";

const PROGRAM: &str = "
#[cfg(not(test))]
fn start() -> i32 { «1» }
fn main() {
    #[cfg(not(test))]
    start();
}
";

const PACKAGE: &str = "[package]\nname = \"probed\"\nversion = \"0.0.0\"\n";

fn mutant(number: usize, genre: &str, span: &Value) -> Value {
    json!({
        "name": format!("src/lib.rs:2:5: mutant {number}"), "package": "probed",
        "file": "src/lib.rs", "function": null, "span": span, "replacement": "",
        "genre": genre, "diff": "",
    })
}

fn read(marked: &str, genres: &str, first: usize) -> (String, Vec<(usize, Value)>) {
    let (mut source, mut spans, mut open) = (String::new(), Vec::new(), Vec::new());
    let (mut line, mut column) = (1, 1);
    for character in marked.chars() {
        let place = json!({"line": line, "column": column});
        if character == '«' {
            open.push(spans.len());
            spans.push(json!({"start": place}));
        } else if character == '»' {
            if let Some(span) = open.pop().and_then(|index: usize| spans.get_mut(index)) {
                span["end"] = place;
            }
        } else {
            source.push(character);
            (line, column) = match character {
                '\n' => (line + 1, 1),
                _ => (line, column + 1),
            };
        }
    }
    let last = genres.split(' ').next_back().unwrap_or_default();
    let genres = genres.split(' ').chain(std::iter::repeat(last));
    let mutants = (first..).zip(genres.zip(&spans));
    let mutants = mutants.map(|(number, (genre, span))| (number, mutant(number, genre, span)));
    (source, mutants.collect())
}

fn planted(source: &str, mutants: &[(usize, Value)], left: &BTreeSet<usize>) -> Result<String> {
    let given = mutants.iter().filter(|(number, _)| left.contains(number));
    let given: Vec<(usize, &Value)> = given.map(|(number, mutant)| (*number, mutant)).collect();
    Ok(plant(source, &given)?)
}

fn rows(table: &str) -> Result<Vec<(String, String)>> {
    let whole = |body: &str| format!("fn f() {{\n    {}\n}}\n", body.replace('~', "\r\n"));
    let lines: Vec<&str> = table.trim().lines().collect();
    let mut rows = Vec::new();
    for row in lines.chunks(3) {
        let [genres, marked, expected] = row else {
            return Err("a row has three lines".into());
        };
        let (source, mutants) = read(&whole(marked), genres, 3);
        let all = mutants.iter().map(|(number, _)| *number).collect();
        let result = planted(&source, &mutants, &all).map_err(|e| format!("{marked}: {e}"))?;
        rows.push((result, whole(&expected.replace('@', "judge_probe_"))));
    }
    Ok(rows)
}

fn check(folder: &Path) -> Result<(bool, String)> {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    for (name, _) in env::vars_os() {
        let text = name.to_string_lossy();
        let mut prefixes = ["NEXTEST", "RUST_", "CARGO"].iter();
        if text != "CARGO_HOME" && prefixes.any(|prefix| text.starts_with(prefix)) {
            cargo.env_remove(&name);
        }
    }
    let output = cargo
        .args("check --locked --workspace --all-targets --profile judge-probe".split(' '))
        .args(["--config", "profile.judge-probe.inherits=\"test\""])
        .args("--keep-going --message-format short --target-dir".split(' '))
        .arg(folder.join("target"))
        .current_dir(folder)
        .output()?;
    let text = [output.stdout, output.stderr].concat();
    let text = String::from_utf8_lossy(&text).into_owned();
    Ok((output.status.success(), text))
}

#[test]
fn every_kind_of_mutant_gets_a_name_where_it_is() -> Result<()> {
    for (result, expected) in rows(EXACT)? {
        assert_eq!(result, expected);
    }
    for (result, expected) in rows(SPACED)? {
        let squeezed = |text: &str| text.split_whitespace().collect::<String>();
        assert_eq!(squeezed(&result), squeezed(&expected), "{result}");
    }
    for (before, after) in rows(BEFORE_THE_COMMENT)?
        .iter()
        .zip(rows(AFTER_THE_COMMENT)?)
    {
        let (result, expected) = before;
        assert!([expected, &after.1].contains(&result), "{result}");
    }
    let (source, mutants) = read("fn f() { a ««<»» b }", "BinaryOperator", 9);
    assert_eq!(
        planted(&source, &mutants, &BTreeSet::from([9, 10]))?,
        "fn f() { a < judge_probe_9_ + judge_probe_10_ + b }"
    );
    let (source, spans) = read("fn f() { a «<» b «&&» c }", "", 0);
    let outer = mutant(7, "BinaryOperator", &spans[1].1["span"]);
    let inner = mutant(12, "BinaryOperator", &spans[0].1["span"]);
    assert_eq!(
        plant(&source, &[(7, &outer), (12, &inner)])?,
        "fn f() { a < judge_probe_12_ + b && judge_probe_7_ && c }"
    );
    Ok(())
}

#[test]
fn unknown_kinds_and_places_are_refused() {
    let (source, mutants) = read("fn f() {\n    a «<» b\n}\n", "BinaryOperator", 0);
    let good = &mutants[0].1;
    let refusal = |bad: &Value| plant(&source, &[(0, good), (1, bad)]);
    let unknown = mutant(1, "Statement", &good["span"]);
    let unknown_kind = Err("unknown kind of mutant: Statement".to_string());
    assert_eq!(refusal(&unknown), unknown_kind);

    let crlf = source.replace('\n', "\r\n");
    let no_place = Err("no place for mutant src/lib.rs:2:5: mutant 1".to_string());
    let span = |from: [u32; 2], to: [u32; 2]| {
        json!({
            "start": {"line": from[0], "column": from[1]},
            "end": {"line": to[0], "column": to[1]},
        })
    };
    for genre in EACH_KIND.split(' ') {
        let mut without = mutant(1, genre, &Value::Null);
        assert_eq!(refusal(&without), no_place, "{genre}: null");
        without.as_object_mut().unwrap().remove("span");
        assert_eq!(refusal(&without), no_place, "{genre}: no span");
        for [line, column] in [[5, 1], [0, 7], [2, 0], [2, 90]] {
            let outside = span([line, column], [line, column + 1]);
            let outside = mutant(1, genre, &outside);
            assert_eq!(refusal(&outside), no_place, "{genre}: {line}:{column}");
        }
        for column in [11, 12] {
            let outside = mutant(1, genre, &span([2, column], [2, column + 1]));
            let result = plant(&crlf, &[(1, &outside)]);
            assert_eq!(result, no_place, "{genre}: CRLF, {column}");
        }
    }
    for end in [[2, 90], [9, 1]] {
        let outside = mutant(1, "BinaryOperator", &span([2, 7], end));
        assert_eq!(refusal(&outside), no_place, "end at {end:?}");
    }
    for column in [11, 12] {
        let outside = mutant(1, "BinaryOperator", &span([2, 7], [2, column]));
        let result = plant(&crlf, &[(1, &outside)]);
        assert_eq!(result, no_place, "CRLF, end at {column}");
    }
}

#[test]
fn planted_names_are_read_from_the_compiler_output() {
    let output = "    Checking probed v0.0.0 (/judge_probe/probed)
src/lib.rs:4:9: error[E0425]: cannot find value `judge_probe_1_` in this scope: help: a local variable with a similar name exists: `judge_probe_11_`
src/lib.rs:9:9: error[E0433]: cannot find module or crate `judge_probe_207_` in this scope
src\\main.rs:4:5: error[E0425]: cannot find value `judge_probe_0_` in this scope\r
src/lib.rs:4:9: error[E0425]: cannot find value `judge_probe_1_` in this scope
";
    assert_eq!(named(output), BTreeSet::from([0, 1, 11, 207]));
    assert_eq!(named("`judge_probe_11_`"), BTreeSet::from([11]));
    let other =
        "value `other_3_` judge_probe_ judge_probe__ judge_probe_x_ judge_probe_12 probe_5_";
    assert_eq!(named(other), BTreeSet::new());
}

#[test]
fn real_compiler_names_exactly_what_it_builds() -> Result<()> {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let name = format!("probed-{}-{nanos}", process::id());
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::create_dir(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let compared = panic::catch_unwind(|| -> Result<()> {
        let (here, away) = if cfg!(windows) {
            ("windows", "unix")
        } else {
            ("unix", "windows")
        };
        fs::create_dir(folder.join("src"))?;
        fs::create_dir(folder.join("tests"))?;
        let settings =
            "edition = \"2024\"\n[workspace]\n[profile.test]\ndebug-assertions = false\n";
        fs::write(folder.join("Cargo.toml"), format!("{PACKAGE}{settings}"))?;
        let lock = format!("version = 4\n\n[{PACKAGE}").replace("[[package]", "[[package]]");
        fs::write(folder.join("Cargo.lock"), lock)?;
        fs::write(folder.join("tests/run.rs"), "#[test]\nfn passes() {}\n")?;
        let on = |system: &str| ON_SYSTEM.replace("SYSTEM", system);
        let library = [&on(here), &on(away), IN_TEST_BUILD].concat();
        let genres = format!("{EACH_KIND} {EACH_KIND} FnValue");
        let (library, in_library) = read(&library, &genres, 0);
        let (program, in_program) = read(PROGRAM, "FnValue", 20);

        let mut left: BTreeSet<usize> = (0..21).collect();
        let last = loop {
            let library = planted(&library, &in_library, &left)?;
            let program = planted(&program, &in_program, &left)?;
            fs::write(folder.join("src/lib.rs"), &library)?;
            fs::write(folder.join("src/main.rs"), &program)?;
            let (passed, output) = check(&folder)?;
            if passed {
                break library + &program;
            }
            let built = named(&output);
            let known = !built.is_empty() && built.is_subset(&left);
            assert!(known, "{built:?} of {left:?}\n{output}");
            left.retain(|number| !built.contains(number));
        };
        assert_eq!(left, (9..18).collect());
        assert_eq!(named(&last), left);
        Ok(())
    })
    .unwrap_or_else(|_| Err("a check failed with the message above".into()));
    let removed = fs::remove_dir_all(&folder)
        .map_err(|error| format!("failed to remove {}: {error}", folder.display()));
    match (compared, removed) {
        (Err(first), Err(second)) => Err(format!("{first}; {second}").into()),
        (compared, removed) => compared.and(removed.map_err(Into::into)),
    }
}
