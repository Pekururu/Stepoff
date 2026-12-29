//! Launcher Options: startup flags, performance values and command preview.

use eframe::egui::{self, Align, Rect, Ui, pos2};

use super::{
    App, FolderTarget,
    addons::{panes, plain_path},
    kit::{self, Font, rect},
};
use crate::launcher_options::{LauncherSettings, split_arguments};

type Flag = (
    &'static str,
    &'static str,
    fn(&LauncherSettings) -> bool,
    fn(&mut LauncherSettings) -> &mut bool,
);

const FLAGS: [Flag; 14] = [
    (
        "Fullscreen",
        "Arma3.cfg",
        |s| s.fullscreen,
        |s| &mut s.fullscreen,
    ),
    (
        "Borderless Window",
        "Arma3.cfg",
        |s| s.borderless,
        |s| &mut s.borderless,
    ),
    (
        "Windowed Mode",
        "-window",
        |s| s.windowed,
        |s| &mut s.windowed,
    ),
    (
        "No Splash Screen",
        "-noSplash",
        |s| s.no_splash,
        |s| &mut s.no_splash,
    ),
    (
        "Skip Intro",
        "-skipIntro",
        |s| s.skip_intro,
        |s| &mut s.skip_intro,
    ),
    (
        "Default World Empty",
        "-world=empty",
        |s| s.world_empty,
        |s| &mut s.world_empty,
    ),
    (
        "Enable Hyper-Threading",
        "-enableHT",
        |s| s.enable_ht,
        |s| &mut s.enable_ht,
    ),
    (
        "Use Huge Pages",
        "-hugePages",
        |s| s.huge_pages,
        |s| &mut s.huge_pages,
    ),
    (
        "Show Script Errors",
        "-showScriptErrors",
        |s| s.show_script_errors,
        |s| &mut s.show_script_errors,
    ),
    ("No Pause", "-noPause", |s| s.no_pause, |s| &mut s.no_pause),
    (
        "File Patching",
        "-filePatching",
        |s| s.file_patching,
        |s| &mut s.file_patching,
    ),
    ("No Logs", "-noLogs", |s| s.no_logs, |s| &mut s.no_logs),
    (
        "Check Signatures",
        "-checkSignatures",
        |s| s.check_signatures,
        |s| &mut s.check_signatures,
    ),
    (
        "Headless Client",
        "-client",
        |s| s.headless_client,
        |s| &mut s.headless_client,
    ),
];

const BEHAVIOR: &[Flag] = &[
    (
        "Close Stepoff on launch",
        "",
        |s| s.close_on_launch,
        |s| &mut s.close_on_launch,
    ),
    (
        "Auto-check repos on startup",
        "",
        |s| s.check_repositories_on_start,
        |s| &mut s.check_repositories_on_start,
    ),
    (
        "Check for Stepoff updates",
        "",
        |s| s.check_for_updates,
        |s| &mut s.check_for_updates,
    ),
    (
        "Start TeamSpeak with Arma",
        "",
        |s| s.launch_teamspeak_with_arma,
        |s| &mut s.launch_teamspeak_with_arma,
    ),
    (
        "Include MP missions",
        "mpmissions",
        |s| s.include_mp_missions,
        |s| &mut s.include_mp_missions,
    ),
];

impl App {
    pub(super) fn launcher_options_screen(&mut self, ui: &mut Ui, body: Rect) {
        let (left, right) = panes(body);
        self.parameters_pane(ui, left);
        self.performance_pane(ui, right);
    }

