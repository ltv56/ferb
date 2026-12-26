//! `ferb wait`: until an app has done something, and never longer than the time given.

use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::shot::Picture;
use crate::{Stop, inside};

/// Looking at pixels means taking a picture each time, so it is not done too often.
const LOOK: Duration = Duration::from_millis(20);

pub enum Until {
    Window(String),
    /// A window, a place in it, and what has to be there.
    Pixel(String, u32, u32, Want),
    Line(PathBuf, String),
}

pub enum Want {
    /// As 0xrrggbb.
    Color(u32),
    /// Anything but what is there at the first look.
    Change,
}

pub fn run(until: &Until, time: Duration) -> Result<(), Stop> {
    let end = Instant::now() + time;
    match until {
        Until::Window(name) => {
            inside::run_pointer()?;
            by(end, || {
                inside::window(name)
                    .map(drop)
                    .ok_or_else(|| format!("there is no window {name:?}"))
            })
        }
        Until::Pixel(name, x, y, want) => {
            inside::run_pointer()?;
            let mut first = None;
            by(end, || look(name, *x, *y, want, &mut first))
        }
        Until::Line(file, text) => by(end, || line(file, text)),
    }
}

/// Tries until it works. In the end the last reason why it did not is the reason why it failed.
fn by(end: Instant, mut tried: impl FnMut() -> Result<(), String>) -> Result<(), Stop> {
    loop {
        match tried() {
            Ok(()) => return Ok(()),
            Err(why) if Instant::now() >= end => return Err(Stop::failed(why)),
            Err(_) => sleep(LOOK),
        }
    }
}

fn look(name: &str, x: u32, y: u32, want: &Want, first: &mut Option<u32>) -> Result<(), String> {
    let window = inside::window(name).ok_or_else(|| format!("there is no window {name:?}"))?;
    let picture =
        Picture::of(window).map_err(|error| format!("no picture of {name:?}: {}", error.message()))?;
    let outside = || {
        format!(
            "{x} {y} is not in the window, which is {} by {}",
            picture.width, picture.height
        )
    };
    let color = picture.color(x, y).ok_or_else(outside)?;
    match *want {
        Want::Color(wanted) if color == wanted => Ok(()),
        Want::Color(wanted) => Err(format!("the pixel is not {wanted:06x}: it is {color:06x}")),
        Want::Change if color != *first.get_or_insert(color) => Ok(()),
        Want::Change => Err(format!("the pixel has not changed: it is still {color:06x}")),
    }
}

fn line(file: &Path, text: &str) -> Result<(), String> {
    // A log may hold bytes that are no text.
    let written = std::fs::read(file).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let found = written.is_ok_and(|written| written.lines().any(|line| line.contains(text)));
    found
        .then_some(())
        .ok_or_else(|| format!("no line with {text:?} in {}", file.display()))
}
