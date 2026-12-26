use crate::inner_judge::{run, verdict};
use crate::worktree::tests::Seed;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const FILE: &str = "src/lib.rs";
const FORMATTED: &str = "pub fn m0_fixture() {\n    drop(1);\n}\n";
const UNFORMATTED: &str = "pub fn m0_fixture() {\n  drop( 1 );\n}\n";
const GOOD_EDIT: &str = "\nconst _ADH_WORKTREE_WITNESS: bool = true;\n";
const BAD_EDIT: &str = "\nconst _ADH_WORKTREE_WITNESS:bool=true;\n";
const NAMES: [&str; 2] = ["rustfmt.toml", ".rustfmt.toml"];
const OFF: &str = "disable_all_formatting = true\n";
const TABS: &str = "hard_tabs = true\n";
const BAD_UNLESS_EXPANDED: &str = r#"pub fn m0_fixture() -> (&'static str, &'static str) {
    (
        "$Id$",
        "a second text that is long enough",
    )
}
"#;

type Verdict = Result<bool, String>;

fn formatter() -> io::Result<PathBuf> {
    let output = Command::new("rustc")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["--print", "sysroot"])
        .output()?;
    let sysroot = String::from_utf8(output.stdout).map_err(io::Error::other)?;
    Path::new(sysroot.trim_end())
        .join("bin")
        .join(format!("rustfmt{}", std::env::consts::EXE_SUFFIX))
        .canonicalize()
        .map(plain)
}

#[cfg(windows)]
fn plain(path: PathBuf) -> PathBuf {
    crate::native_boundary::plain_path(&path).unwrap_or(path)
}

#[cfg(not(windows))]
fn plain(path: PathBuf) -> PathBuf {
    path
}

fn judged(seed: &Seed, folder: &Path) -> io::Result<Verdict> {
    let path = seed.fixture.base.join("judge.output");
    let mut output = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    let stage = seed.run.stage(Duration::from_secs(15))?;
    let status = run(
        &formatter()?,
        folder,
        &seed.home,
        &seed.temp,
        output.try_clone()?,
        &stage,
    )?;
    Ok(verdict(status, &mut output).map_err(|error| error.to_string()))
}

fn replay_of(case: &str, candidate: &str) -> io::Result<(Seed, PathBuf)> {
    let seed = Seed::new(case)?;
    let folder = seed.root.join("judge-replay");
    fs::create_dir_all(folder.join("src"))?;
    fs::write(folder.join(FILE), candidate)?;
    Ok((seed, folder))
}

fn assert_only_the_candidate_counts(
    case: &str,
    places: impl Fn(&Seed) -> Vec<PathBuf>,
) -> TestResult {
    let mut wrong = Vec::new();
    for (candidate, accepted, settings) in [(UNFORMATTED, false, OFF), (FORMATTED, true, TABS)] {
        let (seed, folder) = replay_of(&format!("{case}-{accepted}"), candidate)?;
        assert_eq!(
            judged(&seed, &folder)?,
            Ok(accepted),
            "control: without a stray file"
        );
        for index in 0..places(&seed).len() {
            let (seed, folder) = replay_of(&format!("{case}-{accepted}-{index}"), candidate)?;
            let path = places(&seed).swap_remove(index);
            fs::create_dir_all(path.parent().ok_or("no folder")?)?;
            fs::write(&path, settings)?;
            let verdict = judged(&seed, &folder)?;
            if verdict != Ok(accepted) {
                let place = path.strip_prefix(&seed.fixture.base)?.to_path_buf();
                wrong.push((place, settings.trim_end(), verdict));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "rule: the verdict depends only on the candidate: {wrong:?}"
    );
    Ok(())
}

fn named(folder: &Path) -> Vec<PathBuf> {
    NAMES.iter().map(|name| folder.join(name)).collect()
}

#[test]
fn a_settings_file_in_the_folder_of_the_replay_changes_no_verdict() -> TestResult {
    assert_only_the_candidate_counts("settings-parent", |seed| named(&seed.root))
}

#[test]
fn a_settings_file_in_a_higher_folder_changes_no_verdict() -> TestResult {
    assert_only_the_candidate_counts("settings-above", |seed| named(&seed.fixture.base))
}

#[test]
fn a_settings_file_of_the_user_changes_no_verdict() -> TestResult {
    assert_only_the_candidate_counts("settings-user", |seed| {
        ["", ".config/rustfmt", "AppData/Roaming/rustfmt"]
            .iter()
            .flat_map(|folder| named(&seed.home.join(folder)))
            .collect()
    })
}

fn replayed(seed: &Seed, edit: &str, settings: Option<(&str, &str)>) -> io::Result<Verdict> {
    let target = seed.sealed()?;
    OpenOptions::new()
        .append(true)
        .open(target.path.join(FILE))?
        .write_all(edit.as_bytes())?;
    if let Some((name, text)) = settings {
        fs::write(seed.root.join(name), text)?;
    }
    let replay = seed.replay(&target)?;
    judged(seed, &replay.path)
}

#[test]
fn a_settings_file_that_the_engine_leaves_changes_no_verdict() -> TestResult {
    let mut wrong = Vec::new();
    for (index, name) in NAMES.into_iter().enumerate() {
        for (edit, accepted, text) in [(BAD_EDIT, false, OFF), (GOOD_EDIT, true, TABS)] {
            let seed = Seed::new(&format!("engine-settings-{index}-{accepted}"))?;
            seed.commit_file(FILE, FORMATTED)?;
            let verdict = replayed(&seed, edit, Some((name, text)))?;
            if verdict != Ok(accepted) {
                wrong.push((name, text.trim_end(), verdict));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "rule: the verdict depends only on the candidate: {wrong:?}"
    );
    Ok(())
}

#[test]
fn control_an_edit_without_settings_from_the_engine_is_graded_by_its_format() -> TestResult {
    for (edit, accepted) in [(BAD_EDIT, false), (GOOD_EDIT, true)] {
        let seed = Seed::new(&format!("engine-plain-{accepted}"))?;
        seed.commit_file(FILE, FORMATTED)?;
        assert_eq!(replayed(&seed, edit, None)?, Ok(accepted));
    }
    Ok(())
}

fn graded_seed(case: &str, attributes: Option<&str>) -> io::Result<Result<Verdict, String>> {
    let seed = Seed::new(case)?;
    seed.commit_file(FILE, BAD_UNLESS_EXPANDED)?;
    if let Some(name) = attributes {
        let path = seed.root.join(name);
        fs::create_dir_all(path.parent().ok_or(io::ErrorKind::NotFound)?)?;
        fs::write(path, "* ident\n")?;
    }
    match seed.prepare() {
        Ok(target) => judged(&seed, &target.path).map(Ok),
        Err(refused) => Ok(Err(refused.to_string())),
    }
}

#[test]
fn a_badly_formatted_commit_never_passes_through_outside_attributes() -> TestResult {
    let mut accepted = Vec::new();
    for (index, name) in ["repo/.git/info/attributes", "home/.config/git/attributes"]
        .into_iter()
        .enumerate()
    {
        let verdict = graded_seed(&format!("attributes-{index}"), Some(name))?;
        if !matches!(verdict, Err(_) | Ok(Ok(false))) {
            accepted.push((name, verdict));
        }
    }
    assert!(
        accepted.is_empty(),
        "rule: outside attributes change nothing, or the run is refused: {accepted:?}"
    );
    Ok(())
}

#[test]
fn control_the_same_commit_without_outside_attributes_is_rejected() -> TestResult {
    assert_eq!(graded_seed("attributes-none", None)?, Ok(Ok(false)));
    Ok(())
}
