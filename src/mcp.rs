//! `ferb mcp`: the commands of a run as tools for an agent, over the Model Context Protocol: one message of JSON on
//! each line of stdin and stdout. It runs as the program of a run of its own, so what it starts is hidden from the
//! user and ends with it. It lasts as long as the client keeps it open, and no longer.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use windows::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};
use windows::Win32::System::Threading::WaitForSingleObject;

use crate::run::{self, End};
use crate::{inside, page};

/// The versions of the protocol that open with `initialize` and send one message at a time, the newest first.
const VERSIONS: [&str; 2] = ["2025-11-25", "2025-06-18"];
/// Longer than any command waits by itself.
const CALL_TIME: Duration = Duration::from_secs(60);
/// Leaves `find` time to answer before the call is given up.
const MOST_WAIT_MS: f64 = 50_000.0;
/// The argument with which the server is started in its run, so that it cannot start itself without end.
pub const INSIDE: &str = "--inside";

const ABOUT: &str = "Runs Windows apps on a hidden desktop that the user does not see, and works them there with a \
mouse and keys of its own: the user's screen, mouse, keyboard and focus are not touched. Start an app, ask for its \
windows, find where a thing is by its name, click or type, then look: a tool that succeeds has sent the news, which \
does not say that the app acted on it.";

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Whole,
    Truth,
    Words,
}

struct Tool {
    name: &'static str,
    about: &'static str,
    /// Name, kind, whether it must be given, what it is.
    takes: &'static [(&'static str, Kind, bool, &'static str)],
}

const WINDOW: (&str, Kind, bool, &str) = (
    "window",
    Kind::Text,
    true,
    "The title of the window, or its class.",
);
const X: (&str, Kind, bool, &str) = ("x", Kind::Whole, true, "Across the screen, in real pixels.");
const Y: (&str, Kind, bool, &str) = ("y", Kind::Whole, true, "Down the screen, in real pixels.");

const TOOLS: [Tool; 11] = [
    Tool {
        name: "start",
        about: "Starts a program on the hidden desktop and leaves it running. Do not start explorer.exe: it would \
                open on the screen of the user. The answer ends with the file that holds what the program prints.",
        takes: &[
            ("program", Kind::Text, true, "The program, by path or by name."),
            ("args", Kind::Words, false, "Its arguments."),
        ],
    },
    Tool {
        name: "stop",
        about: "Stops a program that start started, with all that it started.",
        takes: &[("process", Kind::Whole, true, "The process that start gave.")],
    },
    Tool {
        name: "windows",
        about: "Lists the windows on the hidden desktop: title, class, left, top, width, height.",
        takes: &[],
    },
    Tool {
        name: "screenshot",
        about: "A picture of one window.",
        takes: &[WINDOW],
    },
    Tool {
        name: "find",
        about: "Where the button, box or the like with this name is: a line with x and y for each.",
        takes: &[
            WINDOW,
            ("name", Kind::Text, true, "The name, as a screen reader says it."),
            (
                "wait_ms",
                Kind::Whole,
                false,
                "How long to wait for it to show. 10000 if not given.",
            ),
        ],
    },
    Tool {
        name: "click",
        about: "Moves the pointer there, presses the left button and lets it go.",
        takes: &[X, Y],
    },
    Tool {
        name: "hover",
        about: "Moves the pointer there. What an app lights up under the pointer stays only if the app is built with \
                use_test_pointer(): in others, web pages among them, it goes out at once.",
        takes: &[X, Y],
    },
    Tool {
        name: "drag",
        about: "Presses the left button at one place, moves to another and lets it go. Only an app built with \
                use_test_pointer() can be dragged out of.",
        takes: &[
            ("from_x", Kind::Whole, true, "Where to press."),
            ("from_y", Kind::Whole, true, "Where to press."),
            ("to_x", Kind::Whole, true, "Where to let go."),
            ("to_y", Kind::Whole, true, "Where to let go."),
        ],
    },
    Tool {
        name: "scroll",
        about: "Turns the wheel over a place.",
        takes: &[
            X,
            Y,
            (
                "notches",
                Kind::Whole,
                true,
                "Above zero is away from the hand, which scrolls up.",
            ),
            ("across", Kind::Truth, false, "The wheel that tilts."),
        ],
    },
    Tool {
        name: "type",
        about: "Types text into what has the focus in a window. A new line is Enter.",
        takes: &[WINDOW, ("text", Kind::Text, true, "What to type.")],
    },
    Tool {
        name: "key",
        about: "Presses a key in a window, such as enter, esc, tab or ctrl+s.",
        takes: &[
            WINDOW,
            (
                "key",
                Kind::Text,
                true,
                "The key, with ctrl, shift or alt in front.",
            ),
        ],
    },
];

