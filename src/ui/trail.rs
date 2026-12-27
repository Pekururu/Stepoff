//! The boot print trail over the Chinook: installer, first start, launching
//! and what's new. The prints light up one by one to show how far things are.
use std::sync::Arc;

use eframe::egui::{self, Color32, ColorImage, Rect, TextureHandle, Ui, pos2, vec2};

/// Size the artwork is drawn at in the installer and the dialogs.
pub(super) const SIZE: egui::Vec2 = vec2(232.0, 400.0);
pub(super) const STEPS: usize = 5;

pub(super) struct Trail {
    backdrop: TextureHandle,
    /// Every print as its own picture: lit, and white for tinting.
    steps: Vec<[Arc<[u8]>; 2]>,
}

impl Trail {
    pub fn new(ctx: &egui::Context) -> Self {
        let picture = eframe::icon_data::from_png_bytes(include_bytes!(
            "../../assets/logo/installer-backdrop.png"
        ))
        .expect("valid backdrop");
        let picture = ColorImage::from_rgba_unmultiplied(
            [picture.width as usize, picture.height as usize],
            &picture.rgba,
        );
        Self {
            backdrop: ctx.load_texture("backdrop", picture, egui::TextureOptions::LINEAR),
            steps: prints(),
        }
    }

    /// Fills `panel`, with the first `lit` prints in colour. A panel of another
    /// shape shows the top of the picture, where the Chinook is.
    pub fn show(&self, ui: &Ui, panel: Rect, lit: usize) {
        let shape = panel.width() / panel.height() / (SIZE.x / SIZE.y);
        let shown = pos2(shape.min(1.0), (1.0 / shape).min(1.0));
        ui.painter().image(
            self.backdrop.id(),
            panel,
            Rect::from_min_max(pos2(0.0, 0.0), shown),
            Color32::WHITE,
        );
        let scale = (panel.width() / SIZE.x).min(panel.height() / SIZE.y);
        let trail = Rect::from_min_size(panel.min, SIZE * scale);
        for (index, [on, off]) in self.steps.iter().enumerate() {
            let id = ui.id().with(("step", index));
            let light = ui.ctx().animate_bool_with_time(id, index < lit, 0.35);
            for (name, svg, tint, share) in [
                ("off", off, Color32::from_white_alpha(56), 1.0 - light),
                ("on", on, Color32::WHITE, light),
            ] {
                if share > 0.0 {
                    egui::Image::from_bytes(
                        format!("bytes://trail/{index}-{name}.svg"),
                        svg.clone(),
                    )
                    .tint(tint.gamma_multiply(share))
                    .fit_to_exact_size(trail.size())
                    .paint_at(ui, trail);
                }
            }
        }
    }
}

fn prints() -> Vec<[Arc<[u8]>; 2]> {
    let source = include_str!("../../assets/logo/installer-trail.svg");
    let colors = regex::Regex::new("#[0-9a-f]{6}").expect("valid colour regex");
    (1..=STEPS)
        .map(|step| {
            let start = source
                .find(&format!("<g id=\"Step_{step}\""))
                .expect("a group for every print");
            let end = start + source[start..].find("</g>").expect("closed group") + 4;
            let lit = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{0}\" height=\"{1}\" viewBox=\"0 0 {0} {1}\">{2}</svg>",
                SIZE.x,
                SIZE.y,
                &source[start..end]
            );
            let white = colors.replace_all(&lit, "#ffffff").into_owned();
            [lit, white].map(|svg| Arc::from(svg.as_bytes()))
        })
        .collect()
}
