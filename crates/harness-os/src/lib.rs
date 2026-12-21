#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;

#[cfg(windows)]
#[path = "windows.rs"]
mod platform;

#[cfg(target_os = "linux")]
pub use platform::LinuxProcess;

#[cfg(windows)]
pub use platform::{
    PathKind, WindowsJob, drive_type, filesystem_name, inspect, security, start_windows_wide,
};

#[derive(Debug, Eq, PartialEq)]
pub enum Outcome {
    Exited(u32),
    TimedOut,
}
