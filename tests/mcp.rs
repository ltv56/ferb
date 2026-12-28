//! `ferb mcp`: the tools an agent is given, spoken to as a client speaks to them.
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const TOOL: &str = env!("CARGO_BIN_EXE_ferb");

fn example(name: &str) -> String {
    let file = PathBuf::from(TOOL)
        .with_file_name("examples")
        .join(format!("{name}.exe"));
    file.to_string_lossy().into_owned()
}

struct Client {
    server: Child,
    to: Option<ChildStdin>,
    /// Each line that the server writes.
    from: Receiver<String>,
    asked: u64,
}

impl Client {
    fn new() -> Self {
        let mut command = Command::new(TOOL);
        command
            .env_remove("FERB_POINTER")
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut server = command.spawn().unwrap();
        let to = server.stdin.take();
        let lines = BufReader::new(server.stdout.take().unwrap()).lines();
        let (heard, from) = channel();
        // A thread of its own, so that a server which does not answer fails the test and does not hold it.
        std::thread::spawn(move || lines.map_while(Result::ok).try_for_each(|line| heard.send(line)));
        Self {
            server,
            to,
            from,
            asked: 0,
        }
    }

    fn say(&mut self, line: &str) {
        let to = self.to.as_mut().unwrap();
        writeln!(to, "{line}").unwrap();
        to.flush().unwrap();
    }

    fn hear(&mut self) -> Value {
        // Longer than the server waits for a tool.
        let line = self
            .from
            .recv_timeout(Duration::from_secs(70))
            .expect("no answer from the server");
        serde_json::from_str(&line).unwrap_or_else(|error| panic!("not a message, {error}: {line}"))
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.asked += 1;
        let id = self.asked;
        self.say(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string());
        let answer = self.hear();
        assert_eq!(answer["id"], id, "{answer}");
        answer
    }

