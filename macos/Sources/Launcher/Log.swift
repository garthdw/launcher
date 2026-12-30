import AppKit

/// Where the log goes when stderr is `/dev/null`.
let logPath = FileManager.default.homeDirectoryForCurrentUser.appending(path: "Library/Logs/launcher.log").path

/// Sends the log to `~/Library/Logs/launcher.log` when stderr is `/dev/null`, as it is for an app
/// opened by Finder, `open` or at login, then notes the launch there. Moving file descriptor 2
/// catches the Rust core's `log!` as well as `log`. A terminal, pipe or file on stderr is
/// left alone: whoever started the app is reading it there.
func startLog() {
    // A Rust binary ignores SIGPIPE at startup, and the core expects it to, but this one is Swift:
    // without this, logging to a pipe whose reader has gone (`just run | tee`) kills the app.
    signal(SIGPIPE, SIG_IGN)
    if stderrIsDiscarded() {
        // One older file keeps the log bounded without a logging framework.
        var rotateFailure: String?
        if let size = try? FileManager.default.attributesOfItem(atPath: logPath)[.size] as? Int,
           size > 1_000_000, rename(logPath, logPath + ".1") != 0 {
            rotateFailure = "can't rotate \(logPath): \(String(cString: strerror(errno)))"
        }
        let file = open(logPath, O_WRONLY | O_APPEND | O_CREAT, 0o600)
        // On failure there's nowhere to say so: stderr still goes nowhere.
        guard file >= 0 else { return }
        // Tighten logs created by earlier builds with 0o644.
        fchmod(file, 0o600)
        // With stderr closed, `open` returns descriptor 2 itself.
        if file != STDERR_FILENO {
            dup2(file, STDERR_FILENO)
            close(file)
        }
        if let rotateFailure { log(rotateFailure) }
    }
    let trusted = AXIsProcessTrusted() ? "granted" : "missing"
    log("launched \(Date.now.ISO8601Format()) from \(Bundle.main.bundlePath); Accessibility permission \(trusted)")
}

private func stderrIsDiscarded() -> Bool {
    var stderrStatus = stat()
    var null = stat()
    guard fstat(STDERR_FILENO, &stderrStatus) == 0 else { return true }
    return stat("/dev/null", &null) == 0
        && stderrStatus.st_mode & S_IFMT == S_IFCHR && stderrStatus.st_rdev == null.st_rdev
}
