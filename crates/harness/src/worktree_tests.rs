use super::{
    Capture, GREEN_WITNESS, Git, MAX_FIXTURE_BYTES, RED_WITNESS, Worktree, absent, commit_witness,
    drain, optional_bytes, ordinary_directory, prepare, replay_candidate, verify_frozen,
    verify_private_git_home, verify_seed,
};
use crate::lifecycle::Lifecycle;
#[cfg(windows)]
use crate::reservation::tests::add_reparse_point;
use crate::reservation::tests::{Fixture, git, within};
use crate::timeout_policy::Policy;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

#[path = "worktree_attributes_tests.rs"]
mod attributes;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const WITNESS: &str = "src/lib.rs";
const SEALED: &str = "pub fn m0_fixture() {}\n";
const PATIENT: Policy = Policy {
    command: Duration::from_secs(15),
    inactivity: Duration::from_secs(60),
    wall: Duration::from_secs(60),
    grace: Duration::from_millis(1),
};

const FORWARDER: &str = r#"
use std::{env, fs, io, process};

fn main() -> io::Result<()> {
    let program = env::current_exe()?;
    let plan = fs::read_to_string(program.with_extension("plan"))?;
    let [git, when, source, target] = plan.lines().collect::<Vec<_>>()[..] else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let chosen = arguments.iter().any(|argument| argument == when);
    if chosen && target == "answer" {
        print!("{}", fs::read_to_string(source)?);
        return Ok(());
    }
    let status = process::Command::new(git).args(&arguments).status()?;
    if chosen {
        fs::copy(source, target)?;
    }
    process::exit(status.code().unwrap_or(1))
}
"#;

pub(crate) fn unsealed(path: &Path, base: &str, revision: &str, run: &Lifecycle) -> Worktree {
    Worktree {
        lifecycle: run.clone(),
        path: path.to_path_buf(),
        revision: revision.to_owned(),
        base_revision: base.to_owned(),
        capture: None,
        witness: None,
    }
}

pub(crate) struct Seed {
    pub(crate) run: Lifecycle,
    git: PathBuf,
    pub(crate) root: PathBuf,
    pub(crate) repo: PathBuf,
    pub(crate) home: PathBuf,
    pub(crate) temp: PathBuf,
    pub(crate) fixture: Fixture,
}

impl Seed {
    pub(crate) fn new(case: &str) -> io::Result<Self> {
        let fixture = Fixture::new(case)?;
        let root = fixture.root.clone();
        let run = Lifecycle::with_policy(Instant::now(), PATIENT)?;
        #[cfg(windows)]
        let run = run.pinned(&std::sync::Arc::new(fixture.reserve()?));
        let seed = Self {
            run,
            git: git()?,
            repo: root.join("repo"),
            home: root.join("home"),
            temp: root.join("tmp"),
            root,
            fixture,
        };
        seed.git(&["init", "--quiet", "--initial-branch=main", "--template="])?;
        seed.commit_file(WITNESS, SEALED)?;
        Ok(seed)
    }

    fn git(&self, arguments: &[&str]) -> io::Result<String> {
        self.fixture.git(&self.repo, arguments)
    }

    fn write(&self, name: &str, content: &str) -> io::Result<()> {
        let path = self.repo.join(name);
        fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        fs::write(path, content)
    }

    fn commit(&self) -> io::Result<String> {
        self.git(&["commit", "--quiet", "--allow-empty", "-m", "fixture"])?;
        self.git(&["rev-parse", "HEAD"])
    }

    pub(crate) fn commit_file(&self, name: &str, content: &str) -> io::Result<String> {
        self.write(name, content)?;
        self.git(&["add", "--", name])?;
        self.commit()
    }

