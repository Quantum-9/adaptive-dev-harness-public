use super::{NativeBoundary, plain_path};
use crate::native_acl::tests::change_access;
use crate::reservation::tests::{Fixture, add_reparse_point, git, private_file, within};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn admit(root: &Path) -> io::Result<NativeBoundary> {
    enter(&root.join("bin/m0-fake-engine.exe"), &root.join("repo"))
}

fn enter(engine: &Path, directory: &Path) -> io::Result<NativeBoundary> {
    let engine: PathBuf = engine.components().collect();
    within(directory, || NativeBoundary::verify(&engine, &git()?))
}

pub(crate) fn junction(link: &Path, target: &Path) -> io::Result<()> {
    let output = Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr).into_owned();
        return Err(io::Error::other(reason));
    }
    Ok(())
}

#[test]
fn only_the_pinned_fixture_place_is_admitted() -> TestResult {
    let fixture = Fixture::new("native-place")?;
    let root = &fixture.root;
    let repo = root.join("repo");
    for (from, to, engine) in [
        ("bin/m0-fake-engine.exe", "bin/other.exe", "bin/other.exe"),
        ("bin", "tools", "tools/m0-fake-engine.exe"),
    ] {
        fs::rename(root.join(from), root.join(to))?;
        assert!(
            enter(&root.join(engine), &repo).is_err(),
            "rule: {engine} is not the pinned engine"
        );
        fs::rename(root.join(to), root.join(from))?;
    }
    let other = fixture.base.join("other");
    fs::rename(root, &other)?;
    assert!(
        admit(&other).is_err(),
        "rule: only the positive fixture is admitted"
    );
    fs::rename(&other, root)?;
    assert!(
        enter(&fixture.engine, &root.join("home")).is_err(),
        "rule: a run starts in the fixture seed only"
    );
    assert!(admit(root).is_ok());
    Ok(())
}

#[test]
fn a_fixture_that_others_can_read_is_refused() -> TestResult {
    let fixture = Fixture::new("native-private")?;
    let root = &fixture.root;
    for name in [
        "..",
        "",
        "bin",
        "repo",
        "home",
        "tmp",
        "bin/m0-fake-engine.exe",
    ] {
        let place = root.join(name);
        change_access(&place, &["/grant", "*S-1-1-0:R"])?;
        assert!(
            admit(root).is_err(),
            "rule: {name:?} is private to its owner"
        );
        change_access(&place, &["/remove", "*S-1-1-0"])?;
    }
    assert!(admit(root).is_ok());
    Ok(())
}

#[test]
fn a_fixture_reached_through_a_junction_is_refused() -> TestResult {
    let fixture = Fixture::new("native-junction")?;
    let alias = fixture.base.join("alias");
    junction(&alias, &fixture.base)?;
    let refused = admit(&alias.join("positive")).is_err();
    fs::remove_dir(&alias)?;
    assert!(refused, "rule: no ancestor is a reparse point");
    assert!(admit(&fixture.root).is_ok());
    Ok(())
}

#[test]
fn a_reparse_point_inside_the_fixture_is_refused() -> TestResult {
    for name in ["tmp", "bin/m0-fake-engine.exe"] {
        let case = format!("native-reparse-{}", name.len());
        let fixture = Fixture::new(&case)?;
        assert!(admit(&fixture.root).is_ok());
        add_reparse_point(&fixture.root.join(name))?;
        let engine = &fixture.engine;
        assert!(
            enter(engine, &fixture.root.join("repo")).is_err(),
            "rule: {name} is no reparse point"
        );
    }
    Ok(())
}

#[test]
fn an_engine_with_a_second_name_is_refused() -> TestResult {
    let fixture = Fixture::new("native-linked")?;
    let second = fixture.base.join("second.exe");
    fs::hard_link(&fixture.engine, &second)?;
    assert!(
        admit(&fixture.root).is_err(),
        "rule: a linked fixture executable is refused"
    );
    fs::remove_file(second)?;
    assert!(admit(&fixture.root).is_ok());
    Ok(())
}

#[test]
fn only_the_admitted_engine_and_git_are_confirmed() -> TestResult {
    let fixture = Fixture::new("native-identity")?;
    let boundary = admit(&fixture.root)?;
    let copy = fixture.root.join("bin").join("copy.exe");
    fs::copy(&fixture.engine, &copy)?;
    private_file(&copy)?;
    assert!(boundary.confirm_engine(&fixture.engine).is_ok());
    assert!(
        boundary.confirm_engine(&copy).is_err(),
        "rule: an equal copy is not the admitted engine"
    );
    assert!(boundary.confirm_git(&git()?).is_ok());
    assert!(
        boundary.confirm_git(&copy).is_err(),
        "rule: another program is not the admitted Git"
    );
    Ok(())
}

#[test]
fn an_admitted_engine_cannot_change() -> TestResult {
    let fixture = Fixture::new("native-held")?;
    let boundary = admit(&fixture.root)?;
    let engine = &fixture.engine;
    assert!(fs::write(engine, "other").is_err());
    assert!(fs::rename(engine, fixture.base.join("moved.exe")).is_err());
    assert!(fs::remove_file(engine).is_err());
    assert_eq!(fs::read(engine)?, b"inert");
    drop(boundary);
    assert!(fs::write(engine, "other").is_ok());
    Ok(())
}

#[test]
fn only_the_managed_worktree_is_confirmed() -> TestResult {
    let fixture = Fixture::new("native-worktree")?;
    let boundary = admit(&fixture.root)?;
    let worktree = fixture.root.join("worktree");
    assert!(boundary.confirm_worktree(&worktree).is_err());
    let elsewhere = fixture.root.join("elsewhere");
    fs::create_dir(&elsewhere)?;
    assert!(
        boundary.confirm_worktree(&elsewhere).is_err(),
        "rule: another directory is not the managed worktree"
    );
    junction(&worktree, &elsewhere)?;
    assert!(
        boundary.confirm_worktree(&worktree).is_err(),
        "rule: the worktree is no reparse point"
    );
    fs::remove_dir(&worktree)?;
    fs::create_dir(&worktree)?;
    assert!(boundary.confirm_worktree(&worktree).is_ok());
    assert!(boundary.confirm_worktree(&worktree.canonicalize()?).is_ok());
    Ok(())
}

#[test]
fn only_an_ordinary_local_dos_path_is_plain() -> TestResult {
    for path in [r"C:\fixture\engine.exe", r"\\?\C:\fixture\engine.exe"] {
        assert_eq!(
            plain_path(Path::new(path))?,
            Path::new(r"C:\fixture\engine.exe")
        );
    }
    for path in [
        r"fixture\engine.exe",
        r"\fixture\engine.exe",
        r"C:fixture\engine.exe",
        r"C:\fixture\..\engine.exe",
        r"\\server\share\engine.exe",
        r"\\?\UNC\server\share\engine.exe",
        r"\\.\C:\fixture\engine.exe",
        r"C:\fixture\engine.exe:stream",
        r"C:\fixture.\engine.exe",
        r"C:\fixture \engine.exe",
    ] {
        assert!(
            plain_path(Path::new(path)).is_err(),
            "rule: {path:?} is not an ordinary local DOS path"
        );
    }
    Ok(())
}
