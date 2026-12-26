//! What the command line asks for.
use std::time::Duration;

use crate::keys::{self, Combo};
use crate::mcp;
use crate::queue::Needs;

use crate::mouse::Action;
use crate::wait::{Until, Want};

const MEASURE_TIME: Duration = Duration::from_secs(3);
const LEAST_TIMES: usize = 8;
/// Private memory of a window moves by about this much on its own.
const WITHIN_KB: u64 = 256;
const BUILD_WAIT: Duration = Duration::from_secs(3600);
const BUILD_TIME: Duration = Duration::from_secs(3600);
const TIMEOUT: Duration = Duration::from_secs(60);
const MOVE_TIME: Duration = Duration::from_millis(100);
/// How long `down` waits for the other runs that have a button down.
const TURN_WAIT: Duration = Duration::from_secs(30);
/// How long `wait` waits if not told otherwise.
const EVENT_WAIT: Duration = Duration::from_secs(10);

pub struct RunOptions<'a> {
    pub timeout: Duration,
    /// The folder for the report, if one is wanted.
    pub report: Option<&'a str>,
    /// How many times to run it.
    pub repeat: u32,
    /// The app was broken on purpose, so the test has to fail.
    pub expect_fail: bool,
}

pub enum Order<'a> {
    Run(RunOptions<'a>, &'a [String]),
    Mouse(Action),
    /// A window, and the file its picture goes into.
    Shot(&'a str, &'a str),
    Wait(Until, Duration),
    /// A window, the program it should be of, and where its sources are.
    Check(&'a str, &'a str, Option<&'a str>),
    /// A file, and where to drop it.
    Drop(&'a str, (i16, i16)),
    Doctor,
    /// What the build needs, and the command.
    Build(Needs, &'a [String]),
    /// Folders to look in, and how many days since something in them was written.
    Clean(&'a [String], u64),
    /// Folders to remove.
    Delete(&'a [String]),
    /// Ports and files.
    Who(&'a [String]),
    /// Window, for how long, and where to add the sample.
    Measure(&'a str, Duration, Option<&'a str>),
    /// Window, how many times, the growth that is let by in KB, and what to do each time.
    Leak(&'a str, usize, u64, &'a [String]),
    /// Samples of the old, and of the new.
    Compare(&'a str, &'a str),
    /// The picture before, the one after, and where to put the part that changed.
    Diff(&'a str, &'a str, Option<&'a str>),
    /// Folders of reports, and the page to write.
    Page(&'a [String], &'a str),
    /// Window and text.
    Type(&'a str, &'a str),
    /// Window and key.
    Key(&'a str, Combo),
    /// Window, name, and how long to wait for it.
    Find(&'a str, &'a str, Duration),
    Windows,
    /// Whether it is in the run that it made for itself.
    Mcp(bool),
}

pub fn read(args: &[String]) -> Result<Order<'_>, String> {
    let (command, rest) = args.split_first().ok_or("what should it do?")?;
    match command.as_str() {
        "run" => read_run(rest),
        "mouse" => read_mouse(rest).map(Order::Mouse),
        "shot" => match rest {
            [window, file] => Ok(Order::Shot(window, file)),
            _ => Err("shot takes a window and a file".to_owned()),
        },
        "wait" => read_wait(rest),
        "check" => match rest {
            [window, exe] => Ok(Order::Check(window, exe, None)),
            [window, exe, sources] => Ok(Order::Check(window, exe, Some(sources))),
            _ => Err("check takes a window, a program and maybe a source folder".to_owned()),
        },
        "doctor" if rest.is_empty() => Ok(Order::Doctor),
        "build" => read_build(rest),
        "who" if !rest.is_empty() => Ok(Order::Who(rest)),
        "measure" => read_measure(rest),
        "leak" => read_leak(rest),
        "type" => match rest {
            [window, text] => Ok(Order::Type(window, text)),
            _ => Err("type takes a window and a text".to_owned()),
        },
        "windows" if rest.is_empty() => Ok(Order::Windows),
        "mcp" => match rest {
            [] => Ok(Order::Mcp(false)),
            [inside] if inside == mcp::INSIDE => Ok(Order::Mcp(true)),
            _ => Err("mcp takes nothing".to_owned()),
        },
        "find" => match rest {
            [window, name] => Ok(Order::Find(window, name, EVENT_WAIT)),
            [window, name, ms] => Ok(Order::Find(window, name, millis(ms)?)),
            _ => Err("find takes a window, a name and maybe how long to wait in ms".to_owned()),
        },
        "key" => match rest {
            [window, combo] => Ok(Order::Key(window, keys::combo(combo)?)),
            _ => Err("key takes a window and a key, such as enter or ctrl+s".to_owned()),
        },
        "page" => match rest {
            [folders @ .., flag, file] if flag == "--save" && !folders.is_empty() => {
                Ok(Order::Page(folders, file))
            }
            _ => Err("page takes folders of reports, and after --save the file to write".to_owned()),
        },
        "diff" => match rest {
            [before, after] => Ok(Order::Diff(before, after, None)),
            [before, after, flag, file] if flag == "--save" => Ok(Order::Diff(before, after, Some(file))),
            _ => Err("diff takes two pictures, and after --save a file for the part that changed".to_owned()),
        },
        "compare" => match rest {
            [old, new] => Ok(Order::Compare(old, new)),
            _ => Err("compare takes two files: the old samples and the new".to_owned()),
        },
        "clean" => match rest {
            [flag, folders @ ..] if flag == "--delete" && !folders.is_empty() => Ok(Order::Delete(folders)),
            [flag, days, folders @ ..] if flag == "--older" && !folders.is_empty() => {
                let days = days
                    .parse()
                    .map_err(|_| format!("{days:?} is not a number of days"))?;
                Ok(Order::Clean(folders, days))
            }
            [first, ..] if !first.starts_with("--") => Ok(Order::Clean(rest, 0)),
            _ => Err("clean takes folders to look in, or --delete and what to remove".to_owned()),
        },
        "drop" => match rest {
            [file, x, y] => Ok(Order::Drop(file, (side(x)?, side(y)?))),
            _ => Err("drop takes a file, x and y".to_owned()),
        },
        _ => Err(format!("there is no command {command:?}")),
    }
}

fn read_run(mut rest: &[String]) -> Result<Order<'_>, String> {
    let mut options = RunOptions {
        timeout: TIMEOUT,
        report: None,
        repeat: 1,
        expect_fail: false,
    };
    loop {
        match rest {
            [flag, more @ ..] if flag == "--expect-fail" => {
                options.expect_fail = true;
                rest = more;
            }
            [flag, times, more @ ..] if flag == "--repeat" => {
                let number = times.parse().ok().filter(|number| (1..=10_000).contains(number));
                options.repeat = number.ok_or_else(|| format!("{times:?} is not 1 to 10000 times"))?;
                rest = more;
            }
            [flag, seconds, more @ ..] if flag == "--timeout" => {
                let seconds: u32 = seconds
                    .parse()
                    .map_err(|_| format!("{seconds:?} is no number of seconds"))?;
                options.timeout = Duration::from_secs(seconds.into());
                rest = more;
            }
            [flag, folder, more @ ..] if flag == "--report" && folder != "--" => {
                options.report = Some(folder);
                rest = more;
            }
            [flag, program @ ..] if flag == "--" && !program.is_empty() => {
                return Ok(Order::Run(options, program));
            }
            _ => return Err("the program to run comes after --".to_owned()),
        }
    }
}

fn read_wait(words: &[String]) -> Result<Order<'_>, String> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let (until, time) = match words[..] {
        ["window", window, ref time @ ..] => (Until::Window(window.to_owned()), time),
        ["pixel", window, x, y, want, ref time @ ..] => {
            let side = |word: &str| word.parse::<u32>().map_err(|_| format!("{word:?} is no pixel"));
            let want = match want {
                "changed" => Want::Change,
                color => Want::Color(rgb(color)?),
            };
            (Until::Pixel(window.to_owned(), side(x)?, side(y)?, want), time)
        }
        ["line", file, text, ref time @ ..] => (Until::Line(file.into(), text.to_owned()), time),
        _ => return Err("wait for a window, a pixel or a line".to_owned()),
    };
    if time.len() > 1 {
        return Err("too much after the time to wait".to_owned());
    }
    let time = time
        .first()
        .map(|ms| millis(ms))
        .transpose()?
        .unwrap_or(EVENT_WAIT);
    Ok(Order::Wait(until, time))
}

/// `rrggbb`, as on a web page.
fn rgb(word: &str) -> Result<u32, String> {
    let color = u32::from_str_radix(word, 16).ok().filter(|_| word.len() == 6);
    color.ok_or_else(|| format!("{word:?} is no colour such as ff8000"))
}

fn millis(word: &str) -> Result<Duration, String> {
    let ms: u32 = word
        .parse()
        .map_err(|_| format!("{word:?} is no number of milliseconds"))?;
    Ok(Duration::from_millis(ms.into()))
}

fn read_build(mut rest: &[String]) -> Result<Order<'_>, String> {
    let mut needs = Needs {
        memory: 3,
        disk: 5,
        wait: BUILD_WAIT,
        timeout: BUILD_TIME,
    };
    loop {
        let [word, more @ ..] = rest else {
            return Err("no command given after --".to_owned());
        };
        if word == "--" {
            if more.is_empty() {
                return Err("no command given after --".to_owned());
            }
            return Ok(Order::Build(needs, more));
        }
        let [number, more @ ..] = more else {
            return Err(format!("{word} needs a number"));
        };
        let number: u32 = number
            .parse()
            .map_err(|_| format!("{number:?} is not a number"))?;
        let number = u64::from(number);
        match word.as_str() {
            "--memory" => needs.memory = number,
            "--disk" => needs.disk = number,
            "--wait" => needs.wait = Duration::from_secs(number),
            "--timeout" if number > 0 => needs.timeout = Duration::from_secs(number),
            _ => return Err(format!("build does not take {word:?}")),
        }
        rest = more;
    }
}

fn read_measure(rest: &[String]) -> Result<Order<'_>, String> {
    let [window, options @ ..] = rest else {
        return Err("no window given".to_owned());
    };
    let mut options = options;
    let (mut time, mut file) = (MEASURE_TIME, None);
    while let [word, value, more @ ..] = options {
        match word.as_str() {
            "--for" => {
                let seconds = value.parse().ok().filter(|seconds| (1..=3600).contains(seconds));
                time = Duration::from_secs(
                    seconds.ok_or_else(|| format!("{value:?} is not 1 to 3600 seconds"))?,
                );
            }
            "--save" => file = Some(value.as_str()),
            _ => return Err(format!("measure does not take {word:?}")),
        }
        options = more;
    }
    match options {
        [] => Ok(Order::Measure(window, time, file)),
        [word, ..] => Err(format!("{word:?} needs a value")),
    }
}

fn read_leak(rest: &[String]) -> Result<Order<'_>, String> {
    let usage = || "leak takes a window, a number of times, and after -- a command".to_owned();
    let [window, times, more @ ..] = rest else {
        return Err(usage());
    };
    let times = times
        .parse()
        .ok()
        .filter(|times| (LEAST_TIMES..=100_000).contains(times));
    let times = times.ok_or_else(|| format!("leak needs at least {LEAST_TIMES} times to see a trend"))?;
    let (within, command) = match more {
        [flag, kb, dashes, command @ ..] if flag == "--within" && dashes == "--" => (
            kb.parse().map_err(|_| format!("{kb:?} is not a number of KB"))?,
            command,
        ),
        [dashes, command @ ..] if dashes == "--" => (WITHIN_KB, command),
        _ => return Err(usage()),
    };
    if command.is_empty() {
        return Err(usage());
    }
    Ok(Order::Leak(window, times, within, command))
}