    fn client(&self) -> Git<'_> {
        Git {
            lifecycle: &self.run,
            executable: &self.git,
            home: &self.home,
            temp: &self.temp,
            hooks: self.home.join("hooks"),
        }
    }

    pub(crate) fn prepare(&self) -> io::Result<Worktree> {
        self.prepare_with(&self.git)
    }

    fn prepare_with(&self, git: &Path) -> io::Result<Worktree> {
        prepare(
            &self.root, &self.repo, git, &self.home, &self.temp, &self.run,
        )
    }

    fn seal(&self, path: &Path, witness: &'static str) -> io::Result<Capture> {
        Capture::seal(&self.client(), path, &self.repo, &self.home, witness)
    }

    pub(crate) fn sealed(&self) -> io::Result<Worktree> {
        let mut target = self.prepare()?;
        target.capture = Some(self.seal(&target.path, WITNESS)?);
        Ok(target)
    }

    fn take(&self, target: &Worktree) -> io::Result<Vec<u8>> {
        target
            .capture
            .as_ref()
            .ok_or(io::ErrorKind::NotFound)?
            .take_witness(&target.path, &self.home)
    }

    pub(crate) fn replay(&self, target: &Worktree) -> io::Result<Worktree> {
        replay_candidate(target, &self.git, &self.home, &self.temp)
    }

    fn frozen(&self, target: &Worktree) -> io::Result<()> {
        verify_frozen(target, &self.git, &self.home, &self.temp)
    }

    fn verify(&self) -> io::Result<()> {
        verify_seed(&self.client(), &self.repo, &self.repo.join(".git"))
    }

    fn forwarder(&self) -> io::Result<PathBuf> {
        let source = self.fixture.base.join("forwarder.rs");
        let program = self
            .fixture
            .base
            .join(format!("forwarder{}", std::env::consts::EXE_SUFFIX));
        fs::write(&source, FORWARDER)?;
        let output = Command::new("rustc")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["--edition", "2024", "-o"])
            .args([&program, &source])
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other(
                String::from_utf8_lossy(&output.stderr).into_owned(),
            ));
        }
        Ok(program)
    }

    fn plan(&self, when: &str, source: &Path, target: &Path) -> io::Result<()> {
        let plan = format!(
            "{}\n{when}\n{}\n{}\n",
            self.git.display(),
            source.display(),
            target.display()
        );
        fs::write(self.fixture.base.join("forwarder.plan"), plan)
    }
}

fn append(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut content = fs::read(path)?;
    content.extend(bytes);
    fs::write(path, content)
}

fn sealed_plus(bytes: &[u8]) -> Vec<u8> {
    [SEALED.as_bytes(), bytes].concat()
}

#[test]
fn a_run_gets_one_linked_worktree_at_the_committed_seed_revision() -> TestResult {
    let seed = Seed::new("prepare")?;
    let head = seed.git(&["rev-parse", "HEAD"])?;
    let target = seed.prepare()?;
    assert_eq!(
        (&target.path, &target.revision, &target.base_revision),
        (&seed.root.join("worktree"), &head, &head)
    );
    assert_eq!(
        seed.fixture.git(&target.path, &["rev-parse", "HEAD"])?,
        head
    );
    let common = seed
        .fixture
        .git(&target.path, &["rev-parse", "--git-common-dir"])?;
    assert_eq!(
        Path::new(&common).canonicalize()?,
        seed.repo.join(".git").canonicalize()?,
        "rule: the worktree is linked to the private seed"
    );
    assert_eq!(fs::read_to_string(target.path.join(WITNESS))?, SEALED);
    Ok(())
}

fn after_a_move(
    case: &str,
    moved: &str,
    change: impl FnOnce(&Seed, &Path) -> io::Result<()>,
) -> io::Result<bool> {
    let seed = Seed::new(case)?;
    seed.commit()?;
    let source = seed.fixture.base.join("source");
    let target = seed.repo.join(".git").join(moved);
    change(&seed, &source)?;
    let forwarder = seed.forwarder()?;
    seed.plan("add", &source, &target)?;
    let prepared = seed.prepare_with(&forwarder).is_ok();
    if fs::read(source)? != fs::read(target)? {
        return Err(io::Error::other("the move did not happen"));
    }
    Ok(prepared)
}

fn earlier_revision(seed: &Seed, source: &Path) -> io::Result<()> {
    fs::write(source, seed.git(&["rev-parse", "HEAD~1"])? + "\n")
}

