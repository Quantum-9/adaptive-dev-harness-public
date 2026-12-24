use super::{PROGRAM, judged, reserve};
use crate::controller::ATTEMPT;
use crate::reservation::Reservation;
use crate::storage::{Claim, Store};
use crate::worktree::Worktree;
use crate::worktree::tests::Seed;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

#[cfg(windows)]
#[path = "windows_judge_private_tests.rs"]
mod private;

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Verdict = Result<bool, String>;

const SETTINGS: &str = ".cargo/config.toml";
const LEFT: &str = "[env]\nADH_LEFT = \"by the Engine\"\n";
const OCCUPIED: &str = "control path already occupied";
const PLANTED: &str = "planted.txt";
const COMMITTED: [(&str, &str); 3] = [
    ("src/lib.rs", "pub fn m0_fixture() {}\n"),
    (".gitignore", "*.log\n"),
    ("notes.txt", "one\r\ntwo\n"),
];
const HOMES: [&str; 2] = ["HOME", "USERPROFILE"];
const TEMPS: [&str; 3] = ["TMP", "TEMP", "TMPDIR"];

const STAND_IN: &str = r#"
use std::path::{Path, PathBuf};
use std::{env, fs, io, process};

const REJECTION: &str = "FAIL fmt: last 40 lines\nDiff in src/lib.rs:1:\n";
const REJECTED: i32 = if cfg!(windows) { 3 } else { 1 };

fn note(report: &mut String, kind: &str, name: &Path, value: &[u8]) {
    let (name, value) = (name.display(), value.escape_ascii());
    report.push_str(&format!("{kind}\t{name}\t{value}\n"));
}

#[cfg(unix)]
fn identity(folder: &Path) -> io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(folder).map(|data| format!("{}:{}", data.dev(), data.ino()))
}

#[cfg(windows)]
fn identity(folder: &Path) -> io::Result<String> {
    folder.canonicalize().map(|path| path.display().to_string())
}

#[cfg(unix)]
fn mode(folder: &Path) -> io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(folder).map(|data| format!("{:o}", data.mode() & 0o7777))
}

#[cfg(windows)]
fn mode(folder: &Path) -> io::Result<String> {
    fs::metadata(folder).map(|_| "none".to_owned())
}

