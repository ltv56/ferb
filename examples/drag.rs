//! Two apps for a real drag and drop: `drag source <file>` drags the file when it is pressed, `drag target` says
//! what lands on it. `drag drive <file>` is a test script that drags from the one onto the other, and `drag past
//! <file>` one that goes over an app that does not answer, and lets go before it does. `drag late <file>` is the
//! same with a source that is slow to start its drag.
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio, exit};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::{
    BHID_DataObject, DragQueryFileW, HDROP, IShellItem, SHCreateItemFromParsingName,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

/// The file the source drags.
static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// The file a slow target writes when it takes one.
static MARK: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// How long the source takes from its press to the start of the drag, as an app may on a busy PC.
static LATE: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["drive", file] => drive(file, false),
        ["past", file] => drive(file, true),
        ["late", file] => drive_with(file, true, &["late"]),
        ["source", file, ref late @ ..] => {
            FILE.set(file.to_owned()).unwrap();
            let late = if late.is_empty() { 0 } else { 300 };
            LATE.set(Duration::from_millis(late)).unwrap();
            window(Role::Source);
        }
        ["target"] => window(Role::Target),
        ["target", "slow", mark] => {
            MARK.set(mark.to_owned()).unwrap();
            window(Role::SlowTarget);
        }
        ["busy"] => window(Role::Busy),
        ["catch", ref command @ ..] => catch(command),
        _ => exit(9),
    }
}

fn drive(file: &str, past_a_busy_one: bool) {
    drive_with(file, past_a_busy_one, &[]);
}

#[expect(clippy::zombie_processes, reason = "the run stops them")]
fn drive_with(file: &str, past_a_busy_one: bool, source_args: &[&str]) {
    let start = |args: &[&str]| {
        let mut app = Command::new(std::env::current_exe().unwrap());
        let app = app.args(args).stdout(Stdio::piped()).spawn().unwrap();
        BufReader::new(app.stdout.unwrap())
            .lines()
            .map(|line| line.unwrap())
    };
    let mouse = |args: &[&str]| {
        let tool = std::env::var("FERB").unwrap();
        let status = Command::new(tool).arg("mouse").args(args).status().unwrap();
        if !status.success() {
            exit(status.code().unwrap());
        }
    };
    // Past a busy one, the target is slow to take the file as well.
    let marked = mark(file);
    let slow = ["target", "slow", &marked];
    let fast = ["target"];
    let mut target = start(if past_a_busy_one { &slow[..] } else { &fast });
    let mut busy = past_a_busy_one.then(|| start(&["busy"]));
    let mut source = start(&[&["source", file], source_args].concat());
    let hear = |from: &mut dyn Iterator<Item = String>| println!("{}", from.next().unwrap());
    hear(&mut target);
    if let Some(busy) = &mut busy {
        hear(busy);
    }
    hear(&mut source);
    mouse(&["move", "150", "100", "0"]);
    mouse(&["down"]);
    hear(&mut source);
    if let Some(busy) = &mut busy {
        mouse(&["move", "325", "100", "0"]);
        // It says so, and only then stops answering.
        hear(busy);
    }
    mouse(&["move", "500", "100"]);
    if busy.is_none() {
        hear(&mut target);
    }
    mouse(&["up"]);
    if busy.is_some() {
        // Looked at the moment `up` is back.
        let taken = std::path::Path::new(&mark(file)).exists();
        println!("the drop was done when up returned: {taken}");
    }
    let end = source.next().unwrap();
    println!("{end}");
    if end != "source: dropped" {
        exit(1);
    }
    if busy.is_some() {
        hear(&mut target);
    }
    hear(&mut target);
}

/// What a slow target writes when it takes the file.
fn mark(file: &str) -> String {
    format!("{file}.taken")
}

/// Starts the target alone, runs this command of the tool, and says what landed.
#[expect(clippy::zombie_processes, reason = "the run stops it")]
fn catch(command: &[&str]) {
    let mut app = Command::new(std::env::current_exe().unwrap());
    let app = app.arg("target").stdout(Stdio::piped()).spawn().unwrap();
    let mut said = BufReader::new(app.stdout.unwrap()).lines();
    println!("{}", said.next().unwrap().unwrap());
    let tool = std::env::var("FERB").unwrap();
    let status = Command::new(tool).args(command).status().unwrap();
    if !status.success() {
        exit(status.code().unwrap());
    }
    let landed = said
        .map_while(std::result::Result::ok)
        .find(|line| line.contains("got"));
    println!("{}", landed.unwrap());
}

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