#[test]
fn a_worktree_at_another_revision_is_refused() -> TestResult {
    let same = |seed: &Seed, source: &Path| fs::copy(seed.repo.join(".git/HEAD"), source).map(drop);
    assert!(after_a_move("same", "HEAD", same)?);
    assert!(
        !after_a_move(
            "other-revision",
            "worktrees/worktree/HEAD",
            earlier_revision
        )?,
        "rule: the worktree has the exact committed seed revision"
    );
    Ok(())
}

#[test]
fn a_seed_whose_branch_moves_during_preparation_is_refused() -> TestResult {
    assert!(
        !after_a_move("moved-branch", "refs/heads/main", earlier_revision)?,
        "rule: the seed keeps its committed revision"
    );
    Ok(())
}

#[test]
fn a_seed_that_leaves_its_branch_during_preparation_is_refused() -> TestResult {
    let detached =
        |seed: &Seed, source: &Path| fs::write(source, seed.git(&["rev-parse", "HEAD"])? + "\n");
    assert!(
        !after_a_move("left-branch", "HEAD", detached)?,
        "rule: preparation leaves the seed unchanged"
    );
    Ok(())
}

#[test]
fn a_seed_whose_index_changes_during_preparation_is_refused() -> TestResult {
    let rewritten = |seed: &Seed, source: &Path| {
        let index = seed.repo.join(".git/index");
        let kept = seed.fixture.base.join("index");
        fs::copy(&index, &kept)?;
        seed.git(&["update-index", "--index-version", "4"])?;
        fs::rename(&index, source)?;
        fs::rename(kept, index)
    };
    assert!(
        !after_a_move("moved-index", "index", rewritten)?,
        "rule: preparation leaves the seed unchanged"
    );
    Ok(())
}

#[test]
fn only_a_full_commit_identity_names_a_revision() -> TestResult {
    let mut seed = Seed::new("identity")?;
    let head = seed.git(&["rev-parse", "HEAD"])?;
    let answer = seed.fixture.base.join("answer");
    let forwarder = seed.forwarder()?;
    seed.plan("rev-parse", &answer, Path::new("answer"))?;
    seed.git = forwarder;
    let short = head.get(..39).ok_or("short identity")?;
    for (text, expected) in [
        (head.clone(), Some(head.clone())),
        (short.to_owned(), None),
        (format!("{short}z"), None),
    ] {
        fs::write(&answer, format!("{text}\n"))?;
        assert_eq!(
            seed.client().revision(&seed.repo).ok(),
            expected,
            "rule: an ambiguous revision binds nothing: {text}"
        );
    }
    Ok(())
}

#[test]
fn git_is_the_pinned_absolute_program() -> TestResult {
    let seed = Seed::new("pin")?;
    let program = seed.forwarder()?;
    let same = seed.repo.join(".git/HEAD");
    let copy = seed.fixture.base.join("copy");
    fs::copy(&same, &copy)?;
    seed.plan("add", &copy, &same)?;
    let name = Path::new(program.file_name().ok_or("forwarder name")?);
    assert!(
        within(&seed.fixture.base, || seed.prepare_with(name)).is_err(),
        "rule: the current folder never selects Git"
    );
    assert!(!seed.root.join("worktree").exists());
    seed.prepare_with(&program)?;
    Ok(())
}

#[test]
fn a_leftover_worktree_folder_is_refused() -> TestResult {
    let seed = Seed::new("leftover")?;
    let leftover = seed.root.join("worktree");
    fs::create_dir(&leftover)?;
    assert!(
        seed.prepare().is_err(),
        "rule: a run never takes over a place that it did not make"
    );
    fs::remove_dir(leftover)?;
    seed.prepare()?;
    Ok(())
}

#[test]
fn a_seed_that_differs_from_its_commit_is_refused() -> TestResult {
    let seed = Seed::new("unclean")?;
    for (name, content) in [("stray.txt", "stray\n"), (WITNESS, "changed\n")] {
        seed.write(name, content)?;
        assert!(
            seed.prepare().is_err(),
            "rule: a run starts from the exact committed seed: {name}"
        );
        assert!(!seed.root.join("worktree").exists());
        seed.git(&["checkout", "--quiet", "--", "."])?;
        seed.git(&["clean", "--quiet", "--force"])?;
    }
    seed.prepare()?;
    Ok(())
}

