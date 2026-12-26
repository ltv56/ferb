//! `ferb run --report <folder>`: `result.json`, what the program said in `output.log`, and pictures of the windows
//! that were there when it did not pass.

use std::fs::{File, OpenOptions};
use std::io::{PipeReader, PipeWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::System::StationsAndDesktops::{HDESK, SetThreadDesktop};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowRect, IsWindowVisible};
use windows::core::BOOL;

use crate::shot::Picture;

/// Holds the folder of the report, so that the commands of the test can note their steps in it.
const VARIABLE: &str = "FERB_REPORT";
const STEPS: &str = "steps.jsonl";

fn remove_ours(folder: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let ours = ["result.json", "output.log", STEPS].contains(&name.as_str())
            || (name.starts_with("window-") && name.ends_with(".png"));
        if ours {
            std::fs::remove_file(folder.join(name))?;
        }
    }
    Ok(())
}

/// Removes what an earlier report wrote here, and in the folders that one with `--repeat` made.
pub fn clear(folder: &Path) -> std::io::Result<()> {
    remove_ours(folder)?;
    for number in 1.. {
        let one = folder.join(number.to_string());
        if !one.join("output.log").is_file() && !one.join("result.json").is_file() {
            break;
        }
        remove_ours(&one)?;
        // It stays if something else is in it.
        let _ = std::fs::remove_dir(&one);
    }
    Ok(())
}

/// Texts as the inside of a JSON list.
pub fn list(items: &[String]) -> String {
    items
        .iter()
        .map(|item| quoted(item))
        .collect::<Vec<_>>()
        .join(",")
}

pub struct Report {
    folder: PathBuf,
    log: Arc<Mutex<File>>,
    started: u128,
    /// One message for each stream of the program that has come to its end.
    copied: Vec<Receiver<()>>,
}

impl Report {
    /// An empty one: nothing that an earlier run wrote there stays.
    pub fn begin(folder: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let folder = std::path::absolute(folder)?;
        clear(&folder)?;
        let log = Arc::new(Mutex::new(File::create(folder.join("output.log"))?));
        // SAFETY: on Windows a variable may be changed with any number of threads.
        unsafe { std::env::set_var(VARIABLE, &folder) };
        // Pictures are in real pixels.
        let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        Ok(Self {
            folder,
            log,
            started: now(),
            copied: Vec::new(),
        })
    }

    /// Where the program writes, to have it passed on to `to` and kept in the log.
    pub fn stream(&mut self, mut to: impl Write + Send + 'static) -> std::io::Result<PipeWriter> {
        let (reader, writer) = std::io::pipe()?;
        let log = self.log.clone();
        let (done, copied) = channel();
        self.copied.push(copied);
        std::thread::spawn(move || {
            copy(reader, &mut to, &log);
            let _ = done.send(());
        });
        Ok(writer)
    }

    /// Pictures of every window that is shown on the desktop of the run.
    pub fn pictures(&self, desktop: HDESK) -> Vec<String> {
        let (folder, desktop) = (self.folder.clone(), desktop.0 as usize);
        // A thread of its own, as only one without windows can move to another desktop.
        let taken = std::thread::spawn(move || {
            if unsafe { SetThreadDesktop(HDESK(desktop as *mut _)) }.is_err() {
                return Vec::new();
            }
            let save = |(number, window): (usize, HWND)| {
                let name = format!("window-{}.png", number + 1);
                let file = folder.join(&name);
                Picture::of(window)
                    .and_then(|picture| picture.save(&file.to_string_lossy()))
                    .ok()?;
                Some(name)
            };
            shown().into_iter().enumerate().filter_map(save).collect()
        });
        taken.join().unwrap_or_default()
    }

    /// Call it when nothing that the run started is left.
    pub fn finish(self, end: &Ending, program: &[String], pictures: &[String]) -> std::io::Result<()> {
        // What is still on the way comes through at once. Do not hang if something holds a stream open.
        let by = Instant::now() + Duration::from_secs(2);
        for copied in &self.copied {
            let _ = copied.recv_timeout(by.saturating_duration_since(Instant::now()));
        }
        let steps = std::fs::read_to_string(self.folder.join(STEPS)).unwrap_or_default();
        let json = format!(
            "{{\"outcome\":{},\"why\":{},\"exit\":{},\"seconds\":{:.1},\"started\":{},\"commit\":{},\
             \"program\":[{}],\"pictures\":[{}],\"steps\":[{}]}}\n",
            quoted(end.outcome),
            quoted(&end.why),
            end.exit,
            end.took.as_secs_f32(),
            self.started,
            commit().map_or("null".to_owned(), |commit| quoted(&commit)),
            list(program),
            list(pictures),
            steps.lines().collect::<Vec<_>>().join(","),
        );
        std::fs::write(self.folder.join("result.json"), json)
    }
}

pub struct Ending {
    pub outcome: &'static str,
    pub why: String,
    pub exit: u8,
    pub took: Duration,
}

/// Notes what a command of the test did, if its run makes a report.
pub fn step(command: &[String], took: Duration, exit: u8, why: &str) {
    let Some(folder) = std::env::var_os(VARIABLE) else {
        return;
    };
    let line = format!(
        "{{\"at\":{},\"command\":{},\"exit\":{exit},\"took_ms\":{},\"why\":{}}}\n",
        now(),
        quoted(&command.join(" ")),
        took.as_millis(),
        quoted(why),
    );
    // One write, so that two commands at once do not mix. A step that cannot be noted does not fail the test.
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(Path::new(&folder).join(STEPS));
    let _ = file.and_then(|mut file| file.write_all(line.as_bytes()));
}

fn copy(mut from: PipeReader, to: &mut impl Write, log: &Mutex<File>) {
    let mut some = [0; 4096];
    while let Ok(length @ 1..) = from.read(&mut some) {
        if let Ok(mut log) = log.lock() {
            let _ = log.write_all(&some[..length]);
        }
        let _ = to.write_all(&some[..length]).and_then(|()| to.flush());
    }
}

pub fn shown() -> Vec<HWND> {
    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
        let mut place = RECT::default();
        let sized = unsafe { GetWindowRect(window, &mut place) }.is_ok()
            && place.right > place.left
            && place.bottom > place.top;
        if sized && unsafe { IsWindowVisible(window) }.as_bool() {
            unsafe { &mut *(found.0 as *mut Vec<HWND>) }.push(window);
        }
        true.into()
    }
    let mut found: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(look), LPARAM((&raw mut found) as isize)) };
    found
}

/// The commit that the folder we are in was at, to know later what was tested.
fn commit() -> Option<String> {
    let mut git = Command::new("git");
    git.args(["rev-parse", "HEAD"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut git = git.spawn().ok()?;
    let by = Instant::now() + Duration::from_secs(5);
    while git.try_wait().ok()?.is_none() {
        if Instant::now() > by {
            let _ = git.kill();
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let output = git
        .wait_with_output()
        .ok()
        .filter(|output| output.status.success())?;
    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

pub fn now() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis())
}

/// As a string of JSON.
pub fn quoted(text: &str) -> String {
    let mut quoted = String::from('"');
    for letter in text.chars() {
        match letter {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            letter if letter < ' ' => quoted.push_str(&format!("\\u{:04x}", letter as u32)),
            letter => quoted.push(letter),
        }
    }
    quoted.push('"');
    quoted
}