    fn parameters_pane(&mut self, ui: &mut Ui, pane: Rect) {
        kit::fill(ui, pane, kit::colors().surface);
        let (left, top) = (pane.left() + 20.0, pane.top());
        kit::heading(
            ui,
            rect(left, top, 400.0, 44.0),
            "EXECUTABLE & STARTUP PARAMETERS",
        );
        field_label(
            ui,
            rect(left, top + 64.0, 320.0, 18.0),
            "Arma 3 Executable Location",
        );
        let chosen = self.options.settings.game_directory.is_some();
        let browse = rect(pane.right() - 112.0, top + 88.0, 92.0, 36.0);
        if kit::button("Browse").show(ui, browse).clicked() {
            self.pick_folder(FolderTarget::Game, "Select the Arma 3 folder");
        }
        let reset = browse
            .translate(egui::vec2(-124.0, 0.0))
            .with_max_x(browse.left() - 8.0);
        if chosen
            && kit::button("Use Steam's")
                .show(ui, reset)
                .on_hover_text("Forget the chosen folder and use the one Steam reports")
                .clicked()
        {
            self.set_game_folder(None);
        }
        let end = if chosen { reset } else { browse }.left() - 8.0;
        let path = rect(left, top + 88.0, end - left, 36.0);
        kit::fill(ui, path, kit::colors().input);
        let executable = self.options.environment.executable.as_deref();
        let display_path = executable.map(plain_path);
        kit::text(
            ui,
            path.shrink2(egui::vec2(12.0, 0.0)),
            display_path.as_deref().unwrap_or(if self.scanning {
                "Looking for Arma 3…"
            } else {
                "Not found. Browse to your Arma 3 folder."
            }),
            Font::Mono.id(11.0),
            if executable.is_some() || self.scanning {
                kit::colors().text
            } else {
                kit::colors().danger
            },
            Align::Min,
        );

        kit::subheading(ui, rect(left, top + 162.0, 300.0, 18.0), "RUN PARAMETERS");
        self.flags(ui, &FLAGS, pane, top + 186.0, 39.0);
        kit::subheading(
            ui,
            rect(left, top + 472.0, 300.0, 18.0),
            "LAUNCHER BEHAVIOR",
        );
        self.flags(ui, BEHAVIOR, pane, top + 494.0, 32.0);
        let note = rect(left + 30.0, pane.bottom() - 44.0, pane.width() - 70.0, 32.0);
        kit::dot(
            ui,
            pos2(note.left() - 11.0, note.center().y),
            6.0,
            kit::colors().accent,
        );
        kit::text(
            ui,
            note,
            "Changes are saved automatically and used at the next launch.",
            Font::Regular.id(11.5),
            kit::colors().secondary,
            Align::Min,
        );
    }

    fn flags(&mut self, ui: &mut Ui, flags: &[Flag], pane: Rect, top: f32, height: f32) {
        let column = (pane.width() - 32.0) / 2.0;
        for (index, (label, argument, read, write)) in flags.iter().enumerate() {
            let row = rect(
                pane.left() + 32.0 + (index % 2) as f32 * column,
                top + (index / 2) as f32 * height,
                column - 34.0,
                38.0,
            );
            let value = read(&self.options.settings);
            if kit::checkbox(
                ui,
                kit::inset(row, 0.0, 14.0, 14.0),
                label,
                label,
                value,
                true,
            ) {
                let mut settings = self.options.settings.clone();
                let before_mp = settings.include_mp_missions;
                *write(&mut settings) = !value;
                settings.keep_one_display_mode(&self.options.settings);
                let mp_changed = settings.include_mp_missions != before_mp;
                self.save_settings(settings);
                if mp_changed {
                    self.refresh_missions();
                }
                continue;
            }
            kit::text(
                ui,
                Rect::from_min_max(pos2(row.left() + 22.0, row.top()), row.max),
                label,
                Font::Medium.id(12.0),
                if value {
                    kit::colors().text
                } else {
                    kit::colors().secondary
                },
                Align::Min,
            );
            kit::text(
                ui,
                row,
                argument,
                Font::Mono.id(10.0),
                kit::colors().muted,
                Align::Max,
            );
        }
    }