fn files(report: &mut String, root: &Path, folder: &Path) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path == root.join(".git") {
            continue;
        }
        if path.is_dir() {
            files(report, root, &path)?;
        } else {
            let name = path.strip_prefix(root).map_err(io::Error::other)?;
            note(report, "file", name, &fs::read(&path)?);
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let program = env::current_exe()?;
    let ending = fs::read_to_string(program.with_file_name("ending"))?;
    let arguments: Vec<_> = env::args_os().collect();
    let named = |flag: &str| {
        let at = arguments.iter().position(|argument| argument == flag)?;
        arguments.get(at + 1).map(PathBuf::from)
    };
    let current = env::current_dir()?;
    let workspace = named("--workspace").unwrap_or_else(|| current.clone());
    let mut report = String::new();
    files(&mut report, &workspace, &workspace)?;
    let mut folders = vec![current, workspace];
    folders.extend(named("--temp"));
    let temporary = ["TMP", "TEMP", "TMPDIR"].into_iter().filter_map(env::var_os);
    folders.extend(temporary.map(PathBuf::from));
    for above in folders.iter().flat_map(|folder| folder.ancestors()) {
        let settings = above.join(".cargo/config.toml");
        if let Ok(text) = fs::read(&settings) {
            note(&mut report, "settings", &settings, &text);
        }
    }
    for name in ["HOME", "USERPROFILE", "TMP", "TEMP", "TMPDIR"] {
        if let Some(folder) = env::var_os(name).map(PathBuf::from) {
            note(&mut report, "mode", Path::new(name), mode(&folder)?.as_bytes());
            for above in folder.ancestors() {
                if let Ok(identity) = identity(above) {
                    note(&mut report, "variable", Path::new(name), identity.as_bytes());
                }
            }
            folders.push(folder);
        }
    }
    for folder in &folders {
        note(&mut report, "folder", folder, b"");
    }
    fs::write(program.with_file_name("report"), report)?;
    let planted = folders.iter().any(|folder| folder.join("planted.txt").exists());
    let (text, code) = match ending.as_str() {
        "accept" => ("", 0),
        "accept if planted" if planted => ("", 0),
        "reject" | "accept if planted" => (REJECTION, REJECTED),
        "silent 1" => ("", 1),
        "crash 101" => (REJECTION, 101),
        "crash 137" => (REJECTION, 137),
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    print!("{text}");
    process::exit(code)
}
"#;

struct Report(Vec<[String; 3]>);

impl Report {
    fn read(path: &Path) -> io::Result<Option<Self>> {
        let text = match fs::read_to_string(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            text => text?,
        };
        fs::remove_file(path)?;
        text.lines()
            .map(|line| {
                let mut parts = line.splitn(3, '\t').map(str::to_owned);
                let mut part = || parts.next().ok_or(io::ErrorKind::InvalidData);
                Ok([part()?, part()?, part()?])
            })
            .collect::<io::Result<_>>()
            .map(|lines| Some(Self(lines)))
    }

    fn of(&self, wanted: &str) -> impl Iterator<Item = (&str, &str)> {
        self.0
            .iter()
            .filter(move |[kind, ..]| kind == wanted)
            .map(|[_, name, value]| (name.as_str(), value.as_str()))
    }

    fn files(&self) -> BTreeMap<String, String> {
        self.of("file")
            .map(|(name, bytes)| (name.replace('\\', "/"), bytes.to_owned()))
            .collect()
    }

    fn left_settings(&self) -> Vec<String> {
        let left = LEFT.as_bytes().escape_ascii().to_string();
        let mut seen: Vec<_> = self
            .of("settings")
            .filter(|(_, text)| *text == left)
            .map(|(path, _)| path.to_owned())
            .collect();
        seen.sort();
        seen.dedup();
        seen
    }
}

struct Case {
    _store: Store,
    _reservation: Arc<Reservation>,
    target: Worktree,
    seed: Seed,
}

impl Case {
    fn new(name: &str, extra: &[(&str, &str)]) -> Result<Self, Box<dyn std::error::Error>> {
        let seed = Seed::new(&format!("outer-{name}"))?;
        for (file, content) in COMMITTED.iter().chain(extra) {
            let path = seed.repo.join(file);
            fs::create_dir_all(path.parent().ok_or("no folder")?)?;
            fs::write(path, content)?;
        }
        seed.fixture.git(&seed.repo, &["add", "--all"])?;
        let commit = ["commit", "--quiet", "-m", "outer"];
        seed.fixture.git(&seed.repo, &commit)?;
        let (seed, reservation) = reserve(seed)?;
        let mut store = reservation.open_fresh_store()?;
        store.bind(&reservation.epoch, seed.run.deadline_ns()?, seed.run.wall())?;
        assert!(store.authorize(ATTEMPT, "inert task", "worktree", "fake-engine")?);
        assert_eq!(store.claim(ATTEMPT)?, Claim::Granted);
        let target = seed.prepare()?;
        let case = Self {
            _store: store,
            _reservation: reservation,
            target,
            seed,
        };
        case.build_stand_in()?;
        Ok(case)
    }

    fn trusted(&self) -> PathBuf {
        self.seed.fixture.base.join("trusted")
    }

    fn build_stand_in(&self) -> io::Result<()> {
        let program = self.trusted().join("bin").join(PROGRAM);
        let source = self.trusted().join("stand-in.rs");
        fs::create_dir_all(self.trusted().join("bin"))?;
        fs::write(&source, STAND_IN)?;
        let output = Command::new("rustc")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["--edition", "2024", "-o"])
            .args([&program, &source])
            .output()?;
        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr).into_owned();
            return Err(io::Error::other(reason));
        }
        Ok(())
    }

    fn run(&self, ending: &str) -> io::Result<(Verdict, Option<Report>)> {
        let program = self.trusted().join("bin").join(PROGRAM);
        fs::write(program.with_file_name("ending"), ending)?;
        let verdict = judged(&self.seed, &self.target, &self.trusted(), &program);
        let report = Report::read(&program.with_file_name("report"))?;
        let verdict = verdict.map_err(|error| error.to_string());
        if let Err(reason) = &verdict
            && reason.contains(OCCUPIED)
        {
            return Err(io::Error::other(format!("fixture: {reason}")));
        }
        Ok((verdict, report))
    }

    fn accepted(&self) -> Result<Report, Box<dyn std::error::Error>> {
        let (verdict, report) = self.run("accept")?;
        assert_eq!(verdict, Ok(true), "control: the Judge runs and accepts");
        Ok(report.ok_or("control: the stand-in ran")?)
    }
}

