//! Design tokens and painted components from `stepoff.figcraft`.
//! Screens place these at explicit rects, matching the design's pixel grid.

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontFamily, FontId, Id, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, pos2, text::LayoutJob, vec2,
};
use std::{collections::HashMap, sync::Arc, sync::LazyLock};

pub const CANVAS: Color32 = Color32::from_rgb(0x14, 0x17, 0x18);
pub const SURFACE: Color32 = Color32::from_rgb(0x20, 0x24, 0x26);
pub const INPUT: Color32 = Color32::from_rgb(0x2d, 0x33, 0x35);
pub const BORDER: Color32 = Color32::from_rgb(0x41, 0x49, 0x4b);
pub const MUTED: Color32 = Color32::from_rgb(0x88, 0x93, 0x93);
pub const SECONDARY: Color32 = Color32::from_rgb(0xab, 0xb5, 0xb5);
pub const TEXT: Color32 = Color32::from_rgb(0xe6, 0xe9, 0xe8);
pub const ACCENT: Color32 = Color32::from_rgb(0xff, 0xb5, 0x47);
pub const DANGER: Color32 = Color32::from_rgb(0xd6, 0x6b, 0x65);
const HOVER: Color32 = Color32::from_rgb(0x38, 0x3f, 0x42);
const ROW_HOVER: Color32 = Color32::from_rgb(0x26, 0x2b, 0x2d);
const ACCENT_HOVER: Color32 = Color32::from_rgb(0xff, 0xc4, 0x6b);
const DANGER_HOVER: Color32 = Color32::from_rgb(0xe3, 0x83, 0x7e);
const RADIUS: CornerRadius = CornerRadius::same(2);

#[derive(Clone, Copy, PartialEq)]
pub enum Font {
    Regular,
    Medium,
    Semi,
    Bold,
    Mono,
}

impl Font {
    pub fn id(self, size: f32) -> FontId {
        let family = match self {
            Self::Regular => FontFamily::Proportional,
            Self::Medium => FontFamily::Name("medium".into()),
            Self::Semi => FontFamily::Name("semi".into()),
            Self::Bold => FontFamily::Name("bold".into()),
            Self::Mono => FontFamily::Monospace,
        };
        FontId::new(size, family)
    }
}

pub fn install(ctx: &egui::Context) {
    egui_extras::install_image_loaders(ctx);

    let mut fonts = egui::FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (name, family, bytes) in [
        (
            "inter",
            FontFamily::Proportional,
            &include_bytes!("../../assets/fonts/Inter-Regular.ttf")[..],
        ),
        (
            "inter-medium",
            FontFamily::Name("medium".into()),
            include_bytes!("../../assets/fonts/Inter-Medium.ttf"),
        ),
        (
            "inter-semi",
            FontFamily::Name("semi".into()),
            include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
        ),
        (
            "inter-bold",
            FontFamily::Name("bold".into()),
            include_bytes!("../../assets/fonts/Inter-Bold.ttf"),
        ),
        (
            "mono",
            FontFamily::Monospace,
            include_bytes!("../../assets/fonts/LiberationMono-Regular.ttf"),
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), Arc::new(egui::FontData::from_static(bytes)));
        let mut stack = vec![name.to_owned()];
        stack.extend(fallback.iter().cloned());
        fonts.families.insert(family, stack);
    }
    ctx.set_fonts(fonts);

    let mut style = egui::Style::default();
    style.interaction.selectable_labels = false;
    style.spacing.button_padding = vec2(10.0, 6.0);
    style.spacing.menu_margin = egui::Margin::same(4);
    for (text, font) in [
        (egui::TextStyle::Body, Font::Regular.id(12.0)),
        (egui::TextStyle::Button, Font::Medium.id(12.0)),
        (egui::TextStyle::Small, Font::Regular.id(10.5)),
        (egui::TextStyle::Monospace, Font::Mono.id(11.0)),
    ] {
        style.text_styles.insert(text, font);
    }
    let visuals = &mut style.visuals;
    *visuals = egui::Visuals::dark();
    visuals.panel_fill = CANVAS;
    visuals.window_fill = SURFACE;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.window_corner_radius = RADIUS;
    visuals.menu_corner_radius = RADIUS;
    visuals.extreme_bg_color = INPUT;
    visuals.selection.bg_fill = Color32::from_rgb(0x6b, 0x52, 0x2b);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.text_cursor.stroke.color = ACCENT;
    for (widget, fill, stroke) in [
        (&mut visuals.widgets.noninteractive, SURFACE, SECONDARY),
        (&mut visuals.widgets.inactive, SURFACE, TEXT),
        (&mut visuals.widgets.hovered, HOVER, TEXT),
        (&mut visuals.widgets.active, HOVER, ACCENT),
        (&mut visuals.widgets.open, INPUT, TEXT),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::NONE;
        widget.fg_stroke = Stroke::new(1.0_f32, stroke);
        widget.corner_radius = RADIUS;
        widget.expansion = 0.0;
    }
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_style(style);
}

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        [$(($name, include_str!(concat!("../../assets/icons/", $name, ".svg")))),*]
    };
}

