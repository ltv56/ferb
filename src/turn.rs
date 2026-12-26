//! One button down at a time in all the runs of a session: Windows can run only one drag at once. The run holds
//! the turn, as `ferb mouse down` is gone long before `up`. A run that is killed loses it, and the next one gets it.

use std::sync::Arc;
use std::thread::{sleep, spawn};
use std::time::Duration;

use ferb::pointer::{Pointer, TURN};
use windows::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::{HSTRING, Result};

/// Takes and gives back the turn as the pointer of the run asks, until the program ends.
pub fn keep(pointer: Arc<Pointer>) -> Result<()> {
    // Made here, so that a failure ends the run. The thread gets it as a number, as a handle cannot cross.
    let mutex = unsafe { CreateMutexW(None, false, &HSTRING::from(TURN)) }?.0 as usize;
    spawn(move || {
        let mutex = windows::Win32::Foundation::HANDLE(mutex as *mut _);
        let mut held = false;
        loop {
            match (pointer.turn_wanted(), held) {
                (true, false) => {
                    let got = unsafe { WaitForSingleObject(mutex, 10) };
                    held = got == WAIT_OBJECT_0 || got == WAIT_ABANDONED;
                }
                (true, true) => {
                    pointer.grant_turn();
                    sleep(Duration::from_millis(2));
                }
                (false, true) => held = unsafe { ReleaseMutex(mutex) }.is_err(),
                (false, false) => sleep(Duration::from_millis(5)),
            }
        }
    });
    Ok(())
}
