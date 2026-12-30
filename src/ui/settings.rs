//! Unified application settings: General app behavior, Look & Feel, and Language.
//! Arma 3 executable, startup flags, addons, and External Apps stay in their own screens.

use eframe::egui::{self, Align, Context, Rect, Stroke, StrokeKind, Ui, pos2, vec2};

use super::{
    App,
    dialogs::{Answer, Dialog, buttons, title_row},
    kit::{self, Font, rect},
};
use crate::look::{self, FontScale, Look, Palette, Rgb, UiFont};

const ISSUES: &str = "https://github.com/Pekururu/Stepoff/issues";

#[derive(Clone, Copy, PartialEq)]
pub(super) enum SettingsTab {
    General,
    LookAndFeel,
    Language,
}

impl SettingsTab {
    const ALL: [(Self, &'static str, f32); 3] = [
        (Self::General, "General", 92.0),
        (Self::LookAndFeel, "Look & Feel", 112.0),
        (Self::Language, "Language", 98.0),
    ];
}

pub(super) struct SettingsForm {
    tab: SettingsTab,
    close_on_launch: bool,
    check_repositories_on_start: bool,
    check_for_updates: bool,
    launch_teamspeak_with_arma: bool,
    include_mp_missions: bool,
    use_keyring: bool,
    notify_on_sync_complete: bool,
    language: String,
    language_notice: Option<Result<String, String>>,
    look: Look,
    /// The colour the sliders change: background, accent or text.
    role: usize,
    ts3_status: crate::ts3_theme::ThemeStatus,
    ts3_notice: Option<Result<String, String>>,
}

impl App {
    pub(super) fn open_settings(&mut self, tab: SettingsTab) {
        let settings = &self.options.settings;
        self.dialog = Some(Dialog::Settings(SettingsForm {
            tab,
            close_on_launch: settings.close_on_launch,
            check_repositories_on_start: settings.check_repositories_on_start,
            check_for_updates: settings.check_for_updates,
            launch_teamspeak_with_arma: settings.launch_teamspeak_with_arma,
            include_mp_missions: settings.include_mp_missions,
            use_keyring: settings.use_keyring,
            notify_on_sync_complete: settings.notify_on_sync_complete,
            language: settings.language.clone(),
            language_notice: None,
            look: self.look,
            role: 0,
            ts3_status: crate::ts3_theme::status(),
            ts3_notice: None,
        }));
    }

    pub(super) fn settings_dialog(
        &mut self,
        ctx: &Context,
        mut form: SettingsForm,
    ) -> Option<Dialog> {
        let before_look = form.look;
        let before_language = form.language.clone();
        let mut answer = Answer::Open;
        let mut ts3_action: Option<bool> = None;
        let mut open_languages_dir = false;

        let closed = kit::modal(ctx, "settings", vec2(660.0, 668.0), |ui, area| {
            let y = title_row(ui, area, "Settings");
            let mut x = area.left() + 24.0;
            for (tab, label, width) in SettingsTab::ALL {
                if kit::tab(ui, rect(x, y, width, 34.0), label, None, form.tab == tab) {
                    form.tab = tab;
                }
                x += width + 4.0;
            }
            ui.painter().line_segment(
                [
                    pos2(area.left() + 24.0, y + 34.0),
                    pos2(area.right() - 24.0, y + 34.0),
                ],
                Stroke::new(1.0_f32, kit::colors().border),
            );

            let content_top = y + 48.0;
            match form.tab {
                SettingsTab::General => general_tab(ui, area, content_top, &mut form),
                SettingsTab::LookAndFeel => {
                    ts3_action = look_tab(ui, area, content_top, &mut form);
                }
                SettingsTab::Language => {
                    open_languages_dir = language_tab(ui, area, content_top, &mut form);
                }
            }

            if kit::button("Report an issue")
                .icon("external-link")
                .show(
                    ui,
                    rect(area.left() + 24.0, area.bottom() - 50.0, 220.0, 34.0),
                )
                .on_hover_text(ISSUES)
                .clicked()
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(ISSUES));
            }
            answer = buttons(ui, area, kit::button("Save").primary(), true, None);
        });

