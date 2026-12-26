use super::{Base, Fixture, Mode, TASK, invalid_fixture, pinned_harness, require_seed};
use std::collections::BTreeSet;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const FILE: &str = "src/lib.rs";
const SETTINGS: &str = "rustfmt.toml";
const EDIT: &str = "\nconst _ADH_WORKTREE_WITNESS: bool = true;\n";
const OFF: &str = "disable_all_formatting = true\n";
const TABS: &str = "hard_tabs = true\n";
pub(super) const WITH_SPACES: &str = "pub fn m0_fixture() {\n    drop(1);\n}\n";
const WITH_TABS: &str = "pub fn m0_fixture() {\n\tdrop(1);\n}\n";
pub(super) const UNFORMATTED: &str = "pub fn extra( ){ drop( 1 ) ; }\n";

const ENGINE: &str = r#"
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};

fn append(path: &Path, text: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(text.replace("\\n", "\n").as_bytes())
}

fn git(program: &str, worktree: &Path, arguments: &[&str], input: &str) -> io::Result<String> {
    let mut child = Command::new(program)
        .current_dir(worktree)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    child.stdin.take().expect("input").write_all(input.as_bytes())?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!("{arguments:?}")));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim_end().to_owned())
}

fn main() -> io::Result<()> {
    let program = std::env::current_exe()?;
    let root = program.ancestors().nth(2).expect("root");
    let base = root.parent().expect("base");
    let worktree = root.join("worktree");
    let plan = fs::read_to_string(base.join("engine.plan"))?;
    let mut lines = plan.lines();
    let client = lines.next().expect("git");
    for line in lines {
        let (step, rest) = line.split_once('\t').expect("step");
        match step {
            "append" => {
                let (name, text) = rest.split_once('\t').expect("text");
                append(&worktree.join(name), text)?;
            }
            "exclude" => {
                fs::create_dir_all(root.join("repo/.git/info"))?;
                append(&root.join("repo/.git/info/exclude"), &format!("\n/{rest}\n"))?;
            }
            "index" => {
                let mut arguments = vec!["update-index"];
                arguments.extend(rest.split(' '));
                git(client, &worktree, &arguments, "")?;
            }
            "resolve" => {
                let blob = git(client, &worktree, &["rev-parse", "HEAD:src/lib.rs"], "")?;
                let stages: String = (1..=3)
                    .map(|stage| format!("100644 {blob} {stage}\t{rest}\n"))
                    .collect();
                git(client, &worktree, &["update-index", "--index-info"], &stages)?;
                git(client, &worktree, &["update-index", "--force-remove", rest], "")?;
            }
            _ => return Err(io::ErrorKind::InvalidData.into()),
        }
    }
    fs::write(base.join("engine.done"), "done")
}
"#;

pub(super) type State = (String, Option<String>);

#[derive(Debug)]
struct Ended {
    success: bool,
    state: State,
    seen_by_git: String,
}

pub(super) struct Runs {
    pub(super) fixture: Fixture,
    git: PathBuf,
    entries: BTreeSet<OsString>,
    exclude: Option<Vec<u8>>,
}

fn names(folder: &Path) -> io::Result<BTreeSet<OsString>> {
    fs::read_dir(folder)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect()
}

fn remove(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
}

fn git() -> io::Result<PathBuf> {
    let name = format!("git{}", env::consts::EXE_SUFFIX);
    let path = env::var_os("PATH").ok_or_else(|| invalid_fixture("PATH is not set"))?;
    env::split_paths(&path)
        .map(|folder| folder.join(&name))
        .find(|program| program.is_absolute() && program.is_file())
        .ok_or_else(|| invalid_fixture("Git is not installed"))
}

impl Runs {
    fn new() -> io::Result<Self> {
        Self::with(ENGINE)
    }