/// One side of a place on the screen.
fn side(word: &str) -> Result<i16, String> {
    word.parse()
        .map_err(|_| format!("{word:?} is no place on a screen"))
}

fn read_mouse(words: &[String]) -> Result<Action, String> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words[..] {
        ["down"] => Ok(Action::Down { wait: TURN_WAIT }),
        ["down", ms] => Ok(Action::Down { wait: millis(ms)? }),
        ["up"] => Ok(Action::Up),
        ["wheel", notches, ref across @ ..] if matches!(across, [] | ["across"]) => {
            let number = notches
                .parse()
                .ok()
                .filter(|number| (-100..=100).contains(number) && *number != 0);
            Ok(Action::Wheel {
                notches: number.ok_or_else(|| format!("{notches:?} is not -100 to 100 notches"))?,
                across: !across.is_empty(),
            })
        }
        ["move", x, y, ref time @ ..] if time.len() <= 1 => {
            let time = time
                .first()
                .map(|ms| millis(ms))
                .transpose()?
                .unwrap_or(MOVE_TIME);
            Ok(Action::Move {
                to: (side(x)?, side(y)?),
                time,
            })
        }
        _ => Err("the mouse can move <x> <y> [ms], go down, go up or wheel <notches> [across]".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    fn order(line: &str) -> Result<(u64, String), String> {
        match read(&words(line))? {
            Order::Run(options, program) => Ok((options.timeout.as_secs(), program.join(" "))),
            _ => Err("not a run".to_owned()),
        }
    }

    #[test]
    fn the_mouse_moves_in_a_tenth_of_a_second_if_not_told_otherwise() {
        let action = |line| match read(&words(line)) {
            Ok(Order::Mouse(action)) => Some(action),
            _ => None,
        };
        let moves = |to, ms| {
            Some(Action::Move {
                to,
                time: Duration::from_millis(ms),
            })
        };
        assert_eq!(action("mouse move 5 -6"), moves((5, -6), 100));
        assert_eq!(action("mouse move 5 6 0"), moves((5, 6), 0));
        let down = |ms| {
            Some(Action::Down {
                wait: Duration::from_millis(ms),
            })
        };
        assert_eq!(action("mouse down"), down(30_000));
        assert_eq!(action("mouse down 200"), down(200));
        assert_eq!(action("mouse up"), Some(Action::Up));
    }

    #[test]
    fn options_come_before_the_program_and_its_own_come_after() {
        assert_eq!(order("run -- app"), Ok((60, "app".to_owned())));
        assert_eq!(
            order("run --timeout 5 -- app --timeout 9"),
            Ok((5, "app --timeout 9".to_owned()))
        );
    }

    #[test]
    fn a_wrong_line_is_refused() {
        for line in [
            "",
            "walk -- app",
            "run",
            "run --",
            "run app",
            "run --timeout -- app",
            "run --timeout -1 -- app",
            "run --report -- app",
            "mouse",
            "mouse click",
            "mouse down 1 2",
            "mouse down now",
            "shot",
            "shot window",
            "wait",
            "wait window",
            "wait window a 1 2",
            "wait pixel a 1 2",
            "wait pixel a -1 2 000000",
            "wait pixel a 1 2 red",
            "wait pixel a 1 2 1234567",
            "wait line file",
            "check window",
            "check a b c d",
            "drop file 1",
            "drop file 1 a",
            "doctor now",
            "who",
            "measure",
            "measure x --for",
            "measure x --for 0",
            "measure x --often 3",
            "leak x 8",
            "leak x 7 -- cmd",
            "leak x 8 --",
            "leak x 8 --within some -- cmd",
            "compare a",
            "diff a",
            "find a",
            "find a b soon",
            "type a",
            "key a hyper+x",
            "mouse wheel 0",
            "mouse wheel 3 down",
            "page a",
            "page --save x.html",
            "diff a b --save",
            "run --repeat 0 -- x",
            "run --repeat many -- x",
            "run --expect-fail x",
            "clean",
            "clean --delete",
            "clean --older soon .",
            "clean --older 3",
            "build",
            "build cargo",
            "build --",
            "build --memory -- cargo",
            "build --timeout 0 -- cargo",
            "mouse move 1",
            "mouse move a 1",
            "mouse move 1 40000",
            "mouse move 1 1 -5",
            "mouse move 1 1 5 6",
        ] {
            assert!(read(&words(line)).is_err(), "{line}");
        }
    }
}
