use crate::animation::{self, Picture};
use crate::output;
use crate::tool::ToolError;
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::ffi::{OsStr, c_void};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GdiFlush, GetDC, HBITMAP, HDC,
    HGDIOBJ, HMONITOR, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, EnumWindows, GetCursorInfo, GetCursorPos,
    GetIconInfo, GetWindowRect, GetWindowTextW, ICONINFO, IsIconic, IsWindowVisible,
    PW_RENDERFULLCONTENT,
};
use windows::core::BOOL;

const MAX_SIDE: i32 = 32_767;
const MAX_PIXELS: i64 = 200_000_000;
const MAX_RECORDED: u64 = 1 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Window {
    pub id: isize,
    pub title: String,
}

fn refuse(reason: impl Into<String>) -> ToolError {
    ToolError::Settings(reason.into())
}

fn failed(error: windows::core::Error) -> ToolError {
    refuse(format!("Windows could not read the screen: {error}"))
}

impl Area {
    fn of(rect: RECT) -> Self {
        Self {
            x: rect.left,
            y: rect.top,
            width: rect.right.saturating_sub(rect.left),
            height: rect.bottom.saturating_sub(rect.top),
        }
    }

    fn check(self) -> Result<Self, ToolError> {
        let sides = 1..=MAX_SIDE;
        let places = -MAX_SIDE..=MAX_SIDE;
        if !places.contains(&self.x) || !places.contains(&self.y) {
            return Err(refuse("This area is not on the screen"));
        }
        if !sides.contains(&self.width)
            || !sides.contains(&self.height)
            || i64::from(self.width) * i64::from(self.height) > MAX_PIXELS
        {
            return Err(refuse("This area cannot be captured"));
        }
        Ok(self)
    }

    pub fn within(self, outer: Self) -> Result<Self, ToolError> {
        let left = self.x.max(outer.x);
        let top = self.y.max(outer.y);
        let right = self
            .x
            .saturating_add(self.width)
            .min(outer.x.saturating_add(outer.width));
        let bottom = self
            .y
            .saturating_add(self.height)
            .min(outer.y.saturating_add(outer.height));
        Self {
            x: left,
            y: top,
            width: right.saturating_sub(left),
            height: bottom.saturating_sub(top),
        }
        .check()
    }
}

struct Screen(HDC);

impl Screen {
    fn open() -> Result<Self, ToolError> {
        let context = unsafe { GetDC(None) };
        if context.is_invalid() {
            return Err(refuse("The screen cannot be read"));
        }
        Ok(Self(context))
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        unsafe { ReleaseDC(None, self.0) };
    }
}

struct Canvas {
    context: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    bits: *mut c_void,
    width: i32,
    height: i32,
}

impl Canvas {
    fn new(screen: &Screen, width: i32, height: i32) -> Result<Self, ToolError> {
        let Area { width, height, .. } = Area {
            x: 0,
            y: 0,
            width,
            height,
        }
        .check()?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        unsafe {
            let context = CreateCompatibleDC(Some(screen.0));
            if context.is_invalid() {
                return Err(refuse("The screen cannot be read"));
            }
            match CreateDIBSection(Some(context), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bitmap) if !bits.is_null() => Ok(Self {
                    before: SelectObject(context, bitmap.into()),
                    context,
                    bitmap,
                    bits,
                    width,
                    height,
                }),
                other => {
                    let _ = DeleteDC(context);
                    Err(other.map_or_else(failed, |bitmap| {
                        let _ = DeleteObject(bitmap.into());
                        refuse("There is not enough memory for this picture")
                    }))
                }
            }
        }
    }

    fn pixels(&self) -> Result<RgbaImage, ToolError> {
        let length = self.width as usize * self.height as usize * 4;
        let mut pixels = unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits.cast::<u8>(), length).to_vec()
        };
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        RgbaImage::from_raw(self.width as u32, self.height as u32, pixels)
            .ok_or_else(|| refuse("The screen cannot be read"))
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.context, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.context);
        }
    }
}

unsafe extern "system" fn add_monitor(_: HMONITOR, _: HDC, rect: *mut RECT, list: LPARAM) -> BOOL {
    let list = unsafe { &mut *(list.0 as *mut Vec<Area>) };
    list.push(Area::of(unsafe { *rect }));
    TRUE
}

pub fn monitors() -> Vec<Area> {
    let mut found: Vec<Area> = Vec::new();
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(add_monitor),
            LPARAM(&raw mut found as isize),
        )
    };
    found.sort_by_key(|area| (area.x != 0 || area.y != 0, area.x, area.y));
    found
}

pub fn everything() -> Result<Area, ToolError> {
    let all = monitors();
    let left = all.iter().map(|area| area.x).min();
    let top = all.iter().map(|area| area.y).min();
    let right = all.iter().map(|area| area.x + area.width).max();
    let bottom = all.iter().map(|area| area.y + area.height).max();
    match (left, top, right, bottom) {
        (Some(x), Some(y), Some(right), Some(bottom)) => Area {
            x,
            y,
            width: right - x,
            height: bottom - y,
        }
        .check(),
        _ => Err(refuse("No screen was found")),
    }
}

fn frame_of(window: HWND) -> Option<Area> {
    let mut rect = RECT::default();
    unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut rect).cast(),
            size_of::<RECT>() as u32,
        )
    }
    .ok()?;
    Area::of(rect).check().ok()
}

fn is_hidden(window: HWND) -> bool {
    let mut cloaked = 0_u32;
    let known = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    let shown = unsafe { IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() };
    !shown || (known.is_ok() && cloaked != 0)
}

