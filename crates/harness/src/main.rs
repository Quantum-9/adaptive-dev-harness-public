use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

#[cfg(any(windows, target_os = "linux"))]
mod controller;
#[cfg(any(windows, target_os = "linux"))]
mod fixture_stream;
#[cfg(any(windows, target_os = "linux"))]
mod inner_judge;
#[cfg(any(windows, target_os = "linux"))]
mod lifecycle;
#[cfg(target_os = "linux")]
mod linux_grade;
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
#[cfg(target_os = "linux")]
mod reference_judge;
#[cfg(any(windows, target_os = "linux"))]
mod reservation;
#[cfg(any(test, windows, target_os = "linux"))]
mod storage;
#[cfg(any(windows, target_os = "linux"))]
mod supervisor;
#[cfg(any(windows, target_os = "linux"))]
mod timeout_policy;
#[cfg(windows)]
mod windows_judge;
#[cfg(any(windows, target_os = "linux"))]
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
        #[cfg(not(any(windows, target_os = "linux")))]
        drop(task);
        #[cfg(any(windows, target_os = "linux"))]
        if supervisor::run(task).unwrap_or(false) {
            return Ok(ExitCode::SUCCESS);
        }
        writeln!(io::stderr().lock(), "harness: execution unavailable")?;
        return Ok(ExitCode::FAILURE);
    }
    writeln!(io::stderr().lock(), "usage: harness run <task>")?;
    Ok(ExitCode::from(2))
}

#[cfg(all(test, any(target_os = "linux", windows)))]
mod containment;
#[cfg(all(test, target_os = "linux"))]
mod sandbox;
