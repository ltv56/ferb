//! `ferb build`: one heavy command at a time on this PC, and only when there is memory and disk for it. There is no
//! service: a mutex is the queue, and Windows hands it on when whoever holds it is gone.

use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::{HSTRING, Owned};

use crate::{Stop, machine, run};

const QUEUE: &str = r"Local\ferb-build";
/// Another name for the queue, so that the tests do not stand in the one that real builds use.
const QUEUE_NAME: &str = "FERB_QUEUE";
/// Set for what runs in a build, so that a build inside it does not wait for itself.
const VARIABLE: &str = "FERB_BUILD";
const GIB: u64 = 1 << 30;

pub struct Needs {
    /// GB that can still be committed.
    pub memory: u64,
    /// GB free on the drive that the build writes to.
    pub disk: u64,
    /// How long to wait for the turn and for the room.
    pub wait: Duration,
    /// How long the command may run.
    pub timeout: Duration,
}

/// Runs the command when its turn comes, and gives back its exit code.
pub fn build(needs: &Needs, program: &[String]) -> Result<u32, Stop> {
    let until = Instant::now() + needs.wait;
    let nested = std::env::var_os(VARIABLE).is_some();
    let turn = if nested { None } else { Some(Turn::take(until)?) };
    if !nested {
        wait_for_room(needs, until)?;
        // SAFETY: on Windows a variable may be changed with any number of threads.
        unsafe { std::env::set_var(VARIABLE, "1") };
    }
    if std::env::var_os("CARGO_BUILD_JOBS").is_none() {
        unsafe { std::env::set_var("CARGO_BUILD_JOBS", jobs().to_string()) };
    }
    let start = Instant::now();
    let done = run::beside(program, needs.timeout)
        .map_err(|error| format!("could not run {}: {}", program[0], error.message()))?;
    // Held until the command and all that it started are gone.
    drop(turn);
    let peak = done.peak as f64 / GIB as f64;
    let took = start.elapsed().as_secs_f32();
    let Some(code) = done.code else {
        let limit = needs.timeout.as_secs();
        return Err(Stop::failed(format!(
            "ferb: still running after {limit} s, so it was stopped"
        )));
    };
    eprintln!("ferb: done in {took:.1} s, {peak:.1} GB committed at most");
    Ok(code)
}

fn jobs() -> u64 {
    let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get() as u64);
    jobs_for(machine::memory().map_or(0, |memory| memory.to_commit), cores)
}

/// Clean debug builds of two Rust projects committed 2 to 2.8 GB with one job, and each further job added less than
/// 0.4 GB. So: the GB that can be committed, less two, and one GB for each job.
fn jobs_for(to_commit: u64, cores: u64) -> u64 {
    (to_commit / GIB).saturating_sub(2).clamp(1, cores)
}

/// The place where cargo writes, if it is told, and else where we are. It may not be there yet.
fn output_folder() -> PathBuf {
    let here = std::env::current_dir().unwrap_or_default();
    let told = std::env::var_os("CARGO_TARGET_DIR").map(|folder| here.join(folder));
    told.and_then(|folder| {
        folder
            .ancestors()
            .find(|folder| folder.exists())
            .map(Path::to_owned)
    })
    .unwrap_or(here)
}

fn wait_for_room(needs: &Needs, until: Instant) -> Result<(), Stop> {
    let folder = output_folder();
    let mut said = false;
    loop {
        let memory = machine::memory().map_err(|error| error.message())?.to_commit;
        let disk = machine::disk_free(&folder).map_err(|error| error.message())?;
        let short = |what: &str, has: u64, needs: u64| {
            (has / GIB < needs).then(|| format!("only {} GB of {what}, {needs} needed", has / GIB))
        };
        let lack = short("memory can be committed", memory, needs.memory)
            .or_else(|| short("disk is free", disk, needs.disk));
        let Some(lack) = lack else {
            return Ok(());
        };
        if Instant::now() >= until {
            return Err(Stop::not_counted(format!("ferb: did not build: {lack}")));
        }
        if !said {
            eprintln!("ferb: waiting: {lack}");
            said = true;
        }
        sleep(Duration::from_secs(1));
    }
}

/// The place at the head of the queue, unless we are in a build that has it.
pub fn turn(wait: Duration) -> Result<Option<Turn>, Stop> {
    if std::env::var_os(VARIABLE).is_some() {
        return Ok(None);
    }
    Turn::take(Instant::now() + wait).map(Some)
}

/// Holds the queue, until dropped.
pub struct Turn(Owned<windows::Win32::Foundation::HANDLE>);

impl Turn {
    fn take(until: Instant) -> Result<Self, Stop> {
        let name = std::env::var(QUEUE_NAME).unwrap_or_else(|_| QUEUE.to_owned());
        let mutex = unsafe { CreateMutexW(None, false, &HSTRING::from(name)) }
            .map_err(|error| format!("cannot queue: {}", error.message()))?;
        // SAFETY: it is a handle that nobody else closes.
        let mutex = unsafe { Owned::new(mutex) };
        let held = |time: u32| {
            let end = unsafe { WaitForSingleObject(*mutex, time) };
            // Abandoned: whoever held it is gone, and it is ours now.
            end == WAIT_OBJECT_0 || end == WAIT_ABANDONED
        };
        if !held(0) {
            eprintln!("ferb: waiting for a build to end");
            let left = until.saturating_duration_since(Instant::now()).as_millis();
            if !held(u32::try_from(left).unwrap_or(u32::MAX - 1)) {
                return Err(Stop::not_counted("ferb: gave up: another build still runs"));
            }
        }
        Ok(Self(mutex))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let _ = unsafe { ReleaseMutex(*self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_jobs_follow_the_memory() {
        let told = [0, 3, 4, 8, 100].map(|gb| jobs_for(gb * GIB, 12));
        assert_eq!(told, [1, 1, 2, 6, 12]);
    }
}
