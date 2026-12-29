// Runs in KWin for each window action, since only KWin can move another app's window. It asks the
// launcher where the active window goes, which does the arithmetic; see windows.rs.

const LAUNCHER = "dev.dewet.launcher";

function ask(method, question, act) {
    callDBus(LAUNCHER, "/dev/dewet/launcher", LAUNCHER, method, JSON.stringify(question), answer => {
        if (answer) {
            act(JSON.parse(answer));
        }
    });
}

function place(window) {
    const question = {
        id: window.internalId.toString(),
        app: window.resourceClass,
        frame: window.frameGeometry,
        maximised: window.maximizeMode !== 0,
        full_screen: window.fullScreen,
        // Dialogs and palettes belong where their app put them.
        movable: window.normalWindow && window.moveable && !window.transient,
        displays: workspace.screens.map(screen => ({
            frame: screen.geometry,
            visible: workspace.clientArea(KWin.MaximizeArea, screen, workspace.currentDesktop),
        })),
    };
    ask("PlaceWindow", question, answer => {
        if (answer.visible) {
            keepWithin(window, answer.visible);
        }
        window.setMaximize(false, false);
        window.frameGeometry = answer.frame;
        if (answer.maximised) {
            window.setMaximize(true, true);
        }
    });
}

// Apps resize in their own time, and some not as small as asked, which would leave the window
// hanging off the display's edge.
function keepWithin(window, visible) {
    const settled = new QTimer();
    settled.singleShot = true;
    settled.interval = 150;
    settled.timeout.connect(() => {
        ask("KeepWithin", { frame: window.frameGeometry, visible }, frame => {
            window.frameGeometry = frame;
        });
    });
    window.frameGeometryChanged.connect(() => settled.start());
}

const isPanel = window => window.resourceClass === "launcher" && !window.moveable;

let placed = false;
function placeOnce(window) {
    if (window && !placed && !isPanel(window)) {
        placed = true;
        place(window);
    }
}

placeOnce(workspace.activeWindow);
// The launcher has hidden its panel, but KWin may still be giving the focus back.
workspace.windowActivated.connect(placeOnce);
