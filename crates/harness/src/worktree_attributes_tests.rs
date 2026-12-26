use super::{GREEN_WITNESS, Seed, TestResult, WITNESS, append};
use std::fs;
use std::io;
#[cfg(windows)]
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;

const EXPANDS: &str = "pub const ID: &str = \"$Id$\";\n";
const ATTRIBUTES: [(&str, &str); 2] = [("ident", "* ident\n"), ("eol", "* text eol=crlf\n")];

#[derive(Clone, Copy)]
enum Place {
    Seed,
    GitHome,
    #[cfg(windows)]
    Machine,
}

#[cfg(windows)]
fn of_the_machine(mut seed: Seed) -> io::Result<(Seed, PathBuf)> {
    let machine = seed.fixture.base.join("machine");
    let core = PathBuf::from(seed.git(&["--exec-path"])?);
    let tools = core.ancestors().nth(2).ok_or(io::ErrorKind::NotFound)?;
    let installed = tools.parent().ok_or(io::ErrorKind::NotFound)?;
    let copied = machine.join(tools.file_name().ok_or(io::ErrorKind::NotFound)?);
    for folder in [
        machine.join("cmd"),
        machine.join("etc"),
        copied.join("bin"),
        copied.join("libexec/git-core"),
    ] {
        fs::create_dir_all(folder)?;
    }
    let git = machine.join("cmd/git.exe");
    fs::copy(installed.join("cmd/git.exe"), &git)?;
    fs::copy(
        core.join("git.exe"),
        copied.join("libexec/git-core/git.exe"),
    )?;
    for entry in fs::read_dir(tools.join("bin"))? {
        let entry = entry?;
        let name = entry.file_name();
        if name == "git.exe"
            || Path::new(&name)
                .extension()
                .is_some_and(|kind| kind == "dll")
        {
            fs::copy(entry.path(), copied.join("bin").join(name))?;
        }
    }
    seed.git = git;
    let attributes = machine.join("etc/gitattributes");
    let used = Command::new(&seed.git)
        .args(["var", "GIT_ATTR_SYSTEM"])
        .env_remove("GIT_ATTR_NOSYSTEM")
        .output()?;
    let used = String::from_utf8_lossy(&used.stdout).into_owned();
    if fs::write(&attributes, "").is_err()
        || Path::new(used.trim_end()).canonicalize()? != attributes.canonicalize()?
    {
        return Err(io::Error::other(format!("fixture: Git reads {used}")));
    }
    Ok((seed, attributes))
}

fn seed_with(case: &str, place: Place, attributes: &str) -> io::Result<Seed> {
    let seed = Seed::new(case)?;
    seed.commit_file(WITNESS, EXPANDS)?;
    let (seed, path) = match place {
        Place::Seed => {
            let path = seed.repo.join(".git/info/attributes");
            (seed, path)
        }
        Place::GitHome => {
            let path = seed.home.join(".config/git/attributes");
            (seed, path)
        }
        #[cfg(windows)]
        Place::Machine => of_the_machine(seed)?,
    };
    fs::create_dir_all(path.parent().ok_or(io::ErrorKind::NotFound)?)?;
    fs::write(path, attributes)?;
    Ok(seed)
}

fn assert_the_worktree_is_exact(name: &str, place: Place) -> TestResult {
    let mut wrong = Vec::new();
    for (case, attributes) in ATTRIBUTES {
        let seed = seed_with(&format!("{name}-{case}"), place, attributes)?;
        if let Ok(target) = seed.prepare() {
            let graded = fs::read_to_string(target.path.join(WITNESS))?;
            if graded != EXPANDS {
                wrong.push((case, graded));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "rule: attributes from outside the commit change no graded byte: {wrong:?}"
    );
    Ok(())
}

fn assert_the_replay_is_exact(name: &str, place: Place) -> TestResult {
    let expected = [EXPANDS.as_bytes(), GREEN_WITNESS].concat();
    let mut wrong = Vec::new();
    for (case, attributes) in ATTRIBUTES {
        let seed = seed_with(&format!("{name}-replay-{case}"), place, attributes)?;
        let replay = seed.sealed().and_then(|target| {
            append(&target.path.join(WITNESS), GREEN_WITNESS)?;
            seed.replay(&target)
        });
        if let Ok(replay) = replay {
            let graded = fs::read(replay.path.join(WITNESS))?;
            if graded != expected {
                wrong.push((case, String::from_utf8_lossy(&graded).into_owned()));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "rule: attributes from outside the commit change no replayed byte: {wrong:?}"
    );
    Ok(())
}

#[test]
fn attributes_beside_the_seed_change_no_graded_byte() -> TestResult {
    assert_the_worktree_is_exact("info", Place::Seed)
}

#[test]
fn attributes_in_the_git_home_change_no_graded_byte() -> TestResult {
    assert_the_worktree_is_exact("git-home", Place::GitHome)
}

#[cfg(windows)]
#[test]
fn attributes_of_the_machine_change_no_graded_byte() -> TestResult {
    assert_the_worktree_is_exact("machine", Place::Machine)
}

#[test]
fn control_attributes_beside_the_seed_change_no_replayed_byte() -> TestResult {
    assert_the_replay_is_exact("info", Place::Seed)
}

#[test]
fn control_attributes_in_the_git_home_change_no_replayed_byte() -> TestResult {
    assert_the_replay_is_exact("git-home", Place::GitHome)
}

#[cfg(windows)]
#[test]
fn control_a_machine_without_attributes_gives_the_committed_bytes() -> TestResult {
    let seed = seed_with("machine-empty", Place::Machine, "")?;
    let target = seed.prepare()?;
    assert_eq!(fs::read_to_string(target.path.join(WITNESS))?, EXPANDS);
    Ok(())
}

#[test]
fn control_a_seed_without_outside_attributes_is_graded_as_committed() -> TestResult {
    let seed = Seed::new("no-attributes")?;
    seed.commit_file(WITNESS, EXPANDS)?;
    let target = seed.sealed()?;
    let file = target.path.join(WITNESS);
    assert_eq!(fs::read_to_string(&file)?, EXPANDS);
    append(&file, GREEN_WITNESS)?;
    let replay = seed.replay(&target)?;
    assert_eq!(
        fs::read(replay.path.join(WITNESS))?,
        [EXPANDS.as_bytes(), GREEN_WITNESS].concat()
    );
    Ok(())
}
