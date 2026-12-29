//! Moves other apps' windows, which on Wayland only the compositor can: a script run in KWin
//! (`windows.js`) sends the active window here, and puts it where `launcher_window` says.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use dbus::blocking::Connection;
use launcher_core::{BUNDLE_IDENTIFIER, log};
use launcher_window::{Display, Rect, WindowAction, moved_within, restore_placement};
use serde::{Deserialize, Serialize};

use crate::bus::{TIMEOUT, answer, connect, describe, has_owner};

const KWIN: &str = "org.kde.KWin";
/// How long the script stays in KWin: enough for an app to resize its window.
const SCRIPT_LIFE: Duration = Duration::from_secs(1);

pub struct Windows {
    state: Arc<Mutex<State>>,
    script: PathBuf,
}

#[derive(Default)]
struct State {
    /// Actions whose script hasn't asked yet, in the order pressed.
    pending: VecDeque<WindowAction>,
    /// Each window before its first layout or display move since the last restore, by KWin's id.
    originals: HashMap<String, Original>,
}

struct Original {
    frame: Rect,
    maximised: bool,
    displays: Vec<Display>,
}

/// What the script says of the active window.
#[derive(Deserialize)]
struct Window {
    id: String,
    app: String,
    frame: Frame,
    maximised: bool,
    full_screen: bool,
    movable: bool,
    displays: Vec<Screen>,
}

#[derive(Deserialize)]
struct Screen {
    frame: Frame,
    visible: Frame,
}

/// Where the script puts it.
#[derive(Debug, PartialEq, Serialize)]
struct Answer {
    frame: Frame,
    maximised: bool,
    /// What to keep it within; none when it goes back to exactly where it was.
    visible: Option<Frame>,
}

