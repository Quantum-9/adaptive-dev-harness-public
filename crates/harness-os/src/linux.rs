use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt, parent_id};
use std::process::{Child, Command, ExitStatus};
use std::time::Instant;

pub struct LinuxProcess(Child);

impl LinuxProcess {
    pub fn spawn(command: &mut Command, deadline: Instant) -> io::Result<Self> {
        let parent = std::process::id();
        // SAFETY: the child only uses Linux syscalls, a monotonic clock read and allocation-free errors.
        unsafe { command.pre_exec(move || admit(parent, deadline)) };
        command.process_group(0).spawn().map(Self)
    }

    pub fn prepare_supervision(file: &File) -> io::Result<()> {
        // SAFETY: this sets only the calling process's subreaper flag.
        check(unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) })?;
        inherit(file)
    }

    pub fn group_id(&self) -> io::Result<i32> {
        i32::try_from(self.0.id()).map_err(io::Error::other)
    }

    pub fn exited(&self) -> io::Result<bool> {
        Pidfd::open(self.group_id()?)?.exited()
    }

    pub fn terminate(&self) -> io::Result<()> {
        let group = self.group_id()?;
        // SAFETY: a positive group is derived from our unreaped child created with process_group(0).
        check(unsafe { libc::kill(-group, libc::SIGKILL) })
    }

    pub fn reap(mut self) -> io::Result<ExitStatus> {
        let group = self.group_id()?;
        let status = self.0.wait()?;
        // SAFETY: a negative owned group selects only our adopted children, no status pointer is required.
        while unsafe { libc::waitpid(-group, std::ptr::null_mut(), libc::WNOHANG) } > 0 {}
        Ok(status)
    }
}

pub struct Pidfd(OwnedFd);

impl Pidfd {
    pub fn open(process: i32) -> io::Result<Self> {
        // SAFETY: pidfd_open takes two integers and no memory.
        let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, process, 0) };
        let raw = i32::try_from(raw).map_err(io::Error::other)?;
        check(raw)?;
        // SAFETY: the successful call returned a new descriptor without another owner.
        Ok(Self(unsafe { OwnedFd::from_raw_fd(raw) }))
    }

    pub fn exited(&self) -> io::Result<bool> {
        let (fd, events, revents) = (self.0.as_raw_fd(), libc::POLLIN, 0);
        let mut watched = libc::pollfd {
            fd,
            events,
            revents,
        };
        // SAFETY: one initialized entry is writable, and a zero timeout never blocks.
        check(unsafe { libc::poll(&raw mut watched, 1, 0) })?;
        Ok(watched.revents & libc::POLLIN != 0)
    }

    pub fn kill(&self) -> io::Result<()> {
        let (call, fd) = (libc::SYS_pidfd_send_signal, self.0.as_raw_fd());
        // SAFETY: the descriptor is live and a zero pointer requests the default signal information.
        check(unsafe { libc::syscall(call, fd, libc::SIGKILL, 0_usize, 0) })
    }
}

pub fn inherit(file: &impl AsFd) -> io::Result<()> {
    // SAFETY: the borrowed descriptor stays open and F_SETFD takes an integer flag.
    check(unsafe { libc::fcntl(file.as_fd().as_raw_fd(), libc::F_SETFD, 0) })
}

pub fn ask(mut peer: &UnixStream, word: u8, answer: &mut [u8]) -> io::Result<(usize, i32)> {
    let (level, option) = (libc::SOL_SOCKET, libc::SO_PASSCRED);
    let (fd, on) = (peer.as_raw_fd(), 1_i32);
    // SAFETY: the option value is one live integer of the stated size.
    check(unsafe { libc::setsockopt(fd, level, option, (&raw const on).cast(), 4) })?;
    peer.write_all(&[word])?;
    let (iov_base, iov_len) = (answer.as_mut_ptr().cast(), answer.len());
    let mut part = libc::iovec { iov_base, iov_len };
    let mut control = [0_i32; 8];
    // SAFETY: a message header of zeros is valid and names no memory.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    (message.msg_iov, message.msg_iovlen) = (&raw mut part, 1);
    (message.msg_control, message.msg_controllen) = (control.as_mut_ptr().cast(), 32);
    // SAFETY: the header names the live answer and control buffers with their sizes.
    let count = unsafe { libc::recvmsg(fd, &raw mut message, 0) };
    let count = usize::try_from(count).map_err(|_| io::Error::last_os_error())?;
    match control {
        [_, _, libc::SOL_SOCKET, libc::SCM_CREDENTIALS, sender, ..] => Ok((count, sender)),
        _ => Err(io::ErrorKind::UnexpectedEof.into()),
    }
}

pub fn guard_init() -> io::Result<()> {
    // SAFETY: the signal applies to the calling process on death of its parent.
    check(unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) })?;
    // SAFETY: this only closes the calling process to inspection by its own user.
    check(unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) })?;
    // SAFETY: this only marks descriptors to be closed in programs that are started later.
    check(unsafe { libc::close_range(3, u32::MAX, libc::CLOSE_RANGE_CLOEXEC.cast_signed()) })
}

pub fn next_ended() -> io::Result<(i32, ExitStatus)> {
    let mut status = 0;
    // SAFETY: the status is writable and every child belongs to the calling init.
    let ended = unsafe { libc::waitpid(-1, &raw mut status, 0) };
    check(ended)?;
    Ok((ended, ExitStatus::from_raw(status)))
}

pub fn ask_all_to_end() -> io::Result<()> {
    // SAFETY: the calling init reaches only the other processes of its own namespace.
    check(unsafe { libc::kill(-1, libc::SIGTERM) })
}

fn admit(parent: u32, deadline: Instant) -> io::Result<()> {
    // SAFETY: the signal applies to this child on death of the spawning thread.
    check(unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) })?;
    if parent_id() != parent || Instant::now() >= deadline {
        return Err(io::ErrorKind::TimedOut.into());
    }
    Ok(())
}

fn check(raw: impl Into<i64>) -> io::Result<()> {
    (raw.into() >= 0)
        .then_some(())
        .ok_or_else(io::Error::last_os_error)
}
