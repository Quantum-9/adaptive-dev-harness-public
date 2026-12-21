use super::Outcome;
use std::ffi::{OsStr, OsString, c_void};
use std::io;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, HANDLE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, ResumeThread, STARTUPINFOEXW,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

const CLEANUP: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(10);

pub(super) fn run(
    executable: &Path,
    argument: &OsStr,
    cwd: &Path,
    home: &Path,
    temp: &Path,
    timeout: Duration,
) -> io::Result<Outcome> {
    let executable_z = wide_z(executable.as_os_str())?;
    let cwd_z = wide_z(cwd.as_os_str())?;
    let mut arguments = command_line(executable.as_os_str(), argument)?;
    let environment = private_environment(home, temp)?;
    let wait_ms = timeout_millis(timeout)?;
    let job = Job::new()?;
    let mut handles = [job.0.as_raw_handle()];
    let mut attributes = Attributes::new(&mut handles)?;
    let process = launch(
        &executable_z,
        &mut arguments,
        &cwd_z,
        &environment,
        &mut attributes,
    )?;
    if let Err(error) = job.check_membership(&process.process) {
        return Err(process.reject(error));
    }
    if let Err(error) = process.resume() {
        return Err(process.reject(error));
    }
    let result = process.wait(wait_ms);
    job.stop()?;
    result
}

struct Job(OwnedHandle);

impl Job {
    fn new() -> io::Result<Self> {
        // SAFETY: null security attributes and name request an unnamed, non-inherited handle.
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: CreateJobObjectW returned a non-null owned handle.
        let job = Self(unsafe { OwnedHandle::from_raw_handle(raw) });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: job is valid; payload is the documented extended limit structure and size.
        check(unsafe {
            SetInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_u32::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()?,
            )
        })?;
        Ok(job)
    }

    fn check_membership(&self, process: &OwnedHandle) -> io::Result<()> {
        let mut contained = 0;
        // SAFETY: both handles are live and contained is a writable BOOL.
        check(unsafe {
            IsProcessInJob(
                process.as_raw_handle(),
                self.0.as_raw_handle(),
                &raw mut contained,
            )
        })?;
        if contained == 0 {
            return Err(io::Error::other(
                "Windows did not assign the suspended child to its job",
            ));
        }
        Ok(())
    }

    fn active(&self) -> io::Result<u32> {
        let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: job is valid and accounting is writable with the documented size.
        check(unsafe {
            QueryInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut accounting).cast(),
                size_u32::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>()?,
                null_mut(),
            )
        })?;
        Ok(accounting.ActiveProcesses)
    }

    fn stop(&self) -> io::Result<()> {
        if self.active()? != 0 {
            // SAFETY: job is a valid owned handle and only contains this invocation's tree.
            let status = unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
            if status == 0 {
                let error = io::Error::last_os_error();
                if self.active()? != 0 {
                    return Err(error);
                }
            }
        }
        let start = Instant::now();
        while self.active()? != 0 {
            if start.elapsed() >= CLEANUP {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "could not verify Windows job quiescence",
                ));
            }
            thread::sleep(POLL);
        }
        Ok(())
    }
}

struct Attributes<'a> {
    list: LPPROC_THREAD_ATTRIBUTE_LIST,
    _allocation: Vec<usize>,
    _handles: &'a mut [HANDLE; 1],
}

impl<'a> Attributes<'a> {
    fn new(handles: &'a mut [HANDLE; 1]) -> io::Result<Self> {
        let mut bytes = 0;
        // SAFETY: a null first argument requests the necessary allocation size.
        let result = unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &raw mut bytes) };
        let status = io::Error::last_os_error();
        if result != 0
            || bytes == 0
            || status.raw_os_error() != i32::try_from(ERROR_INSUFFICIENT_BUFFER).ok()
        {
            return Err(io::Error::other(format!(
                "could not size job attribute list: {status}"
            )));
        }
        let mut allocation = vec![0_usize; bytes.div_ceil(size_of::<usize>())];
        let list = allocation.as_mut_ptr().cast();
        // SAFETY: the allocation is aligned, large enough, and remains stable until deletion.
        check(unsafe { InitializeProcThreadAttributeList(list, 1, 0, &raw mut bytes) })?;
        let payload = handles.as_mut_ptr().cast::<c_void>();
        let attributes = Self {
            list,
            _allocation: allocation,
            _handles: handles,
        };
        // SAFETY: the one-handle array is live and borrowed through deletion of the attribute list.
        check(unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                payload,
                size_of::<[HANDLE; 1]>(),
                null_mut(),
                null_mut(),
            )
        })?;
        Ok(attributes)
    }
}

impl Drop for Attributes<'_> {
    fn drop(&mut self) {
        // SAFETY: list was initialized and neither its storage nor its payload has been dropped.
        unsafe { DeleteProcThreadAttributeList(self.list) };
    }
}

struct Suspended {
    process: OwnedHandle,
    thread: OwnedHandle,
}

