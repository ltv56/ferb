//! `ferb check`: a result counts only if it is about the right program, built from the sources as they are. A wrong
//! one is not a failure of the app, so it is `NOT COUNTED`.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
use windows::core::{Owned, PWSTR};

use crate::{Stop, inside};

/// Folders that a build writes into, or that hold nothing to build from.
const NOT_SOURCES: [&str; 3] = ["target", "node_modules", ".git"];

pub fn run(window: &str, exe: &str, sources: Option<&str>) -> Result<(), Stop> {
    inside::run_pointer()?;
    let cannot =
        |what: &str, error: std::io::Error| Stop::not_counted(format!("cannot read {what}: {error}"));
    let found =
        inside::window(window).ok_or_else(|| Stop::not_counted(format!("there is no window {window:?}")))?;
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(found, Some(&mut process)) };
    let image = image_of(process).map_err(|error| cannot("the program of the window", error.into()))?;
    let wanted = std::fs::canonicalize(exe).map_err(|error| cannot(exe, error))?;
    if std::fs::canonicalize(&image).map_err(|error| cannot(exe, error))? != wanted {
        let why = format!("{window:?} is the window of {}, not of {exe}", image.display());
        return Err(Stop::not_counted(why));
    }
    if let Some(sources) = sources {
        let built = wanted
            .metadata()
            .and_then(|file| file.modified())
            .map_err(|error| cannot(exe, error))?;
        let newer = newer_than(Path::new(sources), built).map_err(|error| cannot(sources, error))?;
        if let Some(newer) = newer {
            let why = format!("{exe} is older than {}: build it again", newer.display());
            return Err(Stop::not_counted(why));
        }
    }
    let bytes = std::fs::read(&wanted).map_err(|error| cannot(exe, error))?;
    println!("pid {process} sha256 {} {}", sha256(&bytes)?, image.display());
    Ok(())
}

pub fn image_of(process: u32) -> windows::core::Result<PathBuf> {
    let mut name = [0u16; 1024];
    let mut length = name.len() as u32;
    unsafe {
        let process = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process)?);
        QueryFullProcessImageNameW(
            *process,
            PROCESS_NAME_WIN32,
            PWSTR(name.as_mut_ptr()),
            &mut length,
        )?;
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&name[..length as usize])))
}

/// The first file found under `folder` that was written after `built`.
fn newer_than(folder: &Path, built: SystemTime) -> std::io::Result<Option<PathBuf>> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            if NOT_SOURCES.iter().all(|name| entry.file_name() != *name)
                && let Some(newer) = newer_than(&entry.path(), built)?
            {
                return Ok(Some(newer));
            }
        } else if kind.is_file() && entry.metadata()?.modified()? > built {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

pub fn sha256(bytes: &[u8]) -> Result<String, Stop> {
    let mut hash = [0u8; 32];
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut hash) };
    status
        .ok()
        .map_err(|error| format!("cannot take the mark of a file: {}", error.message()))?;
    Ok(hash.iter().map(|byte| format!("{byte:02x}")).collect())
}