#[derive(Deserialize)]
struct Settled {
    frame: Frame,
    visible: Frame,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
struct Frame {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl From<Frame> for Rect {
    fn from(frame: Frame) -> Self {
        let Frame {
            x,
            y,
            width,
            height,
        } = frame;
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

impl From<Rect> for Frame {
    fn from(rect: Rect) -> Self {
        let Rect {
            x,
            y,
            width,
            height,
        } = rect;
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// Whether the desktop lets the launcher move other apps' windows, as only KDE's does.
pub fn can_move(connection: &Connection) -> bool {
    has_owner(connection, KWIN)
}

impl Windows {
    /// `None` where no app may move another's windows. The script
    /// asks on `listening`, once `listen` takes it.
    pub fn new(listening: &Connection) -> Option<Self> {
        if !can_move(listening) {
            return None;
        }
        let script = runtime_folder()?.join(format!("{BUNDLE_IDENTIFIER}.windows.js"));
        if let Err(error) = std::fs::write(&script, include_str!("windows.js")) {
            log!(
                "can't write {}, so windows won't move: {error}",
                script.display()
            );
            return None;
        }
        let state = Arc::new(Mutex::new(State::default()));
        answer(listening, "PlaceWindow", {
            let state = state.clone();
            move |window| {
                let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                state.place(window)
            }
        });
        answer(listening, "KeepWithin", |settled: Settled| {
            let frame = Rect::from(settled.frame);
            let within = moved_within(frame, settled.visible.into());
            (within != frame).then(|| Frame::from(within))
        });
        Some(Self { state, script })
    }

    /// Lays out the active window, or the one KWin activates next when that's the panel.
    pub fn perform(&self, action: WindowAction) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.pending.push_back(action);
        drop(state);
        let state = self.state.clone();
        let script = self.script.clone();
        std::thread::spawn(move || {
            if let Err(problem) = run(&script.display().to_string()) {
                log!("KWin can't move windows: {problem}");
                let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                state.pending.pop_back();
            }
        });
    }
}

fn runtime_folder() -> Option<PathBuf> {
    let folder = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    if folder.is_none() {
        log!("no XDG_RUNTIME_DIR, so windows won't move");
    }
    folder
}

/// Runs the script at `path` in KWin for as long as it needs.
fn run(path: &str) -> Result<(), String> {
    static RUNS: AtomicUsize = AtomicUsize::new(0);
    // KWin runs one script of a name at a time.
    let name = format!(
        "{BUNDLE_IDENTIFIER}.{}",
        RUNS.fetch_add(1, Ordering::Relaxed)
    );
    let connection = connect()?;
    let scripting = connection.with_proxy(KWIN, "/Scripting", TIMEOUT);
    let _number: (i32,) = scripting
        .method_call("org.kde.kwin.Scripting", "loadScript", (path, &name))
        .map_err(|error| describe(&error))?;
    // Starts every script not yet running. Starting this one by its number can reach another, as
    // KWin gives out the numbers of scripts still loaded.
    let ran: Result<(), _> = scripting.method_call("org.kde.kwin.Scripting", "start", ());
    if ran.is_ok() {
        std::thread::sleep(SCRIPT_LIFE);
    }
    let unloaded: Result<(bool,), _> =
        scripting.method_call("org.kde.kwin.Scripting", "unloadScript", (&name,));
    ran.and(unloaded.map(|_| ()))
        .map_err(|error| describe(&error))
}

impl State {
    /// Where the next pending action puts `window`; `None` to leave it alone.
    fn place(&mut self, window: Window) -> Option<Answer> {
        let action = self.pending.pop_front()?;
        if window.full_screen {
            log!("leaving {}'s full-screen window alone", window.app);
            return None;
        }
        if !window.movable {
            log!("{}'s active window isn't one to move", window.app);
            return None;
        }
        let frame = Rect::from(window.frame);
        let displays: Vec<Display> = window
            .displays
            .iter()
            .map(|screen| Display {
                frame: screen.frame.into(),
                visible: screen.visible.into(),
            })
            .collect();
        if action == WindowAction::Restore {
            let original = self.originals.remove(&window.id)?;
            let fitted = restore_placement(original.frame, &original.displays, frame, &displays);
            return Some(Answer {
                frame: fitted.map_or(original.frame, |fitted| fitted.frame).into(),
                maximised: original.maximised,
                visible: fitted.map(|fitted| fitted.visible.into()),
            });
        }
        let placement = action.place(frame, &displays)?;
        self.originals.entry(window.id).or_insert(Original {
            frame,
            maximised: window.maximised,
            displays,
        });
        let moves_display = matches!(
            action,
            WindowAction::NextDisplay | WindowAction::PreviousDisplay
        );
        Some(Answer {
            frame: placement.frame.into(),
            // KWin's own state, so the window looks and behaves as maximised windows do.
            maximised: action == WindowAction::Maximise || moves_display && window.maximised,
            visible: Some(placement.visible.into()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
        Frame {
            x,
            y,
            width,
            height,
        }
    }

    const START: Frame = frame(100.0, 100.0, 500.0, 400.0);

    /// On two displays side by side, each with a panel 40 high at the bottom.
    fn window(at: Frame) -> Window {
        Window {
            id: "{1}".into(),
            app: "org.kde.kate".into(),
            frame: at,
            maximised: false,
            full_screen: false,
            movable: true,
            displays: [0.0, 1000.0]
                .map(|x| Screen {
                    frame: frame(x, 0.0, 1000.0, 800.0),
                    visible: frame(x, 0.0, 1000.0, 760.0),
                })
                .into(),
        }
    }

    fn after(state: &mut State, action: WindowAction, window: Window) -> Option<Answer> {
        state.pending.push_back(action);
        state.place(window)
    }

    #[test]
    fn restoring_returns_to_before_the_first_layout() {
        let mut state = State::default();
        let left = after(&mut state, WindowAction::LeftHalf, window(START));
        let left = left.map(|answer| answer.frame);
        assert_eq!(left, Some(frame(0.0, 0.0, 500.0, 760.0)));
        let moved = window(frame(0.0, 0.0, 500.0, 760.0));
        let next = after(&mut state, WindowAction::NextDisplay, moved);
        assert_eq!(
            next.map(|answer| answer.frame),
            Some(frame(1000.0, 0.0, 500.0, 760.0))
        );
        let restore = |state: &mut State| {
            let moved = window(frame(1000.0, 0.0, 500.0, 760.0));
            after(state, WindowAction::Restore, moved)
        };
        assert_eq!(
            restore(&mut state),
            Some(Answer {
                frame: START,
                maximised: false,
                visible: None,
            })
        );
        assert_eq!(restore(&mut state), None, "it's back already");
    }

    #[test]
    fn a_maximised_window_stays_so_on_another_display_and_when_restored() {
        let mut state = State::default();
        let maximised = |at| Window {
            maximised: true,
            ..window(at)
        };
        let whole = frame(0.0, 0.0, 1000.0, 760.0);
        let next = after(&mut state, WindowAction::NextDisplay, maximised(whole));
        assert_eq!(
            next.map(|answer| (answer.frame, answer.maximised)),
            Some((frame(1000.0, 0.0, 1000.0, 760.0), true))
        );
        let half = after(&mut state, WindowAction::LeftHalf, maximised(whole));
        assert_eq!(half.map(|answer| answer.maximised), Some(false));
        let restored = after(&mut state, WindowAction::Restore, window(START));
        assert_eq!(
            restored.map(|answer| (answer.frame, answer.maximised)),
            Some((whole, true))
        );
    }

    #[test]
    fn full_screen_windows_and_dialogs_stay_put() {
        let mut state = State::default();
        let full_screen = Window {
            full_screen: true,
            ..window(START)
        };
        let dialog = Window {
            movable: false,
            ..window(START)
        };
        assert_eq!(after(&mut state, WindowAction::LeftHalf, full_screen), None);
        assert_eq!(after(&mut state, WindowAction::LeftHalf, dialog), None);
        assert!(state.pending.is_empty() && state.originals.is_empty());
    }

    #[test]
    fn kwins_question_is_read() -> Result<(), serde_json::Error> {
        // Its frames have more than the four numbers.
        let rect = r#"{"x":1,"y":2,"width":3,"height":4,"left":1,"top":2,"right":4,"bottom":6}"#;
        let window: Window = serde_json::from_str(&format!(
            r#"{{"id":"{{1}}","app":"kate","frame":{rect},"maximised":false,"full_screen":false,
                "movable":true,"displays":[{{"frame":{rect},"visible":{rect}}}]}}"#
        ))?;
        assert_eq!(window.frame, frame(1.0, 2.0, 3.0, 4.0));
        Ok(())
    }
}