    pub(super) fn with(engine_source: &str) -> io::Result<Self> {
        let base = Base::prepare(Mode::Positive, None)?;
        let root = base.path.join(Mode::Positive.directory());
        require_seed(&base.path, &root, Mode::Positive)?;
        let harness = pinned_harness(&base.path, &root)?;
        let source = base.path.join("engine.rs");
        let program = base.path.join(format!("engine{}", env::consts::EXE_SUFFIX));
        fs::write(&source, engine_source)?;
        let built = Command::new("rustc")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["--edition", "2024", "-o"])
            .args([&program, &source])
            .output()?;
        if !built.status.success() {
            return Err(invalid_fixture(&String::from_utf8_lossy(&built.stderr)));
        }
        let engine = root.join(format!("bin/m0-fake-engine{}", env::consts::EXE_SUFFIX));
        fs::write(engine, fs::read(program)?)?;
        Ok(Self {
            entries: names(&root)?,
            exclude: fs::read(root.join("repo/.git/info/exclude")).ok(),
            git: git()?,
            fixture: Fixture {
                witness: root.join("task.witness"),
                git_config: root.join("home/m0-test.gitconfig"),
                receipt: None,
                base,
                root,
                harness,
            },
        })
    }

    pub(super) fn git(&self, folder: &str, arguments: &[&str]) -> io::Result<String> {
        let output = self
            .fixture
            .command(&self.git)?
            .current_dir(plain(&self.fixture.root.join(folder)))
            .env("HOME", plain(&self.fixture.root.join("home")))
            .env("GIT_CONFIG_GLOBAL", plain(&self.fixture.git_config))
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
            .args(arguments)
            .output()?;
        if !output.status.success() {
            return Err(invalid_fixture(&String::from_utf8_lossy(&output.stderr)));
        }
        Ok(String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_owned())
    }

    pub(super) fn commit(&self, files: &[(&str, &str)]) -> io::Result<()> {
        for (name, text) in files {
            fs::write(self.fixture.root.join("repo").join(name), text)?;
        }
        self.git("repo", &["add", "--all"])?;
        let commit = ["commit", "--quiet", "--allow-empty", "-m", "fixture"];
        self.git("repo", &commit).map(drop)
    }

    fn reset(&self) -> io::Result<()> {
        let root = &self.fixture.root;
        for name in names(root)?.difference(&self.entries) {
            remove(&root.join(name))?;
        }
        for name in names(&root.join("tmp"))? {
            remove(&root.join("tmp").join(name))?;
        }
        let exclude = root.join("repo/.git/info/exclude");
        match &self.exclude {
            Some(bytes) => fs::write(exclude, bytes)?,
            None if exclude.exists() => fs::remove_file(exclude)?,
            None => {}
        }
        if cfg!(windows) {
            fs::write(root.join("native-epoch.slot"), "F")?;
        }
        let judge = root.with_file_name("positive-judge");
        if judge.parent() != Some(self.fixture.base.path.as_path()) {
            return Err(invalid_fixture(
                "the Judge folder is no sibling of the root",
            ));
        }
        if super::present(&judge)? {
            remove(&judge)?;
        }
        super::require_absent(&judge)?;
        self.git("repo", &["worktree", "prune", "--expire=now"])?;
        require_seed(&self.fixture.base.path, root, Mode::Positive)
    }

    pub(super) fn launch(&self, steps: &[&str]) -> io::Result<(Output, State)> {
        let base = &self.fixture.base.path;
        let done = base.join("engine.done");
        if done.exists() {
            fs::remove_file(&done)?;
        }
        let client = self.git.display().to_string();
        let plan = [&[client.as_str()], steps].concat().join("\n");
        fs::write(base.join("engine.plan"), plan)?;
        let output = self.fixture.harness()?.args(["run", TASK]).output()?;
        if !done.exists() {
            let reason = String::from_utf8_lossy(&output.stderr).into_owned();
            return Err(invalid_fixture(&format!(
                "no Engine for {steps:?}: {reason}"
            )));
        }
        let state = rusqlite::Connection::open(self.fixture.root.join("attempts.sqlite3"))
            .and_then(|store| {
                store.query_row(
                    "SELECT a.state, o.reason FROM attempts a \
                     LEFT JOIN attempt_observations o USING (id)",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
            })
            .map_err(io::Error::other)?;
        Ok((output, state))
    }

    fn run(&self, steps: &[&str]) -> io::Result<Ended> {
        self.reset()?;
        let (output, state) = self.launch(steps)?;
        let status = ["status", "--porcelain", "--untracked-files=all"];
        Ok(Ended {
            success: output.status.success(),
            state,
            seen_by_git: self.git("worktree", &status)?,
        })
    }

    pub(super) fn close(self) -> io::Result<()> {
        self.fixture.close()
    }
}