unsafe extern "system" fn add_window(window: HWND, list: LPARAM) -> BOOL {
    let list = unsafe { &mut *(list.0 as *mut Vec<Window>) };
    let mut title = [0; 256];
    let length = unsafe { GetWindowTextW(window, &mut title) };
    if length > 0 && !is_hidden(window) && frame_of(window).is_some() {
        list.push(Window {
            id: window.0 as isize,
            title: String::from_utf16_lossy(&title[..length as usize]),
        });
    }
    TRUE
}

pub fn windows() -> Vec<Window> {
    let mut found: Vec<Window> = Vec::new();
    let _ = unsafe { EnumWindows(Some(add_window), LPARAM(&raw mut found as isize)) };
    found.retain(|window| window.title != "Program Manager");
    found
}

fn draw_pointer(canvas: &Canvas, area: Area) {
    let mut info = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if GetCursorInfo(&mut info).is_err() || info.flags != CURSOR_SHOWING {
            return;
        }
        let mut icon = ICONINFO::default();
        if GetIconInfo(info.hCursor.into(), &mut icon).is_err() {
            return;
        }
        let x = info.ptScreenPos.x - area.x - icon.xHotspot as i32;
        let y = info.ptScreenPos.y - area.y - icon.yHotspot as i32;
        let _ = DrawIconEx(
            canvas.context,
            x,
            y,
            info.hCursor.into(),
            0,
            0,
            0,
            None,
            DI_NORMAL,
        );
        let _ = DeleteObject(icon.hbmMask.into());
        if !icon.hbmColor.is_invalid() {
            let _ = DeleteObject(icon.hbmColor.into());
        }
    }
}

pub fn capture(area: Area, pointer: bool) -> Result<RgbaImage, ToolError> {
    let area = area.within(everything()?)?;
    let screen = Screen::open()?;
    let canvas = Canvas::new(&screen, area.width, area.height)?;
    unsafe {
        BitBlt(
            canvas.context,
            0,
            0,
            area.width,
            area.height,
            Some(screen.0),
            area.x,
            area.y,
            SRCCOPY | CAPTUREBLT,
        )
    }
    .map_err(failed)?;
    if pointer {
        draw_pointer(&canvas, area);
    }
    canvas.pixels()
}

pub fn capture_window(id: isize) -> Result<RgbaImage, ToolError> {
    if !windows().iter().any(|window| window.id == id) {
        return Err(refuse("This window is closed or minimized"));
    }
    let window = HWND(id as *mut c_void);
    let mut rect = RECT::default();
    unsafe { GetWindowRect(window, &mut rect) }.map_err(failed)?;
    let outer = Area::of(rect).check()?;
    let screen = Screen::open()?;
    let canvas = Canvas::new(&screen, outer.width, outer.height)?;
    let drawn = unsafe {
        PrintWindow(
            window,
            canvas.context,
            PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT),
        )
    };
    if !drawn.as_bool() {
        return Err(refuse("This window does not allow a picture"));
    }
    let picture = canvas.pixels()?;
    let inner = frame_of(window).unwrap_or(outer).within(outer)?;
    Ok(image::imageops::crop_imm(
        &picture,
        (inner.x - outer.x) as u32,
        (inner.y - outer.y) as u32,
        inner.width as u32,
        inner.height as u32,
    )
    .to_image())
}

pub fn pointer() -> Result<(i32, i32), ToolError> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.map_err(failed)?;
    Ok((point.x, point.y))
}

fn stem(kind: &str) -> String {
    chrono::Local::now()
        .format(&format!("{kind} %Y-%m-%d %H-%M-%S"))
        .to_string()
}

pub fn save(picture: &RgbaImage, folder: &Path) -> Result<PathBuf, ToolError> {
    fs::create_dir_all(folder)?;
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut bytes, image::ImageFormat::Png)?;
    let name = stem("Screenshot");
    Ok(output::save_new(
        folder,
        OsStr::new(&name),
        "png",
        bytes.get_ref(),
    )?)
}

pub fn recording_path(folder: &Path, extension: &str) -> Result<PathBuf, ToolError> {
    fs::create_dir_all(folder)?;
    let name = stem("Recording");
    Ok(output::create_unused(folder, OsStr::new(&name), extension)?.1)
}

pub fn record_gif(
    area: Area,
    folder: &Path,
    rate: f64,
    seconds: f64,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<PathBuf, ToolError> {
    if !(1.0..=25.0).contains(&rate) || !(1.0..=300.0).contains(&seconds) {
        return Err(refuse(
            "Use 1 to 25 pictures a second and at most 300 seconds",
        ));
    }
    let pause = Duration::from_secs_f64(1.0 / rate);
    let start = Instant::now();
    let mut frames: Vec<Picture> = Vec::new();
    let mut taken = start;
    let mut used = 0;
    loop {
        let now = Instant::now();
        let pixels = capture(area, true)?;
        used += pixels.as_raw().len() as u64;
        if let Some(last) = frames.last_mut() {
            last.milliseconds = (now - taken).as_secs_f64() * 1000.0;
        }
        taken = now;
        frames.push(Picture {
            pixels,
            milliseconds: 1000.0 / rate,
        });
        let passed = start.elapsed().as_secs_f64();
        progress(passed);
        if stop.load(Ordering::Relaxed) || passed >= seconds || used >= MAX_RECORDED {
            break;
        }
        thread::sleep(pause.saturating_sub(now.elapsed()));
    }
    animation::save_frames(&frames, folder, &stem("Recording"))
}