fn accepted_or_refused(
    name: &str,
    extra: &[(&str, &str)],
    (stray, text): (&str, &str),
) -> Result<Report, Box<dyn std::error::Error>> {
    let case = Case::new(name, extra)?;
    let path = case.target.path.join(stray);
    fs::create_dir_all(path.parent().ok_or("no folder")?)?;
    fs::write(path, text)?;
    let (verdict, report) = case.run("accept")?;
    if let Some(report) = report {
        assert_eq!(verdict, Ok(true), "control: the Judge accepts");
        return Ok(report);
    }
    assert!(verdict.is_err(), "rule: no verdict without a Judge");
    Case::new(&format!("{name}-clean"), extra)?
        .accepted()
        .map_err(|error| format!("{stray} is not why {verdict:?}: {error}").into())
}

fn leave_settings(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder.join(".cargo"))?;
    fs::write(folder.join(SETTINGS), LEFT)
}

fn assert_no_left_settings(report: &Report) {
    let seen = report.left_settings();
    assert!(
        seen.is_empty(),
        "rule: no settings of the Engine lie at or above a folder of the Judge: {seen:?}"
    );
}

fn committed() -> BTreeMap<String, String> {
    COMMITTED
        .iter()
        .map(|(name, text)| {
            let bytes = text.as_bytes().escape_ascii().to_string();
            ((*name).to_owned(), bytes)
        })
        .collect()
}

#[test]
fn settings_that_the_engine_left_in_tmp_are_not_above_the_judge() -> TestResult {
    let case = Case::new("settings-tmp", &[])?;
    leave_settings(&case.seed.temp)?;
    assert_no_left_settings(&case.accepted()?);
    Ok(())
}

#[test]
fn settings_that_the_engine_left_in_the_fixture_root_are_not_above_the_judge() -> TestResult {
    let case = Case::new("settings-root", &[])?;
    leave_settings(&case.seed.root)?;
    assert_no_left_settings(&case.accepted()?);
    Ok(())
}

#[test]
fn untracked_settings_in_the_worktree_are_not_above_the_judge() -> TestResult {
    let report = accepted_or_refused("settings-worktree", &[], (SETTINGS, LEFT))?;
    assert_no_left_settings(&report);
    Ok(())
}

#[test]
fn ignored_settings_in_the_worktree_are_not_above_the_judge() -> TestResult {
    let ignored = [(".gitignore", ".cargo/\n")];
    let report = accepted_or_refused("settings-ignored", &ignored, (SETTINGS, LEFT))?;
    assert_no_left_settings(&report);
    Ok(())
}

#[test]
fn control_the_stand_in_sees_settings_of_its_own_commit() -> TestResult {
    let case = Case::new("settings-commit", &[(SETTINGS, LEFT)])?;
    let seen = case.accepted()?.left_settings();
    assert!(!seen.is_empty(), "control: committed settings are seen");
    Ok(())
}

#[cfg(unix)]
fn identity(folder: &Path) -> io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(folder).map(|data| format!("{}:{}", data.dev(), data.ino()))
}

