//! Launcher Options: startup flags, performance values and command preview.

use eframe::egui::{self, Align, Rect, Ui, pos2};

use super::{
    App, FolderTarget,
    addons::{panes, plain_path},
    kit::{self, Font, rect},
};
use crate::launcher_options::LauncherSettings;

type Flag = (
    &'static str,
    &'static str,
    fn(&mut LauncherSettings) -> &mut bool,
);

const FLAGS: [Flag; 12] = [
    ("No Splash Screen", "-noSplash", |s| &mut s.no_splash),
    ("Skip Intro", "-skipIntro", |s| &mut s.skip_intro),
    ("Default World Empty", "-world=empty", |s| {
        &mut s.world_empty
    }),
    ("Enable Hyper-Threading", "-enableHT", |s| &mut s.enable_ht),
    ("Use Huge Pages", "-hugePages", |s| &mut s.huge_pages),
    ("Windowed Mode", "-window", |s| &mut s.windowed),
    ("Show Script Errors", "-showScriptErrors", |s| {
        &mut s.show_script_errors
    }),
    ("No Pause", "-noPause", |s| &mut s.no_pause),
    ("File Patching", "-filePatching", |s| &mut s.file_patching),
    ("No Logs", "-noLogs", |s| &mut s.no_logs),
    ("Check Signatures", "-checkSignatures", |s| {
        &mut s.check_signatures
    }),
    ("Headless Client", "-client", |s| &mut s.headless_client),
];

const BEHAVIOR: &[Flag] = &[
    ("Close Stepoff on launch", "", |s| &mut s.close_on_launch),
    ("Auto-check repos on startup", "", |s| {
        &mut s.check_repositories_on_start
    }),
];

impl App {
    pub(super) fn launcher_options_screen(&mut self, ui: &mut Ui, body: Rect) {
        let (left, right) = panes(body);
        self.parameters_pane(ui, left);
        self.performance_pane(ui, right);
    }

    fn parameters_pane(&mut self, ui: &mut Ui, pane: Rect) {
        kit::fill(ui, pane, kit::SURFACE);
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
        kit::fill(ui, path, kit::INPUT);
        let executable = self.options.environment.executable.as_deref();
        kit::text(
            ui,
            path.shrink2(egui::vec2(12.0, 0.0)),
            executable.map_or(
                if self.scanning {
                    "Looking for Arma 3…"
                } else {
                    "Not found. Browse to your Arma 3 folder."
                },
                plain_path,
            ),
            Font::Mono.id(11.0),
            if executable.is_some() || self.scanning {
                kit::TEXT
            } else {
                kit::DANGER
            },
            Align::Min,
        );

        kit::subheading(ui, rect(left, top + 166.0, 300.0, 18.0), "RUN PARAMETERS");
        self.flags(ui, &FLAGS, pane, top + 196.0, 48.0);
        kit::subheading(
            ui,
            rect(left, top + 516.0, 300.0, 18.0),
            "LAUNCHER BEHAVIOR",
        );
        self.flags(ui, BEHAVIOR, pane, top + 544.0, 38.0);
        let note = rect(left + 30.0, pane.bottom() - 44.0, pane.width() - 70.0, 32.0);
        kit::dot(
            ui,
            pos2(note.left() - 11.0, note.center().y),
            6.0,
            kit::ACCENT,
        );
        kit::text(
            ui,
            note,
            "Changes are saved automatically and used at the next launch.",
            Font::Regular.id(11.5),
            kit::SECONDARY,
            Align::Min,
        );
    }

    fn flags(&mut self, ui: &mut Ui, flags: &[Flag], pane: Rect, top: f32, height: f32) {
        let column = (pane.width() - 32.0) / 2.0;
        for (index, (label, argument, access)) in flags.iter().enumerate() {
            let row = rect(
                pane.left() + 32.0 + (index % 2) as f32 * column,
                top + (index / 2) as f32 * height,
                column - 34.0,
                38.0,
            );
            let mut settings = self.options.settings.clone();
            let value = access(&mut settings);
            if kit::checkbox(
                ui,
                kit::inset(row, 0.0, 14.0, 14.0),
                label,
                label,
                *value,
                true,
            ) {
                *value = !*value;
                self.save_settings(settings);
                continue;
            }
            kit::text(
                ui,
                Rect::from_min_max(pos2(row.left() + 22.0, row.top()), row.max),
                label,
                Font::Medium.id(12.0),
                if *value { kit::TEXT } else { kit::SECONDARY },
                Align::Min,
            );
            kit::text(
                ui,
                row,
                argument,
                Font::Mono.id(10.0),
                kit::MUTED,
                Align::Max,
            );
        }
    }

