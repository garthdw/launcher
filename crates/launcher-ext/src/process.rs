//! Spawning, cancelling, and communicating with external plugin processes.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use launcher_core::log;
use zeroize::Zeroizing;

use crate::protocol::{Request, Response, parse_response_line};

const LOGIN_PATH_TIMEOUT: Duration = Duration::from_secs(3);

/// Cooperative cancellation token shared between the UI thread and an in-flight plugin request.
#[derive(Clone, Default)]
pub struct Cancel(Arc<Mutex<CancelState>>);

#[derive(Default)]
struct CancelState {
    cancelled: bool,
    next_id: u64,
    callbacks: HashMap<u64, Box<dyn FnOnce() + Send>>,
}

/// Unregisters a `Cancel` callback when dropped so completed requests don't retain closures.
pub struct CancelGuard {
    cancel: Cancel,
    id: u64,
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        let mut state = lock(&self.cancel.0);
        state.callbacks.remove(&self.id);
    }
}

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_cancelled(&self) -> bool {
        lock(&self.0).cancelled
    }

    pub fn cancel(&self) {
        let callbacks: Vec<Box<dyn FnOnce() + Send>> = {
            let mut state = lock(&self.0);
            if state.cancelled {
                return;
            }
            state.cancelled = true;
            state
                .callbacks
                .drain()
                .map(|(_, callback)| callback)
                .collect()
        };
        for callback in callbacks {
            callback();
        }
    }

    pub fn on_cancel(&self, callback: impl FnOnce() + Send + 'static) -> CancelGuard {
        let mut state = lock(&self.0);
        if state.cancelled {
            drop(state);
            callback();
            return CancelGuard {
                cancel: self.clone(),
                id: 0,
            };
        }
        state.next_id += 1;
        let id = state.next_id;
        state.callbacks.insert(id, Box::new(callback));
        CancelGuard {
            cancel: self.clone(),
            id,
        }
    }
}

/// Resolves the user's login-shell `PATH` once, falling back to the process's `PATH`.
pub fn resolve_login_path() -> OsString {
    let fallback = std::env::var_os("PATH").unwrap_or_default();
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| OsString::from("/bin/sh"));
    let mut child = match Command::new(&shell)
        .args(["-l", "-c", "printf '%s' \"$PATH\""])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            log!(
                "can't run login shell {} to resolve PATH: {error}",
                Path::new(&shell).display()
            );
            return fallback;
        }
    };
    let group = pid_to_pgid(child.id());
    let Some(mut stdout) = child.stdout.take() else {
        kill_group(group);
        reap(child);
        return fallback;
    };
    let (sender, receiver) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("launcher-ext path".into())
        .spawn(move || {
            let mut buffer = Vec::new();
            let result = stdout.read_to_end(&mut buffer).map(|_| buffer);
            let _send_failed = sender.send(result);
        });
    if let Err(error) = spawned {
        log!("can't read login shell PATH: {error}");
        kill_group(group);
        reap(child);
        return fallback;
    }
    match receiver.recv_timeout(LOGIN_PATH_TIMEOUT) {
        Ok(Ok(bytes)) if !bytes.is_empty() => {
            reap(child);
            if let Ok(text) = String::from_utf8(bytes) {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    return OsString::from(trimmed);
                }
            }
            fallback
        }
        Ok(Ok(_)) => {
            reap(child);
            fallback
        }
        Ok(Err(error)) => {
            log!("failed reading login shell PATH: {error}");
            kill_group(group);
            reap(child);
            fallback
        }
        Err(_) => {
            log!("login shell timed out resolving PATH");
            kill_group(group);
            reap(child);
            fallback
        }
    }
}

/// Finds `exec` in `plugin_dir` first, then as a path if it contains `/`, then on `path_env`.
pub fn find_executable(exec: &str, plugin_dir: &Path, path_env: &OsStr) -> Option<PathBuf> {
    let in_plugin = plugin_dir.join(exec);
    if is_executable_file(&in_plugin) {
        return Some(in_plugin);
    }
    let as_path = Path::new(exec);
    if exec.contains('/') {
        return is_executable_file(as_path).then(|| as_path.to_path_buf());
    }
    find_on_path(exec, path_env)
}

/// Whether every command in `requires` exists as an executable on `path_env`.
pub fn has_all_requires(requires: &[String], path_env: &OsStr) -> bool {
    requires
        .iter()
        .all(|binary| find_on_path(binary, path_env).is_some())
}

