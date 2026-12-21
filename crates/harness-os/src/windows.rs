use super::Outcome;
use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    DuplicateHandle, HANDLE, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION as Accounting,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION as Limits,
    JobObjectBasicAccountingInformation as ACCOUNTING, JobObjectExtendedLimitInformation as LIMITS,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
    GetExitCodeProcess, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION,
    ResumeThread, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute as set_attribute,
    WaitForSingleObject,
};

#[path = "inspection.rs"]
mod inspection;

pub use inspection::{PathKind, drive_type, filesystem_name, inspect, security};

pub fn start_windows_wide(
    executable: &[u16],
    arguments: &mut [u16],
    cwd: &[u16],
    environment: &[u16],
    output: Option<std::io::PipeWriter>,
    epoch: &std::fs::File,
    permit: impl FnOnce() -> io::Result<()>,
) -> io::Result<WindowsJob> {
    if [executable, &*arguments, cwd].into_iter().any(|field| {
        field
            .strip_suffix(&[0])
            .is_none_or(|text| text.is_empty() || text.contains(&0))
    }) || arguments.len() > 32_767
        || environment
            .strip_suffix(&[0, 0])
            .is_none_or(|body| body.split(|unit| *unit == 0).any(<[u16]>::is_empty))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let job = Job::new()?;
    let lease = inherit_lease(epoch.as_raw_handle())?;
    let writer = output
        .as_ref()
        .map_or(null_mut(), AsRawHandle::as_raw_handle);
    let mut handles = [job.0.as_raw_handle(), lease.as_raw_handle(), writer];
    if !writer.is_null() {
        // SAFETY: the pipe writer remains owned until process creation returns.
        check(unsafe { SetHandleInformation(writer, 1, 1) })?;
    }
    let mut attributes = Attributes::new(&mut handles)?;
    let (process, thread) = launch(executable, arguments, cwd, environment, &mut attributes)?;
    drop(attributes);
    drop(output);
    if let Err(error) = job
        .check_membership(&process)
        .and_then(|()| permit())
        .and_then(|()| {
            // SAFETY: launch returned this live primary thread suspended.
            let count = unsafe { ResumeThread(thread.as_raw_handle()) };
            check(i32::from(count == 1))
        })
    {
        let handle = process.as_raw_handle();
        // SAFETY: the unadmitted suspended child is owned and its process handle remains live.
        check(unsafe { TerminateProcess(handle, 1) })?;
        // SAFETY: this bounded wait borrows the same live process handle.
        if unsafe { WaitForSingleObject(handle, 2000) } != WAIT_OBJECT_0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        return Err(error);
    }
    Ok(WindowsJob { job, process })
}

pub struct WindowsJob {
    job: Job,
    process: OwnedHandle,
}

impl WindowsJob {
    pub fn wait(&self, timeout: Duration) -> io::Result<Outcome> {
        let millis = timeout_millis(timeout)?;
        let handle = self.process.as_raw_handle();
        // SAFETY: the process handle remains open throughout this bounded wait.
        match unsafe { WaitForSingleObject(handle, millis) } {
            WAIT_OBJECT_0 => {
                let mut exit = 0;
                // SAFETY: the handle stays live and exit is writable.
                check(unsafe { GetExitCodeProcess(handle, &raw mut exit) })?;
                Ok(Outcome::Exited(exit))
            }
            WAIT_TIMEOUT => Ok(Outcome::TimedOut),
            _ => Err(io::Error::last_os_error()),
        }
    }

    pub fn active(&self) -> io::Result<u32> {
        let mut accounting = Accounting::default();
        let job = self.job.0.as_raw_handle();
        let data = (&raw mut accounting).cast();
        let size = size_u32::<Accounting>()?;
        // SAFETY: job is valid and accounting is writable with the documented size.
        check(unsafe { QueryInformationJobObject(job, ACCOUNTING, data, size, null_mut()) })?;
        Ok(accounting.ActiveProcesses)
    }

