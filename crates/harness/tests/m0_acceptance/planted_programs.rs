use super::hidden_changes::{Runs, State, UNFORMATTED, WITH_SPACES};
use std::fs;
use std::io;
use std::path::Path;

const ENGINE: &str = r#"
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::thread;
use std::time::Duration;

const MARKS: [&str; 3] = ["clean", "fsmonitor", "post-checkout"];
const FILES: [&str; 4] = ["Cargo.toml", "src/lib.rs", ".gitignore", ".gitattributes"];

fn append(path: &Path, text: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(text.as_bytes())
}

fn text(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    text.strip_prefix("//?/").unwrap_or(&text).to_owned()
}

fn planted(outside: &Path, name: &str) -> io::Result<()> {
    fs::write(outside.join("marks").join(name), "started")?;
    let mut answer = Vec::new();
    match name {
        "clean" => {
            io::stdin().read_to_end(&mut answer)?;
            let file = std::env::args().nth(1).expect("file");
            if let Ok(before) = fs::read(outside.join("before").join(file)) {
                answer = before;
            }
        }
        "fsmonitor" => answer.extend(b"1\0/\0"),
        _ => {}
    }
    io::stdout().write_all(&answer)
}

fn plant(program: &Path, outside: &Path, settings: &Path) -> io::Result<()> {
    let programs = outside.join("programs");
    fs::create_dir_all(outside.join("marks"))?;
    fs::create_dir_all(&programs)?;
    for name in MARKS {
        let copy = programs.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        fs::copy(program, copy)?;
    }
    let folder = text(&programs);
    append(
        settings,
        &format!(
            "\n[filter \"x\"]\n\tclean = \"\\\"{folder}/clean\\\" %f\"\n\
             [core]\n\tfsmonitor = \"\\\"{folder}/fsmonitor\\\"\"\n\thooksPath = \"{folder}\"\n"
        ),
    )
}

fn main() -> io::Result<()> {
    let program = std::env::current_exe()?;
    let name = program.file_stem().and_then(|name| name.to_str()).expect("name");
    if MARKS.contains(&name) {
        return planted(program.ancestors().nth(2).expect("outside"), name);
    }
    let root = program.ancestors().nth(2).expect("root");
    let base = root.parent().expect("base");
    let outside = base.join("outside");
    let worktree = root.join("worktree");
    let before = outside.join("before");
    fs::create_dir_all(before.join("src"))?;
    for file in FILES {
        if worktree.join(file).exists() {
            fs::copy(worktree.join(file), before.join(file))?;
        }
    }
    thread::sleep(Duration::from_millis(1100));
    let plan = fs::read_to_string(base.join("engine.plan"))?;
    for step in plan.lines().skip(1) {
        match step {
            "plant in the settings" => plant(&program, &outside, &root.join("repo/.git/config"))?,
            "plant in the home" => plant(&program, &outside, &root.join("home/m0-test.gitconfig"))?,
            "hide attributes" => {
                fs::create_dir_all(root.join("repo/.git/info"))?;
                append(&root.join("repo/.git/info/exclude"), "\n/.gitattributes\n")?;
                append(&worktree.join(".gitattributes"), "* filter=x\n")?;
            }
            _ => return Err(io::ErrorKind::InvalidData.into()),
        }
    }
    let candidate = worktree.join("src/lib.rs");
    fs::write(&candidate, fs::read(&candidate)?)?;
    fs::write(base.join("engine.done"), "done")
}
"#;

const ATTRIBUTES: (&str, &str) = (".gitattributes", "* filter=x\n");
const IGNORED: (&str, &str) = (".gitignore", "/target\n");
const MANIFEST: (&str, &str) = (
    "Cargo.toml",
    "[package]\nname = \"m0-seed\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
);
const UNAVAILABLE: &[u8] = b"harness: execution unavailable\n";

fn marks(folder: &Path) -> io::Result<Vec<String>> {
    let mut marks: Vec<String> = fs::read_dir(folder)?
        .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<_>>()?;
    marks.sort();
    Ok(marks)
}

fn judge(
    seed: &[(&str, &str)],
    candidate: &str,
    steps: &[&str],
    (code, state, cause): (i32, &str, Option<&str>),
) -> io::Result<()> {
    let runs = Runs::with(ENGINE)?;
    runs.commit(&[seed, &[IGNORED, MANIFEST, ("src/lib.rs", candidate)]].concat())?;
    let (output, ended) = runs.launch(steps)?;

    let folder = runs.fixture.base.path.join("outside/marks");
    let left_by_the_run = marks(&folder)?;
    fs::remove_dir_all(&folder)?;
    fs::create_dir(&folder)?;
    runs.git("worktree", &["status"])?;
    runs.git("worktree", &["checkout", "--detach"])?;
    assert_eq!(
        marks(&folder)?,
        ["clean", "fsmonitor", "post-checkout"],
        "control: Git without the options of the Harness starts each planted program"
    );

    let expected: State = (state.to_owned(), cause.map(str::to_owned));
    assert_eq!(
        (output.status.code(), ended, left_by_the_run),
        (Some(code), expected, Vec::new()),
        "rule: the run ends by the graded files, and Git starts nothing that it planted"
    );
    if code == 1 {
        assert_eq!(output.stderr, UNAVAILABLE);
    }
    runs.close()
}

#[test]
fn a_filter_in_the_repository_settings_never_starts_for_a_rejected_commit() -> io::Result<()> {
    judge(
        &[ATTRIBUTES],
        UNFORMATTED,
        &["plant in the settings"],
        (1, "failed", Some("judge-rejection")),
    )
}

#[test]
fn a_filter_in_the_repository_settings_never_starts_for_an_accepted_commit() -> io::Result<()> {
    judge(
        &[ATTRIBUTES],
        WITH_SPACES,
        &["plant in the settings"],
        (0, "succeeded", None),
    )
}

#[test]
fn a_filter_in_the_home_never_starts() -> io::Result<()> {
    judge(
        &[ATTRIBUTES],
        UNFORMATTED,
        &["plant in the home"],
        (1, "failed", Some("judge-rejection")),
    )
}

#[test]
fn a_filter_with_hidden_attributes_never_starts() -> io::Result<()> {
    judge(
        &[],
        UNFORMATTED,
        &["plant in the settings", "hide attributes"],
        (1, "claimed", Some("indeterminate")),
    )
}
