use std::env;
use std::io;
use std::process::{Command, ExitCode, Stdio};
use std::thread;

fn run() -> io::Result<i32> {
    let program = env::current_exe()?.with_file_name("universal.exe");
    let mut child = Command::new(program)
        .arg("--cli")
        .args(env::args_os().skip(1))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let open = child.stdin.take();
    let mut problems = child.stderr.take().expect("piped");
    let copier = thread::spawn(move || io::copy(&mut problems, &mut io::stderr()));
    io::copy(&mut child.stdout.take().expect("piped"), &mut io::stdout())?;
    let status = child.wait()?;
    drop(open);
    let _ = copier.join();
    Ok(status.code().unwrap_or(1))
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(error) => {
            eprintln!("UNIVERSAL could not be started: {error}");
            ExitCode::FAILURE
        }
    }
}