        if open_languages_dir {
            match crate::i18n::languages_dir() {
                Ok(dir) => {
                    let _ = std::fs::create_dir_all(&dir);
                    self.open_path(&dir);
                }
                Err(error) => form.language_notice = Some(Err(error)),
            }
        }

        if form.look != before_look {
            kit::apply_look(ctx, &form.look);
        }
        if form.language != before_language {
            crate::i18n::set_language(&form.language);
        }
        if let Some(install) = ts3_action {
            form.ts3_notice = Some(if install {
                crate::ts3_theme::install(&form.look).map(|_| {
                    "Installed. Pick Stepoff for Theme & Icon Pack in TeamSpeak → Tools → Options → Design.".into()
                })
            } else {
                crate::ts3_theme::remove().map(|()| "TeamSpeak companion theme removed.".into())
            });
            form.ts3_status = crate::ts3_theme::status();
        }

        let kept = match answer {
            Answer::Open if !closed => return Some(Dialog::Settings(form)),
            Answer::Accept if self.may_save() => self.commit_settings(&form),
            _ => false,
        };
        if !kept {
            kit::apply_look(ctx, &self.look);
            crate::i18n::set_language(&self.options.settings.language);
        }
        None
    }

    fn commit_settings(&mut self, form: &SettingsForm) -> bool {
        let mut look_saved = true;
        if form.look != self.look {
            match look::save(&form.look) {
                Ok(()) => {
                    self.look = form.look;
                    if let Ok(true) = crate::ts3_theme::sync_if_installed(&self.look) {
                        self.report(Ok("Settings saved (TeamSpeak theme updated)".into()));
                    }
                }
                Err(error) => {
                    self.report(Err(error));
                    look_saved = false;
                }
            }
        }

        let current = &self.options.settings;
        let general_changed = form.close_on_launch != current.close_on_launch
            || form.check_repositories_on_start != current.check_repositories_on_start
            || form.check_for_updates != current.check_for_updates
            || form.launch_teamspeak_with_arma != current.launch_teamspeak_with_arma
            || form.include_mp_missions != current.include_mp_missions
            || form.use_keyring != current.use_keyring
            || form.notify_on_sync_complete != current.notify_on_sync_complete
            || form.language != current.language;
        if general_changed {
            let mp_changed = form.include_mp_missions != current.include_mp_missions;
            let mut settings = current.clone();
            settings.close_on_launch = form.close_on_launch;
            settings.check_repositories_on_start = form.check_repositories_on_start;
            settings.check_for_updates = form.check_for_updates;
            settings.launch_teamspeak_with_arma = form.launch_teamspeak_with_arma;
            settings.include_mp_missions = form.include_mp_missions;
            settings.use_keyring = form.use_keyring;
            settings.notify_on_sync_complete = form.notify_on_sync_complete;
            settings.language = form.language.clone();
            crate::i18n::set_language(&settings.language);
            self.save_settings(settings);
            if mp_changed {
                self.refresh_missions();
            }
        }

        look_saved
    }
}

