#[cfg(target_os = "linux")]
mod linux;

#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::LinuxProcess;

#[cfg(windows)]
pub use windows::{
    PathKind, WindowsJob, drive_type, filesystem_name, inspect, security, start_windows_wide,
};

#[derive(Debug, Eq, PartialEq)]
pub enum Outcome {
    Exited(u32),
    TimedOut,
}