impl Suspended {
    fn reject(&self, cause: io::Error) -> io::Error {
        use windows_sys::Win32::System::Threading::TerminateProcess;
        // SAFETY: this is the process handle we own for our never-resumed child.
        let result = unsafe { TerminateProcess(self.process.as_raw_handle(), 1) };
        if result == 0 {
            return io::Error::other(format!(
                "{cause}; suspended child termination not confirmed: {}",
                io::Error::last_os_error()
            ));
        }
        // SAFETY: the process handle remains open during this bounded wait.
        let status = unsafe { WaitForSingleObject(self.process.as_raw_handle(), 2_000) };
        if status == WAIT_OBJECT_0 {
            cause
        } else {
            io::Error::other(format!(
                "{cause}; suspended child termination not confirmed"
            ))
        }
    }

    fn resume(&self) -> io::Result<()> {
        // SAFETY: this is the live primary thread handle from CREATE_SUSPENDED.
        let previous = unsafe { ResumeThread(self.thread.as_raw_handle()) };
        if previous == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        if previous != 1 {
            return Err(io::Error::other("unexpected primary thread suspend count"));
        }
        Ok(())
    }

    fn wait(&self, millis: u32) -> io::Result<Outcome> {
        // SAFETY: the process handle remains open throughout this bounded wait.
        match unsafe { WaitForSingleObject(self.process.as_raw_handle(), millis) } {
            WAIT_OBJECT_0 => {
                let mut exit = 0;
                // SAFETY: the handle stays live and exit is writable.
                check(unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &raw mut exit) })?;
                Ok(Outcome::Exited(exit))
            }
            WAIT_TIMEOUT => Ok(Outcome::TimedOut),
            WAIT_FAILED => Err(io::Error::last_os_error()),
            _ => Err(io::Error::other(
                "unexpected result waiting for Windows process",
            )),
        }
    }
}

fn launch(
    application: &[u16],
    line: &mut [u16],
    cwd: &[u16],
    environment: &[u16],
    attributes: &mut Attributes<'_>,
) -> io::Result<Suspended> {
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_u32::<STARTUPINFOEXW>()?;
    startup.lpAttributeList = attributes.list;
    let mut information = PROCESS_INFORMATION::default();
    // SAFETY: strings are terminated, the line writable, the environment double-terminated, and job attributes live.
    check(unsafe {
        CreateProcessW(
            application.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            CREATE_SUSPENDED
                | CREATE_NO_WINDOW
                | CREATE_UNICODE_ENVIRONMENT
                | EXTENDED_STARTUPINFO_PRESENT,
            environment.as_ptr().cast(),
            cwd.as_ptr(),
            &raw const startup.StartupInfo,
            &raw mut information,
        )
    })?;
    // SAFETY: a successful CreateProcessW transfers two valid owned handles.
    let process = unsafe { OwnedHandle::from_raw_handle(information.hProcess) };
    // SAFETY: the primary thread handle is separately owned and distinct from the process handle.
    let thread = unsafe { OwnedHandle::from_raw_handle(information.hThread) };
    Ok(Suspended { process, thread })
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn size_u32<T>() -> io::Result<u32> {
    u32::try_from(size_of::<T>()).map_err(io::Error::other)
}

fn timeout_millis(timeout: Duration) -> io::Result<u32> {
    let millis = timeout.as_nanos().div_ceil(1_000_000);
    if millis == 0 || millis >= u128::from(u32::MAX) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unsupported job timeout",
        ));
    }
    u32::try_from(millis).map_err(io::Error::other)
}

fn wide_z(value: &OsStr) -> io::Result<Vec<u16>> {
    let mut words: Vec<_> = value.encode_wide().collect();
    if words.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "NUL in Windows argument",
        ));
    }
    words.push(0);
    Ok(words)
}

fn command_line(executable: &OsStr, argument: &OsStr) -> io::Result<Vec<u16>> {
    let mut line = Vec::new();
    quote(executable, &mut line)?;
    line.push(u16::from(b' '));
    quote(argument, &mut line)?;
    line.push(0);
    Ok(line)
}

fn quote(value: &OsStr, output: &mut Vec<u16>) -> io::Result<()> {
    const QUOTE: u16 = b'"' as u16;
    const SLASH: u16 = 92;
    output.push(QUOTE);
    let mut slashes = 0;
    for word in value.encode_wide() {
        match word {
            0 => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "NUL in Windows argument",
                ));
            }
            SLASH => slashes += 1,
            _ => {
                let count = if word == QUOTE {
                    slashes * 2 + 1
                } else {
                    slashes
                };
                output.extend(std::iter::repeat_n(SLASH, count));
                output.push(word);
                slashes = 0;
            }
        }
    }
    output.extend(std::iter::repeat_n(SLASH, slashes * 2));
    output.push(QUOTE);
    Ok(())
}

fn private_environment(home: &Path, temp: &Path) -> io::Result<Vec<u16>> {
    let system = std::env::var_os("SystemRoot")
        .filter(|p| Path::new(p).is_absolute())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing absolute SystemRoot"))?;
    let mut block = Vec::new();
    for (name, value) in [
        ("HOME", home.as_os_str()),
        ("SystemRoot", system.as_os_str()),
        ("TEMP", temp.as_os_str()),
        ("TMP", temp.as_os_str()),
        ("USERPROFILE", home.as_os_str()),
    ] {
        let mut field = OsString::from(name);
        field.push("=");
        field.push(value);
        block.extend(wide_z(&field)?);
    }
    block.push(0);
    Ok(block)
}
