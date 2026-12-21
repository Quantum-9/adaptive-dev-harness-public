use super::Outcome;
use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{HANDLE, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT};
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
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION,
    ResumeThread, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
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
    permit: impl FnOnce() -> io::Result<()>,
) -> io::Result<WindowsJob> {
    if [executable, &*arguments, cwd].into_iter().any(|field| {
        field
            .strip_suffix(&[0])
            .is_none_or(|text| text.is_empty() || text.contains(&0))
    }) || arguments.len() > 32_767
        || environment.strip_suffix(&[0, 0]).is_none_or(|body| {
            body.is_empty()
                || body.first() == Some(&0)
                || body.last() == Some(&0)
                || body.windows(2).any(|pair| pair == [0, 0])
        })
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let job = Job::new()?;
    let mut handles = [job.0.as_raw_handle(), null_mut()];
    if let Some(pipe) = &output {
        let [_, writer] = &mut handles;
        *writer = pipe.as_raw_handle();
        // SAFETY: the pipe writer remains owned until process creation returns.
        check(unsafe { SetHandleInformation(*writer, 1, 1) })?;
    }
    let mut attributes = Attributes::new(&mut handles)?;
    let process = launch(executable, arguments, cwd, environment, &mut attributes)?;
    drop(attributes);
    drop(output);
    if let Err(error) = job
        .check_membership(&process.process)
        .and_then(|()| permit())
        .and_then(|()| process.resume())
    {
        let handle = process.process.as_raw_handle();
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
    process: Suspended,
}

impl WindowsJob {
    pub fn wait(&self, timeout: Duration) -> io::Result<Outcome> {
        let millis = timeout_millis(timeout)?;
        let handle = self.process.process.as_raw_handle();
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
        let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: job is valid and accounting is writable with the documented size.
        check(unsafe {
            QueryInformationJobObject(
                self.job.0.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut accounting).cast(),
                size_u32::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>()?,
                null_mut(),
            )
        })?;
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
    handles: &'a mut [HANDLE; 2],
}

impl<'a> Attributes<'a> {
    fn new(handles: &'a mut [HANDLE; 2]) -> io::Result<Self> {
        let [_, output] = handles;
        let count = if output.is_null() { 1 } else { 2 };
        let mut bytes = 0;
        // SAFETY: a null first argument requests the necessary allocation size.
        let result =
            unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &raw mut bytes) };
        if result != 0 || bytes == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut allocation = vec![0_usize; bytes.div_ceil(size_of::<usize>())];
        let list = allocation.as_mut_ptr().cast();
        // SAFETY: the allocation is aligned, large enough, and remains stable until deletion.
        check(unsafe { InitializeProcThreadAttributeList(list, count, 0, &raw mut bytes) })?;
        let attributes = Self {
            list,
            _allocation: allocation,
            handles,
        };
        let [job, output] = &mut *attributes.handles;
        for (key, handle) in [
            (PROC_THREAD_ATTRIBUTE_JOB_LIST, job),
            (PROC_THREAD_ATTRIBUTE_HANDLE_LIST, output),
        ] {
            if !handle.is_null() {
                let payload = std::ptr::from_mut(handle).cast();
                // SAFETY: the borrowed handle array outlives the initialized attribute list.
                check(unsafe {
                    UpdateProcThreadAttribute(
                        list,
                        0,
                        key as usize,
                        payload,
                        size_of::<HANDLE>(),
                        null_mut(),
                        null_mut(),
                    )
                })?;
            }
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

struct Suspended {
    process: OwnedHandle,
    thread: OwnedHandle,
}

impl Suspended {
    fn resume(&self) -> io::Result<()> {
        // SAFETY: this is the live primary thread handle from CREATE_SUSPENDED.
        let previous = unsafe { ResumeThread(self.thread.as_raw_handle()) };
        check(i32::from(previous == 1))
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
    let [_, output] = *attributes.handles;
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
            i32::from(!output.is_null()),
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
