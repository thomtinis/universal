use crate::archives;
use crate::download::download;
use crate::tool::{ToolError, stop_if_cancelled};
use serde::Serialize;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;
use walkdir::WalkDir;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Globalization::{CP_OEMCP, MultiByteToWideChar};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const STATE_FILE: &str = "engines.json";
const CHECK_EVERY: Duration = Duration::from_millis(100);
const KEPT_MESSAGES: u64 = 1 << 20;

#[derive(Debug, Serialize)]
pub struct Engine {
    pub id: &'static str,
    pub name: &'static str,
    pub purpose: &'static str,
    pub version: &'static str,
    pub licence: &'static str,
    pub source: &'static str,
    pub program: &'static str,
    #[serde(skip)]
    pub url: &'static str,
    pub bytes: u64,
    #[serde(skip)]
    pub sha256: &'static str,
}

pub const ENGINES: &[Engine] = &[Engine {
    id: "ffmpeg",
    name: "FFmpeg",
    purpose: "Converts, edits and records video.",
    version: "9.1",
    licence: "LGPL 3.0",
    source: "https://github.com/BtbN/FFmpeg-Builds",
    program: "ffmpeg.exe",
    url: "https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-11-30-12-45/ffmpeg-n9.1-7-gb19b76de55-win64-lgpl-shared-9.1.zip",
    bytes: 82_792_900,
    sha256: "6a8af335105d39a89a4314b03d913e5e2d37a54301ba3c88e9d4a02b04fdced7",
}];

#[derive(Debug, Serialize)]
pub struct EngineState {
    #[serde(flatten)]
    engine: &'static Engine,
    path: Option<PathBuf>,
    downloaded: bool,
}

pub struct Engines {
    folder: PathBuf,
}

fn find_engine(id: &str) -> Result<&'static Engine, ToolError> {
    ENGINES
        .iter()
        .find(|engine| engine.id == id)
        .ok_or_else(|| ToolError::Settings("This engine is unknown".into()))
}

impl Engines {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    fn paths(&self) -> BTreeMap<String, PathBuf> {
        fs::read(self.folder.join(STATE_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save(&self, id: &str, path: Option<PathBuf>) -> Result<(), ToolError> {
        let mut paths = self.paths();
        match path {
            Some(path) => paths.insert(id.to_owned(), path),
            None => paths.remove(id),
        };
        let text = serde_json::to_vec(&paths).map_err(|_| ToolError::Crashed)?;
        let fresh = self.folder.join("engines.new");
        fs::write(&fresh, text)?;
        Ok(fs::rename(fresh, self.folder.join(STATE_FILE))?)
    }

    fn own_folder(&self, engine: &Engine) -> PathBuf {
        self.folder
            .join(format!("{}-{}", engine.id, engine.version))
    }

    pub fn list(&self) -> Vec<EngineState> {
        let paths = self.paths();
        ENGINES
            .iter()
            .map(|engine| {
                let path = paths.get(engine.id).filter(|path| path.is_file()).cloned();
                EngineState {
                    engine,
                    downloaded: path
                        .as_ref()
                        .is_some_and(|path| path.starts_with(self.own_folder(engine))),
                    path,
                }
            })
            .collect()
    }

    pub fn program(&self, id: &str) -> Result<PathBuf, ToolError> {
        let engine = find_engine(id)?;
        self.paths()
            .remove(id)
            .filter(|path| path.is_file())
            .ok_or_else(|| {
                ToolError::Settings(format!(
                    "This needs {}, which is not set up yet. Open the Store page and look under Engines",
                    engine.name
                ))
            })
    }

    pub fn choose(&self, id: &str, path: &Path) -> Result<(), ToolError> {
        let engine = find_engine(id)?;
        let name = path.file_name().unwrap_or_default();
        if !name.eq_ignore_ascii_case(engine.program) || !path.is_file() {
            return Err(ToolError::Settings(format!(
                "Choose the file {}",
                engine.program
            )));
        }
        self.save(id, Some(path.to_owned()))
    }

    pub fn install(
        &self,
        id: &str,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), ToolError> {
        let engine = find_engine(id)?;
        let archive = self.folder.join(format!("{id}.zip"));
        download(
            engine.url,
            engine.bytes,
            engine.sha256,
            &archive,
            cancel,
            progress,
        )?;
        let unpacked = archives::extract(&archive, "", None, &self.folder, cancel);
        fs::remove_file(&archive)?;
        let unpacked = unpacked?.folder;
        let target = self.own_folder(engine);
        if target.exists() {
            fs::remove_dir_all(&target)?;
        }
        fs::rename(unpacked, &target)?;
        let program = WalkDir::new(&target)
            .into_iter()
            .flatten()
            .find(|entry| entry.file_name() == engine.program)
            .ok_or_else(|| ToolError::Download(format!("{} is missing", engine.program)))?;
        self.save(id, Some(program.into_path()))
    }

    pub fn remove(&self, id: &str) -> Result<(), ToolError> {
        let target = self.own_folder(find_engine(id)?);
        self.save(id, None)?;
        if target.exists() {
            fs::remove_dir_all(target)?;
        }
        Ok(())
    }
}

struct Job(HANDLE);

impl Job {
    fn holding(child: &Child) -> windows::core::Result<Self> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            let job = Self(CreateJobObjectW(None, None)?);
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )?;
            AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle()))?;
            Ok(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub struct Finished {
    pub success: bool,
    pub messages: String,
}

fn decode_console(bytes: &[u8]) -> String {
    if let Ok(text) = str::from_utf8(bytes) {
        return text.into();
    }
    let mut wide = vec![0; bytes.len()];
    let written =
        unsafe { MultiByteToWideChar(CP_OEMCP, Default::default(), bytes, Some(&mut wide)) };
    match usize::try_from(written) {
        Ok(written) if written > 0 => String::from_utf16_lossy(&wide[..written]),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

pub fn run<S: AsRef<OsStr>>(
    program: &Path,
    folder: &Path,
    arguments: &[S],
    cancel: &AtomicBool,
    line: &mut dyn FnMut(&str),
) -> Result<Finished, ToolError> {
    let mut child = Command::new(program)
        .args(arguments)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| ToolError::Settings(format!("The engine could not start: {error}")))?;
    let job = Job::holding(&child);
    let (sender, lines) = mpsc::channel();
    let output = child.stdout.take();
    let errors = child.stderr.take();
    let messages = thread::spawn(move || {
        let mut kept = Vec::new();
        if let Some(mut errors) = errors {
            let _ = errors.by_ref().take(KEPT_MESSAGES).read_to_end(&mut kept);
            let _ = std::io::copy(&mut errors, &mut std::io::sink());
        }
        decode_console(&kept)
    });
    thread::spawn(move || {
        let Some(output) = output else { return };
        let mut output = BufReader::new(output);
        let mut bytes = Vec::new();
        while output
            .read_until(b'\n', &mut bytes)
            .is_ok_and(|read| read > 0)
        {
            if sender.send(decode_console(&bytes)).is_err() {
                return;
            }
            bytes.clear();
        }
    });
    loop {
        if let Err(error) = stop_if_cancelled(cancel) {
            child.kill()?;
            child.wait()?;
            return Err(error);
        }
        match lines.recv_timeout(CHECK_EVERY) {
            Ok(text) => line(text.trim_end()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => match child.try_wait()? {
                Some(status) => {
                    drop(job);
                    return Ok(Finished {
                        success: status.success(),
                        messages: messages.join().unwrap_or_default(),
                    });
                }
                None => thread::sleep(CHECK_EVERY),
            },
        }
    }
}