fn general_tab(ui: &mut Ui, area: Rect, top: f32, form: &mut SettingsForm) {
    type Toggle = (
        &'static str,
        &'static str,
        fn(&SettingsForm) -> bool,
        fn(&mut SettingsForm) -> &mut bool,
    );

    const ITEMS: &[Toggle] = &[
        (
            "Close Stepoff on launch",
            "Exit Stepoff automatically after Arma 3 starts.",
            |f| f.close_on_launch,
            |f| &mut f.close_on_launch,
        ),
        (
            "Auto-check repos on startup",
            "Check configured repositories for addon updates when Stepoff opens.",
            |f| f.check_repositories_on_start,
            |f| &mut f.check_repositories_on_start,
        ),
        (
            "Check for Stepoff updates",
            "Look for new Stepoff releases on startup.",
            |f| f.check_for_updates,
            |f| &mut f.check_for_updates,
        ),
        (
            "Start TeamSpeak with Arma",
            "Launch TeamSpeak 3 alongside Arma 3 when starting the game.",
            |f| f.launch_teamspeak_with_arma,
            |f| &mut f.launch_teamspeak_with_arma,
        ),
        (
            "Include MP missions",
            "Also scan mpmissions for the Launch Target Eden Editor picker.",
            |f| f.include_mp_missions,
            |f| &mut f.include_mp_missions,
        ),
        (
            "Store passwords in OS keyring",
            "Use Windows Credential Manager or Linux Secret Service (falls back to local config).",
            |f| f.use_keyring,
            |f| &mut f.use_keyring,
        ),
        (
            "Notify when repo sync finishes",
            "Send a desktop notification when a background repository download completes.",
            |f| f.notify_on_sync_complete,
            |f| &mut f.notify_on_sync_complete,
        ),
    ];

    let left = area.left() + 24.0;
    let width = area.width() - 48.0;
    for (index, &(label, description, read, write)) in ITEMS.iter().enumerate() {
        let row = rect(left, top + index as f32 * 56.0, width, 50.0);
        kit::fill(ui, row, kit::colors().input);
        let value = read(form);
        if kit::checkbox(
            ui,
            kit::inset(row, 14.0, 14.0, 14.0),
            label,
            label,
            value,
            true,
        ) {
            *write(form) = !value;
        }
        let text_left = row.left() + 40.0;
        let text_width = row.width() - 54.0;
        kit::text(
            ui,
            rect(text_left, row.top() + 9.0, text_width, 18.0),
            label,
            Font::Medium.id(12.5),
            if value {
                kit::colors().text
            } else {
                kit::colors().secondary
            },
            Align::Min,
        );
        kit::text(
            ui,
            rect(text_left, row.top() + 29.0, text_width, 16.0),
            description,
            Font::Regular.id(11.0),
            kit::colors().muted,
            Align::Min,
        );
    }

    let note_y = top + ITEMS.len() as f32 * 56.0 + 10.0;
    let note = rect(left + 16.0, note_y, width - 16.0, 24.0);
    kit::dot(
        ui,
        pos2(left + 5.0, note.center().y),
        6.0,
        kit::colors().accent,
    );
    kit::text(
        ui,
        note,
        "Changes apply when you click Save.",
        Font::Regular.id(11.5),
        kit::colors().secondary,
        Align::Min,
    );
}

fn look_tab(ui: &mut Ui, area: Rect, top: f32, form: &mut SettingsForm) -> Option<bool> {
    palettes(ui, area.left() + 24.0, top, &mut form.look);
    sliders(ui, area, top + 78.0, form);
    typography_row(ui, area, top + 218.0, &mut form.look);
    let ts3_action = teamspeak_theme_row(
        ui,
        rect(area.left() + 24.0, top + 286.0, area.width() - 48.0, 74.0),
        &form.ts3_status,
        form.ts3_notice.as_ref(),
    );
    let colors = form.look.colors();
    if look::contrast(colors.background, colors.text) < 4.5 {
        let place = rect(area.left() + 24.0, top + 372.0, area.width() - 48.0, 20.0);
        let warning = "This text colour is hard to read on this background.";
        kit::text(
            ui,
            place,
            warning,
            Font::Medium.id(12.0),
            kit::colors().danger,
            Align::Min,
        );
    }
    ts3_action
}

