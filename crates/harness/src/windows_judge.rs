use crate::containment::Ending;
use crate::worktree::{self, JudgeFolder, Worktree};
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Duration;

struct Pins<'a> {
    pwsh: &'a str,
    script: &'a str,
    revision: &'a str,
    arguments: fn(&str, &Path, &Path, &Path) -> io::Result<Vec<OsString>>,
}

pub(super) fn on_success(
    target: &Worktree,
    git: &Path,
    home: &Path,
    temp: &Path,
    lifecycle: &crate::lifecycle::Lifecycle,
) -> io::Result<bool> {
    let pins = Pins {
        pwsh: pin(option_env!("ADH_M0_BUILD_WINDOWS_JUDGE_PWSH"))?,
        script: pin(option_env!("ADH_M0_BUILD_WINDOWS_JUDGE_SCRIPT"))?,
        revision: pin(option_env!("ADH_M0_BUILD_WINDOWS_JUDGE_REVISION"))?,
        arguments: judge_arguments,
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
        return Err(io::Error::other("sealed Windows Judge revision differs"));
    }
    let _executable = hold(Path::new(pins.pwsh))?;
    let _script = hold(Path::new(pins.script))?;
    worktree::verify_frozen(target, git, home, temp)?;
    let JudgeFolder { copy, home, temp } = worktree::judge_folder(target, git)?;
    refuse_cargo_settings_above(&temp)?;
    let workspace = crate::native_boundary::plain_path(&copy.path)?;
    let arguments = (pins.arguments)(pins.script, &workspace, git, &temp)?;
    let stage = lifecycle.stage(Duration::from_secs(600))?;
    let verdict = crate::native_launch::run_judge_process(
        Path::new(pins.pwsh),
        &arguments,
        &workspace,
        &home,
        &temp,
        None,
        &stage,
    )?;
    worktree::verify_frozen(&copy, git, &home, &temp)?;
    stage.check()?;
    match verdict {
        Ending::Exited(0) => Ok(true),
        Ending::Exited(3) => Ok(false),
        Ending::Exited(_) | Ending::Killed(_) | Ending::Stopped => Err(io::Error::other(
            "Windows Judge did not return a conclusive verdict",
        )),
    }
}

fn refuse_cargo_settings_above(folder: &Path) -> io::Result<()> {
    for above in folder.ancestors() {
        for name in ["config", "config.toml"] {
            if above.join(".cargo").join(name).try_exists()? {
                return Err(io::Error::other(
                    "a folder above the Windows Judge holds Cargo settings",
                ));
            }
        }
    }
    Ok(())
}

fn judge_arguments(
    script: &str,
    workspace: &Path,
    git: &Path,
    temp: &Path,
) -> io::Result<Vec<OsString>> {
    let mut arguments: Vec<OsString> = ["-NoProfile", "-NonInteractive", "-File", script]
        .into_iter()
        .map(OsString::from)
        .collect();
    for (key, value) in [
        ("-Workspace", workspace.as_os_str()),
        ("-PrivateRoot", temp.as_os_str()),
        ("-Git", git.as_os_str()),
        (
            "-Snapshot",
            OsStr::new(pin(option_env!("ADH_M0_BUILD_WINDOWS_JUDGE_SNAPSHOT"))?),
        ),
        (
            "-Sh",
            OsStr::new(pin(option_env!("ADH_M0_BUILD_WINDOWS_JUDGE_SH"))?),
        ),
        (
            "-ToolBin",
            OsStr::new(pin(option_env!("ADH_M0_BUILD_WINDOWS_JUDGE_TOOLS"))?),
        ),
        (
            "-CargoHome",
            OsStr::new(pin(option_env!("ADH_M0_BUILD_WINDOWS_JUDGE_CARGO_HOME"))?),
        ),
        (
            "-RustupHome",
            OsStr::new(pin(option_env!("ADH_M0_BUILD_WINDOWS_JUDGE_RUSTUP_HOME"))?),
        ),
        (
            "-RustToolchain",
            OsStr::new(pin(option_env!("ADH_M0_BUILD_WINDOWS_JUDGE_TOOLCHAIN"))?),
        ),
        (
            "-MsvcToolset",
            OsStr::new(pin(option_env!("ADH_M0_BUILD_WINDOWS_JUDGE_MSVC"))?),
        ),
        (
            "-WindowsSdk",
            OsStr::new(pin(option_env!("ADH_M0_BUILD_WINDOWS_JUDGE_SDK"))?),
        ),
        (
            "-WindowsSdkVersion",
            OsStr::new(pin(option_env!("ADH_M0_BUILD_WINDOWS_JUDGE_SDK_VERSION"))?),
        ),
    ] {
        arguments.push(key.into());
        arguments.push(value.to_owned());
    }
    Ok(arguments)
}

fn pin(value: Option<&str>) -> io::Result<&str> {
    value
        .filter(|value| !value.is_empty())
        .ok_or_else(|| io::Error::other("Windows reference Judge build pin missing"))
}

fn hold(path: &Path) -> io::Result<File> {
    if !path.is_absolute() || crate::native_boundary::plain_path(&path.canonicalize()?)? != path {
        return Err(io::Error::other(
            "trusted Windows Judge pin is not a canonical local path",
        ));
    }
    let file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(0x0020_0000)
        .open(path)?;
    let _identity = harness_os::inspect(&file, harness_os::PathKind::File)?;
    Ok(file)
}

#[cfg(test)]
#[path = "windows_judge_tests.rs"]
mod tests;
