//! Makes this process read the pointer of its run where it asks Windows for the mouse, keeps Windows from telling
//! it that the pointer has left when it has not, and keeps it from taking hotkeys, which all desktops share.

use std::ffi::c_void;
use std::io;

use windows::Win32::Foundation::{FARPROC, HMODULE, HWND, POINT};
use windows::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, PAGE_PROTECTION_FLAGS, PAGE_READONLY,
    PAGE_READWRITE, PAGE_WRITECOPY, VirtualProtect, VirtualQuery,
};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::HiDpi::PhysicalToLogicalPointForPerMonitorDPI;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_LBUTTON;
use windows::Win32::UI::WindowsAndMessaging::MSG;
use windows::core::{BOOL, PCSTR, s, w};

use crate::pointer::{LEFT, Pointer};

static POINTER: std::sync::OnceLock<Pointer> = std::sync::OnceLock::new();

pub fn install(pointer: Pointer) -> io::Result<()> {
    // The first one stays. A second call writes the same again, and answers for what it did itself.
    let _ = POINTER.set(pointer);
    let user32 = unsafe { LoadLibraryW(w!("user32.dll")) }?;
    let find = |name: PCSTR| -> io::Result<*mut u8> {
        let function: FARPROC = unsafe { GetProcAddress(user32, name) };
        function
            .map(|function| function as *const () as *mut u8)
            .ok_or_else(io::Error::last_os_error)
    };
    let cursor = cursor as *const c_void;
    let key = key as *const c_void;
    let register = register_hotkey as *const c_void;
    let unregister = unregister_hotkey as *const c_void;
    let track = track as *const c_void;
    // All are found before any is changed. The two for the cursor may be one and the same function.
    let found = [
        (find(s!("GetCursorPos"))?, cursor),
        (find(s!("GetPhysicalCursorPos"))?, cursor),
        (find(s!("GetAsyncKeyState"))?, key),
        (find(s!("GetKeyState"))?, key),
        (find(s!("RegisterHotKey"))?, register),
        (find(s!("UnregisterHotKey"))?, unregister),
        (find(s!("TrackMouseEvent"))?, track),
    ];
    for (function, to) in found {
        unsafe { jump(function, to) }?;
    }
    let real = find(s!("PeekMessageW"))?;
    // SAFETY: that is the type of PeekMessageW.
    let _ = PEEK.set(unsafe { std::mem::transmute::<*mut u8, Peek>(real) });
    let ole = unsafe { LoadLibraryW(w!("ole32.dll")) }?;
    // Before a drag asks which window is under the pointer, OLE asks the input sinks of the screen, and takes their
    // answer. A hidden desktop has none, so on most builds of Windows the drag was over nothing. user32 gives that
    // function a number and no name. A Windows whose OLE does not ask goes to the window at once.
    if let Ok(sinks) = find(PCSTR(SINK_AT_POINT as *const u8)) {
        reroute(ole, sinks as usize, no_sink as *const () as usize)?;
    }
    if !reroute(ole, real as usize, peek as *const () as usize)? {
        return Err(io::Error::other(
            "cannot find how OLE reads its messages on this Windows",
        ));
    }
    Ok(())
}

/// The number of `CompositionInputSinkLuidFromPoint` in user32.
const SINK_AT_POINT: usize = 2550;

/// No sink at the point.
extern "system" fn no_sink(_: u32, _: *const POINT, _: *mut c_void, _: *mut HWND, _: *mut c_void) -> BOOL {
    false.into()
}

type Peek = unsafe extern "system" fn(*mut MSG, HWND, u32, u32, u32) -> BOOL;
static PEEK: std::sync::OnceLock<Peek> = std::sync::OnceLock::new();

/// OLE takes the place of a drag from `MSG.pt`. Windows fills that in from its cursor, which the desktop of a run does
/// not have, so a message that an app posts to its own drag would say 0, 0 and the drag would be over nothing.
unsafe extern "system" fn peek(message: *mut MSG, window: HWND, from: u32, to: u32, remove: u32) -> BOOL {
    let Some(real) = PEEK.get() else {
        return false.into();
    };
    let got = unsafe { real(message, window, from, to, remove) };
    if got.as_bool()
        && let Some(message) = unsafe { message.as_mut() }
    {
        let _ = unsafe { cursor(&mut message.pt) };
    }
    got
}

