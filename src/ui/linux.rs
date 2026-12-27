//! External Apps on Linux: TeamSpeak inside Arma's Proton prefix, and checks of everything the launcher needs from the system.

use std::path::Path;

use eframe::egui::{Align, Rect, Sense, Ui, WidgetInfo, WidgetType, pos2, vec2};

use super::{
    App,
    addons::{empty, panes},
    dialogs::{Confirm, Dialog},
    kit::{self, Font, rect},
};
use crate::{
    diagnostics::{self, HostDependency},
    model::{DiagnosticReport, DiagnosticStatus, RuntimeSetupResult, VoiceStatus},
    voice,
};

#[derive(Default)]
pub(super) struct State {
    snapshot: Option<Snapshot>,
    /// What is running now; one job at a time, as they share the prefix.
    busy: Option<&'static str>,
    failure: Option<Failure>,
}

struct Snapshot {
    voice: VoiceStatus,
    report: DiagnosticReport,
    tools: Vec<HostDependency>,
}

struct Failure {
    message: String,
    log: Option<String>,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self { message, log: None }
    }
}

pub(super) struct Event {
    /// `None` for a plain refresh.
    result: Option<Result<String, Failure>>,
    snapshot: Box<Snapshot>,
}

/// Changes to the Proton prefix. Each makes a restore point first.
#[derive(Clone, Copy)]
pub(super) enum Change {
    TeamSpeak,
    Repair,
}

impl Change {
    pub(super) fn question(self) -> (&'static str, &'static str) {
        match self {
            Self::TeamSpeak => (
                "Install TeamSpeak 3.6.2?",
                "Makes a restore point, then downloads and opens the official installer inside Arma's prefix.",
            ),
            Self::Repair => (
                "Repair the Windows runtimes?",
                "Installs VC140, Direct3D and audio files into Arma's prefix. A restore point is made first. This takes a few minutes.",
            ),
        }
    }
}

/// Packages that explain a failed check, shown with it instead of on their own.
fn tools_for(check: &str) -> &'static [&'static str] {
    match check {
        "arma" => &["steam"],
        "protontricks-launch" => &["protontricks"],
        "audio" => &["wireplumber", "pipewire-pulse"],
        _ => &[],
    }
}

struct Line {
    status: DiagnosticStatus,
    label: String,
    summary: String,
    detail: String,
}

/// Every check and missing package, problems first.
fn lines(snapshot: &Snapshot) -> Vec<Line> {
    let missing = |id: &str| {
        snapshot
            .tools
            .iter()
            .find(|tool| tool.id == id && !tool.installed)
    };
    let mut covered = Vec::new();
    let mut lines = Vec::new();
    for check in &snapshot.report.checks {
        let passed = matches!(check.status, DiagnosticStatus::Pass);
        let hints = tools_for(&check.id)
            .iter()
            .filter(|_| !passed)
            .filter_map(|id| missing(id))
            .map(|tool| {
                covered.push(tool.id.clone());
                tool.hint.as_str()
            })
            .collect::<Vec<_>>();
        lines.push(Line {
            status: check.status.clone(),
            label: check.label.clone(),
            summary: check.summary.clone(),
            detail: if hints.is_empty() {
                check.detail.clone()
            } else {
                hints.join(" ")
            },
        });
    }
    for tool in &snapshot.tools {
        if !tool.installed && !covered.contains(&tool.id) {
            lines.push(Line {
                status: DiagnosticStatus::Warning,
                label: tool.label.clone(),
                summary: "Not installed".into(),
                detail: format!("For {}. {}", tool.purpose, tool.hint),
            });
        }
    }
    lines.sort_by_key(|line| match line.status {
        DiagnosticStatus::Fail => 0,
        DiagnosticStatus::Warning => 1,
        DiagnosticStatus::Pass => 2,
    });
    lines
}

fn setup_result(result: Result<RuntimeSetupResult, String>) -> Result<String, Failure> {
    let result = result?;
    if result.success {
        return Ok("Prefix is ready. A restore point was saved.".into());
    }
    let failed = result.components.iter().filter(|item| !item.success);
    Err(Failure {
        message: failed
            .map(|item| format!("{}: {}", item.label, item.detail))
            .collect::<Vec<_>>()
            .join(" "),
        log: Some(result.log_file),
    })
}

fn block_on<T>(task: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::runtime::Runtime::new()
        .map_err(|error| error.to_string())?
        .block_on(task)
}

