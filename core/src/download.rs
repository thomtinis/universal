use crate::folders::file_hash;
use crate::tool::{ToolError, stop_if_cancelled};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use ureq::Agent;
use ureq::http::StatusCode;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

const ANSWER_TIME: Duration = Duration::from_secs(20);
const LIST_TIME: Duration = Duration::from_secs(60);
const BODY_TIME: Duration = Duration::from_secs(30 * 60);
const BUFFER_BYTES: usize = 1 << 16;

fn failed(error: impl std::fmt::Display) -> ToolError {
    ToolError::Download(error.to_string())
}

fn agent(url: &str, body_time: Duration) -> Result<Agent, ToolError> {
    let local = url.starts_with("http://127.0.0.1:");
    if !local && !url.starts_with("https://") {
        return Err(failed("Only secure https addresses are allowed"));
    }
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Ok(Agent::config_builder()
        .https_only(!local)
        .user_agent("UNIVERSAL")
        .tls_config(tls)
        .timeout_resolve(Some(ANSWER_TIME))
        .timeout_connect(Some(ANSWER_TIME))
        .timeout_recv_response(Some(ANSWER_TIME))
        .timeout_recv_body(Some(body_time))
        .build()
        .into())
}

pub fn fetch(url: &str, limit: u64) -> Result<Vec<u8>, ToolError> {
    let mut response = agent(url, LIST_TIME)?.get(url).call().map_err(failed)?;
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(failed)
}

pub fn download(
    url: &str,
    bytes: u64,
    sha256: &str,
    target: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<(), ToolError> {
    let mut part = target.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let have = fs::metadata(&part).map_or(0, |found| found.len());
    if have < bytes {
        receive(url, bytes, &part, have, cancel, progress)?;
    }
    if fs::metadata(&part)?.len() != bytes || file_hash(&part, "SHA-256")? != sha256 {
        fs::remove_file(&part)?;
        return Err(failed(
            "The file does not match its checksum, so it was deleted",
        ));
    }
    Ok(fs::rename(part, target)?)
}

fn receive(
    url: &str,
    bytes: u64,
    part: &Path,
    have: u64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<(), ToolError> {
    let mut request = agent(url, BODY_TIME)?.get(url);
    if have > 0 {
        request = request.header("Range", format!("bytes={have}-"));
    }
    let mut response = request.call().map_err(failed)?;
    let continues = response.status() == StatusCode::PARTIAL_CONTENT
        && response
            .headers()
            .get("content-range")
            .and_then(|range| range.to_str().ok())
            .is_some_and(|range| range.starts_with(&format!("bytes {have}-")));
    if have > 0 && !continues && response.status() != StatusCode::OK {
        return Err(failed("The server cannot continue this download"));
    }
    let mut file = File::options()
        .create(true)
        .write(true)
        .append(continues)
        .truncate(!continues)
        .open(part)?;
    let mut done = if continues { have } else { 0 };
    let mut reader = response.body_mut().as_reader();
    let mut buffer = vec![0; BUFFER_BYTES];
    loop {
        stop_if_cancelled(cancel)?;
        let length = reader.read(&mut buffer).map_err(failed)?;
        if length == 0 {
            break;
        }
        done += length as u64;
        if done > bytes {
            drop(file);
            fs::remove_file(part)?;
            return Err(failed("The file is larger than announced"));
        }
        file.write_all(&buffer[..length])?;
        progress(done);
    }
    if done < bytes {
        return Err(failed("The connection ended early. Try again to continue"));
    }
    Ok(file.flush()?)
}