/// Icons recoloured to the design tokens. The files carry an older palette:
/// single-colour icons become white so they can be tinted when painted.
static ICONS: LazyLock<HashMap<&'static str, Arc<[u8]>>> = LazyLock::new(|| {
    let hex = regex::Regex::new("#[0-9a-f]{6}").expect("valid colour regex");
    icons![
        "arrow-down",
        "arrow-top",
        "arrow-up",
        "check",
        "chevron-down",
        "chevron-right",
        "external-link",
        "folder",
        "folder-open",
        "help-circle",
        "list-view",
        "lock",
        "modsets-check",
        "more-dots",
        "play",
        "plus",
        "refresh",
        "repo-badge-dev",
        "repo-badge-main",
        "repo-badge-staging",
        "repo-badge-terrains",
        "repo-cloud",
        "search",
        "server",
        "settings",
        "terminal",
        "tools-wrench",
        "trash",
        "tree-view",
        "user-profile",
        "win-close",
        "win-max",
        "win-min",
    ]
    .into_iter()
    .chain([(
        "stepoff",
        include_str!("../../assets/logo/stepoff-mark-small.svg"),
    )])
    .map(|(name, svg)| {
        let svg = hex.replace_all(svg, |capture: &regex::Captures| {
            if !is_multicolour(name) {
                return "#ffffff";
            }
            match &capture[0] {
                "#e89d1e" | "#ffb547" => "#ffb547",
                "#b57410" | "#c27e12" => "#d9922c",
                "#f2f2f2" | "#4fe8b6" | "#e6e9e8" => "#e6e9e8",
                "#38bdf8" => "#abb5b5",
                "#333333" => "#41494b",
                _ => "#141718",
            }
        });
        (name, Arc::from(svg.as_bytes()))
    })
    .collect()
});

fn is_multicolour(name: &str) -> bool {
    name.starts_with("folder") || name.starts_with("repo-badge") || name == "stepoff"
}

pub fn icon(ui: &Ui, rect: Rect, name: &'static str, color: Color32) {
    let Some(bytes) = ICONS.get(name) else {
        debug_assert!(false, "unknown icon {name}");
        return;
    };
    let tint = if is_multicolour(name) {
        Color32::WHITE
    } else {
        color
    };
    egui::Image::from_bytes(format!("bytes://icon/{name}.svg"), bytes.clone())
        .tint(tint)
        .fit_to_exact_size(rect.size())
        .paint_at(ui, rect);
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

/// A rect of `w`×`h` centred on `at`'s vertical middle, `x` from its left edge.
pub fn inset(at: Rect, x: f32, w: f32, h: f32) -> Rect {
    rect(at.left() + x, at.center().y - h / 2.0, w, h)
}

/// Same, with its right edge `x` from the right edge of `at`.
pub fn inset_right(at: Rect, x: f32, w: f32, h: f32) -> Rect {
    rect(at.right() - x - w, at.center().y - h / 2.0, w, h)
}

pub fn fill(ui: &Ui, rect: Rect, color: Color32) {
    ui.painter().rect_filled(rect, RADIUS, color);
}

pub fn dot(ui: &Ui, center: egui::Pos2, diameter: f32, color: Color32) {
    ui.painter().circle_filled(center, diameter / 2.0, color);
}

/// One line of text, vertically centred in `rect` and elided to its width.
/// Returns the painted width.
pub fn text(ui: &Ui, rect: Rect, value: &str, font: FontId, color: Color32, align: Align) -> f32 {
    tracked(ui, rect, value, font, color, align, 0.0)
}

/// Wrapped text from the top of `rect`; keep `rect` tall enough for it.
pub fn paragraph(ui: &Ui, rect: Rect, value: &str, color: Color32) {
    let galley = ui.fonts(|fonts| {
        fonts.layout(
            value.to_owned(),
            Font::Regular.id(12.0),
            color,
            rect.width(),
        )
    });
    ui.painter().galley(rect.min, galley, color);
}

pub fn tracked(
    ui: &Ui,
    rect: Rect,
    value: &str,
    font: FontId,
    color: Color32,
    align: Align,
    spacing: f32,
) -> f32 {
    let mut job = LayoutJob::single_section(
        value.to_owned(),
        egui::TextFormat {
            font_id: font,
            color,
            extra_letter_spacing: spacing,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() + 0.5);
    let galley = ui.fonts(|fonts| fonts.layout_job(job));
    let size = galley.size();
    let x = match align {
        Align::Min => rect.left(),
        Align::Center => rect.center().x - size.x / 2.0,
        Align::Max => rect.right() - size.x,
    };
    ui.painter()
        .galley(pos2(x, rect.center().y - size.y / 2.0), galley, color);
    size.x
}

/// Small tracked capitals: toolbar summaries and the status footer.
pub fn caption(ui: &Ui, rect: Rect, value: &str, align: Align) {
    tracked(
        ui,
        rect,
        &value.to_uppercase(),
        Font::Medium.id(10.0),
        MUTED,
        align,
        0.6,
    );
}

pub fn column(ui: &Ui, rect: Rect, value: &str, align: Align) {
    tracked(ui, rect, value, Font::Semi.id(9.5), MUTED, align, 0.7);
}

pub fn heading(ui: &Ui, rect: Rect, value: &str) {
    tracked(ui, rect, value, Font::Semi.id(11.0), TEXT, Align::Min, 0.8);
}

pub fn subheading(ui: &Ui, rect: Rect, value: &str) {
    tracked(ui, rect, value, Font::Semi.id(10.0), MUTED, Align::Min, 0.8);
}

pub fn pill(ui: &Ui, rect: Rect, value: &str, color: Color32) {
    tracked(
        ui,
        rect,
        value,
        Font::Semi.id(10.0),
        color,
        Align::Center,
        0.4,
    );
}

fn focus_ring(ui: &Ui, rect: Rect, response: &Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            RADIUS,
            Stroke::new(1.5_f32, ACCENT),
            StrokeKind::Outside,
        );
    }
}

