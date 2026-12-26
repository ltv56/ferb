//! `ferb measure`, `ferb leak` and `ferb compare`: what an app costs, and whether a change made that worse. Work is
//! counted in CPU cycles, which hold still from one run to the next where the percent of a core does not.

use std::io::Write;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_INVALID_PARAMETER, FILETIME, HANDLE, HWND};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindow};
use windows::core::Owned;

use crate::machine::{self, Screen};
use crate::{Stop, inside, run};

const MIB: f64 = (1 << 20) as f64;
/// For the app to take in what was just done to it.
const SETTLE: Duration = Duration::from_millis(200);
/// A window that just appeared is still starting. An app at rest is measured, so this much is let by first.
const REST: Duration = Duration::from_secs(1);
const COMMAND_TIME: Duration = Duration::from_secs(60);
/// Fewer samples than this cannot tell a change from noise: with five on each side, chance alone sets them wholly
/// apart less than once in a hundred times.
const SAMPLES: usize = 5;
/// In a file of samples, these say how it was measured and are not measures themselves.
const SCREEN: &str = "screen";
const SECONDS: &str = "seconds";

/// Numbers taken while the screen is off or locked do not compare with others: Windows draws little then, and apps
/// that wait for the screen crawl. The variable is for tests, and for a machine that wrongly seems to have no screen.
fn screen_on() -> Result<(), Stop> {
    let state = match std::env::var("FERB_SCREEN") {
        Ok(state) => state,
        Err(_) => match machine::screen() {
            Screen::On => "on".to_owned(),
            Screen::Off => "off".to_owned(),
            Screen::Locked => "locked".to_owned(),
        },
    };
    if state == "on" {
        return Ok(());
    }
    Err(Stop::not_counted(format!(
        "did not measure: the screen is {state}"
    )))
}

fn window_of(name: &str) -> Result<(HWND, u32), Stop> {
    inside::run_pointer()?;
    let window =
        inside::window(name).ok_or_else(|| Stop::not_counted(format!("there is no window {name:?}")))?;
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    Ok((window, process))
}

struct Process {
    id: u32,
    handle: Owned<HANDLE>,
    name: String,
    started: u64,
}

/// What a process has used so far, and what it holds now.
#[derive(Clone, Copy, Default)]
struct Use {
    cycles: u64,
    /// In steps of 100 ns, in the kernel and out of it.
    time: u64,
    private: u64,
}

fn count(time: FILETIME) -> u64 {
    u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
}

fn times(process: HANDLE) -> windows::core::Result<(u64, u64)> {
    let [mut created, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    unsafe { GetProcessTimes(process, &mut created, &mut ended, &mut kernel, &mut user) }?;
    Ok((count(created), count(kernel) + count(user)))
}

impl Process {
    /// None if it is gone.
    fn open(id: u32, name: String) -> Result<Option<Self>, Stop> {
        let cannot = |error: windows::core::Error| {
            Stop::not_counted(format!("cannot read process {id}: {}", error.message()))
        };
        let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) } {
            Ok(handle) => unsafe { Owned::new(handle) },
            Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(None),
            Err(error) => return Err(cannot(error)),
        };
        let (started, _) = times(*handle).map_err(cannot)?;
        Ok(Some(Self {
            id,
            handle,
            name,
            started,
        }))
    }

    fn used(&self) -> Result<Use, Stop> {
        let cannot = |error: windows::core::Error| {
            Stop::not_counted(format!("cannot read {}: {}", self.name, error.message()))
        };
        let (_, time) = times(*self.handle).map_err(cannot)?;
        let mut cycles = 0;
        let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
        unsafe {
            QueryProcessCycleTime(*self.handle, &mut cycles).map_err(cannot)?;
            let into = (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>();
            let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            GetProcessMemoryInfo(*self.handle, into, size).map_err(cannot)?;
        }
        Ok(Use {
            cycles,
            time,
            private: memory.PrivateUsage as u64,
        })
    }
}

