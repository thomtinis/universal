use crate::engines;
use crate::tool::ToolError;
use std::net::UdpSocket;
use std::path::Path;
use std::sync::atomic::AtomicBool;

fn own_address(bind: &str, toward: &str) -> String {
    let find = || {
        let socket = UdpSocket::bind(bind).ok()?;
        socket.connect(toward).ok()?;
        Some(socket.local_addr().ok()?.ip().to_string())
    };
    find().unwrap_or_else(|| "none".into())
}

pub fn adapters(cancel: &AtomicBool) -> Result<String, ToolError> {
    let root = std::env::var_os("SystemRoot")
        .ok_or_else(|| ToolError::Settings("Windows was not found".into()))?;
    let folder = Path::new(&root).join("System32");
    let mut details = String::new();
    engines::run(
        &folder.join("ipconfig.exe"),
        &folder,
        &["/all"],
        cancel,
        &mut |line| {
            details.push_str(line);
            details.push('\n');
        },
    )?;
    Ok(format!(
        "Local IPv4 address: {}\nLocal IPv6 address: {}\n\n{}",
        own_address("0.0.0.0:0", "192.0.2.1:9"),
        own_address("[::]:0", "[2001:db8::1]:9"),
        details.trim()
    ))
}