fn find_on_path(binary: &str, path_env: &OsStr) -> Option<PathBuf> {
    for directory in std::env::split_paths(path_env) {
        let candidate = directory.join(binary);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    metadata.is_file() && (metadata.permissions().mode() & 0o111 != 0)
}

/// Runs a oneshot plugin executable for a single request: hands each partial answer to
/// `partial` and returns the last. `timeout` bounds the wait for each answer.
pub fn call_oneshot(
    executable: &Path,
    plugin_dir: &Path,
    path_env: &OsStr,
    request: &Request,
    timeout: Duration,
    cancel: &Cancel,
    partial: &mut dyn FnMut(Response),
) -> Result<Response, String> {
    if cancel.is_cancelled() {
        return Err("Cancelled".into());
    }
    let payload = encode_request(request)?;
    let mut stderr =
        tempfile::tempfile().map_err(|error| format!("create temp stderr: {error}"))?;
    let stderr_for_child = stderr
        .try_clone()
        .map_err(|error| format!("clone temp stderr: {error}"))?;

    let mut child = Command::new(executable)
        .current_dir(plugin_dir)
        .env("PATH", path_env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr_for_child)
        .process_group(0)
        .spawn()
        .map_err(|error| format!("can't start {}: {error}", executable.display()))?;

    let group = pid_to_pgid(child.id());
    if let Some(mut stdin) = child.stdin.take()
        && let Err(error) = stdin.write_all(&payload)
    {
        kill_group(group);
        reap(child);
        return Err(format!("can't write request: {error}"));
    }

    let Some(stdout) = child.stdout.take() else {
        kill_group(group);
        reap(child);
        return Err("plugin has no stdout".into());
    };

    let (sender, receiver) = mpsc::channel::<OneshotEvent>();
    let cancel_sender = sender.clone();
    let _guard = cancel.on_cancel(move || {
        kill_group(group);
        let _send_failed = cancel_sender.send(OneshotEvent::Cancelled);
    });

    let expected_id = request.id;
    let reader = thread::Builder::new()
        .name("launcher-ext oneshot".into())
        .spawn(move || {
            read_answers(stdout, expected_id, &sender);
            let _send_failed = sender.send(OneshotEvent::Ended);
        });
    if let Err(error) = reader {
        kill_group(group);
        reap(child);
        return Err(format!("can't read plugin output: {error}"));
    }

    loop {
        match receiver.recv_timeout(timeout) {
            Ok(OneshotEvent::Answer(response)) if response.partial => partial(*response),
            Ok(OneshotEvent::Answer(response)) => {
                reap(child);
                return Ok(*response);
            }
            Ok(OneshotEvent::Ended) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                let status = child.wait().ok();
                return Err(no_answer_message(status, &mut stderr));
            }
            Ok(OneshotEvent::Cancelled) => {
                kill_group(group);
                reap(child);
                return Err("Cancelled".into());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                kill_group(group);
                reap(child);
                return Err(format!("Timed out after {} ms", timeout.as_millis()));
            }
        }
    }
}

enum OneshotEvent {
    Answer(Box<Response>),
    /// Its output closed before the last answer.
    Ended,
    Cancelled,
}

/// Sends each answer to request `expected_id` until the last, which isn't partial.
fn read_answers(stdout: ChildStdout, expected_id: u64, sender: &mpsc::Sender<OneshotEvent>) {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {
                if let Some(response) = parse_response_line(&line)
                    && response.id == expected_id
                {
                    let last = !response.partial;
                    if sender
                        .send(OneshotEvent::Answer(Box::new(response)))
                        .is_err()
                        || last
                    {
                        return;
                    }
                }
            }
        }
    }
}

type PendingMap = Arc<Mutex<HashMap<u64, mpsc::Sender<Result<Response, String>>>>>;

struct RunningProcess {
    group: libc::pid_t,
    stdin: ChildStdin,
    pending: PendingMap,
}

/// Manages a lazily-started persistent plugin process, multiplexing requests by `id`.
#[derive(Default)]
pub struct PersistentRunner {
    slot: Arc<Mutex<Option<RunningProcess>>>,
}

impl Drop for PersistentRunner {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl PersistentRunner {
    pub fn shutdown(&self) {
        let mut slot = lock(&self.slot);
        if let Some(running) = slot.take() {
            // Closing stdin lets a well-behaved plugin exit cleanly before we signal its group.
            drop(running.stdin);
            kill_group(running.group);
        }
    }

    /// Sends `request`: hands each partial answer to `partial` and returns the last. `timeout`
    /// bounds the wait for each answer.
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors `call_oneshot`, which `send` picks between"
    )]
    pub fn call(
        &self,
        executable: &Path,
        plugin_dir: &Path,
        path_env: &OsStr,
        request: &Request,
        timeout: Duration,
        cancel: &Cancel,
        partial: &mut dyn FnMut(Response),
    ) -> Result<Response, String> {
        if cancel.is_cancelled() {
            return Err("Cancelled".into());
        }
        let payload = encode_request(request)?;
        let (sender, receiver) = mpsc::channel();
        {
            let mut slot = lock(&self.slot);
            let running = match slot.as_mut() {
                Some(running) => running,
                None => {
                    let started =
                        start_persistent(executable, plugin_dir, path_env, self.slot.clone())?;
                    slot.insert(started)
                }
            };
            lock(&running.pending).insert(request.id, sender.clone());
            if let Err(error) = running.stdin.write_all(&payload) {
                lock(&running.pending).remove(&request.id);
                return Err(format!("can't send request to plugin: {error}"));
            }
        }

        let cancel_sender = sender;
        let _guard = cancel.on_cancel(move || {
            let _send_failed = cancel_sender.send(Err("Cancelled".into()));
        });

        loop {
            match receiver.recv_timeout(timeout) {
                Ok(_) if cancel.is_cancelled() => {
                    self.give_up(request.id);
                    return Err("Cancelled".into());
                }
                Ok(Ok(response)) if response.partial => partial(response),
                Ok(result) => return result,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    self.give_up(request.id);
                    return Err(format!("Timed out after {} ms", timeout.as_millis()));
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("Plugin exited without answering".into());
                }
            }
        }
    }

    fn give_up(&self, id: u64) {
        let mut slot = lock(&self.slot);
        let Some(running) = slot.as_mut() else {
            return;
        };
        lock(&running.pending).remove(&id);
        if let Ok(line) = encode_request(&Request::cancel(id))
            && let Err(error) = running.stdin.write_all(&line)
        {
            log!("can't send cancel to persistent plugin: {error}");
        }
    }
}