/// Makes every place in `module` that holds the address `from` hold `to`: its way to a function of another module.
/// Says whether there was one.
fn reroute(module: HMODULE, from: usize, to: usize) -> io::Result<bool> {
    let base = module.0 as usize;
    // The headers of the module say how large it is in memory.
    let read = |at: usize| unsafe { ((base + at) as *const u32).read_unaligned() } as usize;
    let end = base + read(read(0x3C) + 24 + 56);
    let (mut at, mut found) = (base, false);
    while at < end {
        let mut region = MEMORY_BASIC_INFORMATION::default();
        if unsafe { VirtualQuery(Some(at as *const c_void), &mut region, size_of_val(&region)) } == 0 {
            break;
        }
        let start = region.BaseAddress as usize;
        at = start + region.RegionSize;
        let data = [PAGE_READONLY, PAGE_READWRITE, PAGE_WRITECOPY].contains(&region.Protect);
        if region.State != MEM_COMMIT || !data {
            continue;
        }
        for slot in (start..at.min(end)).step_by(size_of::<usize>()) {
            let slot = slot as *mut usize;
            let value = unsafe { slot.read() };
            // Ours is there already after a second call.
            found |= value == from || value == to;
            if value == from {
                let mut old = PAGE_PROTECTION_FLAGS::default();
                unsafe {
                    VirtualProtect(slot.cast(), size_of::<usize>(), PAGE_READWRITE, &mut old)?;
                    slot.write(to);
                    VirtualProtect(slot.cast(), size_of::<usize>(), old, &mut old)?;
                }
            }
        }
    }
    Ok(found)
}

/// Sends every call of `function` on to `to`, with `mov rax, to` and `jmp rax`. These twelve bytes fit into each of
/// them: the shortest has sixteen before the next one.
///
/// # Safety
/// No other thread may be in `function`.
unsafe fn jump(function: *mut u8, to: *const c_void) -> windows::core::Result<()> {
    let mut code = [0x48, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xE0];
    code[2..10].copy_from_slice(&(to as u64).to_le_bytes());
    let mut old = PAGE_PROTECTION_FLAGS::default();
    unsafe {
        VirtualProtect(function.cast(), code.len(), PAGE_EXECUTE_READWRITE, &mut old)?;
        function.copy_from_nonoverlapping(code.as_ptr(), code.len());
        VirtualProtect(function.cast(), code.len(), old, &mut old)?;
        FlushInstructionCache(GetCurrentProcess(), Some(function.cast()), code.len())
    }
}

unsafe extern "system" fn cursor(at: *mut POINT) -> BOOL {
    let (Some(at), Some(pointer)) = (unsafe { at.as_mut() }, POINTER.get()) else {
        return false.into();
    };
    (at.x, at.y) = pointer.at();
    // Those are real pixels. An app that Windows scales reckons in its own, and gets the place in those.
    let _ = unsafe { PhysicalToLogicalPointForPerMonitorDPI(None, at) };
    true.into()
}

/// The left button and the keys that the test holds read as down, and no key of the user ever does.
extern "system" fn key(key: i32) -> i16 {
    let down = POINTER.get().is_some_and(|pointer| {
        if key == i32::from(VK_LBUTTON.0) {
            pointer.held() & LEFT != 0
        } else {
            u16::try_from(key).is_ok_and(|key| key < 256 && pointer.pressed(key))
        }
    });
    if down { i16::MIN } else { 0 }
}

/// An app asks here to be told when the pointer leaves a window. The desktop of a run has no cursor, so Windows
/// would answer at once, and what the app lights up under the pointer would go out. `ferb mouse` tells it instead.
extern "system" fn track(_: *mut c_void) -> BOOL {
    true.into()
}

/// Says yes and takes nothing. No key press reaches the desktop of a run, so it would never come anyway.
extern "system" fn register_hotkey(_: HWND, _: i32, _: u32, _: u32) -> BOOL {
    true.into()
}

extern "system" fn unregister_hotkey(_: HWND, _: i32) -> BOOL {
    true.into()
}