#[cfg(windows)]
fn identity(folder: &Path) -> io::Result<String> {
    folder.canonicalize().map(|path| path.display().to_string())
}

fn assert_outside_the_fixture(name: &str, variables: &[&str]) -> TestResult {
    let case = Case::new(name, &[])?;
    let mut engine = BTreeMap::new();
    for folder in [
        &case.seed.root,
        &case.seed.repo,
        &case.seed.home,
        &case.seed.temp,
        &case.target.path,
    ] {
        let known = identity(folder)?.as_bytes().escape_ascii().to_string();
        engine.insert(known, folder.strip_prefix(&case.seed.fixture.base)?);
    }
    let report = case.accepted()?;
    let set: Vec<_> = report
        .of("variable")
        .filter(|(variable, _)| variables.contains(variable))
        .collect();
    assert!(!set.is_empty(), "control: one of {variables:?} is set");
    let wrong: Vec<_> = set
        .iter()
        .filter_map(|(variable, above)| engine.get(*above).map(|folder| (variable, folder)))
        .collect();
    assert!(
        wrong.is_empty(),
        "rule: these are not folders that the Engine could write: {wrong:?}"
    );
    Ok(())
}

#[test]
fn the_home_of_the_judge_is_no_folder_that_the_engine_could_write() -> TestResult {
    assert_outside_the_fixture("home", &HOMES)
}

#[test]
fn the_temporary_folder_of_the_judge_is_no_folder_that_the_engine_could_write() -> TestResult {
    assert_outside_the_fixture("temp", &TEMPS)
}

#[cfg(unix)]
#[test]
fn the_home_and_temporary_folders_of_the_judge_have_mode_0700() -> TestResult {
    let report = Case::new("mode", &[])?.accepted()?;
    let modes: Vec<_> = report.of("mode").collect();
    for variables in [&HOMES[..], &TEMPS] {
        assert!(
            modes.iter().any(|(name, _)| variables.contains(name)),
            "control: one of {variables:?} is set"
        );
    }
    assert!(
        modes.iter().all(|(_, mode)| *mode == "700"),
        "rule: the folders of the Judge are for its owner only: {modes:?}"
    );
    Ok(())
}

fn assert_a_stray_file_is_not_there(name: &str, stray: &str) -> TestResult {
    assert_eq!(
        accepted_or_refused(name, &[], (stray, "stray\n"))?.files(),
        committed(),
        "rule: the Judge gets exactly the bytes of the commit"
    );
    Ok(())
}

#[test]
fn an_untracked_file_of_the_worktree_does_not_reach_the_judge() -> TestResult {
    assert_a_stray_file_is_not_there("untracked", "stray.txt")
}

#[test]
fn an_ignored_file_of_the_worktree_does_not_reach_the_judge() -> TestResult {
    assert_a_stray_file_is_not_there("ignored", "stray.log")
}

#[test]
fn control_the_judge_gets_every_byte_of_a_clean_commit() -> TestResult {
    let case = Case::new("clean", &[])?;
    assert_eq!(case.accepted()?.files(), committed());
    Ok(())
}

fn rejections(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            found.extend(rejections(&entry.path())?);
        } else if kind.is_file()
            && String::from_utf8_lossy(&fs::read(entry.path())?).contains("\nDiff in ")
        {
            found.push(entry.path());
        }
    }
    Ok(found)
}

#[test]
fn the_output_that_an_earlier_judge_left_gives_no_verdict() -> TestResult {
    let earlier = Case::new("output-earlier", &[])?;
    let (first, _) = earlier.run("reject")?;
    assert_eq!(first, Ok(false), "control: the earlier run rejects");
    let case = Case::new("output", &[])?;
    let left = rejections(&earlier.seed.root)?;
    for file in &left {
        let place = case.seed.root.join(file.strip_prefix(&earlier.seed.root)?);
        fs::create_dir_all(place.parent().ok_or("no folder")?)?;
        fs::copy(file, place)?;
    }
    let (verdict, report) = case.run("silent 1")?;
    assert!(
        verdict.is_err(),
        "rule: a run without a result of its own is inconclusive: {left:?}"
    );
    assert!(
        report.is_some() || !left.is_empty(),
        "control: only output that was there already stops the start: {verdict:?}"
    );
    Ok(())
}

