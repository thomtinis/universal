use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;
use tauri::{AppHandle, Manager, State};
use universal_core::clipboard;

const MAX_ENTRIES: usize = 100;
const MAX_ENTRY_BYTES: usize = 1_000_000;
const POLL_INTERVAL: Duration = Duration::from_millis(400);

#[derive(Default)]
pub struct History {
    watching: AtomicBool,
    entries: Mutex<VecDeque<String>>,
}

#[tauri::command]
pub fn watch_clipboard(app: AppHandle, history: State<History>, on: bool) {
    let was_on = history.watching.swap(on, Ordering::AcqRel);
    if on && !was_on {
        thread::spawn(move || watch(&app.state::<History>()));
    }
}

#[tauri::command]
pub fn clipboard_entries(history: State<History>) -> Vec<String> {
    lock(&history).iter().cloned().collect()
}

#[tauri::command]
pub fn clear_clipboard_entries(history: State<History>) {
    lock(&history).clear();
}

#[tauri::command(async)]
pub fn clipboard_to_plain_text() -> Result<String, String> {
    clipboard::keep_plain_text().map_err(|error| error.to_string())
}

fn lock(history: &History) -> std::sync::MutexGuard<'_, VecDeque<String>> {
    history
        .entries
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn watch(history: &History) {
    let mut last = clipboard::change_number();
    while history.watching.load(Ordering::Acquire) {
        thread::sleep(POLL_INTERVAL);
        let current = clipboard::change_number();
        if current == last {
            continue;
        }
        last = current;
        if let Some(text) = clipboard::read_unless_private() {
            remember(&mut lock(history), text);
        }
    }
}

fn remember(entries: &mut VecDeque<String>, text: String) {
    if text.trim().is_empty() || text.len() > MAX_ENTRY_BYTES {
        return;
    }
    entries.retain(|entry| *entry != text);
    entries.push_front(text);
    entries.truncate(MAX_ENTRIES);
}