    fn performance_pane(&mut self, ui: &mut Ui, pane: Rect) {
        kit::fill(ui, pane, kit::colors().surface);
        let (left, top, width) = (pane.left() + 20.0, pane.top(), pane.width() - 40.0);
        kit::heading(
            ui,
            rect(left, top, 400.0, 44.0),
            "PERFORMANCE & COMMAND PREVIEW",
        );
        let threads = std::thread::available_parallelism().map_or(1, |count| count.get());
        let mut updated_settings: Option<LauncherSettings> = None;

        let field = |index: f32| {
            (
                rect(left, top + 64.0 + index * 68.0, width, 18.0),
                rect(left, top + 88.0 + index * 68.0, width, 34.0),
            )
        };
        let cpu = (1..=threads.min(usize::from(u8::MAX)) as u8).collect::<Vec<_>>();
        if let Some(picked) = choice(
            ui,
            field(0.0),
            "CPU Count (-cpuCount)",
            &format!("Auto ({threads} logical threads)"),
            &self.options.settings.cpu_count,
            &cpu,
            |value| value.to_string(),
        ) {
            updated_settings
                .get_or_insert_with(|| self.options.settings.clone())
                .cpu_count = picked;
        }
        if let Some(picked) = choice(
            ui,
            field(1.0),
            "Extra Threads (-exThreads)",
            "Auto",
            &self.options.settings.ex_threads,
            &[0, 1, 3, 5, 7],
            |value| {
                let mut parts = Vec::new();
                for (bit, name) in [(1, "File"), (2, "Texture"), (4, "Geometry")] {
                    if value & bit != 0 {
                        parts.push(name);
                    }
                }
                if parts.is_empty() {
                    parts.push("None");
                }
                format!("{value}  ({})", parts.join(" + "))
            },
        ) {
            updated_settings
                .get_or_insert_with(|| self.options.settings.clone())
                .ex_threads = picked;
        }
        if let Some(picked) = choice(
            ui,
            field(2.0),
            "Max System Memory (-maxMem)",
            "Auto",
            &self.options.settings.max_memory,
            &[2048, 4096, 8192, 12288, 16384, 24576, 32768],
            |value| format!("{value} MB"),
        ) {
            updated_settings
                .get_or_insert_with(|| self.options.settings.clone())
                .max_memory = picked;
        }
        if let Some(picked) = choice(
            ui,
            field(3.0),
            "Max Video Memory (-maxVRAM)",
            "Auto",
            &self.options.settings.max_vram,
            &[2048, 4096, 6144, 8192, 12288, 16384, 24576],
            |value| format!("{value} MB"),
        ) {
            updated_settings
                .get_or_insert_with(|| self.options.settings.clone())
                .max_vram = picked;
        }
        if let Some(picked) = choice(
            ui,
            field(4.0),
            "Memory Allocator (-malloc)",
            "Game default",
            &self.options.settings.malloc,
            &self.allocators,
            |value| value.clone(),
        ) {
            updated_settings
                .get_or_insert_with(|| self.options.settings.clone())
                .malloc = picked;
        }

        field_label(
            ui,
            rect(left, top + 408.0, 300.0, 18.0),
            "Additional Parameters",
        );
        let response = kit::input(
            ui,
            rect(left, top + 432.0, width, 36.0),
            "Additional Parameters",
            &mut self.extra_arguments,
            "-debug -cfg=…",
            true,
        );
        if response.lost_focus() {
            let arguments = split_arguments(&self.extra_arguments);
            if arguments != self.options.settings.extra_arguments {
                updated_settings
                    .get_or_insert_with(|| self.options.settings.clone())
                    .extra_arguments = arguments;
            }
        }
        if let Some(settings) = updated_settings {
            self.save_settings(settings);
        }

        kit::icon(
            ui,
            rect(left, top + 500.0, 15.0, 15.0),
            "terminal",
            kit::colors().accent,
        );
        kit::subheading(
            ui,
            rect(left + 22.0, top + 499.0, 260.0, 18.0),
            "LAUNCH COMMAND PREVIEW",
        );
        let command = self.cached_command_preview().to_owned();
        if kit::button("Copy CLI")
            .size(11.0)
            .show(ui, rect(pane.right() - 108.0, top + 494.0, 88.0, 26.0))
            .clicked()
        {
            ui.ctx().copy_text(command.clone());
            self.report(Ok("Launch command copied".into()));
        }
        let preview = Rect::from_min_max(
            pos2(left, top + 528.0),
            pos2(left + width, (pane.bottom() - 24.0).max(top + 560.0)),
        );
        kit::fill(ui, preview, kit::colors().input);
        kit::scroll(ui, preview.shrink(12.0), "command", |ui| {
            let mut job = egui::text::LayoutJob::single_section(
                command,
                egui::TextFormat {
                    font_id: Font::Mono.id(11.0),
                    color: kit::colors().text,
                    ..Default::default()
                },
            );
            job.wrap.max_width = ui.available_width().max(1.0);
            job.wrap.break_anywhere = true;
            ui.add(egui::Label::new(job).selectable(true));
        });
    }
}

fn field_label(ui: &Ui, area: Rect, value: &str) {
    kit::text(
        ui,
        area,
        value,
        Font::Medium.id(11.5),
        kit::colors().secondary,
        Align::Min,
    );
}

/// Dropdown for an optional setting; the first entry clears it.
/// Returns `Some(new_value)` only when the user picks a different value.
fn choice<T: Clone + PartialEq>(
    ui: &Ui,
    (label_area, area): (Rect, Rect),
    label: &str,
    automatic: &str,
    value: &Option<T>,
    values: &[T],
    show: impl Fn(&T) -> String,
) -> Option<Option<T>> {
    field_label(ui, label_area, label);
    let mut options = vec![automatic.to_owned()];
    options.extend(values.iter().map(&show));
    let current = value.as_ref().map_or_else(|| automatic.to_owned(), show);
    let index = kit::select(ui, area, label, &current, None, &options)?;
    let picked = index.checked_sub(1).map(|index| values[index].clone());
    (picked != *value).then_some(picked)
}

/// Inverse of [`launcher_options::split_arguments`], for showing saved arguments again.
pub(super) fn join_arguments(arguments: &[String]) -> String {
    arguments
        .iter()
        .map(|argument| {
            if argument.contains(char::is_whitespace) {
                format!("\"{argument}\"")
            } else {
                argument.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_with_spaces_survive_editing() {
        let arguments = split_arguments(r#" -debug "-cfg=C:\My Games\a.cfg"  -window "#);
        assert_eq!(arguments, ["-debug", r"-cfg=C:\My Games\a.cfg", "-window"]);
        assert_eq!(split_arguments(&join_arguments(&arguments)), arguments);
    }
}
