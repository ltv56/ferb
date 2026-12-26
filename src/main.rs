mod check;
mod clean;
mod command_line;
mod diff;
mod doctor;
mod drop_file;
mod find;
mod inside;
mod keys;
mod machine;
mod mcp;
mod measure;
mod mouse;
mod order;
mod page;
mod queue;
mod repeat;
mod report;
mod run;
mod shot;
mod turn;
mod wait;
mod who;

use std::process::ExitCode;
use std::time::Instant;

use order::{Order, RunOptions};
use queue::Needs;
use report::{Ending, Report};
use run::End;

const USAGE: &str = "usage: ferb run [--timeout <seconds>] [--report <folder>] [--repeat <times>] [--expect-fail] -- <program> [arguments]
       ferb mouse move <x> <y> [ms] | down [ms] | up
       ferb mouse wheel <notches> [across]
       ferb type <window> <text>
       ferb find <window> <name> [ms]
       ferb windows
       ferb key <window> <key such as enter or ctrl+s>
       ferb shot <window> <file.png>
       ferb wait window <window> [ms]
       ferb wait pixel <window> <x> <y> <rrggbb | changed> [ms]
       ferb wait line <file> <text> [ms]
       ferb check <window> <exe> [source folder]
       ferb drop <file> <x> <y>
       ferb doctor
       ferb mcp
       ferb measure <window> [--for <seconds>] [--save <file>]
       ferb leak <window> <times> [--within <KB>] -- <command> [arguments]
       ferb compare <old samples> <new samples>
       ferb diff <picture before> <picture after> [--save <file.png>]
       ferb page <report folder>... --save <file.html>
       ferb clean [--older <days>] <folder>... | --delete <folder>...
       ferb who <port or file>...
       ferb build [--memory <GB>] [--disk <GB>] [--wait <seconds>] [--timeout <seconds>] -- <command> [arguments]

run: runs the program on a desktop that nobody sees, and stops all that it started.
Its exit code says how the test went: 0 it passed, 77 it could not tell, anything else it failed.
ferb answers with 0, 77 or 1 for that, and with 2 when the program did not run at all.
--report writes result.json there, what the program said, and pictures of its windows if it did not pass.

mouse: only inside a run. Moves a pointer that only the apps under test see, and its left button. Only one run at a
time has a button down, so `down` waits up to 30 s for its turn, or the time given, and then exits with 77.
After a drag, `up` waits until it has been taken, and exits with 77 if that takes more than 10 s.
0 means that the news was sent, if there was a window to send it to, not that the app acted on it.
Wait for what it does.

shot, wait window, wait pixel: only inside a run. A window is named by its title or its class. x and y are counted
from its top left corner. wait gives up after 10 s, or the time given, and exits with 1.

check: only inside a run. Exits with 77 if the window is not of that program, or if the program is older than a file
under the source folder. drop: only inside a run. Drags the file to that place, and exits with 1 if it is not taken.
doctor: says what on this PC could spoil a test.
clean: lists what builds and tests left under these folders. --delete removes the ones you name.
measure: inside a run, the private memory of the app and the CPU it takes over 3 s, or those given, one second after
it was asked. --save adds the numbers to a file. leak: runs the command this many times, and fails if the memory of
the app grows all along. compare: fails if a number in the new samples is above all of the old ones; each file needs
5 samples. With the screen off or locked, nothing is measured, and the exit code is 77.
diff: exits with 1 if the two pictures differ, and says where. --save writes that part of both, side by side.
--repeat runs it that often and fails if it failed once. --expect-fail is for an app you broke on purpose: the run
passes only if the test fails.
page: puts the reports of these folders on one page, what failed first.
type, key, mouse wheel: inside a run, posted to the app as the keyboard and the wheel would post them. Keys go to
what has the focus in the window. Success means that they were sent.
find: inside a run, prints x and y of the middle of what has this name in the window, to give to mouse move.
windows: inside a run, one line for each window shown: title, class, left, top, width, height.
mcp: gives an agent these as tools over the Model Context Protocol, in a run that lasts while the client is there.
who: says which programs listen on a port, or have a file open or run it. It stops none of them.
build: runs one heavy command at a time on this PC, when 3 GB of memory and 5 GB of disk are free for it, or those
given. It waits up to an hour, then exits with 77. It sets CARGO_BUILD_JOBS by the memory there is, unless you have,
and ends with the exit code of the command.";

/// What a test answers when it could not check anything. Other test runners use this number too.
const NOT_COUNTED: u32 = 77;

/// Why a command did not do what it was asked, and what to exit with.
pub struct Stop {
    code: u8,
    why: String,
}

impl Stop {
    /// What was asked for did not come.
    fn failed(why: String) -> Self {
        Self { code: 1, why }
    }

    /// It could not tell. The app is not to blame.
    fn not_counted(why: impl Into<String>) -> Self {
        Self {
            code: 77,
            why: why.into(),
        }
    }
}

