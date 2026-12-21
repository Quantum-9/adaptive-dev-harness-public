use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::time::Duration;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;

#[cfg(windows)]
#[path = "windows.rs"]
mod platform;

#[derive(Debug, Eq, PartialEq)]
pub enum Outcome {
    Exited(u32),
    TimedOut,
}

pub fn run_fixture(
    executable: &Path,
    argument: &OsStr,
    cwd: &Path,
    home: &Path,
    temp: &Path,
    timeout: Duration,
) -> io::Result<Outcome> {
    if !executable.is_absolute()
        || [cwd, home, temp].iter().any(|path| !path.is_absolute())
        || timeout.is_zero()
        || timeout > Duration::from_secs(60)
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    #[cfg(any(target_os = "linux", windows))]
    {
        platform::run(executable, argument, cwd, home, temp, timeout)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _argument = argument;
        Err(io::ErrorKind::Unsupported.into())
    }
}