fn clickable(ui: &Ui, rect: Rect, id: Id, label: &str, enabled: bool) -> Response {
    let response = ui.interact(
        rect,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

#[derive(Clone, Copy)]
pub struct Button<'a> {
    label: &'a str,
    icon: Option<&'static str>,
    primary: bool,
    danger: bool,
    enabled: bool,
    icon_only: bool,
    size: f32,
    salt: u64,
}

pub fn button(label: &str) -> Button<'_> {
    Button {
        label,
        icon: None,
        primary: false,
        danger: false,
        enabled: true,
        icon_only: false,
        size: 12.0,
        salt: 0,
    }
}

/// `label` is what screen readers announce and the tooltip shows.
pub fn icon_button<'a>(icon: &'static str, label: &'a str) -> Button<'a> {
    Button {
        icon: Some(icon),
        icon_only: true,
        ..button(label)
    }
}

impl Button<'_> {
    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn primary(mut self) -> Self {
        self.primary = true;
        self
    }
    /// For what cannot be undone: a primary button in red.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self.primary()
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
    /// Distinguishes equally labelled buttons in repeated rows.
    pub fn salt(mut self, salt: impl std::hash::Hash) -> Self {
        self.salt = Id::new(salt).value();
        self
    }

    pub fn show(self, ui: &Ui, rect: Rect) -> Response {
        let id = ui.id().with((self.label, self.salt));
        let response = clickable(ui, rect, id, self.label, self.enabled);
        let hot = self.enabled && response.hovered();
        let primary = self.primary && self.enabled;
        fill(
            ui,
            rect,
            match (primary, hot) {
                (true, true) if self.danger => DANGER_HOVER,
                (true, false) if self.danger => DANGER,
                (true, true) => ACCENT_HOVER,
                (true, false) => ACCENT,
                (false, true) => HOVER,
                (false, false) => INPUT,
            },
        );
        if !primary {
            ui.painter().rect_stroke(
                rect,
                RADIUS,
                Stroke::new(1.0_f32, BORDER),
                StrokeKind::Inside,
            );
        }
        let color = match (primary, self.enabled) {
            (true, _) => CANVAS,
            (false, true) => TEXT,
            (false, false) => MUTED,
        };
        if self.icon_only {
            if let Some(name) = self.icon {
                let color = if self.enabled { SECONDARY } else { BORDER };
                icon(
                    ui,
                    Rect::from_center_size(rect.center(), Vec2::splat(14.0)),
                    name,
                    color,
                );
            }
            focus_ring(ui, rect, &response);
            return response.on_hover_text(self.label);
        }
        let font = if self.primary {
            Font::Semi.id(self.size + 0.5)
        } else {
            Font::Medium.id(self.size)
        };
        if let Some(name) = self.icon {
            let width = ui.fonts(|fonts| {
                fonts
                    .layout_no_wrap(self.label.into(), font.clone(), color)
                    .size()
                    .x
            });
            let left = rect.center().x - (width + 20.0) / 2.0;
            icon(
                ui,
                self::rect(left, rect.center().y - 6.5, 13.0, 13.0),
                name,
                if primary { CANVAS } else { SECONDARY },
            );
            let label = Rect::from_min_max(pos2(left + 20.0, rect.top()), rect.max);
            text(ui, label, self.label, font, color, Align::Min);
        } else {
            text(ui, rect, self.label, font, color, Align::Center);
        }
        focus_ring(ui, rect, &response);
        response
    }
}

