use crate::audio::guarded;
use crate::files::Work;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;
use tauri::ipc::Response;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};
use universal_core::screen::{self, Area, Window};
use universal_core::tool::ToolError;
use universal_core::video::Ffmpeg;

type Reply<T> = Result<T, String>;

const FADE: Duration = Duration::from_millis(350);
const FOLLOW_EVERY: Duration = Duration::from_millis(15);
const SELECT: &str = "select";
const RECORDING: &str = "recording";
const READING: &str = "reading-ruler";

#[derive(Default)]
pub struct Overlays {
    chosen: Mutex<Option<Sender<Area>>>,
    settings: Mutex<HashMap<String, Value>>,
    pins: AtomicUsize,
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn explain(error: impl std::fmt::Display) -> String {
    error.to_string()
}

pub fn closed(app: &AppHandle, label: &str) {
    let overlays = app.state::<Overlays>();
    held(&overlays.settings).remove(label);
    if label == SELECT {
        held(&overlays.chosen).take();
    }
    if label == "main" {
        app.exit(0);
    }
}

struct Look {
    area: Area,
    protected: bool,
    clicks_through: bool,
    resizable: bool,
    focused: bool,
}

fn open(app: &AppHandle, label: &str, settings: Value, look: &Look) -> Reply<WebviewWindow> {
    if let Some(window) = app.get_webview_window(label) {
        window.set_focus().map_err(explain)?;
        return Ok(window);
    }
    held(&app.state::<Overlays>().settings).insert(label.into(), settings);
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::default())
        .title(label)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(look.resizable)
        .maximizable(false)
        .content_protected(look.protected)
        .focused(look.focused)
        .visible(false)
        .build()
        .map_err(explain)?;
    let place = || -> tauri::Result<()> {
        window.set_position(PhysicalPosition::new(look.area.x, look.area.y))?;
        window.set_size(PhysicalSize::new(look.area.width, look.area.height))?;
        window.set_ignore_cursor_events(look.clicks_through)?;
        window.show()?;
        if look.focused {
            window.set_focus()?;
        }
        Ok(())
    };
    place().map_err(|error| {
        let _ = window.destroy();
        explain(error)
    })?;
    Ok(window)
}

fn monitor_at(x: i32, y: i32) -> Reply<Area> {
    let all = screen::monitors();
    all.iter()
        .find(|area| {
            (area.x..area.x + area.width).contains(&x)
                && (area.y..area.y + area.height).contains(&y)
        })
        .or(all.first())
        .copied()
        .ok_or_else(|| "No screen was found".into())
}

fn current_monitor() -> Reply<Area> {
    let (x, y) = screen::pointer().unwrap_or_default();
    monitor_at(x, y)
}

fn centered(width: i32, height: i32) -> Reply<Area> {
    let monitor = current_monitor()?;
    let width = width.clamp(80, monitor.width);
    let height = height.clamp(40, monitor.height);
    Ok(Area {
        x: monitor.x + (monitor.width - width) / 2,
        y: monitor.y + (monitor.height - height) / 2,
        width,
        height,
    })
}

struct Hidden(Option<WebviewWindow>);

impl Hidden {
    fn new(app: &AppHandle, hide: bool) -> Self {
        let window = app.get_webview_window("main").filter(|_| hide);
        if let Some(window) = &window {
            let _ = window.hide();
        }
        Self(window)
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        if let Some(window) = &self.0 {
            let _ = window.show();
            let _ = window.set_focus();
        }
    }
}

fn choose_area(app: &AppHandle) -> Reply<Option<Area>> {
    let (sender, answer) = channel();
    *held(&app.state::<Overlays>().chosen) = Some(sender);
    let all = screen::everything().map_err(explain)?;
    open(
        app,
        SELECT,
        Value::Null,
        &Look {
            area: all,
            protected: false,
            clicks_through: false,
            resizable: false,
            focused: true,
        },
    )?;
    let chosen = answer.recv().ok();
    thread::sleep(FADE);
    chosen
        .map(|area| {
            Area {
                x: area.x.saturating_add(all.x),
                y: area.y.saturating_add(all.y),
                ..area
            }
            .within(all)
            .map_err(explain)
        })
        .transpose()
}

