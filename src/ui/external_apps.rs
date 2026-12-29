//! External Apps: TeamSpeak 3 management, TFAR/ACRE2/TRE radio plugin guards
//! (Windows & Linux), live TeamSpeak running detection, and Linux system checks.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
use eframe::egui::vec2;
use eframe::egui::{Align, Rect, Sense, Ui, WidgetInfo, WidgetType, pos2};

#[cfg(target_os = "linux")]
use super::dialogs::{Confirm, Dialog};
use super::{
    App,
    addons::{empty, panes},
    kit::{self, Font, rect},
};
#[cfg(target_os = "linux")]
use crate::{
    diagnostics::{self, HostDependency},
    model::{DiagnosticReport, DiagnosticStatus, RuntimeSetupResult},
    voice,
};
use crate::{
    model::{DetectedVoicePlugin, VoicePluginState, VoiceStatus},
    ts3_theme, voice_plugins,
};

const POLL_INTERVAL: Duration = Duration::from_secs(4);

#[derive(Default)]
pub(super) struct State {
    snapshot: Option<Snapshot>,
    /// What is running now; one job at a time.
    busy: Option<&'static str>,
    failure: Option<Failure>,
    last_poll: Option<Instant>,
    polling: bool,
}

struct Snapshot {
    voice: VoiceStatus,
    #[cfg(target_os = "linux")]
    report: DiagnosticReport,
    #[cfg(target_os = "linux")]
    lines: Vec<Line>,
    #[cfg(not(target_os = "linux"))]
    ts3_folders: Vec<(&'static str, PathBuf, bool)>,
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

/// Changes to the Linux Proton prefix. Each makes a restore point first.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
pub(super) enum Change {
    TeamSpeak,
    Repair,
}

#[cfg(target_os = "linux")]
impl Change {
    pub(super) fn question(self) -> (&'static str, &'static str) {
        match self {
            Self::TeamSpeak => (
                "Install TeamSpeak 3.6.2?",
                "Saves a restore point, installs TeamSpeak 3 silently without Overwolf inside Arma's prefix, and disables the controller plugin that causes Proton crashes.",
            ),
            Self::Repair => (
                "Repair the Windows runtimes?",
                "Installs VC140, Direct3D and audio files into Arma's prefix. A restore point is made first. This takes a few minutes.",
            ),
        }
    }
}

fn collect_snapshot() -> Snapshot {
    #[cfg(target_os = "linux")]
    {
        let voice = voice::status();
        let report = diagnostics::report();
        let tools = diagnostics::host_dependencies();
        let lines = build_lines(&report, &tools);
        Snapshot {
            voice,
            report,
            lines,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let addons = crate::sources::catalog().unwrap_or_default();
        let voice_plugins = voice_plugins::detect_current(&addons);
        #[cfg(windows)]
        let executable =
            voice_plugins::windows_teamspeak_exe().map(|path| path.to_string_lossy().into_owned());
        #[cfg(not(windows))]
        let executable: Option<String> = None;
        let theme = ts3_theme::status();
        let ts3_folders = ts3_theme::ts3_config_dir()
            .map(|root| {
                [
                    ("TeamSpeak plugins", root.join("plugins")),
                    ("TeamSpeak themes (styles)", root.join("styles")),
                    ("TeamSpeak icon packs (gfx)", root.join("gfx")),
                    ("TeamSpeak config folder", root),
                ]
                .into_iter()
                .map(|(label, path)| {
                    let available = path.is_dir();
                    (label, path, available)
                })
                .collect()
            })
            .unwrap_or_default();
        Snapshot {
            voice: VoiceStatus {
                prefix_initialized: true,
                protontricks_available: true,
                protontricks_launch_available: true,
                protontricks_backend: None,
                pipewire_available: true,
                audio_input: None,
                audio_output: None,
                teamspeak_installed: executable.is_some() || theme.teamspeak_found,
                teamspeak_executable: executable,
                teamspeak_running: voice_plugins::teamspeak_running(),
                gamepad_plugin_present: false,
                dark_theme_installed: theme.installed,
                voice_plugins,
            },
            ts3_folders,
        }
    }
}

#[cfg(target_os = "linux")]
fn tools_for(check: &str) -> &'static [&'static str] {
    match check {
        "arma" => &["steam"],
        "protontricks-launch" => &["protontricks"],
        "audio" => &["wireplumber", "pipewire-pulse"],
        _ => &[],
    }
}

#[cfg(target_os = "linux")]
struct Line {
    status: DiagnosticStatus,
    label: String,
    summary: String,
    detail: String,
}

#[cfg(target_os = "linux")]
fn build_lines(report: &DiagnosticReport, tools: &[HostDependency]) -> Vec<Line> {
    let missing = |id: &str| tools.iter().find(|tool| tool.id == id && !tool.installed);
    let mut covered = Vec::new();
    let mut lines = Vec::new();
    for check in &report.checks {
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
    for tool in tools {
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

#[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
fn block_on<T>(task: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    crate::runtime().block_on(task)
}

impl App {
    fn external_job(
        &mut self,
        label: &'static str,
        job: impl FnOnce() -> Option<Result<String, Failure>> + Send + 'static,
    ) {
        if self.external_apps.busy.is_some() {
            return;
        }
        self.external_apps.busy = Some(label);
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            let result = job();
            let snapshot = Box::new(collect_snapshot());
            worker.send(super::Event::ExternalApps(Event { result, snapshot }));
        });
    }

    pub(super) fn external_apps_event(&mut self, event: Event) {
        self.external_apps.busy = None;
        self.external_apps.polling = false;
        self.external_apps.last_poll = Some(Instant::now());
        self.external_apps.snapshot = Some(*event.snapshot);
        match event.result {
            Some(Ok(message)) => {
                self.external_apps.failure = None;
                self.report(Ok(message));
            }
            Some(Err(failure)) => {
                self.report(Err(failure.message.clone()));
                self.external_apps.failure = Some(failure);
            }
            None => {}
        }
    }

    pub(super) fn external_apps_running_event(&mut self, running: bool) {
        self.external_apps.polling = false;
        self.external_apps.last_poll = Some(Instant::now());
        if let Some(snapshot) = &mut self.external_apps.snapshot {
            snapshot.voice.teamspeak_running = running;
        }
    }

    fn poll_teamspeak_running(&mut self, ctx: &eframe::egui::Context) {
        if self.external_apps.busy.is_some() || self.external_apps.polling {
            return;
        }
        let due = self
            .external_apps
            .last_poll
            .is_none_or(|at| at.elapsed() >= POLL_INTERVAL);
        if due {
            self.external_apps.polling = true;
            let worker = self.worker.clone();
            std::thread::spawn(move || {
                worker.send(super::Event::ExternalAppsRunning(
                    voice_plugins::teamspeak_running(),
                ));
            });
        } else if let Some(at) = self.external_apps.last_poll
            && let Some(wait) = POLL_INTERVAL.checked_sub(at.elapsed())
        {
            ctx.request_repaint_after(wait);
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn linux_change(&mut self, change: Change) {
        match change {
            Change::Repair => self.external_job("Installing Windows runtimes", || {
                Some(setup_result(block_on(voice::prepare_runtime())))
            }),
            Change::TeamSpeak => self.external_job("Installing TeamSpeak silently", || {
                Some(block_on(voice::install_teamspeak()).map_err(Failure::from))
            }),
        }
    }

    fn start_teamspeak(&mut self) {
        self.external_job("Starting TeamSpeak", || {
            Some(
                voice_plugins::launch_teamspeak_cross_platform()
                    .map(|()| "TeamSpeak is starting".into())
                    .map_err(Failure::from),
            )
        });
    }

    #[cfg(target_os = "linux")]
    fn fix_gamepad_plugin(&mut self) {
        self.external_job("Disabling controller crash plugin", || {
            Some(voice::fix_gamepad_plugin().map_err(Failure::from))
        });
    }

    fn install_voice_plugin(&mut self, mod_path: PathBuf) {
        self.external_job("Installing radio plugin", move || {
            let outcome = voice_plugins::install_from_mod(&mod_path).map(|outcome| {
                let mut message = format!(
                    "Installed {} plugin from {}. Enable it in TeamSpeak under Tools → Options → Addons.",
                    outcome.kind.label(),
                    outcome.mod_name
                );
                if !outcome.other_installed.is_empty() {
                    let others = outcome
                        .other_installed
                        .iter()
                        .map(|kind| kind.label())
                        .collect::<Vec<_>>()
                        .join(", ");
                    message.push_str(&format!(
                        " Note: {others} is also installed — keep only one radio plugin enabled at a time."
                    ));
                }
                message
            });
            Some(outcome.map_err(Failure::from))
        });
    }

    pub(super) fn external_apps_summary(&self) -> String {
        match &self.external_apps.snapshot {
            Some(snapshot) => {
                let state = match (
                    snapshot.voice.teamspeak_installed,
                    snapshot.voice.teamspeak_running,
                ) {
                    (_, true) => "running",
                    (true, false) => "off",
                    (false, false) => "not installed",
                };
                let backend = snapshot
                    .voice
                    .protontricks_backend
                    .as_deref()
                    .map(|name| format!("  ·  Protontricks: {name}"))
                    .unwrap_or_default();
                format!("TeamSpeak {state}{backend}")
            }
            None => "Checking your system".into(),
        }
    }

    pub(super) fn external_apps_screen(&mut self, ui: &mut Ui, body: Rect) {
        if self.external_apps.snapshot.is_none() {
            self.external_job("Checking your system", || None);
        } else {
            self.poll_teamspeak_running(ui.ctx());
        }
        let (top, shift) = (body.top(), body.right() - 1260.0);
        let idle = self.external_apps.busy.is_none();
        if let Some(busy) = self.external_apps.busy {
            kit::caption(ui, rect(20.0, top, 300.0, 36.0), busy, Align::Min);
            kit::progress(ui, rect(20.0, top + 30.0, 220.0, 3.0), None);
        }
        let mut toolbar_right = 1260.0 + shift;
        let check_btn = rect(toolbar_right - 126.0, top, 126.0, 36.0);
        if kit::button("Check Again")
            .icon("refresh")
            .enabled(idle)
            .show(ui, check_btn)
            .clicked()
        {
            self.external_apps.failure = None;
            self.external_job("Checking your system", || None);
        }
        toolbar_right = check_btn.left() - 8.0;
        let rpt_btn = rect(toolbar_right - 102.0, top, 102.0, 36.0);
        if kit::button("RPT Logs")
            .icon("terminal")
            .show(ui, rpt_btn)
            .on_hover_text("Inspect latest Arma 3 .rpt crash & script logs or clean old logs")
            .clicked()
        {
            self.open_rpt_viewer();
        }
        toolbar_right = rpt_btn.left() - 8.0;
        let apps_btn = rect(toolbar_right - 118.0, top, 118.0, 36.0);
        if kit::button("Custom Apps")
            .icon("external-link")
            .show(ui, apps_btn)
            .on_hover_text("Configure additional apps or scripts to launch alongside Arma 3")
            .clicked()
        {
            self.open_custom_apps();
        }
        toolbar_right = apps_btn.left() - 8.0;
        let area = Rect::from_min_max(pos2(body.left(), top + 52.0), body.max);
        let Some(snapshot) = self.external_apps.snapshot.take() else {
            kit::fill(ui, area, kit::colors().surface);
            empty(
                ui,
                area,
                "Checking your system",
                if cfg!(target_os = "linux") {
                    "Looking at Steam, Proton, TeamSpeak and audio."
                } else {
                    "Looking for TeamSpeak 3 and TFAR, ACRE2, or TRE radio mods."
                },
            );
            return;
        };
        #[cfg(target_os = "linux")]
        if kit::button("Support Bundle")
            .enabled(idle)
            .show(ui, rect(toolbar_right - 130.0, top, 130.0, 36.0))
            .on_hover_text("Saves checks, logs and settings to Downloads, without passwords")
            .clicked()
        {
            self.external_job("Collecting the support bundle", || {
                Some(
                    diagnostics::collect_support_bundle()
                        .map(|bundle| format!("Saved {}", bundle.archive))
                        .map_err(Failure::from),
                )
            });
        }
        #[cfg(not(target_os = "linux"))]
        let _ = toolbar_right;
        let ts_panel = rect(area.left(), area.top(), area.width(), 174.0);
        self.teamspeak_panel(ui, ts_panel, &snapshot.voice);

        let plugins_height = if snapshot.voice.voice_plugins.is_empty() {
            46.0
        } else {
            let rows = snapshot.voice.voice_plugins.len().min(3) as f32;
            40.0 + rows * 44.0
        };
        let plugins_panel = rect(
            area.left(),
            ts_panel.bottom() + 12.0,
            area.width(),
            plugins_height,
        );
        self.voice_plugins_panel(ui, plugins_panel, &snapshot.voice);

        let bottom = Rect::from_min_max(pos2(area.left(), plugins_panel.bottom() + 12.0), area.max);
        #[cfg(target_os = "linux")]
        self.checks_view(ui, bottom, &snapshot);
        #[cfg(not(target_os = "linux"))]
        self.windows_voice_guards_view(ui, bottom, &snapshot);

        self.external_apps.snapshot = Some(snapshot);
    }

    fn teamspeak_panel(&mut self, ui: &mut Ui, area: Rect, voice: &VoiceStatus) {
        kit::fill(ui, area, kit::colors().surface);
        let idle = self.external_apps.busy.is_none();
        let installed = voice.teamspeak_installed;
        #[cfg(target_os = "linux")]
        let can_run = voice.prefix_initialized && voice.protontricks_launch_available;
        let (left, y) = (area.left() + 20.0, area.top());
        let width = area.width() - 40.0;
        kit::heading(ui, rect(left, y + 4.0, 200.0, 40.0), "TEAMSPEAK 3");

        #[cfg(target_os = "linux")]
        let help = if !voice.prefix_initialized {
            "Start Arma 3 once from Steam and quit at the main menu, so Proton creates its prefix. Then check again."
        } else if !voice.protontricks_launch_available {
            "Install protontricks from your distribution (e.g. `pacman -S protontricks`) or Flathub (`com.github.Matoking.protontricks`)."
        } else if installed && voice.gamepad_plugin_present {
            "Installed in Arma's prefix, but TeamSpeak's Gamepad & Joystick plugin is still active and can crash under Proton. Click Fix Crash Plugin."
        } else if installed {
            "Installed in Arma's prefix without Overwolf, with the Proton controller crash fix applied. Start TeamSpeak from here or enable auto-start below."
        } else {
            "Installs TeamSpeak 3.6.2 silently into Arma's prefix with no Overwolf, and automatically disables the controller plugin that crashes under Proton."
        };
        #[cfg(not(target_os = "linux"))]
        let help = if installed {
            "TeamSpeak 3 detected. Manage TFAR, ACRE2, and TRE plugins below, or install the Stepoff Companion Theme."
        } else {
            "TeamSpeak 3 was not found in Program Files or %APPDATA%\\TS3Client. Install TeamSpeak 3 (64-bit) to manage radio plugins and the Companion Theme."
        };

        kit::paragraph(
            ui,
            rect(left, y + 44.0, width - 360.0, 34.0),
            help,
            kit::colors().secondary,
        );
        let button = kit::inset_right(
            rect(area.left(), y + 12.0, area.width(), 36.0),
            20.0,
            160.0,
            36.0,
        );
        #[cfg(target_os = "linux")]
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
            let reinstall = button
                .translate(vec2(-116.0, 0.0))
                .with_max_x(button.left() - 8.0);
            if kit::button("Reinstall")
                .enabled(idle && can_run && !voice.teamspeak_running)
                .show(ui, reinstall)
                .clicked()
            {
                self.ask(Change::TeamSpeak);
            }
            if voice.gamepad_plugin_present {
                let fix = rect(reinstall.left() - 144.0, reinstall.top(), 136.0, 36.0);
                if kit::button("Fix Crash Plugin")
                    .enabled(idle && !voice.teamspeak_running)
                    .show(ui, fix)
                    .on_hover_text("Disables gamepad_joystick_win64.dll so controllers and flight sticks do not crash TeamSpeak in Proton")
                    .clicked()
                {
                    self.fix_gamepad_plugin();
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let label = if voice.teamspeak_running {
                "TeamSpeak Running"
            } else {
                "Start TeamSpeak"
            };
            let has_exe = voice.teamspeak_executable.is_some();
            if kit::button(label)
                .primary()
                .enabled(idle && has_exe && !voice.teamspeak_running)
                .show(ui, button)
                .clicked()
            {
                self.start_teamspeak();
            }
        }

        self.failure_row(ui, rect(left, y + 80.0, width, 26.0));

        let auto_start = self.options.settings.launch_teamspeak_with_arma;
        if kit::checkbox(
            ui,
            rect(left, y + 112.0, 16.0, 16.0),
            "auto-start-ts",
            "Start TeamSpeak with Arma",
            auto_start,
            idle,
        ) {
            let mut settings = self.options.settings.clone();
            settings.launch_teamspeak_with_arma = !auto_start;
            self.save_settings(settings);
        }
        kit::text(
            ui,
            rect(left + 26.0, y + 110.0, width - 26.0, 20.0),
            "Start TeamSpeak automatically when launching Arma 3",
            Font::Medium.id(12.0),
            kit::colors().text,
            Align::Min,
        );

        let on = voice.dark_theme_installed;
        let look = self.look;
        if kit::checkbox(
            ui,
            rect(left, y + 142.0, 16.0, 16.0),
            "skin",
            "Stepoff Companion Theme",
            on,
            idle && installed,
        ) {
            self.external_job("Updating TeamSpeak companion theme", move || {
                let result = if on {
                    ts3_theme::remove().map(|()| "Companion stylepack removed".into())
                } else {
                    ts3_theme::install(&look).map(|_| {
                        format!(
                            "Companion stylepack & {}-icon pack installed. Pick Stepoff for Theme & Icon Pack in TeamSpeak → Tools → Options → Design",
                            ts3_theme::ICON_COUNT
                        )
                    })
                };
                Some(result.map_err(Failure::from))
            });
        }
        kit::text(
            ui,
            rect(left + 26.0, y + 140.0, width - 26.0, 20.0),
            &format!(
                "Stepoff Companion Stylepack & {}-icon pack (syncs with Look & Feel)",
                ts3_theme::ICON_COUNT
            ),
            Font::Medium.id(12.0),
            kit::colors().secondary,
            Align::Min,
        );
    }

    fn voice_plugins_panel(&mut self, ui: &mut Ui, area: Rect, voice: &VoiceStatus) {
        kit::fill(ui, area, kit::colors().surface);
        let head = rect(area.left() + 20.0, area.top(), area.width() - 40.0, 40.0);
        kit::heading(ui, head, "RADIO MOD PLUGINS");

        if voice.voice_plugins.is_empty() {
            kit::caption(
                ui,
                rect(
                    area.left() + 20.0,
                    area.top() + 3.0,
                    area.width() - 40.0,
                    40.0,
                ),
                "No TFAR, ACRE2, or TRE mods found in your enabled addon folders.",
                Align::Max,
            );
            return;
        }

        let installed_count = voice
            .voice_plugins
            .iter()
            .filter(|plugin| !matches!(plugin.state, VoicePluginState::NotInstalled))
            .count();
        let right_note = if voice.teamspeak_running {
            "Close TeamSpeak 3 before installing or updating plugins"
        } else if installed_count > 1 {
            "Multiple radio plugins installed · keep only one enabled in TeamSpeak Addons"
        } else if cfg!(target_os = "linux") {
            "Installs directly into Arma's Proton TeamSpeak plugins folder"
        } else {
            "Installs directly into TeamSpeak's plugins folder"
        };
        kit::caption(ui, head, right_note, Align::Max);

        let list = Rect::from_min_max(pos2(area.left(), area.top() + 40.0), area.max);
        let idle = self.external_apps.busy.is_none();
        let can_install = idle
            && voice.prefix_initialized
            && voice.teamspeak_installed
            && !voice.teamspeak_running;
        let mut requested: Option<PathBuf> = None;

        kit::scroll(ui, list, "voice-plugins", |ui| {
            for plugin in &voice.voice_plugins {
                if let Some(path) = voice_plugin_row(ui, plugin, can_install, voice) {
                    requested = Some(path);
                }
            }
        });

        if let Some(mod_path) = requested {
            self.install_voice_plugin(mod_path);
        }
    }

    /// The last failed job stays visible here after the footer notice is gone.
    fn failure_row(&mut self, ui: &Ui, area: Rect) {
        let Some(failure) = &self.external_apps.failure else {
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
                .show(ui, kit::inset_right(area, 0.0, 96.0, 26.0))
                .clicked()
        {
            self.open_path(Path::new(&log));
        }
    }

    #[cfg(target_os = "linux")]
    fn ask(&mut self, change: Change) {
        self.dialog = Some(Dialog::Confirm(Confirm::Linux(change)));
    }

    #[cfg(not(target_os = "linux"))]
    fn windows_voice_guards_view(&mut self, ui: &mut Ui, area: Rect, snapshot: &Snapshot) {
        let voice = &snapshot.voice;
        let (left, right) = panes(area);
        kit::fill(ui, left, kit::colors().surface);
        kit::fill(ui, right, kit::colors().surface);
        let head = |pane: Rect| rect(pane.left() + 20.0, pane.top(), pane.width() - 40.0, 44.0);
        kit::heading(ui, head(left), "RADIO MOD GUARDS");

        let installed_count = voice
            .voice_plugins
            .iter()
            .filter(|plugin| !matches!(plugin.state, VoicePluginState::NotInstalled))
            .count();
        let needs_update = voice
            .voice_plugins
            .iter()
            .filter(|plugin| !matches!(plugin.state, VoicePluginState::UpToDate))
            .count();

        let guards = [
            (
                voice.teamspeak_installed,
                "TeamSpeak 3 Client",
                if voice.teamspeak_installed {
                    "Installed"
                } else {
                    "Not found"
                },
                voice
                    .teamspeak_executable
                    .as_deref()
                    .unwrap_or("Install TeamSpeak 3 (64-bit) to enable radio plugins."),
            ),
            (
                !voice.teamspeak_running,
                "Plugin Write Lock",
                if voice.teamspeak_running {
                    "TeamSpeak running"
                } else {
                    "Ready"
                },
                if voice.teamspeak_running {
                    "Close TeamSpeak 3 before updating TFAR, ACRE2, or TRE DLL files."
                } else {
                    "TeamSpeak is closed — plugin updates can be written safely."
                },
            ),
            (
                needs_update == 0,
                "Radio Plugin Versions",
                if voice.voice_plugins.is_empty() {
                    "No radio mods"
                } else if needs_update == 0 {
                    "All up to date"
                } else {
                    "Action needed"
                },
                if needs_update == 0 {
                    "Every detected TFAR, ACRE2, or TRE plugin matches its mod folder."
                } else {
                    "Install or update the flagged radio plugins above before joining a mission."
                },
            ),
            (
                installed_count <= 1,
                "Radio Plugin Conflicts",
                if installed_count > 1 {
                    "Multiple installed"
                } else {
                    "Clean"
                },
                if installed_count > 1 {
                    "Keep only one radio plugin enabled at a time in TeamSpeak → Tools → Options → Addons."
                } else {
                    "No competing radio plugins detected."
                },
            ),
        ];

        let list = Rect::from_min_max(pos2(left.left(), left.top() + 44.0), left.max);
        kit::scroll(ui, list, "win-guards", |ui| {
            for (ok, label, summary, detail) in guards {
                let (row, response) = kit::row(ui, 56.0, Sense::hover());
                kit::row_background(ui, row, false, false, response.hovered());
                let color = if ok {
                    kit::colors().text
                } else {
                    kit::colors().accent
                };
                kit::dot(ui, pos2(row.left() + 24.0, row.top() + 19.0), 7.0, color);
                let (x, width) = (row.left() + 40.0, row.width() - 60.0);
                kit::text(
                    ui,
                    rect(x, row.top() + 9.0, width * 0.5, 20.0),
                    label,
                    Font::Semi.id(12.5),
                    kit::colors().text,
                    Align::Min,
                );
                kit::text(
                    ui,
                    rect(x + width * 0.5, row.top() + 9.0, width * 0.5, 20.0),
                    summary,
                    Font::Medium.id(11.5),
                    if ok {
                        kit::colors().secondary
                    } else {
                        kit::colors().accent
                    },
                    Align::Max,
                );
                kit::text(
                    ui,
                    rect(x, row.top() + 29.0, width, 18.0),
                    detail,
                    Font::Regular.id(11.0),
                    kit::colors().muted,
                    Align::Min,
                );
            }
        });

        kit::heading(ui, head(right), "TEAMSPEAK FOLDERS");
        let folders_list = Rect::from_min_max(pos2(right.left(), right.top() + 44.0), right.max);
        let mut open = None;
        kit::scroll(ui, folders_list, "win-folders", |ui| {
            for (label, path, available) in &snapshot.ts3_folders {
                let available = *available;
                let (row, response) = kit::row(ui, 46.0, Sense::click());
                kit::row_background(ui, row, false, false, available && response.hovered());
                kit::icon(
                    ui,
                    kit::inset(row, 20.0, 15.0, 15.0),
                    "folder",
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
                let shown = path.to_string_lossy();
                kit::text(
                    ui,
                    rect(row.left() + 48.0, row.top() + 23.0, width, 16.0),
                    if available { &shown } else { "Not created yet" },
                    Font::Mono.id(10.0),
                    kit::colors().muted,
                    Align::Min,
                );
                if available && response.clicked() {
                    open = Some(path.clone());
                }
            }
        });
        if let Some(path) = open {
            self.open_path(&path);
        }
    }

    #[cfg(target_os = "linux")]
    fn checks_view(&mut self, ui: &mut Ui, area: Rect, snapshot: &Snapshot) {
        let (left, right) = panes(area);
        kit::fill(ui, left, kit::colors().surface);
        kit::fill(ui, right, kit::colors().surface);
        let lines = &snapshot.lines;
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
            for line in lines {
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
            "Only when TeamSpeak or a radio mod shows an error",
            Font::Regular.id(11.0),
            kit::colors().muted,
            Align::Min,
        );
        let voice = &snapshot.voice;
        if kit::button("Run Repair")
            .enabled(
                self.external_apps.busy.is_none()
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

fn voice_plugin_row(
    ui: &mut Ui,
    plugin: &DetectedVoicePlugin,
    can_install: bool,
    voice: &VoiceStatus,
) -> Option<PathBuf> {
    let (row, response) = kit::row(ui, 44.0, Sense::hover());
    kit::row_background(ui, row, false, false, response.hovered());
    let (dot_color, status_text, status_color, action_label, primary) = match plugin.state {
        VoicePluginState::NotInstalled => (
            kit::colors().muted,
            "Not installed",
            kit::colors().secondary,
            format!("Install {}", plugin.kind.label()),
            true,
        ),
        VoicePluginState::UpdateAvailable => (
            kit::colors().accent,
            "Update available",
            kit::colors().accent,
            format!("Update {}", plugin.kind.label()),
            true,
        ),
        VoicePluginState::UpToDate => (
            kit::colors().text,
            "Up to date",
            kit::colors().secondary,
            format!("Reinstall {}", plugin.kind.label()),
            false,
        ),
    };
    response.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Label,
            true,
            format!(
                "{} ({}): {}",
                plugin.kind.label(),
                plugin.mod_name,
                status_text
            ),
        )
    });
    kit::dot(ui, pos2(row.left() + 24.0, row.center().y), 7.0, dot_color);
    kit::text(
        ui,
        rect(
            row.left() + 40.0,
            row.top() + 5.0,
            row.width() - 360.0,
            18.0,
        ),
        &format!("{}  ·  {}", plugin.kind.label(), plugin.mod_name),
        Font::Semi.id(12.5),
        kit::colors().text,
        Align::Min,
    );
    kit::text(
        ui,
        rect(
            row.left() + 40.0,
            row.top() + 23.0,
            row.width() - 360.0,
            16.0,
        ),
        &plugin.plugin_dll,
        Font::Mono.id(10.0),
        kit::colors().muted,
        Align::Min,
    );
    kit::text(
        ui,
        kit::inset_right(row, 160.0, 140.0, 44.0),
        status_text,
        Font::Medium.id(11.5),
        status_color,
        Align::Max,
    );
    let mut button = kit::button(&action_label)
        .size(11.5)
        .salt(&plugin.mod_path)
        .enabled(can_install);
    if primary {
        button = button.primary();
    }
    let btn_response = button.show(ui, kit::inset_right(row, 20.0, 128.0, 28.0));
    if !voice.teamspeak_installed {
        btn_response
            .clone()
            .on_hover_text("Install TeamSpeak 3 first");
    } else if voice.teamspeak_running {
        btn_response
            .clone()
            .on_hover_text("Close TeamSpeak 3 first so the plugin files can be updated");
    }
    btn_response
        .clicked()
        .then(|| PathBuf::from(&plugin.mod_path))
}