/// The process of the window, and all that it started, but not this one.
fn tree(root: u32) -> Result<Vec<Process>, Stop> {
    let cannot = |error: windows::core::Error| format!("cannot list the processes: {}", error.message());
    let mut all = Vec::new();
    unsafe {
        let snapshot = Owned::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map_err(cannot)?);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(*snapshot, &mut entry);
        while more.is_ok() {
            let length = entry.szExeFile.iter().position(|unit| *unit == 0);
            let name = String::from_utf16_lossy(&entry.szExeFile[..length.unwrap_or(0)]);
            all.push((entry.th32ProcessID, entry.th32ParentProcessID, name));
            more = Process32NextW(*snapshot, &mut entry);
        }
    }
    let name = all
        .iter()
        .find(|(id, ..)| *id == root)
        .map(|(.., name)| name.clone());
    let ended = || Stop::not_counted("the app ended while it was measured");
    let mut found = vec![Process::open(root, name.ok_or_else(ended)?)?.ok_or_else(ended)?];
    let mut next = 0;
    while next < found.len() {
        let (parent, started) = (found[next].id, found[next].started);
        next += 1;
        for (id, _, name) in all
            .iter()
            .filter(|(id, of, _)| *of == parent && *id != std::process::id())
        {
            // A number is used again, so one that is older than its parent only seems to be its child.
            if let Some(child) = Process::open(*id, name.clone())?
                && child.started >= started
                && !found.iter().any(|seen| seen.id == child.id)
            {
                found.push(child);
            }
        }
    }
    Ok(found)
}

pub fn run(window: &str, time: Duration, save: Option<&str>) -> Result<(), Stop> {
    screen_on()?;
    let (window, root) = window_of(window)?;
    sleep(REST);
    let mut processes = tree(root)?;
    let before = processes
        .iter()
        .map(Process::used)
        .collect::<Result<Vec<_>, _>>()?;
    let start = Instant::now();
    sleep(time);
    if !unsafe { IsWindow(Some(window)) }.as_bool() {
        return Err(Stop::not_counted("the app ended while it was measured"));
    }
    // One that started in the meantime is counted from nothing. One that ended is still read by its handle.
    for process in tree(root)? {
        if !processes.iter().any(|seen| seen.id == process.id) {
            processes.push(process);
        }
    }
    let after = processes
        .iter()
        .map(Process::used)
        .collect::<Result<Vec<_>, _>>()?;
    let seconds = start.elapsed().as_secs_f64();
    screen_on()?;
    let total = |uses: &[Use], of: fn(&Use) -> u64| uses.iter().map(of).sum::<u64>();
    let during = |of: fn(&Use) -> u64| total(&after, of).saturating_sub(total(&before, of)) as f64 / seconds;
    let private = total(&after, |one| one.private) as f64 / MIB;
    let percent = during(|one| one.time) / 1e7 * 100.0;
    let cycles = during(|one| one.cycles) / 1e6;
    let count = processes.len();
    let names: Vec<&str> = processes.iter().map(|process| process.name.as_str()).collect();
    println!(
        "private {private:.1} MB, CPU {percent:.1}% of a core ({cycles:.1} Mcycles/s) over {seconds:.1} s, in {count}: {}",
        names.join(", ")
    );
    if let Some(file) = save {
        let line = format!(
            "{{\"private_mb\":{private:.3},\"cpu_percent\":{percent:.3},\"mcycles_per_s\":{cycles:.3},\
             \"processes\":{count},\"{SECONDS}\":{seconds:.3},\"{SCREEN}\":\"on\"}}\n"
        );
        let opened = std::fs::OpenOptions::new().create(true).append(true).open(file);
        opened
            .and_then(|mut opened| opened.write_all(line.as_bytes()))
            .map_err(|error| format!("cannot write {file}: {error}"))?;
    }
    Ok(())
}

/// Does the same thing over and over, and looks at whether the memory of the app stops growing: a cache does, a leak
/// does not.
pub fn leak(window: &str, times: usize, within_kb: u64, command: &[String]) -> Result<(), Stop> {
    screen_on()?;
    let (_, root) = window_of(window)?;
    let mut held = Vec::with_capacity(times);
    for _ in 0..times {
        let done = run::beside(command, COMMAND_TIME)
            .map_err(|error| Stop::not_counted(format!("cannot run {}: {}", command[0], error.message())))?;
        if done.code != Some(0) {
            let end = done
                .code
                .map_or_else(|| "did not end".to_owned(), |code| format!("ended with {code}"));
            return Err(Stop::not_counted(format!("the command {end}")));
        }
        sleep(SETTLE);
        let private = tree(root)?
            .iter()
            .map(Process::used)
            .try_fold(0, |all, one| one.map(|one| all + one.private))?;
        held.push(private as f64 / 1024.0);
    }
    screen_on()?;
    let shown: Vec<String> = held.iter().map(|kb| format!("{:.1}", kb / 1024.0)).collect();
    println!("private MB after each time: {}", shown.join(" "));
    // A cache stops growing, a leak does not: it has grown from each quarter of the times to the next. Growth that
    // began along the way may be either, and more times would tell.
    let quarter = |at: usize| median(&held[times * at / 4..times * (at + 1) / 4]);
    let [first, second, third] = [0, 1, 2].map(|at| quarter(at + 1) - quarter(at));
    let within = within_kb as f64;
    if third <= within {
        let all = held[times - 1] - held[0];
        // A quarter has to grow by more than what is let by before it shows.
        let unseen = within * 4.0 / times as f64;
        println!(
            "levels off: {all:.0} KB more after {times} times than after the first. A leak under {unseen:.0} KB each \
             time would not show"
        );
        Ok(())
    } else if first > within / 2.0 && second > within / 2.0 {
        let each = third / (times as f64 / 4.0);
        Err(Stop::failed(format!(
            "still growing: {third:.0} KB more in the last quarter of {times} times than in the one before it, as in \
             the quarters before, about {each:.0} KB each time"
        )))
    } else {
        Err(Stop::not_counted(format!(
            "it grew by {third:.0} KB late, but not all along, which may be a cache that filled or a leak that began: \
             run it more times than {times}"
        )))
    }
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        f64::midpoint(sorted[middle - 1], sorted[middle])
    } else {
        sorted[middle]
    }
}