struct Plants {
    scratch: PathBuf,
    files: BTreeSet<PathBuf>,
}

impl Plants {
    fn new(report: &Report, from: &Case, to: &Case) -> io::Result<Self> {
        let mut plants = Self {
            scratch: std::env::temp_dir().canonicalize()?,
            files: BTreeSet::new(),
        };
        for (folder, _) in report.of("folder") {
            let folder = match Path::new(folder).strip_prefix(&from.seed.fixture.base) {
                Ok(name) => to.seed.fixture.base.join(name),
                Err(_) => PathBuf::from(folder),
            };
            let above = folder.ancestors().find(|above| above.exists());
            let above = above.ok_or(io::ErrorKind::NotFound)?.canonicalize()?;
            let below_scratch =
                above.starts_with(&plants.scratch) && (above != plants.scratch || !folder.exists());
            if below_scratch && !folder.starts_with(&to.target.path) {
                plants.files.insert(folder.join(PLANTED));
                fs::create_dir_all(&folder)?;
                fs::write(folder.join(PLANTED), "planted\n")?;
            }
        }
        Ok(plants)
    }
}

impl Drop for Plants {
    fn drop(&mut self) {
        for file in &self.files {
            drop(fs::remove_file(file));
            for folder in file.ancestors().skip(1) {
                let inside = folder
                    .canonicalize()
                    .is_ok_and(|path| path.starts_with(&self.scratch) && path != self.scratch);
                if !inside || fs::remove_dir(folder).is_err() {
                    break;
                }
            }
        }
    }
}

#[test]
fn a_file_planted_in_a_judge_folder_that_is_already_there_gives_no_verdict() -> TestResult {
    let earlier = Case::new("planted-earlier", &[])?;
    let (first, report) = earlier.run("accept if planted")?;
    assert_eq!(first, Ok(false), "control: nothing is planted yet");
    let report = report.ok_or("control: the stand-in ran")?;
    let case = Case::new("planted", &[])?;
    let plants = Plants::new(&report, &earlier, &case)?;
    let (verdict, _) = case.run("accept if planted")?;
    assert_ne!(
        verdict,
        Ok(true),
        "rule: no verdict comes from a planted file: {:?}",
        plants.files
    );
    Ok(())
}

#[test]
fn control_the_stand_in_accepts_when_its_commit_holds_the_planted_file() -> TestResult {
    let case = Case::new("planted-commit", &[(PLANTED, "planted\n")])?;
    let (verdict, _) = case.run("accept if planted")?;
    assert_eq!(verdict, Ok(true));
    Ok(())
}

#[test]
fn a_judge_that_accepts_gives_true() -> TestResult {
    Case::new("accept", &[])?.accepted()?;
    Ok(())
}

#[test]
fn a_judge_that_rejects_gives_false() -> TestResult {
    let (verdict, _) = Case::new("reject", &[])?.run("reject")?;
    assert_eq!(verdict, Ok(false));
    Ok(())
}

#[test]
fn a_judge_that_ends_otherwise_gives_an_error() -> TestResult {
    let mut wrong = Vec::new();
    for (name, ending) in [
        ("silent", "silent 1"),
        ("crash", "crash 101"),
        ("killed", "crash 137"),
    ] {
        let (verdict, report) = Case::new(name, &[])?.run(ending)?;
        assert!(report.is_some(), "control: the stand-in ran: {verdict:?}");
        if verdict.is_ok() {
            wrong.push((ending, verdict));
        }
    }
    assert!(
        wrong.is_empty(),
        "rule: every other end is inconclusive: {wrong:?}"
    );
    Ok(())
}
