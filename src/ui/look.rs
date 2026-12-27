//! Look and Feel: palettes, or colours of the user's own. Changes show at once
//! and are kept with Save.
use eframe::egui::{self, Align, Context, Rect, Stroke, StrokeKind, Ui, pos2, vec2};

use super::{
    App,
    dialogs::{Answer, Dialog, buttons, title_row},
    kit::{self, Font, rect},
};
use crate::look::{self, Look, Palette, Rgb};

pub(super) struct LookForm {
    look: Look,
    /// The colour the sliders change: background, accent or text.
    role: usize,
}

impl App {
    pub(super) fn open_look(&mut self) {
        self.dialog = Some(Dialog::Look(LookForm {
            look: self.look,
            role: 0,
        }));
    }

    pub(super) fn look_dialog(&mut self, ctx: &Context, mut form: LookForm) -> Option<Dialog> {
        let before = form.look;
        let mut answer = Answer::Open;
        let closed = kit::modal(ctx, "look", vec2(620.0, 392.0), |ui, area| {
            let y = title_row(ui, area, "Look and Feel");
            palettes(ui, area.left() + 24.0, y, &mut form.look);
            sliders(ui, area, y + 84.0, &mut form);
            let colors = form.look.colors();
            if look::contrast(colors.background, colors.text) < 4.5 {
                let place = rect(area.left() + 24.0, area.bottom() - 84.0, 572.0, 20.0);
                let warning = "This text colour is hard to read on this background.";
                let font = Font::Medium.id(12.0);
                kit::text(ui, place, warning, font, kit::colors().danger, Align::Min);
            }
            answer = buttons(ui, area, kit::button("Save").primary(), true, None);
        });
        if form.look != before {
            kit::apply(ctx, &form.look.colors());
        }
        let kept = match answer {
            Answer::Open if !closed => return Some(Dialog::Look(form)),
            Answer::Accept if self.may_save() => match look::save(&form.look) {
                Ok(()) => {
                    self.look = form.look;
                    true
                }
                Err(error) => {
                    self.report(Err(error));
                    false
                }
            },
            _ => false,
        };
        if !kept {
            kit::apply(ctx, &self.look.colors());
        }
        None
    }
}

fn palettes(ui: &Ui, left: f32, top: f32, look: &mut Look) {
    for (index, palette) in Palette::ALL.into_iter().enumerate() {
        let card = rect(left + 96.8 * index as f32, top, 88.0, 64.0);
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
                card.left() + 7.0 + 74.0 / 3.0 * part as f32,
                card.top() + 7.0,
                74.0 / 3.0,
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

fn sliders(ui: &mut Ui, area: Rect, top: f32, form: &mut LookForm) {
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
    let swatch = rect(left + 336.0, top, 236.0, 32.0);
    kit::fill(ui, swatch, kit::colors().border);
    kit::fill(ui, swatch.shrink(1.0), kit::color(*color));

    let mut changed = false;
    for (channel, name) in ["Red", "Green", "Blue"].into_iter().enumerate() {
        let y = top + 44.0 + 32.0 * channel as f32;
        let (font, shade) = (Font::Medium.id(12.0), kit::colors().secondary);
        kit::text(ui, rect(left, y, 60.0, 24.0), name, font, shade, Align::Min);
        let place = rect(left + 72.0, y, 500.0, 24.0);
        let builder = egui::UiBuilder::new()
            .max_rect(place)
            .layout(egui::Layout::left_to_right(Align::Center));
        ui.scope_builder(builder, |ui| {
            ui.spacing_mut().slider_width = 440.0;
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
        let (place, shade) = (rect(left + 522.0, y, 50.0, 24.0), kit::colors().text);
        kit::text(ui, place, &value, Font::Medium.id(12.0), shade, Align::Max);
    }
    if changed {
        form.look = Look {
            palette: Palette::Custom,
            custom: colors,
        };
    }
}
