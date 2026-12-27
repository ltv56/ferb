# ferb

Tests a Windows app out of sight, while you keep working on the same PC. The command is `ferb`.

```powershell
ferb run --timeout 40 -- python my_test.py
```

The test, and every app it starts, runs on a desktop that Windows never shows. It cannot take your focus or your keys. When the test ends, runs out of time or is killed, all that it started is stopped.

| The test exits with | ferb says | ferb exits with |
|---|---|---|
| 0 | `PASS` | 0 |
| 77 | `NOT COUNTED`: it could not check anything | 77 |
| anything else, or its time is up | `FAIL` | 1 |
| it did not run at all | an error | 2 |

## Builds that take turns

```powershell
ferb build -- cargo build
ferb build --memory 6 --disk 20 -- cargo build --release
```

Only one `ferb build` on the PC runs at a time, whatever the project or terminal; the others wait. It starts when 3 GB can still be committed and 5 GB of disk is free (`--memory`, `--disk`), waits an hour at most (`--wait`), then exits with 77. Unless you set `CARGO_BUILD_JOBS`, it picks it: the GB that can be committed, less two. That rule comes from clean debug builds of two Rust projects, which committed 2 to 3.4 GB; a release build of a large one may need more, and each build prints what it took.

It ends with the exit code of the command, and stops what the command left running. A command still running after an hour is stopped (`--timeout`). There is no service: when nothing builds, nothing runs.

## Keys and the wheel

```powershell
ferb type "My window" "Xin chào"     # types this, in whatever language; a new line is Enter
ferb key "My window" ctrl+s          # enter, esc, tab, backspace, delete, arrows, f1 to f24, ctrl, shift, alt
ferb mouse wheel -3                  # three notches towards you, over the window under the pointer
ferb mouse wheel 1 across            # the wheel that tilts
```

The text of `type` is part of the command: it shows in the report, and other programs can read it from the list of processes, so do not type a real password. The keys go to what has the focus in the window. Shortcuts that the app reads in its message loop work, and an app built with `use_test_pointer()` also sees Ctrl, Shift and Alt as held when it asks. Without it, the text and the shortcuts still arrive, but asking key by key says they are up. A key is let go about 0.1 s after it was sent: an app slower than that may miss what was held with it.

Not covered: system-wide hotkeys (`RegisterHotKey`), input methods such as UniKey, touch and pinch (Windows injects touch only into the desktop you are using), and the Windows logo key. Try those by hand.

## Finding things by name

Inside a run, `ferb find` asks for a button or a box by its name, the way a screen reader does, and prints the middle of it:

```powershell
$x, $y = -split @(ferb find "My window" "Save")[0]
ferb mouse move $x $y; ferb mouse down; ferb mouse up
```

It waits up to 10 s for the name to show (or the ms you give as a third word), prints one line for each thing of that name, and fails with the names it did find. A thing that is scrolled away or hangs out of its window is not handed out, as no click would reach it.

It only knows what the app tells accessibility tools. Win32, Windows Forms and WPF tell. An app that draws its own buttons may tell nothing: use a picture and a place then. On this PC a Windows Forms window with 50 buttons took about 0.25 s to search, and one with 500 about 1.6 s.

## Web apps (WebView2, Tauri)

The commands above work on a page in WebView2 as they are: find, click, typing, keys, the wheel and pictures. Hover does not: the page gets the pointer and loses it at once (`mouseenter`, then `mouseleave`), so what opens or lights up under the pointer goes away again. This was tried with a small app built on `wry` and `tao`, the libraries under Tauri. Give the test a data folder of its own, so that it does not read or write what the real app keeps, and does not share a browser process with a copy you have open:

```powershell
$env:WEBVIEW2_USER_DATA_FOLDER = "$env:TEMP\my-app-test"
```

That covers the web side only. What the app itself saves elsewhere is for the app to move. The Edge browser, unlike WebView2, draws nothing on a hidden desktop unless started with `--disable-backgrounding-occluded-windows`, and needs `--user-data-dir` for the same reason as above. Chrome and Electron have not been tried. For more than these commands can do, both speak the browser debugging protocol: `--remote-debugging-port`, only while testing.

## For an agent (MCP)

`ferb mcp` gives an agent the same things as tools: start and stop a program, list windows, screenshot, find, click, hover, drag, scroll, type and key. Add it to Claude Code with:

```powershell
claude mcp add ferb -- ferb mcp
```