#[test]
fn a_seed_with_links_or_foreign_settings_is_refused() -> TestResult {
    let seed = Seed::new("seed")?;
    seed.verify()?;
    let head = seed.git(&["rev-parse", "HEAD"])?;
    let blob = seed.git(&["rev-parse", "HEAD:src/lib.rs"])?;
    for (entry, name) in [
        (format!("160000,{head},module"), "module"),
        (format!("120000,{blob},link"), "link"),
        (format!("100644,{blob},.gitmodules"), ".gitmodules"),
    ] {
        seed.git(&["update-index", "--add", "--cacheinfo", &entry])?;
        assert!(
            seed.verify().is_err(),
            "rule: the private seed has no linked content: {name}"
        );
        seed.git(&["update-index", "--force-remove", name])?;
        seed.verify()?;
    }
    seed.git(&["config", "--local", "filter.x.clean", "other"])?;
    assert!(
        seed.verify().is_err(),
        "rule: the seed cannot change how Git works"
    );
    seed.git(&["config", "--local", "--remove-section", "filter.x"])?;
    seed.verify()?;
    Ok(())
}

#[test]
fn a_seed_that_reads_objects_from_elsewhere_is_refused() -> TestResult {
    let seed = Seed::new("alternates")?;
    let info = seed.repo.join(".git/objects/info");
    fs::create_dir_all(&info)?;
    for path in [
        info.join("alternates"),
        info.join("http-alternates"),
        seed.repo.join(".git/commondir"),
    ] {
        fs::write(&path, "")?;
        assert!(
            seed.prepare().is_err(),
            "rule: every object of the seed is in the private place: {}",
            path.display()
        );
        fs::remove_file(path)?;
    }
    seed.prepare()?;
    Ok(())
}

#[test]
fn git_must_work_on_the_private_folder_and_its_metadata() -> TestResult {
    let seed = Seed::new("metadata")?;
    let common = seed.repo.join(".git");
    let client = seed.client();
    client.verify_metadata(&seed.repo, &common)?;
    assert!(
        client.verify_metadata(&seed.repo, &seed.home).is_err(),
        "rule: the common Git folder is the private one"
    );
    assert!(
        client
            .verify_metadata(&seed.repo.join("src"), &common)
            .is_err(),
        "rule: the folder is the top of its worktree"
    );
    Ok(())
}

#[test]
fn an_empty_or_a_double_git_answer_is_refused() -> TestResult {
    let seed = Seed::new("answers")?;
    let client = seed.client();
    let head = seed.git(&["rev-parse", "HEAD"])?;
    assert_eq!(client.text(&seed.repo, &["rev-parse", "HEAD"])?, head);
    for ambiguous in [["rev-parse", "HEAD", "HEAD"], ["log", "-1", "--format=%b"]] {
        assert!(
            client.text(&seed.repo, &ambiguous).is_err(),
            "rule: an ambiguous answer proves nothing: {ambiguous:?}"
        );
    }
    Ok(())
}

#[test]
fn a_git_home_with_settings_or_hooks_is_refused() -> TestResult {
    let fixture = Fixture::new("git-home")?;
    let home = fixture.root.join("home");
    let (hooks, settings) = (home.join("hooks"), home.join("m0-test.gitconfig"));
    verify_private_git_home(&home, &hooks)?;

    fs::write(&settings, "[user]\n")?;
    assert!(
        verify_private_git_home(&home, &hooks).is_err(),
        "rule: the private Git settings are empty"
    );
    fs::write(&settings, "")?;

    fs::write(hooks.join("post-checkout"), "")?;
    assert!(
        verify_private_git_home(&home, &hooks).is_err(),
        "rule: no hook runs"
    );
    fs::remove_file(hooks.join("post-checkout"))?;
    verify_private_git_home(&home, &hooks)?;

    fs::remove_file(&settings)?;
    #[cfg(windows)]
    fs::create_dir(&settings)?;
    #[cfg(unix)]
    let _socket = std::os::unix::net::UnixListener::bind(&settings)?;
    assert!(
        verify_private_git_home(&home, &hooks).is_err(),
        "rule: the private Git settings are a file"
    );
    Ok(())
}