impl App {
    fn linux_job(
        &mut self,
        label: &'static str,
        job: impl FnOnce() -> Option<Result<String, Failure>> + Send + 'static,
    ) {
        if self.linux.busy.is_some() {
            return;
        }
        self.linux.busy = Some(label);
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            let result = job();
            let snapshot = Box::new(Snapshot {
                voice: voice::status(),
                report: diagnostics::report(),
                tools: diagnostics::host_dependencies(),
            });
            worker.send(super::Event::Linux(Event { result, snapshot }));
        });
    }

    pub(super) fn linux_event(&mut self, event: Event) {
        self.linux.busy = None;
        self.linux.snapshot = Some(*event.snapshot);
        match event.result {
            Some(Ok(message)) => {
                self.linux.failure = None;
                self.report(Ok(message));
            }
            Some(Err(failure)) => {
                self.report(Err(failure.message.clone()));
                self.linux.failure = Some(failure);
            }
            None => {}
        }
    }

    pub(super) fn linux_change(&mut self, change: Change) {
        match change {
            Change::Repair => self.linux_job("Installing Windows runtimes", || {
                Some(setup_result(block_on(voice::prepare_runtime())))
            }),
            Change::TeamSpeak => self.linux_job("Installing TeamSpeak", || {
                Some(
                    block_on(voice::install_teamspeak())
                        .map(|_| "TeamSpeak is installed".into())
                        .map_err(Failure::from),
                )
            }),
        }
    }

    fn start_teamspeak(&mut self) {
        self.linux_job("Starting TeamSpeak", || {
            Some(
                voice::launch_teamspeak()
                    .map(|_| "TeamSpeak is starting".into())
                    .map_err(Failure::from),
            )
        });
    }

    pub(super) fn linux_summary(&self) -> String {
        match &self.linux.snapshot {
            Some(snapshot) => {
                let state = match (
                    snapshot.voice.teamspeak_installed,
                    snapshot.voice.teamspeak_running,
                ) {
                    (_, true) => "running",
                    (true, false) => "off",
                    (false, false) => "not installed",
                };
                format!("TeamSpeak {state}")
            }
            None => "Checking your system".into(),
        }
    }

    pub(super) fn external_apps_screen(&mut self, ui: &mut Ui, body: Rect) {
        if self.linux.snapshot.is_none() {
            self.linux_job("Checking your system", || None);
        }
        let (top, shift) = (body.top(), body.right() - 1260.0);
        let idle = self.linux.busy.is_none();
        if let Some(busy) = self.linux.busy {
            kit::caption(ui, rect(20.0, top, 300.0, 36.0), busy, Align::Min);
            kit::progress(ui, rect(20.0, top + 30.0, 220.0, 3.0), None);
        }
        if kit::button("Check Again")
            .icon("refresh")
            .enabled(idle)
            .show(ui, rect(1134.0 + shift, top, 126.0, 36.0))
            .clicked()
        {
            self.linux.failure = None;
            self.linux_job("Checking your system", || None);
        }
        let area = Rect::from_min_max(pos2(body.left(), top + 52.0), body.max);
        let Some(snapshot) = self.linux.snapshot.take() else {
            kit::fill(ui, area, kit::colors().surface);
            empty(
                ui,
                area,
                "Checking your system",
                "Looking at Steam, Proton, TeamSpeak and audio.",
            );
            return;
        };
        if kit::button("Support Bundle")
            .enabled(idle)
            .show(ui, rect(996.0 + shift, top, 130.0, 36.0))
            .on_hover_text("Saves checks, logs and settings to Downloads, without passwords")
            .clicked()
        {
            self.linux_job("Collecting the support bundle", || {
                Some(
                    diagnostics::collect_support_bundle()
                        .map(|bundle| format!("Saved {}", bundle.archive))
                        .map_err(Failure::from),
                )
            });
        }
        let panel = rect(area.left(), area.top(), area.width(), 148.0);
        self.teamspeak_panel(ui, panel, &snapshot.voice);
        self.checks_view(
            ui,
            Rect::from_min_max(pos2(area.left(), panel.bottom() + 16.0), area.max),
            &snapshot,
        );
        self.linux.snapshot = Some(snapshot);
    }

    fn teamspeak_panel(&mut self, ui: &mut Ui, area: Rect, voice: &VoiceStatus) {
        kit::fill(ui, area, kit::colors().surface);
        let idle = self.linux.busy.is_none();
        let installed = voice.teamspeak_installed;
        let can_run = voice.prefix_initialized && voice.protontricks_launch_available;
        let (left, y) = (area.left() + 20.0, area.top());
        let width = area.width() - 40.0;
        kit::heading(ui, rect(left, y + 4.0, 200.0, 40.0), "TEAMSPEAK 3");
        let help = if !voice.prefix_initialized {
            "Start Arma 3 once from Steam and quit at the main menu, so Proton creates its prefix. Then check again."
        } else if !voice.protontricks_launch_available {
            "Install protontricks from your distribution first. The Flatpak version isn't enough, because protontricks-launch is needed too."
        } else if installed {
            "Start it from here, so it shares Arma's prefix. ACRE2 and TFAR add their own plugin when Arma runs. In TeamSpeak, turn off Gamepad and Joystick Hotkey Support."
        } else {
            "Installs into Arma's prefix, where ACRE2 and TFAR add their own plugin. Choose \"Install for all users\" and keep the default folder."
        };
        kit::paragraph(
            ui,
            rect(left, y + 44.0, width - 330.0, 34.0),
            help,
            kit::colors().secondary,
        );
        let button = kit::inset_right(
            rect(area.left(), y + 12.0, area.width(), 36.0),
            20.0,
            160.0,
            36.0,
        );
        if !installed {
            if kit::button("Install TeamSpeak")
                .primary()
                .enabled(idle && can_run)
                .show(ui, button)
                .clicked()
            {
                self.ask(Change::TeamSpeak);
            }
        } else {
            let label = if voice.teamspeak_running {
                "TeamSpeak Running"
            } else {
                "Start TeamSpeak"
            };
            if kit::button(label)
                .primary()
                .enabled(idle && can_run && !voice.teamspeak_running)
                .show(ui, button)
                .clicked()
            {
                self.start_teamspeak();
            }
            if kit::button("Reinstall")
                .enabled(idle && can_run && !voice.teamspeak_running)
                .show(
                    ui,
                    button
                        .translate(vec2(-116.0, 0.0))
                        .with_max_x(button.left() - 8.0),
                )
                .clicked()
            {
                self.ask(Change::TeamSpeak);
            }
        }
        self.failure_row(ui, rect(left, y + 80.0, width, 28.0));

        let on = voice.dark_theme_installed;
        if kit::checkbox(
            ui,
            rect(left, y + 118.0, 16.0, 16.0),
            "skin",
            "Dark TeamSpeak skin",
            on,
            idle && installed,
        ) {
            self.linux_job("Changing the TeamSpeak skin", move || {
                let result = if on {
                    voice::remove_dark_theme().map(|_| "Skin removed".into())
                } else {
                    voice::install_dark_theme().map(|_| {
                        "Skin added. Pick Stepoff Dark in TeamSpeak under Tools, Options, Design"
                            .into()
                    })
                };
                Some(result.map_err(Failure::from))
            });
        }
        kit::text(
            ui,
            rect(left + 26.0, y + 116.0, width - 26.0, 20.0),
            "Stepoff Dark skin (optional, changes colors only)",
            Font::Medium.id(12.0),
            kit::colors().secondary,
            Align::Min,
        );
    }

    /// The last failed job stays visible here after the footer notice is gone.
    fn failure_row(&mut self, ui: &Ui, area: Rect) {
        let Some(failure) = &self.linux.failure else {
            return;
        };
        let text = rect(area.left(), area.top(), area.width() - 110.0, area.height());
        kit::text(
            ui,
            text,
            &failure.message,
            Font::Medium.id(11.5),
            kit::colors().danger,
            Align::Min,
        );
        let log = failure.log.clone();
        if let Some(log) = log
            && kit::button("Open Log")
                .show(ui, kit::inset_right(area, 0.0, 96.0, 28.0))
                .clicked()
        {
            self.open_path(Path::new(&log));
        }
    }

    fn ask(&mut self, change: Change) {
        self.dialog = Some(Dialog::Confirm(Confirm::Linux(change)));
    }

    fn checks_view(&mut self, ui: &mut Ui, area: Rect, snapshot: &Snapshot) {
        let (left, right) = panes(area);
        kit::fill(ui, left, kit::colors().surface);
        kit::fill(ui, right, kit::colors().surface);
        let lines = lines(snapshot);
        let count = |wanted: fn(&DiagnosticStatus) -> bool| {
            lines.iter().filter(|line| wanted(&line.status)).count()
        };
        let head = |pane: Rect| rect(pane.left() + 20.0, pane.top(), pane.width() - 40.0, 44.0);
        kit::heading(ui, head(left), "SYSTEM CHECKS");
        kit::caption(
            ui,
            head(left),
            &format!(
                "{}  ·  {}  ·  {} passed",
                kit::count(count(|s| matches!(s, DiagnosticStatus::Fail)), "problem"),
                kit::count(count(|s| matches!(s, DiagnosticStatus::Warning)), "notice"),
                count(|s| matches!(s, DiagnosticStatus::Pass)),
            ),
            Align::Max,
        );
        let list = Rect::from_min_max(pos2(left.left(), left.top() + 44.0), left.max);
        kit::scroll(ui, list, "checks", |ui| {
            for line in &lines {
                let (row, response) = kit::row(ui, 56.0, Sense::hover());
                kit::row_background(ui, row, false, false, response.hovered());
                response.widget_info(|| {
                    WidgetInfo::labeled(
                        WidgetType::Label,
                        true,
                        format!("{}: {}", line.label, line.summary),
                    )
                });
                let color = match line.status {
                    DiagnosticStatus::Fail => kit::colors().danger,
                    DiagnosticStatus::Warning => kit::colors().accent,
                    DiagnosticStatus::Pass => kit::colors().text,
                };
                kit::dot(ui, pos2(row.left() + 24.0, row.top() + 19.0), 7.0, color);
                let (x, width) = (row.left() + 40.0, row.width() - 60.0);
                kit::text(
                    ui,
                    rect(x, row.top() + 9.0, width * 0.45, 20.0),
                    &line.label,
                    Font::Semi.id(12.5),
                    kit::colors().text,
                    Align::Min,
                );
                kit::text(
                    ui,
                    rect(x + width * 0.45, row.top() + 9.0, width * 0.55, 20.0),
                    &line.summary,
                    Font::Medium.id(11.5),
                    if matches!(line.status, DiagnosticStatus::Pass) {
                        kit::colors().secondary
                    } else {
                        color
                    },
                    Align::Max,
                );
                kit::text(
                    ui,
                    rect(x, row.top() + 29.0, width, 18.0),
                    &line.detail,
                    Font::Regular.id(11.0),
                    kit::colors().muted,
                    Align::Min,
                );
                if !line.detail.is_empty() {
                    response.on_hover_text(&line.detail);
                }
            }
        });

        kit::heading(ui, head(right), "FOLDERS, LOGS & REPAIRS");
        let foot = rect(
            right.left() + 20.0,
            right.bottom() - 58.0,
            right.width() - 40.0,
            44.0,
        );
        let list = Rect::from_min_max(
            pos2(right.left(), right.top() + 44.0),
            pos2(right.right(), foot.top() - 8.0),
        );
        let report = &snapshot.report;
        let mut open = None;
        kit::scroll(ui, list, "folders", |ui| {
            let folders = report
                .paths
                .iter()
                .map(|item| ("folder", item.label.as_str(), &item.path, item.available));
            let logs = report
                .logs
                .iter()
                .take(5)
                .map(|log| ("terminal", log.name.as_str(), &log.path, true));
            let backups = report
                .backups
                .iter()
                .take(4)
                .map(|backup| ("refresh", backup.name.as_str(), &backup.path, true));
            for (icon, label, path, available) in folders.chain(logs).chain(backups) {
                let (row, response) = kit::row(ui, 46.0, Sense::click());
                response.widget_info(|| {
                    WidgetInfo::labeled(WidgetType::Button, available, format!("Open {label}"))
                });
                kit::row_background(ui, row, false, false, available && response.hovered());
                kit::icon(
                    ui,
                    kit::inset(row, 20.0, 15.0, 15.0),
                    icon,
                    kit::colors().secondary,
                );
                let width = row.width() - 70.0;
                kit::text(
                    ui,
                    rect(row.left() + 48.0, row.top() + 5.0, width, 18.0),
                    label,
                    Font::Medium.id(12.0),
                    if available {
                        kit::colors().text
                    } else {
                        kit::colors().muted
                    },
                    Align::Min,
                );
                kit::text(
                    ui,
                    rect(row.left() + 48.0, row.top() + 23.0, width, 16.0),
                    if available { path } else { "Not created yet" },
                    Font::Mono.id(10.0),
                    kit::colors().muted,
                    Align::Min,
                );
                if available && response.on_hover_text(path).clicked() {
                    open = Some(path.clone());
                }
            }
        });
        if let Some(path) = open {
            self.open_path(Path::new(&path));
        }
        kit::text(
            ui,
            rect(foot.left(), foot.top() + 4.0, foot.width() - 120.0, 18.0),
            "Windows runtime repair",
            Font::Medium.id(12.0),
            kit::colors().text,
            Align::Min,
        );
        kit::text(
            ui,
            rect(foot.left(), foot.top() + 22.0, foot.width() - 120.0, 16.0),
            "Only when TeamSpeak or ACRE2 shows an error",
            Font::Regular.id(11.0),
            kit::colors().muted,
            Align::Min,
        );
        let voice = &snapshot.voice;
        if kit::button("Run Repair")
            .enabled(
                self.linux.busy.is_none()
                    && voice.prefix_initialized
                    && voice.protontricks_available,
            )
            .show(ui, kit::inset_right(foot, 0.0, 104.0, 32.0))
            .clicked()
        {
            self.ask(Change::Repair);
        }
    }
}
