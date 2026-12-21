use std::io;
use std::mem::MaybeUninit;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus};
use std::time::Instant;

pub struct LinuxProcess(Child);

impl LinuxProcess {
    #[must_use]
    pub fn vanished(error: &io::Error) -> bool {
        error.kind() == io::ErrorKind::NotFound || error.raw_os_error() == Some(libc::ESRCH)
    }

    pub fn spawn(command: &mut Command, deadline: Instant) -> io::Result<Self> {
        let parent = i32::try_from(std::process::id()).map_err(io::Error::other)?;
        // SAFETY: the child only uses Linux syscalls, a monotonic clock read and allocation-free errors.
        unsafe { command.pre_exec(move || admit(parent, deadline)) };
        command.process_group(0).spawn().map(Self)
    }

    pub fn prepare_supervision(file: &std::fs::File) -> io::Result<()> {
        use std::os::fd::AsRawFd;
        // SAFETY: this sets only the calling process's subreaper flag.
        check(unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) })?;
        // SAFETY: the borrowed descriptor stays open and F_SETFD takes an integer flag.
        check(unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) })
    }

    pub fn group_id(&self) -> io::Result<i32> {
        i32::try_from(self.0.id()).map_err(io::Error::other)
    }

    pub fn exited(&self) -> io::Result<bool> {
        let id = self.0.id();
        let mut observation = MaybeUninit::<libc::siginfo_t>::zeroed();
        let events = libc::WEXITED | libc::WNOWAIT | libc::WNOHANG;
        // SAFETY: the initialized storage is writable; WNOWAIT retains the owned child PID.
        check(unsafe { libc::waitid(libc::P_PID, id, observation.as_mut_ptr(), events) })?;
        // SAFETY: waitid succeeded with WEXITED; zeroed si_pid indicates no reported exit.
        let value = unsafe { observation.assume_init() };
        // SAFETY: status indicates a child observation, so the pid accessor is valid.
        let reported = unsafe { value.si_pid() };
        Ok(reported != 0)
    }

    pub fn terminate(&self) -> io::Result<()> {
        let group = self.group_id()?;
        // SAFETY: a positive group is derived from our unreaped child created with process_group(0).
        match check(unsafe { libc::kill(-group, libc::SIGKILL) }) {
            Err(error) if error.raw_os_error() == Some(libc::ESRCH) => Ok(()),
            result => result,
        }
    }

    pub fn reap(mut self) -> io::Result<ExitStatus> {
        let group = self.group_id()?;
        let status = self.0.wait()?;
        // SAFETY: a negative owned group selects only our adopted children, no status pointer is required.
        while unsafe { libc::waitpid(-group, std::ptr::null_mut(), libc::WNOHANG) } > 0 {}
        Ok(status)
    }
}

fn admit(parent: i32, deadline: Instant) -> io::Result<()> {
    // SAFETY: the signal applies to this child on death of the spawning thread.
    check(unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) })?;
    // SAFETY: getppid has no preconditions and detects reparenting before prctl.
    if unsafe { libc::getppid() } != parent || Instant::now() >= deadline {
        return Err(io::ErrorKind::TimedOut.into());
    }
    Ok(())
}

fn check(status: i32) -> io::Result<()> {
    (status >= 0)
        .then_some(())
        .ok_or_else(io::Error::last_os_error)
}