#[tauri::command]
pub fn finish_selection(window: WebviewWindow, overlays: State<Overlays>, area: Area) {
    if let Some(sender) = held(&overlays.chosen).take() {
        let _ = sender.send(area);
    }
    let _ = window.close();
}

#[tauri::command]
pub fn close_overlay(window: WebviewWindow) {
    if window.label() != "main" {
        let _ = window.close();
    }
}

#[tauri::command]
pub fn overlay_settings(window: WebviewWindow, overlays: State<Overlays>) -> Value {
    held(&overlays.settings)
        .get(window.label())
        .cloned()
        .unwrap_or_default()
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Target {
    Everything,
    Monitor { index: usize },
    Region,
    Window { id: isize },
    Area { area: Area },
}

#[tauri::command(async)]
pub fn screen_choices() -> (Vec<Area>, Vec<Window>) {
    (screen::monitors(), screen::windows())
}

fn area_of(app: &AppHandle, target: &Target) -> Reply<Option<Area>> {
    match target {
        Target::Everything => screen::everything().map(Some).map_err(explain),
        Target::Monitor { index } => screen::monitors()
            .get(*index)
            .copied()
            .map(Some)
            .ok_or_else(|| "This screen is not connected any more".into()),
        Target::Region => choose_area(app),
        Target::Area { area } => Ok(Some(*area)),
        Target::Window { .. } => Err("Choose a screen or an area".into()),
    }
}

fn pictures(app: &AppHandle, folder: Option<PathBuf>) -> Reply<PathBuf> {
    match folder {
        Some(folder) => Ok(folder),
        None => Ok(app.path().picture_dir().map_err(explain)?.join("UNIVERSAL")),
    }
}

#[tauri::command(async)]
pub fn take_screenshot(
    app: AppHandle,
    target: Target,
    delay: u32,
    hide: bool,
    folder: Option<PathBuf>,
) -> Reply<Option<PathBuf>> {
    let folder = pictures(&app, folder)?;
    let _hidden = Hidden::new(&app, hide);
    let area = match target {
        Target::Window { .. } => None,
        _ => match area_of(&app, &target)? {
            Some(area) => Some(area),
            None => return Ok(None),
        },
    };
    thread::sleep(FADE + Duration::from_secs(delay.min(60).into()));
    guarded(|| {
        let picture = match (&target, area) {
            (Target::Window { id }, _) => screen::capture_window(*id)?,
            (_, Some(area)) => screen::capture(area, false)?,
            _ => return Err(ToolError::Settings("Choose an area first".into())),
        };
        screen::save(&picture, &folder).map(Some)
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    target: Target,
    video: bool,
    rate: f64,
    seconds: f64,
    hide: bool,
    folder: Option<PathBuf>,
}

#[tauri::command(async)]
pub fn record_screen(
    app: AppHandle,
    work: State<Work>,
    recording: Recording,
) -> Reply<Option<PathBuf>> {
    let folder = pictures(&app, recording.folder)?;
    let engine = if recording.video {
        let program = crate::engines::open(&app)?
            .program("ffmpeg")
            .map_err(explain)?;
        Some(Ffmpeg::open(program, &work.begin()).map_err(explain)?)
    } else {
        None
    };
    let _hidden = Hidden::new(&app, recording.hide);
    let Some(area) = area_of(&app, &recording.target)? else {
        return Ok(None);
    };
    let stop = work.begin();
    let monitor = monitor_at(area.x, area.y)?;
    let indicator = open(
        &app,
        RECORDING,
        Value::Null,
        &Look {
            area: Area {
                x: monitor.x + (monitor.width - 340) / 2,
                y: monitor.y + 12,
                width: 340,
                height: 64,
            },
            protected: true,
            clicks_through: false,
            resizable: false,
            focused: false,
        },
    )?;
    thread::sleep(FADE);
    let (rate, seconds) = (recording.rate, recording.seconds);
    let result = guarded(|| match &engine {
        Some(engine) => engine.record_screen(area, &folder, rate, seconds, &stop, &mut |_| {}),
        None => screen::record_gif(area, &folder, rate, seconds, &stop, &mut |time| {
            if time >= seconds {
                let _ = app.emit("recording-saving", ());
            }
        }),
    });
    let _ = indicator.close();
    result.map(Some)
}

#[tauri::command(async)]
pub fn show_pin(app: AppHandle, path: PathBuf, width: i32, height: i32) -> Reply<()> {
    let monitor = current_monitor()?;
    let scale = (f64::from(monitor.width) * 0.8 / f64::from(width.max(1)))
        .min(f64::from(monitor.height) * 0.8 / f64::from(height.max(1)))
        .min(1.0);
    let number = app.state::<Overlays>().pins.fetch_add(1, Ordering::Relaxed);
    let area = centered(
        (f64::from(width) * scale).round() as i32,
        (f64::from(height) * scale).round() as i32,
    )?;
    let settings = serde_json::json!({ "path": path });
    let look = Look {
        area,
        protected: false,
        clicks_through: false,
        resizable: true,
        focused: true,
    };
    open(&app, &format!("pin-{number}"), settings, &look).map(drop)
}

#[tauri::command(async)]
pub fn show_ruler(app: AppHandle) -> Reply<()> {
    let look = Look {
        area: centered(800, 160)?,
        protected: false,
        clicks_through: false,
        resizable: true,
        focused: true,
    };
    open(&app, "pixel-ruler", Value::Null, &look).map(drop)
}

#[tauri::command(async)]
pub fn show_magnifier(app: AppHandle, zoom: f64) -> Reply<()> {
    let monitor = current_monitor()?;
    let area = Area {
        x: monitor.x + monitor.width / 4,
        y: monitor.y,
        width: monitor.width / 2,
        height: monitor.height / 4,
    };
    let look = Look {
        area,
        protected: true,
        clicks_through: false,
        resizable: true,
        focused: true,
    };
    let settings = serde_json::json!({ "zoom": zoom.clamp(1.5, 16.0) });
    open(&app, "magnifier", settings, &look).map(drop)
}

#[tauri::command(async)]
pub fn magnify(width: i32, height: i32) -> Reply<Response> {
    let (x, y) = screen::pointer().map_err(explain)?;
    let monitor = monitor_at(x, y)?;
    let width = width.clamp(1, monitor.width);
    let height = height.clamp(1, monitor.height);
    let area = Area {
        x: (x - width / 2).clamp(monitor.x, monitor.x + monitor.width - width),
        y: (y - height / 2).clamp(monitor.y, monitor.y + monitor.height - height),
        width,
        height,
    };
    let picture = guarded(|| screen::capture(area, true))?;
    let mut bytes = Vec::with_capacity(picture.as_raw().len() + 8);
    bytes.extend_from_slice(&picture.width().to_le_bytes());
    bytes.extend_from_slice(&picture.height().to_le_bytes());
    bytes.extend_from_slice(picture.as_raw());
    Ok(Response::new(bytes))
}

#[tauri::command(async)]
pub fn show_reading_ruler(app: AppHandle, height: i32, settings: Value) -> Reply<()> {
    if let Some(window) = app.get_webview_window(READING) {
        window.destroy().map_err(explain)?;
        thread::sleep(FADE);
    }
    let height = height.clamp(10, 600);
    let place = move || -> Reply<Area> {
        let (x, y) = screen::pointer().map_err(explain)?;
        let monitor = monitor_at(x, y)?;
        Ok(Area {
            x: monitor.x,
            y: y - height / 2,
            width: monitor.width,
            height,
        })
    };
    let mut last = place()?;
    let look = Look {
        area: last,
        protected: false,
        clicks_through: true,
        resizable: false,
        focused: false,
    };
    let window = open(&app, READING, settings, &look)?;
    thread::spawn(move || {
        while app
            .get_webview_window(READING)
            .is_some_and(|shown| shown == window)
        {
            if let Ok(next) = place()
                && next != last
            {
                if next.width != last.width {
                    let _ = window.set_size(PhysicalSize::new(next.width, next.height));
                }
                if window
                    .set_position(PhysicalPosition::new(next.x, next.y))
                    .is_err()
                {
                    return;
                }
                last = next;
            }
            thread::sleep(FOLLOW_EVERY);
        }
    });
    Ok(())
}

#[tauri::command(async)]
pub fn hide_reading_ruler(app: AppHandle) {
    if let Some(window) = app.get_webview_window(READING) {
        let _ = window.close();
    }
}
