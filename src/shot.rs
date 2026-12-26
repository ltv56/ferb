//! The picture of one window, also of one that no screen shows.

use windows::Win32::Foundation::{E_OUTOFMEMORY, GENERIC_READ, GENERIC_WRITE, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, SelectObject,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapEncoderNoCache, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
use windows::core::{Error, HSTRING, Result};

use crate::{Stop, inside};

/// Also draws what the window has handed to the graphics card. Not named in the headers for programs.
const WHOLE: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);
/// A file that claims to be larger than any screen is not read into memory.
const MOST_PIXELS: u64 = 1 << 26;

fn imaging() -> Result<IWICImagingFactory> {
    unsafe {
        // It may have been done already, which is as good.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
    }
}

pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Blue, green, red and alpha of each, from the top left, row by row.
    pub pixels: Vec<u8>,
}

impl Picture {
    pub fn of(window: HWND) -> Result<Self> {
        let mut place = RECT::default();
        unsafe { GetWindowRect(window, &mut place) }?;
        let (width, height) = (place.right - place.left, place.bottom - place.top);
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative: the first row is the top one.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let info = BITMAPINFO {
            bmiHeader: header,
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        unsafe {
            let canvas = CreateCompatibleDC(None);
            let bitmap = CreateDIBSection(Some(canvas), &info, DIB_RGB_COLORS, &mut bits, None, 0);
            let pixels = bitmap.and_then(|bitmap| {
                let old = SelectObject(canvas, bitmap.into());
                let drawn = PrintWindow(window, canvas, WHOLE).as_bool();
                let length = width as usize * height as usize * 4;
                let pixels = drawn.then(|| std::slice::from_raw_parts(bits.cast::<u8>(), length).to_vec());
                SelectObject(canvas, old);
                let _ = DeleteObject(bitmap.into());
                pixels.ok_or_else(Error::from_thread)
            });
            let _ = DeleteDC(canvas);
            let mut pixels = pixels?;
            // Old ways of drawing leave the alpha at nothing, which a PNG would show as empty.
            pixels
                .iter_mut()
                .skip(3)
                .step_by(4)
                .for_each(|alpha| *alpha = 255);
            Ok(Self {
                width: width as u32,
                height: height as u32,
                pixels,
            })
        }
    }

    /// As 0xrrggbb, or nothing outside the picture.
    pub fn color(&self, x: u32, y: u32) -> Option<u32> {
        let inside = x < self.width && y < self.height;
        let at = inside.then(|| (y as usize * self.width as usize + x as usize) * 4)?;
        let [blue, green, red] = [0, 1, 2].map(|part| u32::from(self.pixels[at + part]));
        Some(red << 16 | green << 8 | blue)
    }

    /// Reads a PNG, or any other picture that Windows knows.
    pub fn open(file: &str) -> Result<Self> {
        unsafe {
            let wic = imaging()?;
            let file = HSTRING::from(file);
            let decoder =
                wic.CreateDecoderFromFilename(&file, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
            let converter = wic.CreateFormatConverter()?;
            converter.Initialize(
                &decoder.GetFrame(0)?,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let (mut width, mut height) = (0, 0);
            converter.GetSize(&mut width, &mut height)?;
            if u64::from(width) * u64::from(height) > MOST_PIXELS {
                return Err(E_OUTOFMEMORY.into());
            }
            let mut pixels = vec![0; width as usize * height as usize * 4];
            converter.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
            Ok(Self {
                width,
                height,
                pixels,
            })
        }
    }

    pub fn save(&self, file: &str) -> Result<()> {
        unsafe {
            let wic = imaging()?;
            let stream = wic.CreateStream()?;
            stream.InitializeFromFilename(&HSTRING::from(file), GENERIC_WRITE.0)?;
            let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.ok_or_else(Error::from_thread)?;
            frame.Initialize(None)?;
            frame.SetSize(self.width, self.height)?;
            frame.SetPixelFormat(&mut GUID_WICPixelFormat32bppBGRA.clone())?;
            frame.WritePixels(self.height, self.width * 4, &self.pixels)?;
            frame.Commit()?;
            encoder.Commit()
        }
    }
}

pub fn run(window: &str, file: &str) -> std::result::Result<(), Stop> {
    inside::run_pointer()?;
    let found =
        inside::window(window).ok_or_else(|| Stop::failed(format!("there is no window {window:?}")))?;
    let cannot = |error: Error| format!("no picture of {window:?}: {}", error.message());
    Picture::of(found).map_err(cannot)?.save(file).map_err(cannot)?;
    Ok(())
}