The server makes a run of its own, so what the agent starts is hidden from you, and stops when the client closes the server or dies. It is not a service: it lasts as long as the client keeps it. An agent with these tools can start any program, as one with a shell can. Claude Code 2.1 connects to it and lists the tools; no other client has been tried, and it speaks the protocol versions up to 2025-11-25 (a newer client falls back to these).

## What changed on screen

```powershell
ferb shot "My window" before.png
ferb shot "My window" after.png
ferb diff before.png after.png --save changed.png
```

`diff` exits with 0 if the two are the same, and with 1 if not. It says how many pixels differ, in which rectangle, and how much at most. `changed.png` is that rectangle of both pictures side by side, the old one on the left, so that whoever looks reads a few lines of pixels and not two whole windows.

## What it costs

Inside a run, once the app shows its window:

```powershell
ferb measure "My window" --save new.jsonl           # private memory and CPU, over 3 s (--for)
ferb leak "My window" 100 -- ferb mouse up           # does the memory stop growing?
ferb compare old.jsonl new.jsonl                    # anywhere: is the new build worse?
```

`measure` adds up the process of the window and the ones it started. It first lets one second pass, as a window that just appeared is still starting: in the tests' own app that second holds 100 times the work of one at rest. Work is counted in CPU cycles.

`compare` takes five samples of each build at least, best measured in turn: old, new, old, new. A number counts as worse or better only if the two sets do not overlap, which chance alone brings about less than once in a hundred times. To see the noise of your own app, compare a build with itself. Any numbers can be compared, not only those of `measure`: one JSON object to a line, such as `{"frame_ms":4.1}`, the lower the better.

`leak` looks at the memory after each time. It fails only if the memory grew from each quarter of the times to the next. If it grew late but not all along, it answers 77: a cache that fills late looks like a leak that begins late. A garbage-collected app needs many times: a .NET window that was only moved over seemed to leak at 30, and was level at 150.

Nothing is measured with the screen off or locked, as Windows draws little then. Frame times are not measured: from outside the app that takes an administrator. An app can write its own for `compare`. Whether memory and CPU on the hidden desktop are those on a real screen has not been checked.

## What builds and tests leave behind

```powershell
ferb clean D:\DEV $env:TEMP              # size, age in days, kind and place of each, the largest first
ferb clean --older 30 D:\DEV             # only what was last written a month ago
ferb clean --delete D:\DEV\app\target     # removes what you name
```

It lists folders marked as a cache (cargo marks its `target`), `node_modules` next to a `package.json`, linked git worktrees, and browser profiles in the temp folder. Nothing else can be removed with it, and it never follows a link. A worktree goes only if git keeps all of it: not with a changed, new or ignored file, apart from build folders. Its commits stay in the repository. Removing waits for a `ferb build` that is under way. A folder with a file in use is only partly removed; it stays listed, so remove it again once that program is gone.

## Who holds a port or a file

```powershell
ferb who 3000                          # which program listens on TCP port 3000
ferb who D:\app\target\debug\app.exe   # which programs run it or have it open
```

It names each program by its process number and file, and stops none of them. If a file is open but Windows does not say by what, the answer is 77, not "nobody". Only TCP ports that something listens on are looked at.

## Scales, themes and how things look

`ferb shot` takes a window at the scale of the monitor it is on. To see it at 125% or 200%, the app has to open on a monitor of that scale (`ferb doctor` lists them): `ferb` does not change the scale of a monitor, nor the light or dark theme, as those are your settings. Use the app's own switch where it has one.

Nothing looks for clipped text, overlaps or poor contrast: from outside an app it cannot be told which pixels are meant to be text. Someone, or a model that reads pictures, has to look at the shots; `ferb diff` keeps that short.

## One page to look through

```powershell
ferb run --report reports\drag -- python drag.py
ferb run --report reports\fan  -- python fan.py
ferb page reports\drag reports\fan --save report.html
```

The page needs nothing else and can be sent as it is. What failed comes first, then what could not be told, each with its pictures, the steps with their times, and the last lines of output. It shows how long ago each test ran and at which commit. A folder without a report stops it: nothing is left off in silence.

## Tests that cannot be trusted

```powershell
ferb run --repeat 20 -- python test.py      # does it pass every time?
ferb run --expect-fail -- python test.py    # with an app you broke on purpose: does it notice?
```

`--repeat` runs the test again and again, each time on a fresh desktop, and says how often it passed. It fails if it failed once. With `--report`, each time has a folder of its own, `1`, `2` and so on.

