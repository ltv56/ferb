use std::ffi::c_void;
use std::fs::File;
use std::io::PipeWriter;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::time::Duration;

use ferb::pointer::{self, Pointer};
use windows::Win32::Foundation::{
    GENERIC_ALL, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_FAILED, WAIT_TIMEOUT,
};
use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, HDESK,
};
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, CreateProcessW, GetExitCodeProcess, GetProcessId, PROCESS_INFORMATION, ResumeThread,
    STARTF_USESTDHANDLES, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};
use windows::core::{Error, HSTRING, PCWSTR, PWSTR, Result};

use crate::{command_line, turn};

pub enum End {
    Exit(u32),
    /// It was stopped, as its time was up.
    Late,
}

/// A run whose test has ended. What it started is still there until this is dropped.
pub struct Ended {
    pub end: End,
    // Dropped in this order: what runs is stopped before its desktop goes.
    _job: Job,
    desktop: Desktop,
    _pointer: Arc<Pointer>,
}

impl Ended {
    pub fn desktop(&self) -> HDESK {
        self.desktop.handle
    }
}

/// Runs a program where nobody sees it. It writes to the two streams given, or else to those of this program.
pub fn run(program: &[String], timeout: Duration, streams: Option<[PipeWriter; 2]>) -> Result<Ended> {
    let desktop = Desktop::new()?;
    let pointer = give_a_pointer(&desktop)?;
    let job = Job::new()?;
    let mut given = standard();
    if let Some([out, err]) = &streams {
        (given[1], given[2]) = (HANDLE(out.as_raw_handle()), HANDLE(err.as_raw_handle()));
    }
    let process = job.start(program, Some(&desktop), given)?;
    let time = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
    let end = match unsafe { WaitForSingleObject(process.0, time) } {
        WAIT_TIMEOUT => End::Late,
        WAIT_FAILED => return Err(Error::from_thread()),
        _ => {
            let mut code = 0;
            unsafe { GetExitCodeProcess(process.0, &mut code) }?;
            End::Exit(code)
        }
    };
    Ok(Ended {
        end,
        _job: job,
        desktop,
        _pointer: pointer,
    })
}

/// The apps on that desktop have no mouse. This pointer is theirs, and `ferb mouse` moves it.
fn give_a_pointer(desktop: &Desktop) -> Result<Arc<Pointer>> {
    let name = desktop.name.to_string_lossy();
    let pointer = Arc::new(Pointer::create(&name)?);
    turn::keep(pointer.clone())?;
    let tool = std::env::current_exe()?;
    // The program inherits these.
    // SAFETY: on Windows a variable may be changed with any number of threads.
    unsafe {
        std::env::set_var(pointer::VARIABLE, &name);
        std::env::set_var("FERB", tool);
    }
    Ok(pointer)
}

/// Windows shows only one desktop at a time, and this is never that one. A window on it cannot come to the front of
/// the user's, and does not get their keys.
struct Desktop {
    handle: HDESK,
    name: HSTRING,
}

impl Desktop {
    fn new() -> Result<Self> {
        let name = HSTRING::from(format!("ferb-{}", std::process::id()));
        let flags = DESKTOP_CONTROL_FLAGS(0);
        let handle = unsafe { CreateDesktopW(&name, PCWSTR::null(), None, flags, GENERIC_ALL.0, None) }?;
        Ok(Self { handle, name })
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        let _ = unsafe { CloseDesktop(self.handle) };
    }
}

/// How a command that ran beside us ended.
pub struct Done {
    /// None if it was still running when its time was up.
    pub code: Option<u32>,
    /// The most that it and all it started had committed at once, in bytes.
    pub peak: u64,
}

/// Runs a command where we are, and stops all that it started when it ends.
pub fn beside(program: &[String], timeout: Duration) -> Result<Done> {
    let job = Job::new()?;
    let process = job.start(program, None, standard())?;
    let time = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
    let code = match unsafe { WaitForSingleObject(process.0, time) } {
        WAIT_TIMEOUT => None,
        WAIT_FAILED => return Err(Error::from_thread()),
        _ => {
            let mut code = 0;
            unsafe { GetExitCodeProcess(process.0, &mut code) }?;
            Some(code)
        }
    };
    Ok(Done {
        code,
        peak: job.peak()?,
    })
}

fn standard() -> [HANDLE; 3] {
    [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
        .map(|which| unsafe { GetStdHandle(which) }.unwrap_or_default())
}

/// A program that goes on beside us until this is dropped, with all that it started.
pub struct Running {
    pub id: u32,
    _job: Job,
}

/// Starts a program where we are, with no input, writing what it says into the file.
pub fn start_beside(program: &[String], says: &File) -> Result<Running> {
    let job = Job::new()?;
    let nothing = File::open("NUL")?;
    let says = HANDLE(says.as_raw_handle());
    let process = job.start(program, None, [HANDLE(nothing.as_raw_handle()), says, says])?;
    let id = unsafe { GetProcessId(process.0) };
    Ok(Running { id, _job: job })
}

/// All that a test starts. Windows ends it with the last handle to it, also when this program is killed.
struct Job(
    HANDLE,
    #[expect(dead_code, reason = "closes the handle")] OwnedHandle,
);

/// A process, and what closes its handle.
struct Process(
    HANDLE,
    #[expect(dead_code, reason = "closes the handle")] OwnedHandle,
);

impl Job {
    fn new() -> Result<Self> {
        let job = unsafe { CreateJobObjectW(None, PCWSTR::null()) }?;
        let job = Self(job, own(job));
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of_val(&limits) as u32;
        let limits = (&raw const limits).cast::<c_void>();
        unsafe { SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, limits, size) }?;
        Ok(job)
    }

    fn peak(&self) -> Result<u64> {
        let mut used = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        let size = size_of_val(&used) as u32;
        let into = (&raw mut used).cast::<c_void>();
        unsafe {
            QueryInformationJobObject(Some(self.0), JobObjectExtendedLimitInformation, into, size, None)
        }?;
        Ok(used.PeakJobMemoryUsed as u64)
    }

    /// The three are the input, the output and the errors of what is started.
    fn start(&self, program: &[String], desktop: Option<&Desktop>, streams: [HANDLE; 3]) -> Result<Process> {
        let mut line: Vec<u16> = command_line::join(program).encode_utf16().chain([0]).collect();
        let [input, output, error] = streams;
        for handle in [input, output, error] {
            let _ = unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) };
        }
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            // None: the one that we are on.
            lpDesktop: desktop.map_or(PWSTR::null(), |desktop| PWSTR(desktop.name.as_ptr().cast_mut())),
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: input,
            hStdOutput: output,
            hStdError: error,
            ..Default::default()
        };
        let mut made = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                true,
                // It must not start anything before it belongs to the job.
                CREATE_SUSPENDED,
                None,
                PCWSTR::null(),
                &startup,
                &mut made,
            )
        }?;
        let process = Process(made.hProcess, own(made.hProcess));
        let thread = own(made.hThread);
        if let Err(error) = unsafe { AssignProcessToJobObject(self.0, process.0) } {
            let _ = unsafe { TerminateProcess(process.0, 1) };
            return Err(error);
        }
        unsafe { ResumeThread(made.hThread) };
        drop(thread);
        Ok(process)
    }
}

fn own(handle: HANDLE) -> OwnedHandle {
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}