    pub fn terminate(&self) -> io::Result<()> {
        // SAFETY: this live job belongs only to the invocation.
        check(unsafe { TerminateJobObject(self.job.0.as_raw_handle(), 1) })
    }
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
        let mut limits = Limits::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let data = (&raw const limits).cast();
        let size = size_u32::<Limits>()?;
        // SAFETY: job owns raw and the payload has the documented layout and extent.
        check(unsafe { SetInformationJobObject(raw, LIMITS, data, size) })?;
        Ok(job)
    }

    fn check_membership(&self, process: &OwnedHandle) -> io::Result<()> {
        let mut contained = 0;
        let job = self.0.as_raw_handle();
        let child = process.as_raw_handle();
        // SAFETY: both handles are live and contained is a writable BOOL.
        check(unsafe { IsProcessInJob(child, job, &raw mut contained) })?;
        check(contained)
    }
}

struct Attributes<'a> {
    list: LPPROC_THREAD_ATTRIBUTE_LIST,
    _allocation: Vec<usize>,
    handles: &'a mut [HANDLE; 3],
}

impl<'a> Attributes<'a> {
    fn new(handles: &'a mut [HANDLE; 3]) -> io::Result<Self> {
        let mut bytes = 0;
        // SAFETY: a null first argument requests the necessary allocation size.
        let result = unsafe { InitializeProcThreadAttributeList(null_mut(), 2, 0, &raw mut bytes) };
        if result != 0 || bytes == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut allocation = vec![0_usize; bytes.div_ceil(size_of::<usize>())];
        let list = allocation.as_mut_ptr().cast();
        // SAFETY: the allocation is aligned, large enough, and remains stable until deletion.
        check(unsafe { InitializeProcThreadAttributeList(list, 2, 0, &raw mut bytes) })?;
        let attributes = Self {
            list,
            _allocation: allocation,
            handles,
        };
        let (job, inherited) = attributes.handles.split_at_mut(1);
        let handles = match inherited {
            [lease, output] if output.is_null() => std::slice::from_mut(lease),
            _ => inherited,
        };
        for (key, values) in [
            (PROC_THREAD_ATTRIBUTE_JOB_LIST, job),
            (PROC_THREAD_ATTRIBUTE_HANDLE_LIST, handles),
        ] {
            let key = key as usize;
            let data = values.as_mut_ptr().cast();
            let size = std::mem::size_of_val(values);
            // SAFETY: both borrowed slices remain live through attribute list deletion.
            check(unsafe { set_attribute(list, 0, key, data, size, null_mut(), null_mut()) })?;
        }
        Ok(attributes)
    }
}

impl Drop for Attributes<'_> {
    fn drop(&mut self) {
        // SAFETY: list was initialized and neither its storage nor its payload has been dropped.
        unsafe { DeleteProcThreadAttributeList(self.list) };
    }
}

fn inherit_lease(handle: HANDLE) -> io::Result<OwnedHandle> {
    // SAFETY: this pseudo-handle represents our process and needs no close.
    let owner = unsafe { GetCurrentProcess() };
    let mut lease = null_mut();
    // SAFETY: the caller holds the file open, and the new handle has no data access.
    check(unsafe { DuplicateHandle(owner, handle, owner, &raw mut lease, 0, 1, 0) })?;
    // SAFETY: a successful duplication transferred ownership.
    Ok(unsafe { OwnedHandle::from_raw_handle(lease) })
}

fn launch(
    application: &[u16],
    line: &mut [u16],
    cwd: &[u16],
    environment: &[u16],
    attributes: &mut Attributes<'_>,
) -> io::Result<(OwnedHandle, OwnedHandle)> {
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_u32::<STARTUPINFOEXW>()?;
    startup.lpAttributeList = attributes.list;
    let [_, _, output] = *attributes.handles;
    if !output.is_null() {
        startup.StartupInfo.dwFlags = windows_sys::Win32::System::Threading::STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdOutput = output;
    }
    let mut information = PROCESS_INFORMATION::default();
    // SAFETY: strings are terminated, the line writable, the environment double-terminated, and job attributes live.
    check(unsafe {
        CreateProcessW(
            application.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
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
    Ok((process, thread))
}

fn check(result: i32) -> io::Result<()> {
    (result != 0)
        .then_some(())
        .ok_or_else(io::Error::last_os_error)
}

fn size_u32<T>() -> io::Result<u32> {
    u32::try_from(size_of::<T>()).map_err(io::Error::other)
}

fn timeout_millis(timeout: Duration) -> io::Result<u32> {
    let millis = timeout.as_nanos().div_ceil(1_000_000);
    u32::try_from(millis)
        .ok()
        .filter(|ms| (1..u32::MAX).contains(ms))
        .ok_or(io::ErrorKind::InvalidInput.into())
}