/// Makes the run that the server lives in, with the streams of this process, and ends as it ends.
pub fn outside() -> ExitCode {
    let started = std::env::current_exe()
        .map_err(|error| error.to_string())
        .and_then(|tool| {
            let server = [
                tool.to_string_lossy().into_owned(),
                "mcp".to_owned(),
                INSIDE.to_owned(),
            ];
            run::run(&server, Duration::MAX, None).map_err(|error| error.message())
        });
    match started {
        Ok(ended) => match ended.end {
            End::Exit(0) => ExitCode::SUCCESS,
            _ => ExitCode::FAILURE,
        },
        Err(wrong) => {
            eprintln!("{wrong}");
            ExitCode::from(2)
        }
    }
}

struct App {
    running: run::Running,
    log: PathBuf,
}

#[derive(Default)]
struct Server {
    apps: HashMap<u32, App>,
    logs: Vec<PathBuf>,
}

impl Server {
    fn answer(&mut self, method: &str, params: &Value) -> Result<Value, (i32, String)> {
        match method {
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or_default();
                let version = VERSIONS
                    .iter()
                    .find(|version| **version == asked)
                    .unwrap_or(&VERSIONS[0]);
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "ferb", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": ABOUT,
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": TOOLS.iter().map(described).collect::<Vec<_>>()})),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                let tool = TOOLS.iter().find(|tool| tool.name == name);
                let tool = tool.ok_or_else(|| (-32602, format!("there is no tool {name:?}")))?;
                // What went wrong in a tool is for the agent to read, so it is an answer, not an error.
                let (content, failed) = match self.call(tool, &params["arguments"]) {
                    Ok(content) => (content, false),
                    Err(why) => (text(why), true),
                };
                Ok(json!({"content": [content], "isError": failed}))
            }
            _ => Err((-32601, format!("there is no method {method:?}"))),
        }
    }

    fn call(&mut self, tool: &Tool, given: &Value) -> Result<Value, String> {
        check(tool, given)?;
        let word = |name: &str| match &given[name] {
            Value::String(word) => word.clone(),
            other => other
                .as_f64()
                .map_or_else(String::new, |number| format!("{number}")),
        };
        let mouse = |more: &[&str]| -> Vec<String> {
            std::iter::once("mouse")
                .chain(more.iter().copied())
                .map(str::to_owned)
                .collect()
        };
        let (x, y) = (word("x"), word("y"));
        let commands = match tool.name {
            "start" => return self.start(word("program"), &given["args"]).map(text),
            "stop" => return self.stop(&word("process")).map(text),
            "screenshot" => return screenshot(&word("window")),
            "windows" => vec![vec!["windows".to_owned()]],
            "find" => {
                if given["wait_ms"].as_f64().is_some_and(|wait| wait > MOST_WAIT_MS) {
                    return Err(format!("wait_ms is at most {MOST_WAIT_MS}"));
                }
                let mut command = vec!["find".to_owned(), word("window"), word("name")];
                command.extend(given["wait_ms"].is_number().then(|| word("wait_ms")));
                vec![command]
            }
            "click" => vec![mouse(&["move", &x, &y]), mouse(&["down"]), mouse(&["up"])],
            "hover" => vec![mouse(&["move", &x, &y])],
            "drag" => vec![
                mouse(&["move", &word("from_x"), &word("from_y"), "0"]),
                mouse(&["down"]),
                // Slow enough for the app to see that it is a drag.
                mouse(&["move", &word("to_x"), &word("to_y"), "300"]),
                mouse(&["up"]),
            ],
            "scroll" => {
                let mut wheel = mouse(&["wheel", &word("notches")]);
                wheel.extend((given["across"] == true).then(|| "across".to_owned()));
                vec![mouse(&["move", &x, &y, "0"]), wheel]
            }
            "type" => vec![vec!["type".to_owned(), word("window"), word("text")]],
            _ => vec![vec!["key".to_owned(), word("window"), word("key")]],
        };
        let mut said = String::new();
        let mut down = false;
        for command in &commands {
            match ferb(command) {
                Ok(more) => said.push_str(&more),
                Err(why) => {
                    // The button is not to stay down after a drag that failed half way.
                    if down {
                        let _ = ferb(&mouse(&["up"]));
                    }
                    return Err(why);
                }
            }
            down = command.get(1).is_some_and(|word| word == "down")
                || down && command.get(1) != Some(&"up".to_owned());
        }
        Ok(text(if said.is_empty() { "done".to_owned() } else { said }))
    }

    fn start(&mut self, program: String, args: &Value) -> Result<String, String> {
        let args = args.as_array().into_iter().flatten().filter_map(Value::as_str);
        let line: Vec<String> = std::iter::once(program.clone())
            .chain(args.map(str::to_owned))
            .collect();
        let name = format!("ferb-mcp-{}-{}.log", std::process::id(), self.logs.len() + 1);
        let log = std::env::temp_dir().join(name);
        let file = File::create(&log).map_err(|error| format!("cannot write {}: {error}", log.display()))?;
        self.logs.push(log.clone());
        let running = run::start_beside(&line, &file)
            .map_err(|error| format!("cannot start {program}: {}", error.message()))?;
        let id = running.id;
        let said = format!(
            "started {program}, process {id}. What it prints goes to this file:\n{}",
            log.display()
        );
        self.apps.insert(id, App { running, log });
        Ok(said)
    }

    fn stop(&mut self, process: &str) -> Result<String, String> {
        let app = process.parse().ok().and_then(|id| self.apps.remove(&id));
        let App { running, log } = app.ok_or_else(|| format!("start has not started a process {process}"))?;
        drop(running);
        Ok(format!("stopped. What it printed is in {}", log.display()))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // The apps go first, as they hold their files.
        self.apps.clear();
        for log in &self.logs {
            // Windows may take a moment to let go of the file of a process that has just been stopped.
            for _ in 0..50 {
                if std::fs::remove_file(log).is_ok() || !log.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

fn described(tool: &Tool) -> Value {
    let mut properties = serde_json::Map::new();
    let mut required = Vec::new();
    for (name, kind, must, about) in tool.takes {
        let shape = match kind {
            Kind::Text => json!({"type": "string", "description": about}),
            Kind::Whole => json!({"type": "integer", "description": about}),
            Kind::Truth => json!({"type": "boolean", "description": about}),
            Kind::Words => json!({"type": "array", "items": {"type": "string"}, "description": about}),
        };
        properties.insert((*name).to_owned(), shape);
        if *must {
            required.push(*name);
        }
    }
    json!({
        "name": tool.name,
        "description": tool.about,
        "inputSchema": {"type": "object", "properties": properties, "required": required},
    })
}

fn check(tool: &Tool, given: &Value) -> Result<(), String> {
    for (name, kind, must, _) in tool.takes {
        let value = &given[*name];
        if value.is_null() {
            if *must {
                return Err(format!("{} needs {name}", tool.name));
            }
            continue;
        }
        let (fits, wanted) = match kind {
            Kind::Text => (value.is_string(), "text"),
            Kind::Whole => (
                value.as_f64().is_some_and(|number| number.fract() == 0.0),
                "a whole number",
            ),
            Kind::Truth => (value.is_boolean(), "true or false"),
            Kind::Words => {
                let all = value
                    .as_array()
                    .is_some_and(|words| words.iter().all(Value::is_string));
                (all, "a list of texts")
            }
        };
        if !fits {
            return Err(format!("{name} is to be {wanted}"));
        }
    }
    Ok(())
}

fn text(text: String) -> Value {
    json!({"type": "text", "text": text})
}

/// Runs a command of this tool, as a script of a test would, and gives what it said.
fn ferb(command: &[String]) -> Result<String, String> {
    let cannot = |error: std::io::Error| format!("cannot run the command: {error}");
    let tool = std::env::current_exe().map_err(cannot)?;
    let mut run = Command::new(tool);
    run.args(command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = run.spawn().map_err(cannot)?;
    // Read while it runs: a pipe that is full stops whoever writes to it.
    let read = |mut from: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut all = String::new();
            let _ = from.read_to_string(&mut all);
            all
        })
    };
    let out = child.stdout.take().map(|out| read(Box::new(out)));
    let err = child.stderr.take().map(|err| read(Box::new(err)));
    let time = CALL_TIME.as_millis() as u32;
    let late = unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), time) } == WAIT_TIMEOUT;
    if late {
        let _ = child.kill();
    }
    let code = child.wait().map_err(cannot)?.code();
    let [out, err] = [out, err].map(|read| read.and_then(|read| read.join().ok()).unwrap_or_default());
    match code {
        _ if late => Err(format!("the app did not answer within {} s", CALL_TIME.as_secs())),
        Some(0) => Ok(out + &err),
        Some(77) => Err(format!("could not tell: {}", err.trim_end())),
        // The usage of the command line is of no use to one who calls a tool.
        Some(2) => Err(err.lines().next().unwrap_or_default().to_owned()),
        _ => Err(err.trim_end().to_owned()),
    }
}