#[test]
fn a_private_folder_is_absolute_and_not_redirected() -> TestResult {
    let fixture = Fixture::new("folder")?;
    assert_eq!(ordinary_directory(&fixture.root)?, fixture.root);
    let relative = within(&fixture.base, || ordinary_directory(Path::new("positive")));
    assert!(relative.is_err(), "rule: a private path is absolute");
    assert!(
        ordinary_directory(&fixture.engine).is_err(),
        "rule: a file in the place of a folder can redirect Git"
    );
    Ok(())
}

#[test]
fn missing_and_unreadable_evidence_differ() -> TestResult {
    let fixture = Fixture::new("evidence")?;
    let missing = fixture.root.join("missing");
    let impossible = Path::new("no\0path");
    assert_eq!(
        optional_bytes(&fixture.engine)?,
        Some(fs::read(&fixture.engine)?)
    );
    assert_eq!(optional_bytes(&missing)?, None);
    absent(&missing)?;
    assert!(
        optional_bytes(&fixture.root).is_err() && absent(impossible).is_err(),
        "rule: a failed look is not proof of absence"
    );
    Ok(())
}

#[test]
fn a_long_git_answer_is_never_cut_short() -> TestResult {
    let long = io::repeat(b'x').take(MAX_FIXTURE_BYTES + 1);
    assert!(
        drain(long).is_err(),
        "rule: an answer is complete or refused"
    );
    assert_eq!(drain(b"answer".as_slice())?, b"answer");
    Ok(())
}

#[test]
fn a_reference_is_graded_only_while_it_is_unchanged() -> TestResult {
    let seed = Seed::new("frozen")?;
    let mut target = seed.prepare()?;
    seed.frozen(&target)?;

    fs::write(target.path.join("stray.txt"), "stray\n")?;
    assert!(seed.frozen(&target).is_err(), "rule: a reference is clean");
    fs::remove_file(target.path.join("stray.txt"))?;

    target.witness = Some((PathBuf::from(WITNESS), SEALED.into()));
    seed.frozen(&target)?;
    let hide = ["update-index", "--assume-unchanged", "--", WITNESS];
    seed.fixture.git(&target.path, &hide)?;
    append(&target.path.join(WITNESS), GREEN_WITNESS)?;
    assert!(
        seed.frozen(&target).is_err(),
        "rule: the graded bytes are the captured bytes, also when Git sees no change"
    );
    fs::write(target.path.join(WITNESS), SEALED)?;
    seed.frozen(&target)?;

    let moved = ["commit", "--quiet", "--allow-empty", "-m", "moved"];
    seed.fixture.git(&target.path, &moved)?;
    assert!(
        seed.frozen(&target).is_err(),
        "rule: the graded revision is the recorded one"
    );
    Ok(())
}

#[test]
fn only_a_regular_tracked_file_can_carry_the_witness() -> TestResult {
    let seed = Seed::new("seal")?;
    let head = seed.git(&["rev-parse", "HEAD"])?;
    seed.seal(&seed.repo, WITNESS)?;
    seed.commit_file("src/main.rs", SEALED)?;
    assert!(
        seed.seal(&seed.repo, "src/main.rs").is_err(),
        "rule: only the pinned witness file may change"
    );
    seed.commit_file("crates/harness/src/main.rs", SEALED)?;
    seed.seal(&seed.repo, "crates/harness/src/main.rs")?;

    seed.git(&["rm", "--quiet", "--", WITNESS])?;
    seed.commit_file("src/lib.rs/part.rs", SEALED)?;
    assert!(
        seed.seal(&seed.repo, WITNESS).is_err(),
        "rule: a folder is no witness file"
    );

    seed.git(&["rm", "--quiet", "--", "src/lib.rs/part.rs"])?;
    let module = format!("160000,{head},{WITNESS}");
    seed.git(&["update-index", "--add", "--cacheinfo", &module])?;
    seed.commit()?;
    fs::create_dir_all(seed.repo.join(WITNESS))?;
    assert!(
        seed.seal(&seed.repo, WITNESS).is_err(),
        "rule: a linked repository is no witness file"
    );
    Ok(())
}