    fn performance_pane(&mut self, ui: &mut Ui, pane: Rect) {
        kit::fill(ui, pane, kit::SURFACE);
        let (left, top, width) = (pane.left() + 20.0, pane.top(), pane.width() - 40.0);
        kit::heading(
            ui,
            rect(left, top, 400.0, 44.0),
            "PERFORMANCE & COMMAND PREVIEW",
        );
        let before = &self.options.settings;
        let mut settings = before.clone();
        let threads = std::thread::available_parallelism().map_or(1, |count| count.get());
        let mut changed = false;

        let field = |index: f32| {
            (
                rect(left, top + 64.0 + index * 68.0, width, 18.0),
                rect(left, top + 88.0 + index * 68.0, width, 34.0),
            )
        };
        let cpu = (1..=threads.min(usize::from(u8::MAX)) as u8).collect::<Vec<_>>();
        changed |= choice(
            ui,
            field(0.0),
            "CPU Count (-cpuCount)",
            &format!("Auto ({threads} logical threads)"),
            &mut settings.cpu_count,
            &cpu,
            |value| value.to_string(),
        );
        changed |= choice(
            ui,
            field(1.0),
            "Extra Threads (-exThreads)",
            "Auto",
            &mut settings.ex_threads,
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
        );
        changed |= choice(
            ui,
            field(2.0),
            "Max System Memory (-maxMem)",
            "Auto",
            &mut settings.max_memory,
            &[2048, 4096, 8192, 12288, 16384, 24576, 32768],
            |value| format!("{value} MB"),
        );
        changed |= choice(
            ui,
            field(3.0),
            "Max Video Memory (-maxVRAM)",
            "Auto",
            &mut settings.max_vram,
            &[2048, 4096, 6144, 8192, 12288, 16384, 24576],
            |value| format!("{value} MB"),
        );
        changed |= choice(
            ui,
            field(4.0),
            "Memory Allocator (-malloc)",
            "Game default",
            &mut settings.malloc,
            &self.allocators,
            |value| value.clone(),
        );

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
            if arguments != settings.extra_arguments {
                settings.extra_arguments = arguments;
                changed = true;
            }
        }
        if changed {
            self.save_settings(settings);
        }

        kit::icon(
            ui,
            rect(left, top + 500.0, 15.0, 15.0),
            "terminal",
            kit::ACCENT,
        );
        kit::subheading(
            ui,
            rect(left + 22.0, top + 499.0, 260.0, 18.0),
            "LAUNCH COMMAND PREVIEW",
        );
        let command = self.command_preview();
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
        kit::fill(ui, preview, kit::INPUT);
        kit::scroll(ui, preview.shrink(12.0), "command", |ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(command)
                        .font(Font::Mono.id(11.0))
                        .color(kit::TEXT),
                )
                .wrap()
                .selectable(true),
            );
        });
    }
}

fn field_label(ui: &Ui, area: Rect, value: &str) {
    kit::text(
        ui,
        area,
        value,
        Font::Medium.id(11.5),
        kit::SECONDARY,
        Align::Min,
    );
}

/// Dropdown for an optional setting; the first entry clears it.
fn choice<T: Clone + PartialEq>(
    ui: &Ui,
    (label_area, area): (Rect, Rect),
    label: &str,
    automatic: &str,
    value: &mut Option<T>,
    values: &[T],
    show: impl Fn(&T) -> String,
) -> bool {
    field_label(ui, label_area, label);
    let mut options = vec![automatic.to_owned()];
    options.extend(values.iter().map(&show));
    let current = value.as_ref().map_or_else(|| automatic.to_owned(), show);
    let Some(index) = kit::select(ui, area, label, &current, None, &options) else {
        return false;
    };
    let picked = index.checked_sub(1).map(|index| values[index].clone());
    let changed = picked != *value;
    *value = picked;
    changed
}

/// Splits on spaces, keeping `"quoted parts"` together. Nothing here reaches a
/// shell: every argument is handed to the game separately.
fn split_arguments(value: &str) -> Vec<String> {
    let mut arguments = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for character in value.chars() {
        match character {
            '"' => quoted = !quoted,
            character if character.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    arguments.push(std::mem::take(&mut current));
                }
            }
            character => current.push(character),
        }
    }
    if !current.is_empty() {
        arguments.push(current);
    }
    arguments
}

/// Inverse of [`split_arguments`], for showing saved arguments again.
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