fn start_persistent(
    executable: &Path,
    plugin_dir: &Path,
    path_env: &OsStr,
    slot: Arc<Mutex<Option<RunningProcess>>>,
) -> Result<RunningProcess, String> {
    let mut stderr =
        tempfile::tempfile().map_err(|error| format!("create temp stderr: {error}"))?;
    let stderr_for_child = stderr
        .try_clone()
        .map_err(|error| format!("clone temp stderr: {error}"))?;

    let mut child = Command::new(executable)
        .current_dir(plugin_dir)
        .env("PATH", path_env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr_for_child)
        .process_group(0)
        .spawn()
        .map_err(|error| format!("can't start {}: {error}", executable.display()))?;

    let group = pid_to_pgid(child.id());
    let Some(stdin) = child.stdin.take() else {
        kill_group(group);
        reap(child);
        return Err("plugin has no stdin".into());
    };
    let Some(stdout) = child.stdout.take() else {
        kill_group(group);
        reap(child);
        return Err("plugin has no stdout".into());
    };

    let pending = PendingMap::default();

    let route_pending = pending.clone();
    if let Err(error) = thread::Builder::new()
        .name("launcher-ext stdout".into())
        .spawn(move || route_answers(stdout, &route_pending))
    {
        kill_group(group);
        reap(child);
        return Err(format!("can't spawn stdout reader: {error}"));
    }

    let wait_pending = pending.clone();
    if let Err(error) = thread::Builder::new()
        .name("launcher-ext wait".into())
        .spawn(move || {
            let status = child.wait().ok();
            {
                let mut guard = lock(&slot);
                if guard.as_ref().is_some_and(|running| running.group == group) {
                    *guard = None;
                }
            }
            kill_group(group);
            let message = no_answer_message(status, &mut stderr);
            let callers: Vec<_> = lock(&wait_pending).drain().collect();
            for (_, caller) in callers {
                let _send_failed = caller.send(Err(message.clone()));
            }
        })
    {
        kill_group(group);
        return Err(format!("can't spawn process waiter: {error}"));
    }

    Ok(RunningProcess {
        group,
        stdin,
        pending,
    })
}

fn route_answers(stdout: ChildStdout, pending: &PendingMap) {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {
                if let Some(response) = parse_response_line(&line) {
                    let caller = if response.partial {
                        lock(pending).get(&response.id).cloned()
                    } else {
                        lock(pending).remove(&response.id)
                    };
                    if let Some(caller) = caller {
                        let _send_failed = caller.send(Ok(response));
                    }
                }
            }
        }
    }
}

fn encode_request(request: &Request) -> Result<Zeroizing<Vec<u8>>, String> {
    let mut bytes = Zeroizing::new(
        serde_json::to_vec(request).map_err(|error| format!("can't encode request: {error}"))?,
    );
    bytes.push(b'\n');
    Ok(bytes)
}

fn no_answer_message(status: Option<ExitStatus>, stderr: &mut File) -> String {
    if let Some(line) = last_stderr_line(stderr) {
        return line;
    }
    match status {
        Some(status) => format!("Plugin exited ({status}) without answering"),
        None => "Plugin exited without answering".into(),
    }
}

fn last_stderr_line(stderr: &mut File) -> Option<String> {
    stderr.seek(SeekFrom::Start(0)).ok()?;
    let mut text = String::new();
    stderr.read_to_string(&mut text).ok()?;
    text.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

fn pid_to_pgid(pid: u32) -> libc::pid_t {
    libc::pid_t::try_from(pid).unwrap_or(0)
}

fn kill_group(group: libc::pid_t) {
    if group > 0 {
        // SAFETY: `group` is a positive process group id created by `.process_group(0)`.
        unsafe {
            libc::kill(-group, libc::SIGTERM);
        }
    }
}

fn reap(mut child: Child) {
    if let Err(error) = child.wait() {
        log!("failed waiting on external plugin child: {error}");
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