    /// What the tool said, and whether it says that it failed.
    fn call(&mut self, tool: &str, arguments: Value) -> (String, bool) {
        let answer = self.ask("tools/call", json!({"name": tool, "arguments": arguments}));
        let result = &answer["result"];
        let text = result["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{answer}"));
        (text.to_owned(), result["isError"] == true)
    }

    fn done(&mut self, tool: &str, arguments: Value) -> String {
        let (text, failed) = self.call(tool, arguments);
        assert!(!failed, "{tool}: {text}");
        text
    }

    /// Starts an app and gives its process.
    fn start(&mut self, program: &str) -> (u64, PathBuf) {
        let said = self.done("start", json!({"program": example(program)}));
        let id = said
            .split_whitespace()
            .find_map(|word| word.trim_end_matches('.').parse().ok());
        let log = said.lines().last().unwrap();
        (id.unwrap_or_else(|| panic!("{said}")), PathBuf::from(log))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // As a client does, so that the server clears up after itself. Killed only if that does not end it.
        self.to = None;
        let by = Instant::now() + Duration::from_secs(10);
        while self.server.try_wait().is_ok_and(|ended| ended.is_none()) && Instant::now() < by {
            sleep(Duration::from_millis(20));
        }
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

fn alive(id: u64) -> bool {
    let filter = format!("PID eq {id}");
    let listed = Command::new("tasklist")
        .args(["/NH", "/FI", &filter])
        .output()
        .unwrap();
    String::from_utf8_lossy(&listed.stdout).contains(&id.to_string())
}

fn gone_within(id: u64, time: Duration) -> bool {
    let by = Instant::now() + time;
    while alive(id) && Instant::now() < by {
        sleep(Duration::from_millis(100));
    }
    !alive(id)
}

#[test]
fn a_client_is_greeted_and_told_the_tools() {
    let mut client = Client::new();
    let asked = json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}});
    let hello = client.ask("initialize", asked);
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18", "{hello}");
    assert!(hello["result"]["capabilities"]["tools"].is_object(), "{hello}");
    assert_eq!(hello["result"]["serverInfo"]["name"], "ferb", "{hello}");
    // Told of a thing, not asked: nothing comes back, and the next answer is to the next question.
    client.say(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    assert_eq!(client.ask("ping", json!({}))["result"], json!({}));
    for other in ["1900-01-01", "2025-03-26"] {
        let answer = client.ask("initialize", json!({"protocolVersion": other}));
        assert_eq!(answer["result"]["protocolVersion"], "2025-11-25", "{answer}");
    }
    // Answered, so that a client that sends several at once does not wait for ever.
    client.say(r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#);
    assert_eq!(client.hear()["error"]["code"], -32600);
    // How a newer client finds out that it has to greet this one the older way.
    assert_eq!(client.ask("server/discover", json!({}))["error"]["code"], -32601);
    client.say("not json");
    assert_eq!(client.hear()["error"]["code"], -32700);
    let listed = client.ask("tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    let all = [
        "start",
        "stop",
        "windows",
        "screenshot",
        "find",
        "click",
        "hover",
        "drag",
        "scroll",
        "type",
        "key",
    ];
    assert_eq!(names, all);
    assert!(
        tools.iter().all(|tool| tool["inputSchema"]["type"] == "object"),
        "{listed}"
    );
}

#[test]
fn an_agent_drives_an_app_it_started() {
    let mut client = Client::new();
    let (id, log) = client.start("keys");
    assert_eq!(
        client
            .done("find", json!({"window": "ferb-keys", "name": "Press me"}))
            .trim(),
        "455 230"
    );
    let windows = client.done("windows", json!({}));
    assert!(
        windows.contains("\"ferb-keys\" ferb-keys 400 50 300 200"),
        "{windows}"
    );
    client.done("click", json!({"x": 455, "y": 230}));
    client.done("type", json!({"window": "ferb-keys", "text": "-v"}));
    client.done("key", json!({"window": "ferb-keys", "key": "ctrl+s"}));
    client.done("scroll", json!({"x": 455, "y": 100, "notches": -1}));
    let picture = client.ask(
        "tools/call",
        json!({"name": "screenshot", "arguments": {"window": "ferb-keys"}}),
    );
    let content = &picture["result"]["content"][0];
    assert_eq!(
        (&content["type"], &content["mimeType"]),
        (&json!("image"), &json!("image/png")),
        "{picture}"
    );
    assert!(
        content["data"].as_str().unwrap().starts_with("iVBORw0KGgo"),
        "{picture}"
    );
    for wanted in ["pressed", "char 45 ", "char 118 ", "saved"] {
        printed(&log, wanted);
    }
    client.done("stop", json!({"process": id}));
    assert!(gone_within(id, Duration::from_secs(5)));
    let windows = client.done("windows", json!({}));
    assert!(!windows.contains("ferb-keys"), "{windows}");
}

#[test]
fn what_it_started_goes_when_the_client_does() {
    let mut client = Client::new();
    let (id, log) = client.start("keys");
    assert!(alive(id));
    client.to = None;
    let by = Instant::now() + Duration::from_secs(10);
    while client.server.try_wait().unwrap().is_none() {
        assert!(Instant::now() < by, "the server is still there");
        sleep(Duration::from_millis(100));
    }
    assert!(gone_within(id, Duration::from_secs(5)));
    assert!(!log.exists(), "{}", log.display());
}

#[test]
fn what_it_started_goes_when_the_server_is_killed() {
    let mut client = Client::new();
    let (id, log) = client.start("keys");
    client.server.kill().unwrap();
    client.server.wait().unwrap();
    assert!(gone_within(id, Duration::from_secs(5)));
    // A server that is killed cannot clear up.
    let _ = std::fs::remove_file(log);
}

#[test]
fn a_wrong_call_is_told_as_such() {
    let mut client = Client::new();
    let answer = client.ask("tools/call", json!({"name": "format_disk", "arguments": {}}));
    assert_eq!(answer["error"]["code"], -32602, "{answer}");
    for (tool, arguments, told) in [
        ("click", json!({"x": 1}), "y"),
        ("click", json!({"x": 1.5, "y": 2}), "whole number"),
        (
            "find",
            json!({"window": "no such", "name": "x", "wait_ms": 200}),
            "no window",
        ),
        ("key", json!({"window": "no such", "key": "hyper+x"}), "is no key"),
        ("stop", json!({"process": 4}), "started"),
        (
            "find",
            json!({"window": "w", "name": "x", "wait_ms": 120_000}),
            "50000",
        ),
        (
            "start",
            json!({"program": "no-such-program.exe"}),
            "no-such-program.exe",
        ),
    ] {
        let (text, failed) = client.call(tool, arguments.clone());
        assert!(failed && text.contains(told), "{tool} {arguments}: {text}");
        assert!(!text.contains("usage:"), "{text}");
    }
}

/// Waits until the file that an app writes to says this.
fn printed(log: &Path, wanted: &str) {
    let by = Instant::now() + Duration::from_secs(10);
    loop {
        let said = std::fs::read_to_string(log).unwrap();
        if said.contains(wanted) {
            return;
        }
        assert!(Instant::now() < by, "{wanted}: {said}");
        sleep(Duration::from_millis(50));
    }
}

fn wait_for_windows(client: &mut Client, wanted: &[&str]) {
    let by = Instant::now() + Duration::from_secs(10);
    loop {
        let windows = client.done("windows", json!({}));
        if wanted.iter().all(|wanted| windows.contains(wanted)) {
            return;
        }
        assert!(Instant::now() < by, "{wanted:?}: {windows}");
        sleep(Duration::from_millis(50));
    }
}

#[test]
fn an_agent_can_hover_and_drag() {
    let file = std::env::temp_dir().join(format!("ferb-mcp-test-{}.txt", std::process::id()));
    std::fs::write(&file, "dragged").unwrap();
    // TEMP may hold short names, as `RUNNER~1`, and an app is told the long ones.
    let file_name = file
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_owned();
    let mut client = Client::new();
    let (pad, log) = client.start("pad");
    wait_for_windows(&mut client, &[" ferb-pad "]);
    client.done("hover", json!({"x": 60, "y": 70}));
    // The pad counts from its own corner, at 50, 50.
    printed(&log, "move 10 20 |");
    // Its window lies over the place where the drag starts.
    client.done("stop", json!({"process": pad}));
    let mut start = |args: Value| {
        let said = client.done("start", json!({"program": example("drag"), "args": args}));
        PathBuf::from(said.lines().last().unwrap())
    };
    let target = start(json!(["target"]));
    let source = start(json!(["source", file_name]));
    wait_for_windows(&mut client, &["\"ferb drag target\"", "\"ferb drag source\""]);
    client.done(
        "drag",
        json!({"from_x": 150, "from_y": 100, "to_x": 500, "to_y": 100}),
    );
    printed(&source, "source: dropped");
    printed(&target, &format!("target: got {file_name}"));
    std::fs::remove_file(file).unwrap();
}
