//! The page that `ferb run` shares with the apps under test and with `ferb mouse`. All are in one session of Windows,
//! so its name is enough to find it, from any desktop.

use std::ffi::c_void;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::NonNull;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::atomic::{AtomicU32, AtomicU64};

use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW,
    PAGE_READWRITE, UnmapViewOfFile,
};
use windows::core::{Error, HSTRING, Result};

/// Holds the name of the page, in every process of a run.
pub const VARIABLE: &str = "FERB_POINTER";
/// The name of what a run holds while its button is down. Windows can run only one drag at a time.
pub const TURN: &str = "ferb-turn";
/// The left button. Windows says the same in `MK_LBUTTON`.
pub const LEFT: u32 = 1;

#[repr(C)]
struct State {
    /// x in the low half, y in the high half. One value, so that nobody reads half of a move.
    at: AtomicU64,
    held: AtomicU32,
    /// 0: the turn is not wanted. 1: `ferb mouse down` asks for it. 2: the run holds it.
    turn: AtomicU32,
    /// The keys that `ferb key` holds down, one bit for each of the 256 that Windows numbers.
    keys: [AtomicU32; 8],
    /// The window last told of the pointer, in the low half. 1 in the high half: outside its client area. 0: none.
    over: AtomicU64,
}

/// Where the pointer of a run is, and which of its buttons are down.
pub struct Pointer {
    state: NonNull<State>,
    _mapping: OwnedHandle,
}

// SAFETY: all that it points to is atomic.
unsafe impl Send for Pointer {}
unsafe impl Sync for Pointer {}

impl Pointer {
    /// A new one, at 0, 0 with no button down. It lasts as long as someone holds it.
    pub fn create(name: &str) -> Result<Self> {
        let size = size_of::<State>() as u32;
        let name = HSTRING::from(name);
        let mapping =
            unsafe { CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, size, &name) }?;
        let pointer = Self::view(mapping)?;
        pointer.put((0, 0));
        pointer.hold(0);
        pointer.end_turn();
        (0..256).for_each(|key| pointer.press(key, false));
        pointer.set_over(None);
        Ok(pointer)
    }

    pub fn open(name: &str) -> Result<Self> {
        Self::view(unsafe { OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, &HSTRING::from(name)) }?)
    }

    fn view(mapping: HANDLE) -> Result<Self> {
        let mapping = unsafe { OwnedHandle::from_raw_handle(mapping.0) };
        let handle = HANDLE(mapping.as_raw_handle());
        let view = unsafe { MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, size_of::<State>()) };
        let state = NonNull::new(view.Value.cast()).ok_or_else(Error::from_thread)?;
        Ok(Self {
            state,
            _mapping: mapping,
        })
    }

    fn state(&self) -> &State {
        unsafe { self.state.as_ref() }
    }

    /// In pixels of the screen.
    pub fn at(&self) -> (i32, i32) {
        let at = self.state().at.load(SeqCst);
        (at as u32 as i32, (at >> 32) as u32 as i32)
    }

    pub fn put(&self, (x, y): (i32, i32)) {
        let at = u64::from(x as u32) | u64::from(y as u32) << 32;
        self.state().at.store(at, SeqCst);
    }

    pub fn held(&self) -> u32 {
        self.state().held.load(SeqCst)
    }

    pub fn hold(&self, buttons: u32) {
        self.state().held.store(buttons, SeqCst);
    }

    pub fn press(&self, key: u16, down: bool) {
        let (at, bit) = (usize::from(key / 32) % 8, 1 << (key % 32));
        if down {
            self.state().keys[at].fetch_or(bit, SeqCst);
        } else {
            self.state().keys[at].fetch_and(!bit, SeqCst);
        }
    }

    pub fn pressed(&self, key: u16) -> bool {
        self.state().keys[usize::from(key / 32) % 8].load(SeqCst) & 1 << (key % 32) != 0
    }

    /// The window last told of the pointer, and whether outside its client area.
    pub fn over(&self) -> Option<(u32, bool)> {
        let over = self.state().over.load(SeqCst);
        (over != 0).then_some((over as u32, over >> 32 != 0))
    }

    pub fn set_over(&self, over: Option<(u32, bool)>) {
        let over = over.map_or(0, |(window, outside)| {
            u64::from(window) | u64::from(outside) << 32
        });
        self.state().over.store(over, SeqCst);
    }

    /// See [`TURN`].
    pub fn ask_turn(&self) {
        let _ = self.state().turn.compare_exchange(0, 1, SeqCst, SeqCst);
    }

    pub fn turn_wanted(&self) -> bool {
        self.state().turn.load(SeqCst) != 0
    }

    pub fn grant_turn(&self) {
        let _ = self.state().turn.compare_exchange(1, 2, SeqCst, SeqCst);
    }

    pub fn has_turn(&self) -> bool {
        self.state().turn.load(SeqCst) == 2
    }

    pub fn end_turn(&self) {
        self.state().turn.store(0, SeqCst);
    }
}

impl Drop for Pointer {
    fn drop(&mut self) {
        let view = MEMORY_MAPPED_VIEW_ADDRESS {
            Value: self.state.as_ptr().cast::<c_void>(),
        };
        let _ = unsafe { UnmapViewOfFile(view) };
    }
}