fn typography_row(ui: &Ui, area: Rect, top: f32, look: &mut Look) {
    let left = area.left() + 24.0;
    kit::text(
        ui,
        rect(left, top, 280.0, 18.0),
        "Text size",
        Font::Medium.id(11.5),
        kit::colors().secondary,
        Align::Min,
    );
    for (index, scale) in FontScale::ALL.into_iter().enumerate() {
        let place = rect(left + index as f32 * 68.0, top + 22.0, 62.0, 30.0);
        if kit::tab(ui, place, scale.label(), None, look.font_scale == scale) {
            look.font_scale = scale;
        }
    }

    let font_left = left + 312.0;
    kit::text(
        ui,
        rect(font_left, top, 280.0, 18.0),
        "Font family",
        Font::Medium.id(11.5),
        kit::colors().secondary,
        Align::Min,
    );
    for (index, font) in UiFont::ALL.into_iter().enumerate() {
        let place = rect(font_left + index as f32 * 94.0, top + 22.0, 88.0, 30.0);
        if kit::tab(ui, place, font.label(), None, look.ui_font == font) {
            look.ui_font = font;
        }
    }
}

fn language_tab(ui: &mut Ui, area: Rect, top: f32, form: &mut SettingsForm) -> bool {
    let left = area.left() + 24.0;
    let width = area.width() - 48.0;

    let heading_rect = rect(left, top, width, 18.0);
    let heading = ui.interact(
        heading_rect,
        ui.id().with("display-language-heading"),
        egui::Sense::hover(),
    );
    heading.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Label, true, "Display language")
    });
    kit::text(
        ui,
        heading_rect,
        "Display language",
        Font::Medium.id(12.0),
        kit::colors().secondary,
        Align::Min,
    );

    let options = crate::i18n::available_languages();
    const COLS: usize = 4;
    const GAP: f32 = 8.0;
    const CARD_H: f32 = 48.0;
    let grid_height = 4.0 * (CARD_H + GAP);
    let grid_rect = rect(left, top + 24.0, width, grid_height);

    kit::scroll(ui, grid_rect, "language-flag-grid", |ui| {
        for chunk in options.chunks(COLS) {
            let (row_rect, _) = kit::row(ui, CARD_H + GAP, egui::Sense::hover());
            let card_w = (row_rect.width() - GAP * (COLS as f32 - 1.0)) / COLS as f32;
            for (col, opt) in chunk.iter().enumerate() {
                let card = rect(
                    row_rect.left() + col as f32 * (card_w + GAP),
                    row_rect.top(),
                    card_w,
                    CARD_H,
                );
                let active = opt.code.eq_ignore_ascii_case(&form.language);
                let response = ui.interact(
                    card,
                    ui.id().with(("lang-card", &opt.code)),
                    egui::Sense::click(),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, opt.label())
                });
                let hovered = response.hovered();
                let colors = kit::colors();
                let fill = if active || hovered {
                    colors.input
                } else {
                    colors.surface
                };
                kit::fill(ui, card, fill);
                let stroke = if active {
                    Stroke::new(1.5_f32, colors.accent)
                } else if hovered {
                    Stroke::new(1.0_f32, colors.muted)
                } else {
                    Stroke::new(1.0_f32, colors.border)
                };
                ui.painter().rect_stroke(
                    card,
                    egui::CornerRadius::same(2),
                    stroke,
                    StrokeKind::Inside,
                );

                let flag_rect = rect(card.left() + 9.0, card.center().y - 11.0, 32.0, 22.0);
                super::flags::paint(ui, flag_rect, &opt.code);

                let text_left = flag_rect.right() + 8.0;
                let text_w = (card.right() - text_left - 6.0).max(20.0);
                kit::text(
                    ui,
                    rect(text_left, card.top() + 8.0, text_w, 16.0),
                    &opt.native_name,
                    Font::Medium.id(11.5),
                    if active {
                        colors.text
                    } else {
                        colors.secondary
                    },
                    Align::Min,
                );
                kit::text(
                    ui,
                    rect(text_left, card.top() + 25.0, text_w, 14.0),
                    &opt.english_name,
                    Font::Regular.id(10.0),
                    colors.muted,
                    Align::Min,
                );

                if response.clicked() {
                    form.language = opt.code.clone();
                }
                response.on_hover_text(opt.label());
            }
        }
    });

    let mut card_top = grid_rect.bottom() + 10.0;
    if crate::i18n::is_cjk(&form.language) && !kit::has_cjk_fallback() {
        kit::text(
            ui,
            rect(left, card_top, width, 18.0),
            "No system CJK font found — install Noto Sans CJK for Chinese/Japanese/Korean glyphs.",
            Font::Regular.id(11.0),
            kit::colors().danger,
            Align::Min,
        );
        card_top += 22.0;
    }

    let card = rect(left, card_top, width, 114.0);
    kit::fill(ui, card, kit::colors().input);
    kit::text(
        ui,
        rect(card.left() + 16.0, card.top() + 12.0, width - 32.0, 18.0),
        "Custom translation packs",
        Font::Semi.id(12.5),
        kit::colors().text,
        Align::Min,
    );
    kit::paragraph(
        ui,
        rect(card.left() + 16.0, card.top() + 34.0, width - 32.0, 36.0),
        "Drop a .toml file into your Stepoff languages folder to add or override translations. Untranslated labels fall back to English.",
        kit::colors().secondary,
    );
    if kit::button("Export template")
        .show(
            ui,
            rect(card.left() + 16.0, card.bottom() - 40.0, 136.0, 30.0),
        )
        .clicked()
    {
        form.language_notice = Some(
            crate::i18n::export_template()
                .map(|path| format!("Saved template to {}", path.display())),
        );
    }
    let open_dir = kit::button("Open languages folder")
        .show(
            ui,
            rect(card.left() + 162.0, card.bottom() - 40.0, 168.0, 30.0),
        )
        .clicked();
    if let Some(notice) = &form.language_notice {
        let (text, color) = match notice {
            Ok(msg) => (msg.as_str(), kit::colors().accent),
            Err(err) => (err.as_str(), kit::colors().danger),
        };
        kit::text(
            ui,
            rect(left, card.bottom() + 8.0, width, 20.0),
            text,
            Font::Regular.id(11.5),
            color,
            Align::Min,
        );
    }
    open_dir
}

