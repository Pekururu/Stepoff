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
    &'static str,
    Option<&'static str>,
    fn(&LauncherSettings) -> bool,
    fn(&mut LauncherSettings) -> &mut bool,
);

const FLAGS: [Flag; 14] = [
    (
        "Fullscreen",
        "Arma3.cfg",
        "Runs Arma 3 in exclusive fullscreen by setting displayMode=0 in Arma3.cfg before launch.",
        None,
        |s| s.fullscreen,
        |s| &mut s.fullscreen,
    ),
    (
        "Borderless Window",
        "Arma3.cfg",
        "Runs Arma 3 in a fullscreen borderless window (displayMode=2) for fast Alt-Tab switching.",
        None,
        |s| s.borderless,
        |s| &mut s.borderless,
    ),
    (
        "Windowed Mode",
        "-window",
        "Starts Arma 3 in a standard resizable desktop window.",
        None,
        |s| s.windowed,
        |s| &mut s.windowed,
    ),
    (
        "No Splash Screen",
        "-noSplash",
        "Skips the startup publisher logos and splash screens for faster loading.",
        None,
        |s| s.no_splash,
        |s| &mut s.no_splash,
    ),
    (
        "Skip Intro",
        "-skipIntro",
        "Disables the animated background scenes in the main menu.",
        None,
        |s| s.skip_intro,
        |s| &mut s.skip_intro,
    ),
    (
        "Default World Empty",
        "-world=empty",
        "Loads an empty map on the main menu instead of a full terrain to cut startup time and RAM use.",
        None,
        |s| s.world_empty,
        |s| &mut s.world_empty,
    ),
    (
        "Enable Hyper-Threading",
        "-enableHT",
        "Allows Arma 3 to use logical hyper-threaded CPU cores alongside physical cores.",
        None,
        |s| s.enable_ht,
        |s| &mut s.enable_ht,
    ),
    (
        "Use Huge Pages",
        "-hugePages",
        "Requests large memory pages from the OS for the memory allocator to reduce memory overhead.",
        None,
        |s| s.huge_pages,
        |s| &mut s.huge_pages,
    ),
    (
        "Show Script Errors",
        "-showScriptErrors",
        "Shows SQF script error popups on screen; helpful for mission editing and mod debugging.",
        None,
        |s| s.show_script_errors,
        |s| &mut s.show_script_errors,
    ),
    (
        "No Pause",
        "-noPause",
        "Keeps Arma 3 running when the game window loses focus instead of pausing.",
        None,
        |s| s.no_pause,
        |s| &mut s.no_pause,
    ),
    (
        "File Patching",
        "-filePatching",
        "Allows Arma 3 to load unpacked scripts and configs directly from disk for mod development.",
        Some("Caution: most multiplayer servers reject clients with -filePatching enabled."),
        |s| s.file_patching,
        |s| &mut s.file_patching,
    ),
    (
        "No Logs",
        "-noLogs",
        "Stops Arma 3 from writing the diagnostic RPT log file during play.",
        Some("Caution: hides crash and script diagnostics needed when troubleshooting issues."),
        |s| s.no_logs,
        |s| &mut s.no_logs,
    ),
    (
        "Check Signatures",
        "-checkSignatures",
        "Verifies all loaded addon PBO signatures locally during startup.",
        Some("Caution: slows startup and may flag or block unsigned local mods."),
        |s| s.check_signatures,
        |s| &mut s.check_signatures,
    ),
    (
        "Headless Client",
        "-client",
        "Starts Arma 3 as a headless AI client without rendering graphics or audio.",
        Some(
            "Caution: not for normal gameplay — use only when running a dedicated headless client.",
        ),
        |s| s.headless_client,
        |s| &mut s.headless_client,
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
        self.flags(ui, &FLAGS, pane, top + 188.0, 44.0);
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
        for (index, (label, argument, description, warning, read, write)) in
            flags.iter().enumerate()
        {
            let row = rect(
                pane.left() + 32.0 + (index % 2) as f32 * column,
                top + (index / 2) as f32 * height,
                column - 34.0,
                38.0,
            );
            let value = read(&self.options.settings);
            let toggled = kit::checkbox(
                ui,
                kit::inset(row, 0.0, 14.0, 14.0),
                label,
                label,
                value,
                true,
            );
            let arg_width = kit::text(
                ui,
                row,
                argument,
                Font::Mono.id(10.0),
                kit::colors().muted,
                Align::Max,
            );
            let label_right = (row.right() - arg_width - 8.0).max(row.left() + 40.0);
            kit::text(
                ui,
                Rect::from_min_max(
                    pos2(row.left() + 22.0, row.top()),
                    pos2(label_right, row.bottom()),
                ),
                label,
                Font::Medium.id(12.0),
                if value {
                    kit::colors().text
                } else {
                    kit::colors().secondary
                },
                Align::Min,
            );
            ui.interact(
                row,
                ui.id().with(("flag-tip", *label)),
                egui::Sense::hover(),
            )
            .on_hover_ui(|ui| parameter_tooltip(ui, description, *warning));
            if toggled {
                let mut settings = self.options.settings.clone();
                *write(&mut settings) = !value;
                settings.keep_one_display_mode(&self.options.settings);
                self.save_settings(settings);
            }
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
            "Limits how many CPU cores Arma 3 uses. Leave on Auto for most systems.",
            None,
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
            "Controls which background tasks (file I/O, textures, geometry) run on dedicated worker threads.",
            None,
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
            "Sets an explicit cap (in MB) on system RAM Arma 3 may allocate.",
            Some(
                "Caution: leave on Auto unless troubleshooting; too-low limits can cause crashes.",
            ),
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
            "Overrides the amount of GPU VRAM (in MB) Arma 3 assumes is available.",
            Some("Caution: leave on Auto unless your GPU memory is misdetected."),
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
            "Selects an alternative memory allocator DLL from Arma 3's Dll folder.",
            Some(
                "Caution: non-default allocators can affect stability; keep Game default if unsure.",
            ),
            &self.options.settings.malloc,
            &self.allocators,
            |value| value.clone(),
        ) {
            updated_settings
                .get_or_insert_with(|| self.options.settings.clone())
                .malloc = picked;
        }

        let extra_label = rect(left, top + 408.0, 300.0, 18.0);
        field_label(ui, extra_label, "Additional Parameters");
        ui.interact(
            extra_label,
            ui.id().with("extra-params-tip"),
            egui::Sense::hover(),
        )
        .on_hover_ui(|ui| {
            parameter_tooltip(
                ui,
                "Extra command-line arguments appended when launching Arma 3 (quote paths containing spaces).",
                Some("Caution: -mod= and BattlEye flags are managed by Stepoff and cannot be overridden here."),
            );
        });
        let input_width = width - 40.0;
        let response = kit::input(
            ui,
            rect(left, top + 432.0, input_width, 36.0),
            "Additional Parameters",
            &mut self.extra_arguments,
            "-debug -cfg=…",
            true,
        );
        let history_btn = kit::icon_button("chevron-down", "Parameter history")
            .show(ui, rect(left + input_width + 6.0, top + 432.0, 34.0, 36.0))
            .on_hover_text("Recent and pinned parameter presets");
        let mut apply_snippet: Option<String> = None;
        let mut pin_toggle: Option<String> = None;
        let mut remove_snippet: Option<String> = None;
        let current_trimmed = self.extra_arguments.trim().to_owned();
        let pinned = self.options.settings.pinned_extra_arguments.clone();
        let recent: Vec<String> = self
            .options
            .settings
            .recent_extra_arguments
            .iter()
            .filter(|item| !pinned.contains(*item))
            .cloned()
            .collect();
        let menu_width = width.clamp(280.0, 440.0);
        egui::Popup::menu(&history_btn)
            .width(menu_width)
            .show(|ui| {
                kit::style_menu(ui);
                ui.set_min_width(menu_width);
                if !current_trimmed.is_empty() {
                    let is_pinned = pinned.contains(&current_trimmed);
                    ui.horizontal(|ui| {
                        let pin_label = if is_pinned {
                            "Unpin current"
                        } else {
                            "Pin current"
                        };
                        if ui.button(pin_label).clicked() {
                            pin_toggle = Some(current_trimmed.clone());
                        }
                        if ui.button("Clear field").clicked() {
                            apply_snippet = Some(String::new());
                        }
                    });
                    ui.separator();
                }
                if !pinned.is_empty() {
                    kit::menu_section(ui, "PINNED");
                    for item in &pinned {
                        ui.horizontal(|ui| {
                            if ui
                                .selectable_label(current_trimmed == *item, item)
                                .clicked()
                            {
                                apply_snippet = Some(item.clone());
                            }
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("×").on_hover_text("Remove").clicked() {
                                    remove_snippet = Some(item.clone());
                                }
                                if ui.small_button("Unpin").clicked() {
                                    pin_toggle = Some(item.clone());
                                }
                            });
                        });
                    }
                }
                if !recent.is_empty() {
                    if !pinned.is_empty() {
                        ui.separator();
                    }
                    kit::menu_section(ui, "RECENT");
                    for item in &recent {
                        ui.horizontal(|ui| {
                            if ui
                                .selectable_label(current_trimmed == *item, item)
                                .clicked()
                            {
                                apply_snippet = Some(item.clone());
                            }
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("×").on_hover_text("Remove").clicked() {
                                    remove_snippet = Some(item.clone());
                                }
                                if ui.small_button("Pin").clicked() {
                                    pin_toggle = Some(item.clone());
                                }
                            });
                        });
                    }
                }
                if pinned.is_empty() && recent.is_empty() {
                    ui.weak("No saved or recent parameters yet.");
                }
            });

        if let Some(snippet) = apply_snippet {
            self.extra_arguments = snippet.clone();
            let arguments = split_arguments(&snippet);
            let next = updated_settings.get_or_insert_with(|| self.options.settings.clone());
            next.extra_arguments = arguments;
            if !snippet.trim().is_empty() {
                next.record_extra_arguments(&snippet);
            }
        } else if response.lost_focus() {
            let arguments = split_arguments(&self.extra_arguments);
            if arguments != self.options.settings.extra_arguments {
                let next = updated_settings.get_or_insert_with(|| self.options.settings.clone());
                next.extra_arguments = arguments;
                next.record_extra_arguments(&self.extra_arguments);
            }
        }
        if let Some(item) = pin_toggle {
            let next = updated_settings.get_or_insert_with(|| self.options.settings.clone());
            next.toggle_pin_extra_arguments(&item);
            if !item.trim().is_empty() {
                next.record_extra_arguments(&item);
            }
        }
        if let Some(item) = remove_snippet {
            updated_settings
                .get_or_insert_with(|| self.options.settings.clone())
                .remove_extra_arguments_entry(&item);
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

fn parameter_tooltip(ui: &mut Ui, description: &str, warning: Option<&str>) {
    ui.set_max_width(300.0);
    ui.label(
        egui::RichText::new(description)
            .font(Font::Regular.id(11.5))
            .color(kit::colors().text),
    );
    if let Some(caution) = warning {
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(format!("⚠ {caution}"))
                .font(Font::Medium.id(11.0))
                .color(kit::colors().danger),
        );
    }
}

/// Dropdown for an optional setting; the first entry clears it.
/// Returns `Some(new_value)` only when the user picks a different value.
#[allow(clippy::too_many_arguments)]
fn choice<T: Clone + PartialEq>(
    ui: &Ui,
    (label_area, area): (Rect, Rect),
    label: &str,
    automatic: &str,
    description: &str,
    warning: Option<&str>,
    value: &Option<T>,
    values: &[T],
    show: impl Fn(&T) -> String,
) -> Option<Option<T>> {
    field_label(ui, label_area, label);
    let hover_area = label_area.union(area);
    let mut options = vec![automatic.to_owned()];
    options.extend(values.iter().map(&show));
    let current = value.as_ref().map_or_else(|| automatic.to_owned(), show);
    let picked = kit::select(ui, area, label, &current, None, &options)
        .map(|index| index.checked_sub(1).map(|index| values[index].clone()));
    ui.interact(
        hover_area,
        ui.id().with(("choice-tip", label)),
        egui::Sense::hover(),
    )
    .on_hover_ui(|ui| parameter_tooltip(ui, description, warning));
    picked.filter(|choice| choice != value)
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
