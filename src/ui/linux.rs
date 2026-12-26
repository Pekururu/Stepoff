//! External Apps on Linux: TeamSpeak and radio setup inside Arma's Proton
//! prefix, and checks of everything the launcher needs from the system.

use std::path::Path;

use eframe::egui::{Align, Rect, Sense, Ui, WidgetInfo, WidgetType, pos2};

use super::{
    App, Screen,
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
    show_checks: bool,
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
    Prepare,
    TeamSpeak,
    Repair,
}

impl Change {
    pub(super) fn question(self) -> (&'static str, &'static str) {
        match self {
            Self::Prepare => (
                "Prepare the Proton prefix?",
                "Installs the Windows files TeamSpeak and ACRE2 need. A restore point is made first. This takes a few minutes.",
            ),
            Self::TeamSpeak => (
                "Install TeamSpeak 3.6.2?",
                "Makes a restore point, then downloads and opens the official installer inside Arma's prefix.",
            ),
            Self::Repair => (
                "Run the ACRE2 repair?",
                "Installs the VC140 MFC runtime. Only needed when ACRE2 reports it missing. A restore point is made first.",
            ),
        }
    }
}

struct Step {
    title: &'static str,
    done: bool,
    summary: String,
    help: &'static str,
}

fn steps(voice: &VoiceStatus) -> [Step; 4] {
    let radios = voice
        .radio_plugins
        .iter()
        .filter(|radio| radio.mod_directory.is_some())
        .map(|radio| radio.label.as_str())
        .collect::<Vec<_>>();
    let prefix = voice.prefix_initialized && voice.runtime_components.iter().all(|c| c.installed);
    let mods = !radios.is_empty() && voice.cba_directory.is_some();
    let pick = |done: bool, yes: String, no: &str| if done { yes } else { no.to_owned() };
    [
        Step {
            title: "Prepare Proton prefix",
            done: prefix,
            summary: pick(
                prefix,
                "Windows files are in place".into(),
                "Windows files TeamSpeak needs",
            ),
            help: if !voice.prefix_initialized {
                "Start Arma 3 once from Steam and quit at the main menu, so Proton creates its prefix. Then check again."
            } else if !voice.protontricks_available || !voice.protontricks_launch_available {
                "Install protontricks from your distribution first. The Flatpak version isn't enough, because protontricks-launch is needed too."
            } else {
                "Installs the Windows files TeamSpeak and ACRE2 need inside Arma's prefix, after making a restore point. This takes a few minutes."
            },
        },
        Step {
            title: "Radio mod and CBA_A3",
            done: mods,
            summary: pick(
                mods,
                format!("{} and CBA_A3 found", radios.join(" and ")),
                "ACRE2 or TFAR, plus CBA_A3, in your addon folders",
            ),
            help: match (radios.is_empty(), voice.cba_directory.is_none()) {
                (true, true) => {
                    "No radio mod (ACRE2 or TFAR) and no CBA_A3 found. Add the folder that holds them, or sync your unit's repository."
                }
                (true, false) => {
                    "No radio mod found. Add the folder that holds ACRE2 or TFAR, or sync your unit's repository."
                }
                _ => {
                    "CBA_A3 was not found, and the radio mods need it. Add the folder that holds it, or sync your unit's repository."
                }
            },
        },
        Step {
            title: "Install TeamSpeak 3.6.2",
            done: voice.teamspeak_installed,
            summary: pick(
                voice.teamspeak_installed,
                "Installed in Arma's prefix".into(),
                "The official Windows installer",
            ),
            help: "Opens the official Windows installer inside Arma's prefix. Choose \"Install for all users\" and keep the default folder, then check again.",
        },
        Step {
            title: "One-time TeamSpeak settings",
            done: voice.ready,
            summary: pick(
                voice.ready,
                "Radio plugin connected".into(),
                "Gamepad hotkeys off, radio plugin on, check your microphone",
            ),
            help: "Start Arma once with the radio mod on; it installs its own TeamSpeak plugin. In TeamSpeak, turn off Gamepad and Joystick Hotkey Support, turn on the radio plugin, and check your microphone and speakers.",
        },
    ]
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
            Change::Prepare => self.linux_job("Preparing the Proton prefix", || {
                Some(setup_result(block_on(voice::prepare_runtime())))
            }),
            Change::Repair => self.linux_job("Installing the VC140 runtime", || {
                Some(setup_result(block_on(voice::install_mfc140())))
            }),
            Change::TeamSpeak => self.linux_job("Fetching the TeamSpeak installer", || {
                Some(
                    block_on(voice::install_teamspeak())
                        .map(|_| "Installer opened. Check again when it is done.".into())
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
                let steps = steps(&snapshot.voice);
                let done = steps.iter().filter(|step| step.done).count();
                let state = match (
                    snapshot.voice.teamspeak_installed,
                    snapshot.voice.teamspeak_running,
                ) {
                    (_, true) => "running",
                    (true, false) => "off",
                    (false, false) => "not installed",
                };
                format!("Radio setup: {done} of 4 done  ·  TeamSpeak {state}")
            }
            None => "Checking your system".into(),
        }
    }

    pub(super) fn external_apps_screen(&mut self, ui: &mut Ui, body: Rect) {
        if self.linux.snapshot.is_none() {
            self.linux_job("Checking your system", || None);
        }
        let (top, shift) = (body.top(), body.right() - 1260.0);
        let checks = self.linux.show_checks;
        if kit::tab(
            ui,
            rect(20.0, top, 150.0, 36.0),
            "TeamSpeak & Radio",
            None,
            !checks,
        ) {
            self.linux.show_checks = false;
        }
        if kit::tab(
            ui,
            rect(170.0, top, 130.0, 36.0),
            "System Checks",
            None,
            checks,
        ) {
            self.linux.show_checks = true;
        }
        let idle = self.linux.busy.is_none();
        if let Some(busy) = self.linux.busy {
            kit::caption(ui, rect(320.0, top, 300.0, 36.0), busy, Align::Min);
            kit::progress(ui, rect(320.0, top + 30.0, 220.0, 3.0), None);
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
            kit::fill(ui, area, kit::SURFACE);
            empty(
                ui,
                area,
                "Checking your system",
                "Looking at Steam, Proton, TeamSpeak and audio.",
            );
            return;
        };
        if checks {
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
            self.checks_view(ui, area, &snapshot);
        } else {
            let installed = snapshot.voice.teamspeak_installed;
            if kit::button("Start TeamSpeak")
                .icon("external-link")
                .enabled(idle && installed && !snapshot.voice.teamspeak_running)
                .show(ui, rect(976.0 + shift, top, 150.0, 36.0))
                .clicked()
            {
                self.start_teamspeak();
            }
            self.radio_view(ui, area, &snapshot.voice);
        }
        self.linux.snapshot = Some(snapshot);
    }

    fn radio_view(&mut self, ui: &mut Ui, area: Rect, voice: &VoiceStatus) {
        let bottom = Rect::from_min_max(pos2(area.left(), area.bottom() - 186.0), area.max);
        let top = Rect::from_min_max(area.min, pos2(area.right(), bottom.top() - 16.0));
        kit::fill(ui, top, kit::SURFACE);
        kit::fill(ui, bottom, kit::SURFACE);

        let header = rect(top.left(), top.top(), top.width(), 38.0);
        kit::column(
            ui,
            kit::inset(header, 66.0, 200.0, 38.0),
            "STEP",
            Align::Min,
        );
        kit::column(
            ui,
            kit::inset_right(header, 190.0, 100.0, 38.0),
            "STATUS",
            Align::Center,
        );
        kit::column(
            ui,
            kit::inset_right(header, 20.0, 120.0, 38.0),
            "ACTION",
            Align::Max,
        );
        let steps = steps(voice);
        let current = steps.iter().position(|step| !step.done);
        let idle = self.linux.busy.is_none();
        let list = Rect::from_min_max(pos2(top.left(), header.bottom()), top.max);
        kit::scroll(ui, list, "radio-steps", |ui| {
            for (index, step) in steps.iter().enumerate() {
                let active = current == Some(index);
                let (row, response) = kit::row(ui, 76.0, Sense::hover());
                response.widget_info(|| {
                    let state = if step.done { "done" } else { "not done" };
                    WidgetInfo::labeled(WidgetType::Label, true, format!("{}: {state}", step.title))
                });
                kit::row_background(ui, row, active, active, false);
                let mark = kit::inset(row, 28.0, 16.0, 16.0);
                if step.done {
                    kit::icon(ui, mark, "check", kit::ACCENT);
                } else {
                    let color = if active { kit::ACCENT } else { kit::MUTED };
                    kit::dot(ui, mark.center(), 7.0, color);
                }
                let width = row.width() - 400.0;
                kit::text(
                    ui,
                    rect(row.left() + 66.0, row.top() + 16.0, width, 20.0),
                    step.title,
                    Font::Semi.id(13.0),
                    if active || step.done {
                        kit::TEXT
                    } else {
                        kit::SECONDARY
                    },
                    Align::Min,
                );
                kit::text(
                    ui,
                    rect(row.left() + 66.0, row.top() + 38.0, width, 18.0),
                    &step.summary,
                    Font::Regular.id(11.5),
                    kit::MUTED,
                    Align::Min,
                );
                let (state, color) = match (step.done, active) {
                    (true, _) => ("DONE", kit::SECONDARY),
                    (_, true) => ("NEXT", kit::ACCENT),
                    _ => ("WAITING", kit::MUTED),
                };
                kit::pill(ui, kit::inset_right(row, 190.0, 100.0, 24.0), state, color);

                let prefix = voice.prefix_initialized && voice.protontricks_launch_available;
                let (label, enabled) = match index {
                    0 if !step.done => ("Prepare Prefix", prefix && voice.protontricks_available),
                    1 if !step.done => ("Addon Folders", true),
                    2 if step.done => ("Reinstall", prefix),
                    2 => ("Open Installer", prefix),
                    _ => continue,
                };
                let button = kit::button(label).enabled(enabled && (idle || index == 1));
                let button = if active { button.primary() } else { button };
                if button
                    .show(ui, kit::inset_right(row, 20.0, 132.0, 32.0))
                    .clicked()
                {
                    match index {
                        0 => self.ask(Change::Prepare),
                        1 => self.screen = Screen::AddonOptions,
                        _ => self.ask(Change::TeamSpeak),
                    }
                }
            }
        });

        let (left, y) = (bottom.left() + 20.0, bottom.top());
        let width = bottom.width() - 40.0;
        let (title, help) = match current {
            Some(index) => (
                format!("NEXT: {}", steps[index].title.to_uppercase()),
                steps[index].help,
            ),
            None => (
                "READY FOR GAME DAY".into(),
                "Start TeamSpeak from here, not from your desktop: the radio plugin only works with the copy inside Arma's prefix.",
            ),
        };
        kit::heading(ui, rect(left, y + 4.0, width, 40.0), &title);
        kit::paragraph(ui, rect(left, y + 46.0, width, 40.0), help, kit::SECONDARY);
        self.failure_row(ui, rect(left, y + 92.0, width, 30.0));

        let skin = rect(left, y + 143.0, 16.0, 16.0);
        let on = voice.dark_theme_installed;
        if kit::checkbox(
            ui,
            skin,
            "skin",
            "Dark TeamSpeak skin",
            on,
            idle && voice.teamspeak_installed,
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
            rect(left + 26.0, y + 141.0, width - 26.0, 20.0),
            "Stepoff Dark skin for TeamSpeak (optional, changes colors only)",
            Font::Medium.id(12.0),
            kit::SECONDARY,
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
            kit::DANGER,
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
        kit::fill(ui, left, kit::SURFACE);
        kit::fill(ui, right, kit::SURFACE);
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
                    DiagnosticStatus::Fail => kit::DANGER,
                    DiagnosticStatus::Warning => kit::ACCENT,
                    DiagnosticStatus::Pass => kit::TEXT,
                };
                kit::dot(ui, pos2(row.left() + 24.0, row.top() + 19.0), 7.0, color);
                let (x, width) = (row.left() + 40.0, row.width() - 60.0);
                kit::text(
                    ui,
                    rect(x, row.top() + 9.0, width * 0.45, 20.0),
                    &line.label,
                    Font::Semi.id(12.5),
                    kit::TEXT,
                    Align::Min,
                );
                kit::text(
                    ui,
                    rect(x + width * 0.45, row.top() + 9.0, width * 0.55, 20.0),
                    &line.summary,
                    Font::Medium.id(11.5),
                    if matches!(line.status, DiagnosticStatus::Pass) {
                        kit::SECONDARY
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
                    kit::MUTED,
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
                kit::icon(ui, kit::inset(row, 20.0, 15.0, 15.0), icon, kit::SECONDARY);
                let width = row.width() - 70.0;
                kit::text(
                    ui,
                    rect(row.left() + 48.0, row.top() + 5.0, width, 18.0),
                    label,
                    Font::Medium.id(12.0),
                    if available { kit::TEXT } else { kit::MUTED },
                    Align::Min,
                );
                kit::text(
                    ui,
                    rect(row.left() + 48.0, row.top() + 23.0, width, 16.0),
                    if available { path } else { "Not created yet" },
                    Font::Mono.id(10.0),
                    kit::MUTED,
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
            "ACRE2 MFC/VC140 repair",
            Font::Medium.id(12.0),
            kit::TEXT,
            Align::Min,
        );
        kit::text(
            ui,
            rect(foot.left(), foot.top() + 22.0, foot.width() - 120.0, 16.0),
            "Only when ACRE2 shows an extension error",
            Font::Regular.id(11.0),
            kit::MUTED,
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