#[test]
fn a_candidate_workspace_starts_without_ignored_leftovers() -> TestResult {
    let seed = Seed::new("ignored")?;
    seed.commit_file(".gitignore", "*.log\n")?;
    seed.seal(&seed.repo, WITNESS)?;
    seed.write("stray.log", "")?;
    assert!(
        seed.seal(&seed.repo, WITNESS).is_err(),
        "rule: the surrounding files are known before the engine starts"
    );
    Ok(())
}

#[test]
fn only_an_exact_allowed_append_is_captured() -> TestResult {
    let seed = Seed::new("append")?;
    let target = seed.sealed()?;
    let file = target.path.join(WITNESS);
    for allowed in [GREEN_WITNESS, RED_WITNESS] {
        let bytes = sealed_plus(allowed);
        fs::write(&file, &bytes)?;
        assert_eq!(seed.take(&target)?, bytes);
    }
    for (case, bytes) in [
        ("no edit", sealed_plus(b"")),
        ("other text", sealed_plus(b"\nconst OTHER: bool = true;\n")),
        ("two edits", sealed_plus(&GREEN_WITNESS.repeat(2))),
        ("changed base", GREEN_WITNESS.to_vec()),
    ] {
        fs::write(&file, bytes)?;
        assert!(
            seed.take(&target).is_err(),
            "rule: only the pinned edit is admitted: {case}"
        );
    }
    fs::remove_file(file)?;
    assert!(seed.take(&target).is_err());
    Ok(())
}

#[test]
fn a_candidate_that_changes_anything_else_is_refused() -> TestResult {
    let seed = Seed::new("inventory")?;
    let target = seed.sealed()?;
    let file = target.path.join(WITNESS);
    append(&file, GREEN_WITNESS)?;
    for stray in [&target.path, &seed.repo, &seed.home] {
        let stray = stray.join("stray.txt");
        fs::write(&stray, "stray\n")?;
        assert!(
            seed.take(&target).is_err(),
            "rule: the workspace, the seed and the Git home stay as sealed: {}",
            stray.display()
        );
        fs::remove_file(stray)?;
    }
    let kept = fs::metadata(&file)?.permissions();
    let mut changed = kept.clone();
    changed.set_readonly(true);
    fs::set_permissions(&file, changed)?;
    assert!(
        seed.take(&target).is_err(),
        "rule: a changed file mode is another change"
    );
    fs::set_permissions(&file, kept)?;
    assert_eq!(seed.take(&target)?, sealed_plus(GREEN_WITNESS));
    Ok(())
}

#[test]
fn a_seed_as_large_as_the_harness_itself_can_be_captured() -> TestResult {
    const FOLDERS: usize = 20;
    const FILES: usize = 40;
    let seed = Seed::new("large")?;
    for folder in 0..FOLDERS {
        for file in 0..FILES {
            seed.write(&format!("part{folder}/{file}.txt"), "")?;
        }
    }
    seed.git(&["add", "--", "."])?;
    seed.commit()?;
    let target = seed.sealed()?;
    append(&target.path.join(WITNESS), GREEN_WITNESS)?;
    assert_eq!(seed.take(&target)?, sealed_plus(GREEN_WITNESS));
    Ok(())
}

