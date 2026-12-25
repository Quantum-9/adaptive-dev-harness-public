#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(windows)]
pub use windows::*;

#[derive(Debug, Eq, PartialEq)]
pub enum Outcome {
    Exited(u32),
    TimedOut,
}
