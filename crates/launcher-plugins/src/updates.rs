//! Looks for plugin updates every three hours, in a process of its own so that fetching the
//! registry's index leaves nothing in the launcher's memory.

use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use launcher_core::{ResultsChanged, log};
use launcher_marketplace::{Checked, Marketplace};

/// How long to wait after a check, which may have failed, before the next.
const RETRY: Duration = Duration::from_secs(60 * 60);

#[derive(Default)]
pub struct UpdateCheck {
    started: Option<Instant>,
    /// Whether a check is done that `take_finished` hasn't said so of.
    finished: Arc<AtomicBool>,
}

impl UpdateCheck {
    /// Whether a check was done since this was last asked, which may have turned plugins off.
    pub fn take_finished(&self) -> bool {
        self.finished.swap(false, Ordering::Relaxed)
    }

    /// What the last check found. Starts another when one is due, which calls `results_changed`
    /// once it's done.
    pub fn last(
        &mut self,
        marketplace: &Marketplace,
        results_changed: &ResultsChanged,
    ) -> Option<Checked> {
        let last = marketplace.last_check();
        if self
            .started
            .is_none_or(|started| started.elapsed() >= RETRY)
            && marketplace.check_due(last.as_ref())
        {
            self.started = Some(Instant::now());
            let results_changed = results_changed.clone();
            let finished = self.finished.clone();
            let started = thread::Builder::new()
                .name("plugin updates".into())
                .spawn(move || match check() {
                    // A check that failed has said why in the log, which it shares.
                    Ok(true) => {
                        finished.store(true, Ordering::Relaxed);
                        results_changed();
                    }
                    Ok(false) => {}
                    Err(error) => log!("can't check for plugin updates: {error}"),
                });
            if let Err(error) = started {
                log!("can't check for plugin updates: {error}");
            }
        }
        last
    }
}

fn check() -> std::io::Result<bool> {
    let done = Command::new(std::env::current_exe()?)
        .args(["plugin", "outdated"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()?;
    Ok(done.success())
}