fn replays_independently(case: &str, packed: bool) -> TestResult {
    let seed = Seed::new(case)?;
    if packed {
        seed.git(&["repack", "-a", "-d", "--quiet"])?;
    }
    let target = seed.sealed()?;
    let bytes = sealed_plus(GREEN_WITNESS);
    fs::write(target.path.join(WITNESS), &bytes)?;
    let replay = seed.replay(&target)?;
    let ask = |arguments: &[&str]| seed.fixture.git(&replay.path, arguments);

    assert_eq!(replay.path, seed.root.join("judge-replay"));
    assert_eq!(replay.base_revision, target.revision);
    assert_eq!(
        ask(&["rev-list", "--parents", "-n", "1", "HEAD"])?,
        format!("{} {}", replay.revision, target.revision),
        "rule: the graded commit follows the recorded base"
    );
    assert_eq!(ask(&["rev-parse", "--abbrev-ref", "HEAD"])?, "HEAD");
    assert_eq!(
        ask(&["diff", "--name-only", "HEAD~1", "HEAD"])?,
        WITNESS,
        "rule: the graded commit holds the captured edit only"
    );
    assert_eq!(fs::read(replay.path.join(WITNESS))?, bytes);
    seed.frozen(&replay)?;

    fs::remove_dir_all(&seed.repo)?;
    ask(&["fsck", "--strict"])?;
    Ok(())
}

#[test]
fn the_judge_gets_an_independent_replay_of_the_captured_edit() -> TestResult {
    replays_independently("replay", false)
}

#[test]
fn a_seed_with_packed_objects_is_replayed_too() -> TestResult {
    replays_independently("packed", true)
}

#[test]
fn a_replay_on_another_base_is_refused() -> TestResult {
    let seed = Seed::new("base")?;
    let other = seed.commit_file(WITNESS, "pub fn other() {}\n")?;
    seed.commit_file(WITNESS, SEALED)?;
    let mut target = seed.sealed()?;
    append(&target.path.join(WITNESS), GREEN_WITNESS)?;
    target.base_revision = other;
    assert!(
        seed.replay(&target).is_err(),
        "rule: the replay starts from the sealed bytes"
    );
    Ok(())
}

#[test]
fn a_replay_commit_holds_the_captured_edit_on_its_base_and_nothing_else() -> TestResult {
    let seed = Seed::new("commit")?;
    let client = seed.client();
    let first = seed.git(&["rev-parse", "HEAD"])?;
    let mut base = first.clone();
    for (case, admitted) in [
        ("exact", true),
        ("another base", false),
        ("other bytes", false),
        ("another file", false),
    ] {
        seed.write(WITNESS, case)?;
        if case == "another file" {
            seed.write("stray.txt", case)?;
            seed.git(&["add", "--", "stray.txt"])?;
        }
        let parent = if case == "another base" {
            &first
        } else {
            &base
        };
        let bytes = if case == "other bytes" { "" } else { case };
        let result = commit_witness(&client, &seed.repo, WITNESS, parent, bytes.as_bytes());
        base = seed.git(&["rev-parse", "HEAD"])?;
        assert_eq!(result.ok(), admitted.then(|| base.clone()), "rule: {case}");
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn git_settings_behind_a_reparse_point_are_refused() -> TestResult {
    let fixture = Fixture::new("reparse")?;
    let home = fixture.root.join("home");
    let settings = home.join("m0-test.gitconfig");
    verify_private_git_home(&home, &home.join("hooks"))?;
    add_reparse_point(&settings)?;
    assert!(fs::symlink_metadata(&settings)?.is_file());
    assert!(
        verify_private_git_home(&home, &home.join("hooks")).is_err(),
        "rule: a reparse point is refused, whatever its kind"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn a_git_command_ends_only_when_its_whole_family_is_quiet() -> TestResult {
    const LINGER: &str = "alias.linger=!(sleep 1; echo quiet > \"$TMPDIR/last\") >/dev/null 2>&1 &";
    let seed = Seed::new("family")?;
    let arguments = ["-c", LINGER, "linger"].map(std::ffi::OsStr::new);
    seed.client().run(&seed.repo, &arguments)?;
    assert_eq!(
        fs::read_to_string(seed.temp.join("last"))?,
        "quiet\n",
        "rule: a command that leaves a process alive has not ended"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn a_pipe_in_the_place_of_git_metadata_is_refused_at_once() -> TestResult {
    let fixture = Fixture::new("pipe")?;
    let pipe = fixture.root.join("pipe");
    assert!(Command::new("mkfifo").arg(&pipe).status()?.success());
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || sender.send(optional_bytes(&pipe).is_err()));
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(10)),
        Ok(true),
        "rule: no read waits past the deadline"
    );
    Ok(())
}
