use super::*;
use crate::updates::{Command, State, VERSION};

impl View<'_> {
    pub(super) fn updates(&mut self, ui: &Editor, b: Rect) {
        use State::*;
        self.c.tint(b, 0x030407, 165);
        let panel = rect(b.cx() - 271., b.cy() - 144., 542., 288.);
        self.c.border(panel, DIALOG, BORDER);
        let x = panel.x + 24.;
        let y = panel.y;
        let w = panel.w - 48.;
        let right = x + w;
        self.c.text(x, y + 33., "Updates", 19., true, WHITE);
        self.c.right(
            right - 42.,
            y + 33.,
            &format!("Installed  ·  {VERSION}"),
            13.,
            false,
            MUTED,
        );
        self.small(right - 8., y + 33., Icon::Close, Action::Close, MUTED);
        self.c.fill(rect(x, y + 62., w, 1.), BORDER);
        let (heading, description, ink) = match &ui.updates {
            Idle => (
                "Capture Studio for Windows".into(),
                "Check the latest stable release on GitHub.",
                WHITE,
            ),
            Checking => (
                "Checking for updates…".into(),
                "You can keep using Capture Studio.",
                ACCENT,
            ),
            Unpublished => (
                "Update channel unavailable".into(),
                "GitHub returned no stable release. Try checking again later.",
                WHITE,
            ),
            Current => (
                "You’re up to date".into(),
                "You have the latest version of Capture Studio.",
                MINT,
            ),
            Available(r) => (
                format!(
                    "Version {} is available  ·  {:.1} MB",
                    r.version,
                    r.size as f32 / 1e6
                ),
                "Download and verify the update. You choose when to restart.",
                ACCENT,
            ),
            Downloading => (
                "Downloading and verifying…".into(),
                "You can close this panel. The app will stay open.",
                ACCENT,
            ),
            Ready(r) => (
                format!("Version {} is ready", r.version),
                if ui.auto_updates {
                    "Installs when you close the app. You can also restart now."
                } else {
                    "Restart to install. Your previous app will stay in this folder."
                },
                MINT,
            ),
            Error(text) => ("Update stopped".into(), *text, RED),
        };
        self.c.text(x, y + 98., &heading, 17., true, ink);
        self.c
            .fit_text(rect(x, y + 116., w, 24.), description, 14., false, WHITE);
        self.c.fit_text(
            rect(x, y + 153., w, 23.),
            if !ui.error || ui.message.is_empty() {
                if ui.auto_updates {
                    "Automatic updates on  ·  Stable releases only  ·  Install on exit"
                } else {
                    "Backup copy  ·  Automatic updates are paused"
                }
            } else {
                &ui.message
            },
            13.,
            false,
            if ui.error { RED } else { MUTED },
        );
        let action = match ui.updates {
            Checking | Downloading => None,
            Available(_) => Some(("Download update", Command::Download)),
            Ready(_) => Some(("Install and restart", Command::Install)),
            _ => Some(("Get latest update", Command::Check)),
        };
        self.c.fill(rect(x, y + 200., w, 1.), BORDER);
        if let Some((label, command)) = action {
            self.button(
                rect(right - 182., y + 222., 182., 42.),
                None,
                label,
                Action::Update(command),
                true,
            );
        }
        self.button(
            rect(x, y + 222., 106., 42.),
            None,
            "Close",
            Action::Close,
            false,
        );
    }
}
