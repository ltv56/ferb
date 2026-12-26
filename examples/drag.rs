//! Two apps for a real drag and drop: `drag source <file>` drags the file when it is pressed, `drag target` says
//! what lands on it. `drag drive <file>` is a test script that drags from the one onto the other.
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio, exit};

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{
    BHID_DataObject, DragQueryFileW, HDROP, IShellItem, SHCreateItemFromParsingName,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

/// The file the source drags.
static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["drive", file] => drive(file),
        ["source", file] => {
            FILE.set(file.to_owned()).unwrap();
            window(true);
        }
        ["target"] => window(false),
        ["catch", ref command @ ..] => catch(command),
        _ => exit(9),
    }
}

#[expect(clippy::zombie_processes, reason = "the run stops them")]
fn drive(file: &str) {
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
    let mut target = start(&["target"]);
    let mut source = start(&["source", file]);
    let hear = |from: &mut dyn Iterator<Item = String>| println!("{}", from.next().unwrap());
    hear(&mut target);
    hear(&mut source);
    mouse(&["move", "150", "100", "0"]);
    mouse(&["down"]);
    hear(&mut source);
    mouse(&["move", "500", "100"]);
    hear(&mut target);
    mouse(&["up"]);
    hear(&mut target);
    hear(&mut source);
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
struct Target;

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        println!("target: enter");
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
        println!("target: got {}", first_file(data.ok()?)?);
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
    let end = unsafe { DoDragDrop(&data, &drag, DROPEFFECT_COPY, &mut effect) };
    if end == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE {
        println!("source: dropped");
    } else {
        println!("source: not dropped, {end:?}");
    }
    LRESULT(0)
}

extern "system" fn target(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn window(drags: bool) {
    if !ferb::use_test_pointer().unwrap() {
        eprintln!("only inside `ferb run`");
        exit(2);
    }
    let (title, x, feel): (_, _, WNDPROC) = if drags {
        (w!("ferb drag source"), 50, Some(source))
    } else {
        (w!("ferb drag target"), 400, Some(target))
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
        let window = CreateWindowExW(kind, title, title, style, x, 50, 200, 150, None, None, None, None);
        let window = window.unwrap();
        if !drags {
            let target: IDropTarget = Target.into();
            RegisterDragDrop(window, &target).unwrap();
        }
        println!("{}: ready", if drags { "source" } else { "target" });
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    }
}