/// One sample: the numbers by name, and what the screen was.
struct Sample {
    numbers: Vec<(String, f64)>,
    screen: Option<String>,
}

/// Reads a flat JSON object of numbers and plain words, as `ferb measure` writes them, or an app its own.
fn sample(line: &str) -> Option<Sample> {
    let fields = line.trim().strip_prefix('{')?.strip_suffix('}')?;
    let mut sample = Sample {
        numbers: Vec::new(),
        screen: None,
    };
    for field in fields.split(',') {
        let (name, value) = field.split_once(':')?;
        let name = name.trim().strip_prefix('"')?.strip_suffix('"')?;
        let value = value.trim();
        if let Some(word) = value.strip_prefix('"') {
            let word = word.strip_suffix('"')?;
            if name == SCREEN {
                sample.screen = Some(word.to_owned());
            }
        } else {
            let number: f64 = value.parse().ok().filter(|number: &f64| number.is_finite())?;
            if name != SECONDS {
                sample.numbers.push((name.to_owned(), number));
            }
        }
    }
    Some(sample)
}

fn samples(file: &str) -> Result<Vec<Sample>, Stop> {
    let text = std::fs::read_to_string(PathBuf::from(file))
        .map_err(|error| Stop::not_counted(format!("cannot read {file}: {error}")))?;
    let lines = text
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty());
    let read: Result<Vec<_>, Stop> = lines
        .map(|(at, line)| {
            sample(line)
                .ok_or_else(|| format!("{file}: line {} is not a line of measurements", at + 1).into())
        })
        .collect();
    let read = read?;
    if read.len() < SAMPLES {
        let why = format!(
            "{file} has {} samples, and {SAMPLES} are needed to tell a change from noise",
            read.len()
        );
        return Err(Stop::not_counted(why));
    }
    Ok(read)
}

/// The values of one measure, if every sample has it.
fn values(samples: &[Sample], name: &str) -> Option<Vec<f64>> {
    let value = |sample: &Sample| {
        sample
            .numbers
            .iter()
            .find(|(own, _)| own == name)
            .map(|(_, value)| *value)
    };
    samples.iter().map(value).collect()
}

/// Compares two files of samples. Every number is taken to be better the lower it is, and it counts as changed only
/// when all of one side lies above all of the other.
pub fn compare(old_file: &str, new_file: &str) -> Result<(), Stop> {
    let (old, new) = (samples(old_file)?, samples(new_file)?);
    let screen = &old[0].screen;
    if old.iter().chain(&new).any(|sample| sample.screen != *screen) {
        return Err(Stop::not_counted(
            "they were not all measured with the screen in the same state",
        ));
    }
    let range = |values: &[f64]| {
        let least = values.iter().copied().fold(f64::INFINITY, f64::min);
        let most = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        (least, most)
    };
    let mut worse = Vec::new();
    let mut compared = 0;
    for (name, _) in &old[0].numbers {
        let (Some(old), Some(new)) = (values(&old, name), values(&new, name)) else {
            continue;
        };
        let ((old_least, old_most), (new_least, new_most)) = (range(&old), range(&new));
        let verdict = if new_least > old_most {
            worse.push(name.as_str());
            "worse"
        } else if new_most < old_least {
            "better"
        } else {
            "same"
        };
        let (was, is) = (median(&old), median(&new));
        println!(
            "{name:<16} {was:>9.2} ({old_least:.2} to {old_most:.2})  ->  {is:>9.2} ({new_least:.2} to {new_most:.2})  {verdict}"
        );
        compared += 1;
    }
    if compared == 0 {
        return Err(Stop::not_counted("the two files have no measure in common"));
    }
    if !worse.is_empty() {
        return Err(Stop::failed(format!(
            "worse beyond the noise: {}",
            worse.join(", ")
        )));
    }
    Ok(())
}