/// One segment of a tab strip; the active one gets the amber underline.
pub fn tab(ui: &Ui, rect: Rect, label: &str, glyph: Option<&'static str>, active: bool) -> bool {
    let response = clickable(ui, rect, ui.id().with(("tab", label)), label, true);
    fill(
        ui,
        rect,
        if active {
            INPUT
        } else if response.hovered() {
            ROW_HOVER
        } else {
            SURFACE
        },
    );
    let color = if active { TEXT } else { SECONDARY };
    let font = if active { Font::Semi } else { Font::Medium };
    let size = if rect.height() < 30.0 { 11.5 } else { 12.0 };
    if let Some(name) = glyph {
        icon(ui, inset(rect, 10.0, 14.0, 14.0), name, color);
        let label_rect = Rect::from_min_max(pos2(rect.left() + 29.0, rect.top()), rect.max);
        text(ui, label_rect, label, font.id(size), color, Align::Min);
    } else {
        text(ui, rect, label, font.id(size), color, Align::Center);
    }
    if active {
        fill(
            ui,
            self::rect(rect.left(), rect.bottom() - 2.0, rect.width(), 2.0),
            ACCENT,
        );
    }
    focus_ring(ui, rect, &response);
    response.clicked()
}

pub fn checkbox(
    ui: &Ui,
    rect: Rect,
    salt: impl std::hash::Hash,
    label: &str,
    on: bool,
    enabled: bool,
) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect.expand(4.0), ui.id().with(("check", salt)), sense);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, on, label));
    if on {
        fill(ui, rect, if enabled { ACCENT } else { MUTED });
        icon(ui, rect.shrink(2.0), "check", CANVAS);
    } else {
        fill(ui, rect, INPUT);
        let border = if !enabled {
            BORDER
        } else if response.hovered() {
            ACCENT
        } else {
            MUTED
        };
        ui.painter().rect_stroke(
            rect,
            RADIUS,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
    }
    focus_ring(ui, rect, &response);
    response.clicked()
}

/// Background of a list row: selected rows get the lighter fill and amber bar.
pub fn row_background(ui: &Ui, rect: Rect, selected: bool, bar: bool, hovered: bool) {
    if selected || hovered {
        ui.painter()
            .rect_filled(rect, 0.0, if selected { INPUT } else { ROW_HOVER });
    }
    if bar {
        let bar = self::rect(rect.left(), rect.top(), 2.0, rect.height());
        ui.painter().rect_filled(bar, 0.0, ACCENT);
    }
}

/// Allocates the next full-width row of a [`scroll`] area.
pub fn row(ui: &mut Ui, height: f32, sense: Sense) -> (Rect, Response) {
    ui.allocate_exact_size(vec2(ui.available_width(), height), sense)
}

pub fn scroll(ui: &mut Ui, rect: Rect, salt: &str, content: impl FnOnce(&mut Ui)) {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(salt));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing = Vec2::ZERO;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(&mut child, content);
}

/// A closed dropdown: input fill, value and chevron. Attach a menu to it.
pub fn dropdown(
    ui: &Ui,
    rect: Rect,
    label: &str,
    value: &str,
    status: Option<Color32>,
) -> Response {
    let response = clickable(ui, rect, ui.id().with(("dropdown", label)), label, true);
    fill(ui, rect, if response.hovered() { HOVER } else { INPUT });
    let mut left = 12.0;
    if let Some(color) = status {
        dot(ui, pos2(rect.left() + 15.5, rect.center().y), 7.0, color);
        left = 26.0;
    }
    let value_rect = Rect::from_min_max(
        pos2(rect.left() + left, rect.top()),
        pos2(rect.right() - 28.0, rect.bottom()),
    );
    text(
        ui,
        value_rect,
        value,
        Font::Regular.id(12.0),
        TEXT,
        Align::Min,
    );
    icon(
        ui,
        inset_right(rect, 10.0, 12.0, 12.0),
        "chevron-down",
        SECONDARY,
    );
    focus_ring(ui, rect, &response);
    response
}