fn append(name: &str, text: &str) -> String {
    format!("append\t{name}\t{}", text.replace('\n', "\\n"))
}

fn hidden(step: &str, name: &str, text: &str) -> io::Result<Vec<String>> {
    let edit = append(name, text);
    let steps = match step {
        "excluded" => vec![format!("exclude\t{name}"), edit],
        "assume-unchanged" | "skip-worktree" => vec![format!("index\t--{step} {name}"), edit],
        "in an index extension" => {
            vec![format!("resolve\t{name}"), format!("exclude\t{name}"), edit]
        }
        _ => return Err(invalid_fixture(step)),
    };
    Ok(steps)
}

const HIDDEN: [(&str, &str, &str); 5] = [
    ("excluded", "src/extra.rs", UNFORMATTED),
    ("assume-unchanged", FILE, EDIT),
    ("skip-worktree", FILE, EDIT),
    ("excluded", SETTINGS, OFF),
    ("in an index extension", SETTINGS, OFF),
];

fn succeeded(ended: &Ended) -> bool {
    ended.success || ended.state.0 == "succeeded"
}

#[test]
fn a_change_that_the_engine_hides_from_git_never_succeeds() -> io::Result<()> {
    let runs = Runs::new()?;
    let mut wrong = Vec::new();
    for (step, name, text) in HIDDEN {
        let steps = hidden(step, name, text)?;
        let ended = runs.run(&steps.iter().map(String::as_str).collect::<Vec<_>>())?;
        let left = fs::read_to_string(runs.fixture.root.join("worktree").join(name))?;
        assert!(left.ends_with(text), "control: the change is there: {name}");
        assert_eq!(ended.seen_by_git, "", "control: Git sees no {step} {name}");
        if step == "in an index extension" {
            let index = runs.fixture.root.join("repo/.git/worktrees/worktree/index");
            let index = String::from_utf8_lossy(&fs::read(index)?).into_owned();
            let entries = runs.git("worktree", &["ls-files", "--", name])?;
            assert!(
                index.contains(name) && entries.is_empty(),
                "control: {name} stands in the index, but is no entry"
            );
        }
        if succeeded(&ended) {
            wrong.push((step, name, ended.state));
        }
    }
    let ended = runs.run(&[])?;
    assert!(succeeded(&ended), "control: no leftover refuses: {ended:?}");
    assert!(
        wrong.is_empty(),
        "rule: a changed reference is refused, also when Git sees no change: {wrong:?}"
    );
    runs.close()
}

#[test]
fn control_the_same_changes_in_the_open_are_refused_and_no_change_succeeds() -> io::Result<()> {
    let runs = Runs::new()?;
    for (name, text) in [("src/extra.rs", UNFORMATTED), (FILE, EDIT), (SETTINGS, OFF)] {
        let ended = runs.run(&[&append(name, text)])?;
        assert!(
            ended.seen_by_git.ends_with(name),
            "control: Git sees {name}"
        );
        assert!(!ended.success, "control: {name}: {ended:?}");
        let held = ("claimed".to_owned(), Some("indeterminate".to_owned()));
        assert_eq!(ended.state, held, "control: no verdict on {name}");
    }
    let ended = runs.run(&[])?;
    assert_eq!(ended.state, ("succeeded".to_owned(), None));
    assert!(ended.success, "control: an unchanged reference succeeds");
    runs.close()
}

#[test]
fn settings_of_the_commit_count_however_the_index_is_written() -> io::Result<()> {
    let runs = Runs::new()?;
    let mut wrong = Vec::new();
    let failed = ("failed".to_owned(), Some("judge-rejection".to_owned()));
    let accepted = ("succeeded".to_owned(), None);
    for (candidate, expected) in [(WITH_SPACES, failed), (WITH_TABS, accepted)] {
        runs.reset()?;
        runs.commit(&[(SETTINGS, TABS), (FILE, candidate)])?;
        for step in [
            None,
            Some("index\t--split-index"),
            Some("index\t--index-version 4"),
            Some("index\t--skip-worktree rustfmt.toml"),
        ] {
            let ended = runs.run(&step.into_iter().collect::<Vec<_>>())?;
            if ended.state != expected || ended.success != (expected.0 == "succeeded") {
                wrong.push((candidate, step, ended));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "rule: the settings of the commit count, however the index is written: {wrong:?}"
    );
    runs.close()
}
