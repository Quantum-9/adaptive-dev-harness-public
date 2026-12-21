use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

mod controller;
#[cfg(target_os = "linux")]
mod linux_launch;
#[cfg(windows)]
mod native_acl;
#[cfg(windows)]
mod native_boundary;
#[cfg(windows)]
mod native_epoch;
#[cfg(windows)]
mod native_launch;
mod storage;
#[cfg(all(test, any(target_os = "linux", windows)))]
mod timeout_policy;
mod worktree;

#[cfg(test)]
mod storage_tests;

fn main() -> io::Result<ExitCode> {
    let mut args = env::args_os().skip(1);
    let Some(command) = args.next() else {
        return Ok(ExitCode::SUCCESS);
    };
    let task = args.next();
    if command == "run"
        && args.next().is_none()
        && let Some(task) = task.filter(|value| !value.to_string_lossy().trim().is_empty())
    {
        if controller::run(&task).unwrap_or(false) {
            return Ok(ExitCode::SUCCESS);
        }
        writeln!(io::stderr().lock(), "harness: execution unavailable")?;
        return Ok(ExitCode::FAILURE);
    }
    writeln!(io::stderr().lock(), "usage: harness run <task>")?;
    Ok(ExitCode::from(2))
}
