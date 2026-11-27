use std::fmt::Write;
use std::os::fd::OwnedFd;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::io::{self, Errno};
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};

use crate::error::{Error, IoContext, Result};
use crate::model::{Experiment, Fingerprint, Observation, Stream, Termination};
use crate::workspace::{Trial, observe_artifacts, stdin_file};

const CHECK_INTERVAL: Duration = Duration::from_millis(10);
const DRAIN_TIMEOUT: Duration = Duration::from_millis(250);

pub fn run(
    spec: &Experiment,
    trial: &Trial,
    input: &[u8],
    show_output: bool,
    interrupted: &AtomicBool,
) -> Result<Observation> {
    if interrupted.load(Ordering::Relaxed) {
        return Err(Error::Interrupted);
    }

    let stdin = if input.is_empty() {
        Stdio::null()
    } else {
        stdin_file(input)?.into()
    };
    let start = Instant::now();
    let child = Command::new(&spec.program)
        .args(&spec.args)
        .current_dir(&trial.cwd)
        .env_clear()
        .envs(&trial.env)
        .process_group(0)
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .at("launch executable", &spec.program)?;

    let mut process = ProcessGroup::new(child);
    let mut stdout = Capture::new(process.child.stdout.take().expect("piped stdout").into())?;
    let mut stderr = Capture::new(process.child.stderr.take().expect("piped stderr").into())?;
    let deadline = start + spec.timeout;
    let timed_out = loop {
        if interrupted.load(Ordering::Relaxed) {
            return Err(Error::Interrupted);
        }
        if process.exited()? {
            break false;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break true;
        }
        capture_step(&mut stdout, &mut stderr, spec.output_limit, remaining)?;
    };

    let exit = process.stop_and_reap()?;
    let elapsed = start.elapsed();
    let drain_deadline = Instant::now() + DRAIN_TIMEOUT;
    while stdout.pipe.is_some() || stderr.pipe.is_some() {
        if interrupted.load(Ordering::Relaxed) {
            return Err(Error::Interrupted);
        }
        let remaining = drain_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(Error::Invalid(
                "output pipes stayed open after process group cleanup".into(),
            ));
        }
        capture_step(&mut stdout, &mut stderr, spec.output_limit, remaining)?;
    }

    let termination = match (timed_out, exit.code(), exit.signal()) {
        (true, _, _) => Termination::Timeout,
        (false, Some(code), _) => Termination::Exit { code },
        (false, None, Some(signal)) => Termination::Signal { signal },
        _ => {
            return Err(Error::Invalid(
                "could not identify how the child terminated".into(),
            ));
        }
    };
    Ok(Observation {
        termination,
        duration_ms: elapsed.as_millis(),
        stdout: stdout.finish(show_output),
        stderr: stderr.finish(show_output),
        artifacts: observe_artifacts(trial.artifacts.as_ref(), &spec.artifacts)?,
    })
}

struct ProcessGroup {
    child: Child,
    pid: Pid,
    reaped: bool,
}

impl ProcessGroup {
    fn new(child: Child) -> Self {
        let pid = Pid::from_child(&child);
        Self {
            child,
            pid,
            reaped: false,
        }
    }

    fn exited(&self) -> Result<bool> {
        // Keep the leader waitable until the group is signalled so its ID cannot be reused.
        match waitid(
            WaitId::Pid(self.pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | WaitIdOptions::NOHANG,
        ) {
            Ok(status) => Ok(status.is_some()),
            Err(Errno::INTR) => Ok(false),
            Err(error) => Err(error).context("observe child termination"),
        }
    }

    fn stop_and_reap(&mut self) -> Result<ExitStatus> {
        match kill_process_group(self.pid, Signal::KILL) {
            Ok(()) | Err(Errno::SRCH) => (),
            Err(error) => return Err(error).context("terminate child process group"),
        }
        // Signal the direct child as well, in case it moved to a different group.
        self.child.kill().context("terminate direct child")?;
        let exit = self.child.wait().context("reap child process")?;
        self.reaped = true;
        Ok(exit)
    }
}

impl Drop for ProcessGroup {
    fn drop(&mut self) {
        if !self.reaped && self.stop_and_reap().is_err() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

struct Capture {
    pipe: Option<OwnedFd>,
    hash: blake3::Hasher,
    bytes: u64,
    preview: Vec<u8>,
}

impl Capture {
    fn new(pipe: OwnedFd) -> Result<Self> {
        let flags = fcntl_getfl(&pipe).context("read output pipe flags")?;
        fcntl_setfl(&pipe, flags | OFlags::NONBLOCK).context("set output pipe nonblocking")?;
        Ok(Self {
            pipe: Some(pipe),
            hash: blake3::Hasher::new(),
            bytes: 0,
            preview: Vec::new(),
        })
    }

    fn read(&mut self, limit: usize) -> Result<()> {
        let Some(pipe) = &self.pipe else {
            return Ok(());
        };
        let mut buffer = [0; 16 * 1024];
        // Bound each visit so a continuously busy stream cannot starve the deadline or the other stream.
        for _ in 0..4 {
            match io::read(pipe, &mut buffer) {
                Ok(0) => {
                    self.pipe = None;
                    break;
                }
                Ok(size) => {
                    self.bytes += size as u64;
                    self.hash.update(&buffer[..size]);
                    let retained = size.min(limit.saturating_sub(self.preview.len()));
                    self.preview.extend_from_slice(&buffer[..retained]);
                }
                Err(Errno::AGAIN | Errno::INTR) => break,
                Err(error) => return Err(error).context("read child output"),
            }
        }
        Ok(())
    }

    fn finish(self, show_output: bool) -> Stream {
        Stream {
            fingerprint: Fingerprint {
                bytes: self.bytes,
                blake3: self.hash.finalize().to_hex().to_string(),
            },
            truncated: self.bytes > self.preview.len() as u64,
            preview: show_output.then(|| escaped_bytes(&self.preview)),
        }
    }
}

fn capture_step(
    stdout: &mut Capture,
    stderr: &mut Capture,
    limit: usize,
    remaining: Duration,
) -> Result<()> {
    {
        let mut fds = Vec::with_capacity(2);
        for capture in [&*stdout, &*stderr] {
            if let Some(pipe) = &capture.pipe {
                fds.push(PollFd::new(pipe, PollFlags::IN));
            }
        }
        let wait = remaining.min(CHECK_INTERVAL);
        let timeout = rustix::event::Timespec {
            tv_sec: 0,
            tv_nsec: i64::from(wait.subsec_nanos()),
        };
        match poll(&mut fds, Some(&timeout)) {
            Ok(_) => (),
            Err(Errno::INTR) => return Ok(()),
            Err(error) => return Err(error).context("poll child output"),
        }
    }
    stdout.read(limit)?;
    stderr.read(limit)
}

pub fn escaped_bytes(bytes: &[u8]) -> String {
    let mut escaped = String::new();
    for part in bytes.utf8_chunks() {
        for ch in part.valid().chars() {
            escaped.extend(ch.escape_debug());
        }
        for byte in part.invalid() {
            write!(escaped, "\\x{byte:02x}").expect("write to string");
        }
    }
    escaped
}