`--expect-fail` turns the result round: a test that fails on the broken app passes, and a test that passes on it fails, as it does not check what you broke. A run that hangs or crashes counts as failed, so run the test on the good app first: one that fails on both proves nothing.

## The PC itself

```powershell
ferb doctor
```

It prints one line for each thing that can spoil a test: an anti-cheat that runs, Defender, memory and disk left, a screen that is off or locked, and the scale of each monitor. It only reads, and needs no administrator.

## A report

```powershell
ferb run --report out -- python my_test.py
```

`out\result.json` says the outcome, how long it took, the commit of the folder you were in, and each `ferb` command of the test with its time and exit code. `out\output.log` holds what the test printed. A run that did not pass also leaves a picture of every window it had open.

## A mouse for the test

Windows gives no mouse to a desktop that is not shown: `SetCursorPos` and `SendInput` fail there. So the test build of an app brings one along. Add this crate as an optional dependency and call it first:

```rust
fn main() -> std::io::Result<()> {
    #[cfg(feature = "test-pointer")]
    ferb::use_test_pointer()?;
    // the app
}
```

Then the test moves it, inside `ferb run`:

```powershell
ferb mouse move 200 120      # glides there, in pixels of the screen
ferb mouse down
ferb mouse move 600 120 300  # in 300 ms
ferb mouse up
```

`use_test_pointer` changes its own process and no other. Leave it out of the build you release. It rewrites seven functions of user32: four for the mouse, `TrackMouseEvent`, and `RegisterHotKey` and `UnregisterHotKey`, because all desktops share one list of hotkeys and an app under test would take yours. It is told that it has them, and takes none. It also steps in where `ole32` reads its messages, to put the place of the pointer into them: that is where a drag looks. Exit code 0 of `ferb mouse` means that a window was sent the news, not that the app acted on it, so a test waits for what the app does.

A highlight under the pointer stays only in an app that calls `use_test_pointer`. An app asks Windows to tell it when the pointer leaves (`TrackMouseEvent`), and on a desktop with no cursor Windows says so at once. With the call, `ferb mouse` tells it when the pointer really leaves.

Over a title bar that the app draws itself, `ferb mouse` sends the title bar messages, as Windows does, so its buttons light up and click. The minimize, maximize and close buttons of the title bar of Windows do not react, as Windows follows those with the real mouse: `ferb key "My app" alt+f4` closes.

Windows runs only one drag at a time, so only one run has a button down at any moment. `down` waits for its turn, 30 s at most (`ferb mouse down <ms>` changes that), and then exits with 77. Runs can go on side by side otherwise. While `down` waits, the app sees the pointer resting where it is, so what hovering does there may happen first: a test should look at what the app shows, not count on the time.

After a drag, `up` comes back once the app under the pointer has taken what was dropped, or 77 if it has not after 10 s.

## Seeing what the app does

```powershell
ferb wait window "My app"              # until it is shown
ferb wait pixel "My app" 10 10 008000  # until that pixel is that colour, or "changed"
ferb wait line app.log "saved" 5000    # until a line holds these words
ferb shot "My app" app.png             # a picture of that window alone
```

`wait` gives up after 10 s, or the time given in milliseconds, and exits with 1, saying what it saw last. A window is named by its title or its class, and places in it are counted from its top left corner. Only `wait line` works outside a run.

## Files from outside, and the right build

```powershell
ferb drop C:\tmp\photo.jpg 500 300           # drags that file into the app at that place; 1 if it is not taken
ferb check "My app" target\debug\app.exe .    # 77 unless that window is that program, newer than every file here
```

`check` prints the process and the SHA-256 of the program. It skips `target`, `node_modules` and `.git` when it looks for sources.

## What it cannot do yet

- The mouse has its left button and its wheel only: no right button, no double click, no cursor shape.
- An app that does not call `use_test_pointer` and registers a hotkey takes it from your desktop too, for as long as it runs.
- A web page cannot be dragged in or out of (WebView2 and Edge): the browser starts the drag in a process of its own, which does not see the test's mouse, and ends it at once. A file dragged onto an app from Explorer is what `ferb drop` does. Explorer itself is never started by a test: it would open on your desktop.
- A program that hands its work to a copy that is already running opens on your screen: `explorer.exe`, or a browser started without a profile of its own.
- The clipboard is shared with your desktop: a test that copies replaces what you had copied. A window station of its own would separate it, but Windows draws no window there.
- `.cmd` and `.bat` files need `cmd /c` in front.

It needs no administrator rights, installs nothing and does not touch other processes.

## Build

```powershell
cargo install --path .
```

MIT licensed.
