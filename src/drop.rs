//! `ferb drop`: drags a file from outside into an app. This program is the one it is dragged from, under the pointer
//! of the run, which it takes for itself as the apps under test do.

use std::sync::Arc;
use std::thread::{sleep, spawn};
use std::time::Duration;

use ferb::pointer::{LEFT, Pointer};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_NONE, IDropSource, OleInitialize};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName, SHDoDragDrop};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GUITHREADINFO, GetGUIThreadInfo, WINDOW_EX_STYLE, WM_LBUTTONUP, WS_POPUP,
};
use windows::core::{HSTRING, w};

use crate::{Stop, inside, mouse};

/// Long enough for an app to see the file come over it.
const OVER: Duration = Duration::from_millis(100);
const MOVE: Duration = Duration::from_millis(200);
const TURN_WAIT: Duration = Duration::from_secs(30);

pub fn run(file: &str, to: (i16, i16)) -> Result<(), Stop> {
    let pointer = Arc::new(inside::run_pointer()?);
    let to = (to.0.into(), to.1.into());
    mouse::on_a_screen(to)?;
    if !std::path::Path::new(file).exists() {
        return Err(format!("there is no file {file}").into());
    }
    ferb::use_test_pointer().map_err(|error| format!("cannot drag: {error}"))?;
    let data = data_of(file).map_err(|error| format!("cannot drag {file}: {}", error.message()))?;
    mouse::take_turn(&pointer, TURN_WAIT)?;
    pointer.hold(LEFT);
    let carrier = carry(pointer.clone(), to);
    // Windows runs the drag inside this call, and returns when the button is up.
    let taken = unsafe { SHDoDragDrop(None, &data, None::<&IDropSource>, DROPEFFECT_COPY) };
    let carried = carrier.join().unwrap_or(Err("the pointer got lost".to_owned()));
    pointer.end_turn();
    carried?;
    match taken {
        Ok(effect) if effect != DROPEFFECT_NONE => Ok(()),
        Ok(_) => Err(Stop::failed(format!(
            "the app at {} {} did not take {file}",
            to.0, to.1
        ))),
        Err(error) => Err(format!("cannot drag: {}", error.message()).into()),
    }
}

fn data_of(file: &str) -> windows::core::Result<IDataObject> {
    let file = std::path::absolute(file)?;
    unsafe {
        OleInitialize(None)?;
        // The pointer is found through the threads of windows, so this one needs a window, which nobody sees.
        let (kind, style) = (WINDOW_EX_STYLE(0), WS_POPUP);
        CreateWindowExW(
            kind,
            w!("STATIC"),
            w!("ferb drop"),
            style,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )?;
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(file.as_os_str()), None)?;
        item.BindToHandler(None, &BHID_DataObject)
    }
}

/// Takes the pointer to its place and lets go there, while the thread that started this is inside the drag.
fn carry(pointer: Arc<Pointer>, to: (i32, i32)) -> std::thread::JoinHandle<Result<(), String>> {
    let dragging = unsafe { GetCurrentThreadId() };
    spawn(move || {
        let window = holds_the_mouse(dragging);
        mouse::glide(&pointer, to, MOVE)?;
        sleep(OVER);
        pointer.hold(0);
        let window = holds_the_mouse(dragging)
            .or(window)
            .ok_or("the drag did not begin")?;
        mouse::post(window, WM_LBUTTONUP, &pointer)
    })
}

/// The window of that thread that has the mouse, once the drag has begun.
fn holds_the_mouse(thread: u32) -> Option<HWND> {
    for _ in 0..100 {
        let mut state = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetGUIThreadInfo(thread, &mut state) }.is_ok() && !state.hwndCapture.is_invalid() {
            return Some(state.hwndCapture);
        }
        sleep(Duration::from_millis(5));
    }
    None
}
