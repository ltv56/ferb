//! For the test build of an app: with it, the app sees the pointer that `ferb mouse` moves.

#[cfg(target_arch = "x86_64")]
mod hook;
#[doc(hidden)]
pub mod pointer;

use std::io;

/// Gives this process the pointer of the `ferb run` it was started in, and returns true. Anywhere else it changes
/// nothing and returns false.
///
/// Call it first in `main`, before other threads start, and only in a test build: it rewrites the start of
/// `GetCursorPos`, `GetPhysicalCursorPos`, `GetAsyncKeyState` and `GetKeyState` in this process. No other process is
/// touched. A process that the app starts has to call it as well. The keyboard is not imitated: the last two then
/// say that every key but the left button is up.
///
/// # Errors
/// The run cannot be reached, or Windows refuses the change. The app should stop then: the test would not be
/// looking at what it thinks.
pub fn use_test_pointer() -> io::Result<bool> {
    let Some(name) = std::env::var_os(pointer::VARIABLE) else {
        return Ok(false);
    };
    install(pointer::Pointer::open(&name.to_string_lossy())?)?;
    Ok(true)
}

#[cfg(target_arch = "x86_64")]
use hook::install;

#[cfg(not(target_arch = "x86_64"))]
fn install(_: pointer::Pointer) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "the test pointer is for x86-64 only",
    ))
}