#[implement(IDropTarget)]
struct Target {
    name: &'static str,
    /// How long it does not answer when something comes over it, and when it is dropped.
    stall: Duration,
    stall_at_drop: Duration,
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        println!("{}: enter", self.name);
        std::thread::sleep(self.stall);
        unsafe { *effect = DROPEFFECT_COPY };
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe { *effect = DROPEFFECT_COPY };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        std::thread::sleep(self.stall_at_drop);
        if let Some(mark) = MARK.get() {
            std::fs::write(mark, "")?;
        }
        println!("{}: got {}", self.name, first_file(data.ok()?)?);
        unsafe { *effect = DROPEFFECT_COPY };
        Ok(())
    }
}

fn first_file(data: &IDataObject) -> Result<String> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let mut name = [0u16; 1024];
    unsafe {
        let mut held = data.GetData(&format)?;
        let length = DragQueryFileW(HDROP(held.u.hGlobal.0), 0, Some(&mut name));
        ReleaseStgMedium(&mut held);
        Ok(String::from_utf16_lossy(&name[..length as usize]))
    }
}

extern "system" fn source(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message != WM_LBUTTONDOWN {
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    }
    let path = HSTRING::from(FILE.get().unwrap().as_str());
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&path, None) }.unwrap();
    let data: IDataObject = unsafe { item.BindToHandler(None, &BHID_DataObject) }.unwrap();
    let drag: IDropSource = Source.into();
    let mut effect = DROPEFFECT::default();
    println!("source: dragging");
    std::thread::sleep(*LATE.get().unwrap());
    let _awake = stay_awake();
    let end = unsafe { DoDragDrop(&data, &drag, DROPEFFECT_COPY, &mut effect) };
    if end == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE {
        println!("source: dropped");
    } else {
        println!("source: not dropped, {end:?}");
    }
    LRESULT(0)
}

/// Wakes the drag of this thread while no button is down, until what it returns is let go. A drag looks at the
/// button only when a message comes, and can miss that it went up, so apps do this.
fn stay_awake() -> Sender<()> {
    let drag = unsafe { GetCurrentThreadId() };
    let (over, is_over) = channel();
    std::thread::spawn(move || {
        while is_over.recv_timeout(Duration::from_millis(30)) == Err(RecvTimeoutError::Timeout) {
            if unsafe { GetAsyncKeyState(VK_LBUTTON.0.into()) } >= 0 {
                let _ = unsafe { PostThreadMessageW(drag, WM_MOUSEMOVE, WPARAM(0), LPARAM(0)) };
            }
        }
    });
    over
}

extern "system" fn target(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Source,
    Target,
    SlowTarget,
    Busy,
}

fn window(role: Role) {
    if !ferb::use_test_pointer().unwrap() {
        eprintln!("only inside `ferb run`");
        exit(2);
    }
    let (title, name, x, width, feel): (_, _, _, _, WNDPROC) = match role {
        Role::Source => (w!("ferb drag source"), "source", 50, 200, Some(source)),
        Role::Target | Role::SlowTarget => (w!("ferb drag target"), "target", 400, 200, Some(target)),
        Role::Busy => (w!("ferb drag busy"), "busy", 260, 130, Some(target)),
    };
    unsafe {
        OleInitialize(None).unwrap();
        let class = WNDCLASSW {
            lpfnWndProc: feel,
            lpszClassName: title,
            ..Default::default()
        };
        RegisterClassW(&class);
        let (kind, style) = (WINDOW_EX_STYLE(0), WS_POPUP | WS_VISIBLE);
        let window = CreateWindowExW(
            kind, title, title, style, x, 50, width, 150, None, None, None, None,
        );
        let window = window.unwrap();
        if role != Role::Source {
            let millis = |mine: bool, millis| Duration::from_millis(if mine { millis } else { 0 });
            let stall = millis(role == Role::Busy, 1500);
            let stall_at_drop = millis(role == Role::SlowTarget, 1000);
            let target: IDropTarget = Target {
                name,
                stall,
                stall_at_drop,
            }
            .into();
            RegisterDragDrop(window, &target).unwrap();
        }
        println!("{name}: ready");
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    }
}