/// Dropdown whose menu lists `options`; returns the newly picked index.
pub fn select(
    ui: &Ui,
    rect: Rect,
    label: &str,
    value: &str,
    status: Option<Color32>,
    options: &[String],
) -> Option<usize> {
    let response = dropdown(ui, rect, label, value, status);
    let mut picked = None;
    egui::Popup::menu(&response)
        .width(rect.width() - 10.0)
        .show(|ui| {
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    ui.set_min_width(rect.width() - 10.0);
                    for (index, option) in options.iter().enumerate() {
                        if ui.selectable_label(option == value, option).clicked() {
                            picked = Some(index);
                        }
                    }
                });
        });
    picked
}

pub fn input(
    ui: &mut Ui,
    rect: Rect,
    label: &str,
    value: &mut String,
    hint: &str,
    mono: bool,
) -> Response {
    fill(ui, rect, INPUT);
    let font = if mono { Font::Mono } else { Font::Regular }.id(12.0);
    let response = ui.put(
        Rect::from_center_size(rect.center(), vec2(rect.width() - 24.0, 18.0)),
        egui::TextEdit::singleline(value)
            .frame(false)
            .margin(Vec2::ZERO)
            .vertical_align(Align::Center)
            .font(font)
            .text_color(TEXT)
            .hint_text(hint),
    );
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(label));
    focus_ring(ui, rect, &response);
    response
}

/// Small bar chart, newest value on the right, scaled to its highest bar.
pub fn bars(ui: &Ui, area: Rect, values: impl DoubleEndedIterator<Item = f32> + Clone) {
    const STEP: f32 = 4.0;
    fill(ui, area, INPUT);
    let count = (area.width() / STEP) as usize;
    let recent = values.rev().take(count);
    let highest = recent.clone().fold(1.0, f32::max);
    for (index, value) in recent.enumerate() {
        let height = (area.height() * value / highest).max(1.0);
        let left = area.right() - (index + 1) as f32 * STEP;
        fill(
            ui,
            rect(left + 1.0, area.bottom() - height, STEP - 1.0, height),
            ACCENT,
        );
    }
}

pub fn progress(ui: &Ui, rect: Rect, fraction: Option<f32>) {
    fill(ui, rect, INPUT);
    let (start, width) = match fraction {
        Some(fraction) => (0.0, fraction.clamp(0.0, 1.0)),
        None => {
            // Unknown duration: a travelling segment, not an invented percentage.
            ui.ctx().request_repaint();
            let time = ui.input(|input| input.time) as f32;
            ((time * 0.6).fract() * 1.3 - 0.3, 0.3)
        }
    };
    let left = (rect.left() + rect.width() * start).max(rect.left());
    let right = (rect.left() + rect.width() * (start + width)).min(rect.right());
    if right > left {
        let bar = Rect::from_min_max(pos2(left, rect.top()), pos2(right, rect.bottom()));
        fill(ui, bar, ACCENT);
    }
}

/// Centred dialog surface with the amber top edge. `content` gets its rect.
pub fn modal(
    ctx: &egui::Context,
    id: &str,
    size: Vec2,
    content: impl FnOnce(&mut Ui, Rect),
) -> bool {
    egui::Modal::new(Id::new(id))
        .frame(egui::Frame::NONE)
        .backdrop_color(Color32::from_rgba_unmultiplied(0x0c, 0x0f, 0x10, 190))
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            fill(ui, rect, SURFACE);
            fill(
                ui,
                self::rect(rect.left(), rect.top(), rect.width(), 2.0),
                ACCENT,
            );
            content(ui, rect);
        })
        .should_close()
}

/// Height for a dialog around a list: `rest` for everything else, and as much
/// of the list as fits in `most`.
pub fn dialog_height(rest: f32, list: f32, most: f32) -> f32 {
    (rest + list).min(most)
}

pub fn bytes(value: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut size = value as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 || size >= 100.0 {
        format!("{size:.0} {}", UNITS[unit])
    } else {
        format!("{size:.1} {}", UNITS[unit])
    }
}

pub fn count(value: usize, noun: &str) -> String {
    let plural = match value {
        1 => "",
        _ if noun.ends_with("DLC") => "",
        _ => "s",
    };
    match noun.strip_suffix('y') {
        Some(stem) if value != 1 => format!("{value} {stem}ies"),
        _ => format!("{value} {noun}{plural}"),
    }
}