fn screenshot(window: &str) -> Result<Value, String> {
    let file = std::env::temp_dir().join(format!("ferb-mcp-{}.png", std::process::id()));
    let path = file.to_string_lossy().into_owned();
    ferb(&["shot".to_owned(), window.to_owned(), path])?;
    let bytes = std::fs::read(&file).map_err(|error| format!("cannot read the picture: {error}"));
    let _ = std::fs::remove_file(&file);
    let data = page::base64(&bytes?).ok_or("cannot send the picture")?;
    Ok(json!({"type": "image", "data": data, "mimeType": "image/png"}))
}

/// Answers until the client closes its end.
pub fn serve() -> ExitCode {
    if let Err(stop) = inside::run_pointer() {
        eprintln!("{}", stop.why);
        return ExitCode::from(stop.code);
    }
    let mut server = Server::default();
    let mut to = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else {
            break;
        };
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Err(error) => {
                let error = json!({"code": -32700, "message": error.to_string()});
                json!({"jsonrpc": "2.0", "id": null, "error": error})
            }
            Ok(message) if !message.is_object() => {
                let error = json!({"code": -32600, "message": "one message to a line"});
                json!({"jsonrpc": "2.0", "id": null, "error": error})
            }
            Ok(message) => {
                // Without an id it tells of something. Without a method it answers, and nothing was asked.
                let (Some(id), Some(method)) = (message.get("id"), message["method"].as_str()) else {
                    continue;
                };
                match server.answer(method, &message["params"]) {
                    Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                    Err((code, why)) => {
                        let error = json!({"code": code, "message": why});
                        json!({"jsonrpc": "2.0", "id": id, "error": error})
                    }
                }
            }
        };
        if writeln!(to, "{answer}").and_then(|()| to.flush()).is_err() {
            break;
        }
    }
    ExitCode::SUCCESS
}