impl<T: Into<String>> From<T> for Stop {
    fn from(why: T) -> Self {
        Self {
            code: 2,
            why: why.into(),
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let start = Instant::now();
    let done = match order::read(&args) {
        Ok(Order::Run(options, program)) => return test(&options, program),
        Ok(Order::Build(needs, program)) => return build(&needs, program),
        // Its stdout is for the client alone.
        Ok(Order::Mcp(false)) => return mcp::outside(),
        Ok(Order::Mcp(true)) => return mcp::serve(),
        Ok(Order::Mouse(action)) => mouse::run(&action),
        Ok(Order::Shot(window, file)) => shot::run(window, file),
        Ok(Order::Wait(until, time)) => wait::run(&until, time),
        Ok(Order::Check(window, exe, sources)) => check::run(window, exe, sources),
        Ok(Order::Drop(file, to)) => drop_file::run(file, to),
        Ok(Order::Clean(folders, older)) => clean::list(folders, older),
        Ok(Order::Delete(folders)) => clean::delete(folders),
        Ok(Order::Who(things)) => who::run(things),
        Ok(Order::Measure(window, time, file)) => measure::run(window, time, file),
        Ok(Order::Leak(window, times, within, command)) => measure::leak(window, times, within, command),
        Ok(Order::Compare(old, new)) => measure::compare(old, new),
        Ok(Order::Diff(before, after, save)) => diff::run(before, after, save),
        Ok(Order::Page(folders, file)) => page::run(folders, file),
        Ok(Order::Type(window, text)) => keys::type_text(window, text),
        Ok(Order::Key(window, combo)) => keys::press(window, &combo),
        Ok(Order::Find(window, name, time)) => find::run(window, name, time),
        Ok(Order::Windows) => inside::list_windows(),
        Ok(Order::Doctor) => {
            doctor::run();
            Ok(())
        }
        Err(wrong) => Err(format!("{wrong}\n\n{USAGE}").into()),
    };
    let (code, why) = done.map_or_else(|stop| (stop.code, stop.why), |()| (0, String::new()));
    if !why.is_empty() {
        eprintln!("{why}");
    }
    report::step(&args, start.elapsed(), code, &why);
    ExitCode::from(code)
}

/// Ends with the exit code of the command, so that whoever asked sees what it saw.
fn build(needs: &Needs, program: &[String]) -> ExitCode {
    match queue::build(needs, program) {
        Ok(code) => {
            u8::try_from(code).map_or_else(|_| std::process::exit(code.cast_signed()), ExitCode::from)
        }
        Err(stop) => {
            eprintln!("{}", stop.why);
            ExitCode::from(stop.code)
        }
    }
}

fn test(options: &RunOptions, program: &[String]) -> ExitCode {
    if options.repeat > 1 {
        return repeat::repeat(options, program).map_or_else(
            |wrong| {
                eprintln!("{wrong}");
                ExitCode::from(2)
            },
            ExitCode::from,
        );
    }
    match run_test(options, program) {
        Ok(end) => {
            let why = if end.why.is_empty() {
                String::new()
            } else {
                format!(" {}", end.why)
            };
            eprintln!("{}{why} ({:.1} s)", end.outcome, end.took.as_secs_f32());
            ExitCode::from(end.exit)
        }
        Err(wrong) => {
            eprintln!("{wrong}");
            ExitCode::from(2)
        }
    }
}

fn run_test(options: &RunOptions, program: &[String]) -> Result<Ending, String> {
    let cannot = |error: std::io::Error| format!("cannot write the report: {error}");
    let mut report = options
        .report
        .map(|folder| Report::begin(folder.as_ref()))
        .transpose()
        .map_err(cannot)?;
    let streams = match &mut report {
        Some(report) => Some([
            report.stream(std::io::stdout()).map_err(cannot)?,
            report.stream(std::io::stderr()).map_err(cannot)?,
        ]),
        None => None,
    };
    let start = Instant::now();
    let ended = run::run(program, options.timeout, streams)
        .map_err(|error| format!("could not run {}: {}", program[0], error.message()))?;
    let (outcome, why, exit) = match ended.end {
        End::Exit(0) => ("PASS", String::new(), 0),
        End::Exit(NOT_COUNTED) => ("NOT COUNTED", String::new(), 77),
        End::Exit(code) => ("FAIL", format!("exit code {}", code.cast_signed()), 1),
        End::Late => (
            "FAIL",
            format!("still running after {} s", options.timeout.as_secs()),
            1,
        ),
    };
    let (outcome, why, exit) = match exit {
        0 if options.expect_fail => {
            let why = "it passed, though the app was broken on purpose: it does not check what was broken";
            ("FAIL", why.to_owned(), 1)
        }
        1 if options.expect_fail => ("PASS", format!("caught: {why}"), 0),
        _ => (outcome, why, exit),
    };
    let ending = Ending {
        outcome,
        why,
        exit,
        took: start.elapsed(),
    };
    let Some(report) = report else {
        return Ok(ending);
    };
    let pictures = if exit == 0 {
        Vec::new()
    } else {
        report.pictures(ended.desktop())
    };
    // Stops what is left, so that all it wrote is in.
    drop(ended);
    report.finish(&ending, program, &pictures).map_err(cannot)?;
    Ok(ending)
}
