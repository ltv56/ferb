//! `ferb who`: which programs listen on a port or have a file open. It only asks, and stops nothing.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

use windows::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, ERROR_SHARING_VIOLATION, ERROR_SUCCESS, NO_ERROR, WIN32_ERROR,
};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::System::RestartManager::{
    CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources, RmStartSession,
};
use windows::core::{PCWSTR, PWSTR};

use crate::{Stop, check};

pub fn run(things: &[String]) -> Result<(), Stop> {
    for thing in things {
        let holders = match thing.parse::<u16>() {
            Ok(port) => listeners(port)?,
            Err(_) => openers(Path::new(thing))?,
        };
        if holders.is_empty() {
            println!("nobody holds {thing}");
        }
        for process in holders {
            let image = match check::image_of(process) {
                Ok(image) => image.display().to_string(),
                Err(_) if process == 4 => "System (Windows itself)".to_owned(),
                Err(_) => "a program that Windows does not name".to_owned(),
            };
            println!("pid {process}  {image}  holds {thing}");
        }
    }
    Ok(())
}

/// The processes that accept TCP connections on this port.
fn listeners(port: u16) -> Result<Vec<u32>, Stop> {
    // The port is in the lower two bytes, the higher one first.
    let is_it = |local: u32| u16::from_be(local as u16) == port;
    let mut found = Vec::new();
    let table = tcp_table(u32::from(AF_INET.0))?;
    // SAFETY: Windows filled the table with as many rows as it says.
    let rows: &[MIB_TCPROW_OWNER_PID] = unsafe {
        let table = table.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>();
        std::slice::from_raw_parts((&raw const (*table).table).cast(), (*table).dwNumEntries as usize)
    };
    found.extend(
        rows.iter()
            .filter(|row| is_it(row.dwLocalPort))
            .map(|row| row.dwOwningPid),
    );
    let table = tcp_table(u32::from(AF_INET6.0))?;
    // SAFETY: the same.
    let rows: &[MIB_TCP6ROW_OWNER_PID] = unsafe {
        let table = table.as_ptr().cast::<MIB_TCP6TABLE_OWNER_PID>();
        std::slice::from_raw_parts((&raw const (*table).table).cast(), (*table).dwNumEntries as usize)
    };
    found.extend(
        rows.iter()
            .filter(|row| is_it(row.dwLocalPort))
            .map(|row| row.dwOwningPid),
    );
    found.sort_unstable();
    found.dedup();
    Ok(found)
}

/// The table of listening ports, in a buffer that is aligned for it.
fn tcp_table(family: u32) -> Result<Vec<u32>, Stop> {
    let mut table = Vec::<u32>::new();
    let mut size = 0;
    loop {
        let into = (!table.is_empty()).then(|| table.as_mut_ptr().cast::<c_void>());
        let error =
            unsafe { GetExtendedTcpTable(into, &mut size, false, family, TCP_TABLE_OWNER_PID_LISTENER, 0) };
        if error == NO_ERROR.0 && !table.is_empty() {
            return Ok(table);
        }
        if error != ERROR_INSUFFICIENT_BUFFER.0 {
            return Err(cannot("read the ports", WIN32_ERROR(error)));
        }
        table.resize((size as usize).div_ceil(4), 0);
    }
}

fn cannot(what: &str, error: WIN32_ERROR) -> Stop {
    let error = windows::core::Error::from(error.to_hresult());
    Stop::not_counted(format!("cannot {what}: {}", error.message()))
}

struct Session(u32);

impl Drop for Session {
    fn drop(&mut self) {
        let _ = unsafe { RmEndSession(self.0) };
    }
}

/// The processes that have this file open, or run it, as Windows tells an installer that wants to replace it.
fn openers(file: &Path) -> Result<Vec<u32>, Stop> {
    let shown = file.display();
    let file = std::path::absolute(file).map_err(|error| format!("{shown}: {error}"))?;
    if !file.is_file() {
        return Err(format!("{shown} is neither a port nor a file").into());
    }
    let name: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    let ok = |what: &str, error: WIN32_ERROR| {
        (error == ERROR_SUCCESS)
            .then_some(())
            .ok_or_else(|| cannot(what, error))
    };
    let mut session = 0;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    ok("ask who has it", unsafe {
        RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr()))
    })?;
    let session = Session(session);
    ok("ask who has it", unsafe {
        RmRegisterResources(session.0, Some(&[PCWSTR(name.as_ptr())]), None, None)
    })?;
    let mut apps = Vec::<RM_PROCESS_INFO>::new();
    let (mut needed, mut count, mut reasons) = (0, 0, 0);
    loop {
        let error = unsafe {
            RmGetList(
                session.0,
                &mut needed,
                &mut count,
                Some(apps.as_mut_ptr()),
                &mut reasons,
            )
        };
        if error != ERROR_MORE_DATA {
            ok("ask who has it", error)?;
            break;
        }
        apps.resize_with(needed as usize, Default::default);
        count = needed;
    }
    apps.truncate(count as usize);
    if apps.is_empty() && is_open(&file) {
        return Err(Stop::not_counted(format!(
            "something has {shown} open, but Windows does not say what"
        )));
    }
    Ok(apps.iter().map(|app| app.Process.dwProcessId).collect())
}

/// Whether someone has the file open: then it cannot be opened without sharing it.
fn is_open(file: &Path) -> bool {
    let alone = std::fs::OpenOptions::new().read(true).share_mode(0).open(file);
    let sharing = ERROR_SHARING_VIOLATION.0.cast_signed();
    alone.is_err_and(|error| error.raw_os_error() == Some(sharing))
}
