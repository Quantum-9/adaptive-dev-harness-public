use std::error::Error;
use std::path::Path;
use std::process::{self, Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, panic};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn isolated(program: &str, repo: &Path) -> Command {
    let mut command = Command::new(program);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command
        .current_dir(repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", repo.join("no-such-config"))
        .env("GIT_AUTHOR_NAME", "fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid");
    command
}

fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let output = isolated("git", repo).args(args).output()?;
    let errors = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return Err(format!("git {args:?}: {errors}").into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_string())
}

fn in_repository(name: &str, test: fn(&Path) -> Result<()>) -> Result<()> {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let name = format!("{name}-{}-{nanos}", process::id());
    let repo = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::create_dir(&repo).map_err(|error| format!("{}: {error}", repo.display()))?;
    let tested = panic::catch_unwind(|| {
        git(&repo, &["init", "-q", "--template="])?;
        fs::write(repo.join("file.txt"), "text\n")?;
        git(&repo, &["add", "file.txt"])?;
        git(
            &repo,
            &["commit", "-q", "-m", "Start", "-m", "Why: a base."],
        )?;
        test(&repo)
    })
    .unwrap_or_else(|_| Err("a check failed with the message above".into()));
    let removed = fs::remove_dir_all(&repo)
        .map_err(|error| format!("failed to remove {}: {error}", repo.display()));
    match (tested, removed) {
        (Err(first), Err(second)) => Err(format!("{first}; {second}").into()),
        (tested, removed) => tested.and(removed.map_err(Into::into)),
    }
}

fn lose_a_commit(repo: &Path) -> Result<String> {
    let lost = git(
        repo,
        &["commit-tree", "-p", "HEAD", "-m", "Lost", "HEAD^{tree}"],
    )?;
    git(repo, &["branch", "lost-branch", &lost])?;
    git(repo, &["tag", "-a", "-m", "Lost", "lost-tag", &lost])?;
    remove_object(repo, &lost)?;
    Ok(lost)
}

fn remove_object(repo: &Path, object: &str) -> Result<()> {
    let (folder, file) = object.split_at(2);
    fs::remove_file(repo.join(".git/objects").join(folder).join(file))?;
    Ok(())
}

fn unlistable_range(repo: &Path) -> Result<String> {
    fs::create_dir_all(repo.join(".github"))?;
    fs::write(repo.join(".github/CODEOWNERS"), "/protected/ @owner\n")?;
    fs::write(repo.join("Cargo.toml"), "[broken\n")?;
    git(repo, &["add", "-A"])?;
    git(repo, &["commit", "-q", "-m", "Base", "-m", "Why: a base."])?;
    let base = git(repo, &["rev-parse", "HEAD"])?;
    fs::write(repo.join("other.txt"), "other\n")?;
    git(repo, &["add", "-A"])?;
    git(repo, &["commit", "-q", "-m", "Next", "-m", "Why: a range."])?;
    Ok(base)
}

fn audit(repo: &Path, base: &str) -> Result<(Option<i32>, String)> {
    let Output { status, stderr, .. } = isolated(env!("CARGO_BIN_EXE_judge"), repo)
        .args(["audit", base])
        .output()?;
    Ok((status.code(), String::from_utf8_lossy(&stderr).into_owned()))
}

#[test]
fn base_whose_object_is_missing_is_a_git_failure() -> Result<()> {
    in_repository("missing-base", |repo| {
        let lost = lose_a_commit(repo)?;
        for base in [lost.as_str(), "lost-branch", "lost-tag"] {
            let (code, stderr) = audit(repo, base)?;
            assert_eq!(code, Some(2), "{base}: {stderr}");
            assert!(
                stderr.contains(&format!("git failed: rev-parse {base}")),
                "{base}: {stderr}"
            );
        }
        Ok(())
    })
}

#[test]
fn unknown_name_and_name_of_a_file_or_tree_are_a_wrong_base() -> Result<()> {
    in_repository("wrong-base", |repo| {
        git(repo, &["tag", "a-tree", "HEAD^{tree}"])?;
        git(repo, &["tag", "a-file", "HEAD:file.txt"])?;
        let tree = git(repo, &["rev-parse", "HEAD^{tree}"])?;
        for base in ["no-such-revision", "a-tree", "a-file", &tree] {
            let (code, stderr) = audit(repo, base)?;
            assert_eq!(code, Some(2), "{base}: {stderr}");
            assert!(
                stderr.contains("expected one base revision"),
                "{base}: {stderr}"
            );
            assert!(!stderr.contains("git failed:"), "{base}: {stderr}");
        }
        Ok(())
    })
}

#[test]
fn revision_with_a_missing_file_object_is_a_git_failure() -> Result<()> {
    in_repository("missing-file", |repo| {
        let base = unlistable_range(repo)?;
        let lost = git(repo, &["rev-parse", "HEAD:file.txt"])?;
        remove_object(repo, &lost)?;
        let missing = git(repo, &["rev-list", "--objects", "--all", "--missing=print"])?;
        let missing: Vec<&str> = missing
            .lines()
            .filter(|line| line.starts_with('?'))
            .collect();
        assert_eq!(missing, [format!("?{lost}")]);
        let (code, stderr) = audit(repo, &base)?;
        assert_eq!(code, Some(2), "{stderr}");
        assert!(stderr.contains(&base), "{stderr}");
        assert!(stderr.contains("git failed: "), "{stderr}");
        assert!(!stderr.contains("git failed: -"), "{stderr}");
        Ok(())
    })
}

#[test]
fn revision_with_every_file_object_reaches_the_listing() -> Result<()> {
    in_repository("every-file", |repo| {
        let base = unlistable_range(repo)?;
        let (code, stderr) = audit(repo, &base)?;
        assert_eq!(code, Some(2), "{stderr}");
        assert!(stderr.contains("test-list-failed"), "{stderr}");
        assert!(!stderr.contains("git failed:"), "{stderr}");
        Ok(())
    })
}
