use crate::containment::Ending;
use crate::sandbox::Plan;
use crate::worktree::{self, JudgeFolder, Worktree};
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

struct Pins<'a> {
    just: &'a str,
    snapshot: &'a str,
    revision: &'a str,
    tools: &'a str,
    cargo_home: &'a str,
    rustup_home: &'a str,
}

pub(super) fn on_success(
    target: &Worktree,
    git: &Path,
    home: &Path,
    temp: &Path,
    lifecycle: &crate::lifecycle::Lifecycle,
) -> io::Result<bool> {
    let (Some(just), Some(snapshot), Some(revision), Some(tools), Some(cargo_home)) = (
        option_env!("ADH_M0_BUILD_TRUSTED_JUST"),
        option_env!("ADH_M0_BUILD_TRUSTED_SNAPSHOT"),
        option_env!("ADH_M0_BUILD_TRUSTED_JUDGE_REVISION"),
        option_env!("ADH_M0_BUILD_TRUSTED_TOOLS"),
        option_env!("ADH_M0_BUILD_TRUSTED_CARGO_HOME"),
    ) else {
        return Err(io::Error::other("sealed Judge prototype is not configured"));
    };
    let rustup_home = option_env!("ADH_M0_BUILD_TRUSTED_RUSTUP_HOME")
        .ok_or_else(|| io::Error::other("missing trusted Rustup root"))?;
    let pins = Pins {
        just,
        snapshot,
        revision,
        tools,
        cargo_home,
        rustup_home,
    };
    judge(&pins, target, git, home, temp, lifecycle)
}

fn judge(
    pins: &Pins<'_>,
    target: &Worktree,
    git: &Path,
    home: &Path,
    temp: &Path,
    lifecycle: &crate::lifecycle::Lifecycle,
) -> io::Result<bool> {
    if target.base_revision != pins.revision {
        return Err(io::Error::other("trusted offline reference changed"));
    }
    for input in [pins.just, pins.snapshot] {
        let path = Path::new(input);
        if !path.is_absolute()
            || path.canonicalize()? != path
            || !fs::symlink_metadata(path)?.is_file()
        {
            return Err(io::Error::other(
                "trusted Judge input is not an ordinary absolute file",
            ));
        }
    }
    worktree::verify_frozen(target, git, home, temp)?;
    let JudgeFolder {
        copy,
        home: judge_home,
        temp: judge_temp,
    } = worktree::judge_folder(target, git)?;
    let log = temp.join("judge-output.log");
    let output = OpenOptions::new().create_new(true).write(true).open(&log)?;
    let stage = lifecycle.stage(Duration::from_secs(600))?;
    let plan = Plan {
        program: Path::new(pins.just),
        arguments: &["check-offline".into(), pins.snapshot.into()],
        folder: &copy.path,
        environment: environment(pins, &judge_home, &judge_temp),
        output: Some(output),
        logged: true,
        network: false,
        places: places(pins, [&copy.path, &judge_home, &judge_temp])?,
    };
    let ending = crate::sandbox::judge(plan, &stage)?;
    worktree::verify_frozen(&copy, git, &judge_home, &judge_temp)?;
    stage.check()?;
    verdict(ending, &log)
}

fn environment(pins: &Pins<'_>, home: &Path, temp: &Path) -> Vec<(&'static str, OsString)> {
    vec![
        ("PATH", pins.tools.into()),
        ("HOME", home.into()),
        ("USERPROFILE", home.into()),
        ("CARGO_HOME", pins.cargo_home.into()),
        ("RUSTUP_HOME", pins.rustup_home.into()),
        ("CARGO_NET_OFFLINE", "true".into()),
        ("TMPDIR", temp.into()),
        ("LC_ALL", "C".into()),
    ]
}

fn places(pins: &Pins<'_>, own: [&Path; 3]) -> io::Result<Vec<(&'static str, PathBuf)>> {
    let writable = own.into_iter().chain([Path::new(pins.cargo_home)]);
    let sealed = [pins.rustup_home, pins.snapshot].map(Path::new);
    let inputs: Vec<_> = writable
        .map(|path| ("--bind", path))
        .chain(sealed.map(|path| ("--ro-bind", path)))
        .collect();
    for (_, path) in &inputs {
        if !path.is_absolute() || path.canonicalize()? != *path {
            return Err(io::Error::other("Judge mount input is not canonical"));
        }
        let beneath = |(option, folder): &(&str, &Path)| {
            *option == "--bind" && path != folder && path.starts_with(folder)
        };
        if inputs.iter().any(beneath) {
            return Err(io::Error::other(
                "Judge mount input lies beneath a writable one",
            ));
        }
    }
    Ok([
        ("--dev", "/dev"),
        ("--proc", "/proc"),
        ("--tmpfs", "/tmp"),
        ("--ro-bind", "/usr"),
        ("--ro-bind", "/etc"),
    ]
    .map(|(option, path)| (option, Path::new(path)))
    .into_iter()
    .chain(inputs)
    .map(|(option, path)| (option, path.to_owned()))
    .collect())
}

fn verdict(ending: Ending, log: &Path) -> io::Result<bool> {
    match ending {
        Ending::Exited(0) => return Ok(true),
        Ending::Exited(1) if fs::metadata(log)?.len() <= 1_048_576 => {
            let output = fs::read_to_string(log)?;
            if output.lines().any(|line| line.starts_with("FAIL fmt:"))
                && output.lines().any(|line| line.starts_with("Diff in "))
            {
                return Ok(false);
            }
        }
        Ending::Exited(_) | Ending::Killed(_) | Ending::Stopped => (),
    }
    Err(io::Error::other(
        "reference Judge did not return a conclusive verdict",
    ))
}

#[cfg(test)]
#[path = "reference_judge_tests.rs"]
mod tests;
