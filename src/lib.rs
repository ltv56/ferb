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
/// `GetCursorPos`, `GetPhysicalCursorPos`, `GetAsyncKeyState`, `GetKeyState`, `RegisterHotKey` and
/// `UnregisterHotKey` in this process, and it sends the calls that `ole32` makes to `PeekMessageW` through one of its
/// own, which puts the place of the pointer into each message. No other process is touched. A process that the app
/// starts has to call it as well. The keyboard is not imitated: `GetAsyncKeyState` and `GetKeyState` then say that every key but the left
/// button is up.
///
/// The app is told that it has the hotkeys it asks for, and takes none: all desktops share one list of them, so it
/// would take them from the user.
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