fn teamspeak_theme_row(
    ui: &mut Ui,
    area: Rect,
    status: &crate::ts3_theme::ThemeStatus,
    notice: Option<&Result<String, String>>,
) -> Option<bool> {
    kit::fill(ui, area, kit::colors().input);
    let left = area.left() + 14.0;
    let text_width = area.width() - 230.0;
    kit::text(
        ui,
        rect(left, area.top() + 10.0, text_width, 18.0),
        "TeamSpeak 3 companion theme & icons",
        Font::Semi.id(12.0),
        kit::colors().text,
        Align::Min,
    );
    let (subtitle, subtitle_color) = match notice {
        Some(Ok(msg)) => (msg.as_str(), kit::colors().accent),
        Some(Err(err)) => (err.as_str(), kit::colors().danger),
        None if status.installed => (
            "Installed · pick Stepoff for Theme & Icon Pack in TeamSpeak Design",
            kit::colors().secondary,
        ),
        None if status.teamspeak_found => (
            "Unified dark stylepack + full Flea-cut icon set, synced with this palette",
            kit::colors().secondary,
        ),
        None => (
            "Install TeamSpeak 3 first to enable the companion theme",
            kit::colors().muted,
        ),
    };
    kit::paragraph(
        ui,
        rect(left, area.top() + 30.0, text_width, 36.0),
        subtitle,
        subtitle_color,
    );

    let mut action = None;
    let primary_rect = rect(area.right() - 122.0, area.top() + 20.0, 108.0, 32.0);
    if !status.installed {
        if kit::button("Install Theme")
            .size(11.5)
            .enabled(status.teamspeak_found)
            .show(ui, primary_rect)
            .clicked()
        {
            action = Some(true);
        }
    } else {
        if kit::button("Update Theme")
            .size(11.5)
            .enabled(status.teamspeak_found)
            .show(ui, primary_rect)
            .clicked()
        {
            action = Some(true);
        }
        let remove_rect = rect(primary_rect.left() - 84.0, primary_rect.top(), 76.0, 32.0);
        if kit::button("Remove")
            .size(11.5)
            .show(ui, remove_rect)
            .clicked()
        {
            action = Some(false);
        }
    }
    action
}

