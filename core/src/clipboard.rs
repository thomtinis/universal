use crate::tool::ToolError;
use clipboard_win::formats::{RawData, Unicode};
use clipboard_win::{Clipboard, get, is_format_avail, register_format, set_clipboard_string};

const OPEN_ATTEMPTS: usize = 10;
const PRIVATE_FORMATS: [&str; 2] = [
    "ExcludeClipboardContentFromMonitorProcessing",
    "Clipboard Viewer Ignore",
];
const HISTORY_PERMISSION: &str = "CanIncludeInClipboardHistory";

pub fn change_number() -> u32 {
    clipboard_win::seq_num().map_or(0, std::num::NonZeroU32::get)
}

pub fn read_unless_private() -> Option<String> {
    let _open = Clipboard::new_attempts(OPEN_ATTEMPTS).ok()?;
    if is_private() {
        return None;
    }
    get(Unicode).ok()
}

fn is_private() -> bool {
    let available = |name: &str| {
        register_format(name)
            .map(std::num::NonZeroU32::get)
            .filter(|&format| is_format_avail(format))
    };
    let forbidden = available(HISTORY_PERMISSION).is_some_and(|format| {
        get::<Vec<u8>, _>(RawData(format)).map_or(true, |value| value.iter().all(|&byte| byte == 0))
    });
    forbidden || PRIVATE_FORMATS.iter().any(|name| available(name).is_some())
}

pub fn keep_plain_text() -> Result<String, ToolError> {
    let text = clipboard_win::get_clipboard_string()
        .map_err(|_| ToolError::Settings("The clipboard holds no text".into()))?;
    set_clipboard_string(&text).map_err(|error| ToolError::Settings(error.to_string()))?;
    Ok(text)
}
