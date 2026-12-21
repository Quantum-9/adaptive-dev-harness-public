use std::io;
use std::mem::MaybeUninit;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus};

pub struct LinuxProcess(Child);

impl LinuxProcess {
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        command.process_group(0).spawn().map(Self)
    }

    pub fn prepare_supervision(file: &std::fs::File) -> io::Result<()> {
        use std::os::fd::AsRawFd;
        // SAFETY: this sets only the calling process's subreaper flag.
        if unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) } < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the borrowed descriptor stays open and F_SETFD takes an integer flag.
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) } == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn group_id(&self) -> io::Result<i32> {
        i32::try_from(self.0.id()).map_err(io::Error::other)
    }

    pub fn exited(&self) -> io::Result<bool> {
        let id = self.0.id();
        let mut observation = MaybeUninit::<libc::siginfo_t>::zeroed();
        let events = libc::WEXITED | libc::WNOWAIT | libc::WNOHANG;
        // SAFETY: the initialized storage is writable; WNOWAIT retains the owned child PID.
        let status = unsafe { libc::waitid(libc::P_PID, id, observation.as_mut_ptr(), events) };
        if status < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: waitid succeeded with WEXITED; zeroed si_pid indicates no reported exit.
        let value = unsafe { observation.assume_init() };
        // SAFETY: status indicates a child observation, so the pid accessor is valid.
        let reported = unsafe { value.si_pid() };
        Ok(reported != 0)
    }

    pub fn terminate(&self) -> io::Result<()> {
        let group = self.group_id()?;
        // SAFETY: a positive group is derived from our unreaped child created with process_group(0).
        let result = unsafe { libc::kill(-group, libc::SIGKILL) };
        if result < 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::ESRCH) {
                return Err(error);
            }
        }
        Ok(())
    }

    pub fn reap(mut self) -> io::Result<ExitStatus> {
        let group = self.group_id()?;
        let status = self.0.wait()?;
        // SAFETY: a negative owned group selects only our adopted children, no status pointer is required.
        while unsafe { libc::waitpid(-group, std::ptr::null_mut(), libc::WNOHANG) } > 0 {}
        Ok(status)
    }
}