fn palettes(ui: &Ui, left: f32, top: f32, look: &mut Look) {
    for (index, palette) in Palette::ALL.into_iter().enumerate() {
        let card = rect(left + 100.0 * index as f32, top, 92.0, 64.0);
        let name = format!("{palette:?}");
        let response = kit::clickable(ui, card, ui.id().with(&name), &name, true);
        let shades = kit::colors();
        let border = if look.palette == palette {
            Stroke::new(2.0_f32, shades.accent)
        } else if response.hovered() {
            Stroke::new(1.0_f32, shades.secondary)
        } else {
            Stroke::new(1.0_f32, shades.border)
        };
        kit::fill(ui, card, shades.input);
        let colors = look.of(palette);
        for (part, color) in [colors.background, colors.accent, colors.text]
            .into_iter()
            .enumerate()
        {
            let swatch = rect(
                card.left() + 7.0 + 78.0 / 3.0 * part as f32,
                card.top() + 7.0,
                78.0 / 3.0,
                24.0,
            );
            ui.painter().rect_filled(swatch, 0.0, kit::color(color));
        }
        kit::text(
            ui,
            Rect::from_min_max(pos2(card.left() + 8.0, card.top() + 34.0), card.max),
            &name,
            Font::Medium.id(12.0),
            shades.text,
            Align::Min,
        );
        ui.painter()
            .rect_stroke(card, 2.0, border, StrokeKind::Inside);
        kit::focus_ring(ui, card, &response);
        if response.clicked() {
            look.palette = palette;
        }
    }
}

fn sliders(ui: &mut Ui, area: Rect, top: f32, form: &mut SettingsForm) {
    let left = area.left() + 24.0;
    for (role, name) in ["Background", "Accent", "Text"].into_iter().enumerate() {
        let place = rect(left + 112.0 * role as f32, top, 104.0, 32.0);
        if kit::tab(ui, place, name, None, form.role == role) {
            form.role = role;
        }
    }
    // Changing a palette's colour starts the custom one from there.
    let mut colors = form.look.colors();
    let color: &mut Rgb = match form.role {
        0 => &mut colors.background,
        1 => &mut colors.accent,
        _ => &mut colors.text,
    };
    let swatch = rect(left + 336.0, top, area.width() - 48.0 - 336.0, 32.0);
    kit::fill(ui, swatch, kit::colors().border);
    kit::fill(ui, swatch.shrink(1.0), kit::color(*color));

    let mut changed = false;
    for (channel, name) in ["Red", "Green", "Blue"].into_iter().enumerate() {
        let y = top + 42.0 + 30.0 * channel as f32;
        let (font, shade) = (Font::Medium.id(12.0), kit::colors().secondary);
        kit::text(ui, rect(left, y, 60.0, 24.0), name, font, shade, Align::Min);
        let place = rect(left + 72.0, y, 520.0, 24.0);
        let builder = egui::UiBuilder::new()
            .max_rect(place)
            .layout(egui::Layout::left_to_right(Align::Center));
        ui.scope_builder(builder, |ui| {
            ui.spacing_mut().slider_width = 460.0;
            ui.visuals_mut().widgets.inactive.bg_fill = kit::colors().border;
            let slider = egui::Slider::new(&mut color[channel], 0..=255)
                .show_value(false)
                .trailing_fill(true);
            let response = ui.add(slider);
            response
                .widget_info(|| egui::WidgetInfo::slider(true, f64::from(color[channel]), name));
            changed |= response.changed();
        });
        let value = color[channel].to_string();
        let (place, shade) = (rect(left + 542.0, y, 50.0, 24.0), kit::colors().text);
        kit::text(ui, place, &value, Font::Medium.id(12.0), shade, Align::Max);
    }
    if changed {
        form.look = Look {
            palette: Palette::Custom,
            custom: colors,
            ..form.look
        };
    }
}
