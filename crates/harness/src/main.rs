use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> io::Result<ExitCode> {
    let mut args = env::args_os().skip(1);
    let Some(command) = args.next() else {
        return Ok(ExitCode::SUCCESS);
    };

    let (message, status) = if command == "run"
        && args
            .next()
            .is_some_and(|task| !task.to_string_lossy().trim().is_empty())
        && args.next().is_none()
    {
        ("harness: execution unavailable", ExitCode::FAILURE)
    } else {
        ("usage: harness run <task>", ExitCode::from(2))
    };

    writeln!(io::stderr().lock(), "{message}")?;
    Ok(status)
}

#[cfg(test)]
mod storage;

#[cfg(test)]
mod storage_tests;
