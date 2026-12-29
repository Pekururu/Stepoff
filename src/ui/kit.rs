//! Design tokens and painted components.
//! Screens place these at explicit rects, matching the design's pixel grid.

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontFamily, FontId, Id, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, pos2, text::LayoutJob, vec2,
};
use std::{cell::Cell, collections::HashMap, sync::Arc, sync::LazyLock};

use crate::look;

/// Every shade of the interface.
#[derive(Clone, Copy)]
pub struct Colors {
    pub canvas: Color32,
    pub surface: Color32,
    pub input: Color32,
    pub border: Color32,
    pub muted: Color32,
    pub secondary: Color32,
    pub text: Color32,
    pub accent: Color32,
    /// Text and icons on top of the accent colour.
    pub on_accent: Color32,
    pub warning: Color32,
    pub success: Color32,
    pub danger: Color32,
    hover: Color32,
    row_hover: Color32,
    accent_hover: Color32,
    danger_hover: Color32,
}

impl Colors {
    /// With the default colours these are the design's own shades.
    fn new(base: &look::Colors) -> Self {
        let shade = |part| color(look::mix(base.background, base.text, part));
        let on_accent = [base.background, base.text]
            .into_iter()
            .max_by(|left, right| {
                look::contrast(base.accent, *left).total_cmp(&look::contrast(base.accent, *right))
            })
            .unwrap_or(base.background);
        Self {
            canvas: color(base.background),
            surface: shade(0.06),
            input: shade(0.125),
            border: shade(0.23),
            muted: shade(0.67),
            secondary: shade(0.82),
            text: color(base.text),
            accent: color(base.accent),
            on_accent: color(on_accent),
            // Fixed, so that status states look consistent in every palette.
            warning: Color32::from_rgb(0xe8, 0xa8, 0x38),
            success: Color32::from_rgb(0x4c, 0xc4, 0x72),
            danger: Color32::from_rgb(0xd6, 0x6b, 0x65),
            hover: shade(0.18),
            row_hover: shade(0.09),
            accent_hover: color(look::mix(base.accent, [255; 3], 0.2)),
            danger_hover: Color32::from_rgb(0xe3, 0x83, 0x7e),
        }
    }
}

thread_local! {
    static COLORS: Cell<Colors> = Cell::new(Colors::new(&look::Colors::default()));
    static FONT_SCALE: Cell<f32> = const { Cell::new(1.0) };
    static ACTIVE_FONT: Cell<look::UiFont> = const { Cell::new(look::UiFont::Inter) };
}

pub fn colors() -> Colors {
    COLORS.get()
}

pub fn font_scale() -> f32 {
    FONT_SCALE.get()
}

pub fn color([red, green, blue]: look::Rgb) -> Color32 {
    Color32::from_rgb(red, green, blue)
}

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
        FontId::new((size * font_scale()).clamp(8.5, 36.0), family)
    }
}

fn font_definitions(ui_font: look::UiFont) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::empty();
    let bundled = [
        (
            "inter",
            &include_bytes!("../../assets/fonts/Inter-Regular.ttf")[..],
        ),
        (
            "inter-medium",
            include_bytes!("../../assets/fonts/Inter-Medium.ttf"),
        ),
        (
            "inter-semi",
            include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
        ),
        (
            "inter-bold",
            include_bytes!("../../assets/fonts/Inter-Bold.ttf"),
        ),
        (
            "mono",
            include_bytes!("../../assets/fonts/LiberationMono-Regular.ttf"),
        ),
    ];
    for (name, bytes) in bundled {
        fonts
            .font_data
            .insert(name.into(), Arc::new(egui::FontData::from_static(bytes)));
    }
    fonts
        .families
        .insert(FontFamily::Monospace, vec!["mono".into()]);

    let cjk_fallback = cached_cjk_fallback();
    if let Some(cjk_data) = cjk_fallback.clone() {
        fonts.font_data.insert("cjk-fallback".into(), cjk_data);
    }
    let with_cjk = |mut chain: Vec<String>| -> Vec<String> {
        if cjk_fallback.is_some() {
            chain.push("cjk-fallback".into());
        }
        chain
    };
    if cjk_fallback.is_some()
        && let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace)
    {
        mono.push("cjk-fallback".into());
    }

    match ui_font {
        look::UiFont::Inter => {
            for (family, name) in [
                (FontFamily::Proportional, "inter"),
                (FontFamily::Name("medium".into()), "inter-medium"),
                (FontFamily::Name("semi".into()), "inter-semi"),
                (FontFamily::Name("bold".into()), "inter-bold"),
            ] {
                fonts.families.insert(family, with_cjk(vec![name.into()]));
            }
        }
        look::UiFont::Mono => {
            for family in [
                FontFamily::Proportional,
                FontFamily::Name("medium".into()),
                FontFamily::Name("semi".into()),
                FontFamily::Name("bold".into()),
            ] {
                fonts
                    .families
                    .insert(family, with_cjk(vec!["mono".into(), "inter".into()]));
            }
        }
        look::UiFont::System => {
            let (regular, bold) = load_system_ui_fonts();
            if let Some(bytes) = regular {
                fonts.font_data.insert(
                    "sys-regular".into(),
                    Arc::new(egui::FontData::from_owned(bytes)),
                );
            }
            if let Some(bytes) = bold {
                fonts.font_data.insert(
                    "sys-bold".into(),
                    Arc::new(egui::FontData::from_owned(bytes)),
                );
            }
            let has_reg = fonts.font_data.contains_key("sys-regular");
            let has_bold = fonts.font_data.contains_key("sys-bold");
            let reg_chain = with_cjk(if has_reg {
                vec!["sys-regular".into(), "inter".into()]
            } else {
                vec!["inter".into()]
            });
            let bold_chain = with_cjk(if has_bold {
                vec!["sys-bold".into(), "inter-bold".into()]
            } else if has_reg {
                vec!["sys-regular".into(), "inter".into()]
            } else {
                vec!["inter".into()]
            });
            fonts
                .families
                .insert(FontFamily::Proportional, reg_chain.clone());
            fonts
                .families
                .insert(FontFamily::Name("medium".into()), reg_chain);
            fonts
                .families
                .insert(FontFamily::Name("semi".into()), bold_chain.clone());
            fonts
                .families
                .insert(FontFamily::Name("bold".into()), bold_chain);
        }
    }
    fonts
}

/// Loads a system CJK fallback font once (if installed on the OS) so Simplified
/// Chinese, Traditional Chinese, Japanese, and Korean render cleanly without
/// bundling multi-megabyte CJK fonts into the Stepoff binary.
fn cached_cjk_fallback() -> Option<Arc<egui::FontData>> {
    static CJK: LazyLock<Option<Arc<egui::FontData>>> = LazyLock::new(|| {
        const MAX_FONT_BYTES: u64 = 32 * 1024 * 1024;
        #[cfg(windows)]
        let candidates: &[&str] = &[
            r"C:\Windows\Fonts\msyh.ttc",
            r"C:\Windows\Fonts\msjh.ttc",
            r"C:\Windows\Fonts\YuGothR.ttc",
            r"C:\Windows\Fonts\malgun.ttf",
            r"C:\Windows\Fonts\simsun.ttc",
        ];
        #[cfg(not(windows))]
        let candidates: &[&str] = &[
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/google-noto-sans-cjk-vf-fonts/NotoSansCJK-VF.ttc",
            "/usr/share/fonts/adobe-source-han-sans/SourceHanSansCN-Regular.otf",
            "/usr/share/fonts/wenquanyi/wqy-zenhei/wqy-zenhei.ttc",
            "/usr/share/fonts/TTF/DroidSansFallbackFull.ttf",
            "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
        ];
        let read_checked = |path: &std::path::Path| -> Option<Arc<egui::FontData>> {
            let meta = std::fs::metadata(path).ok()?;
            if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_FONT_BYTES {
                return None;
            }
            std::fs::read(path)
                .ok()
                .map(|bytes| Arc::new(egui::FontData::from_owned(bytes)))
        };
        for path in candidates {
            if let Some(data) = read_checked(std::path::Path::new(path)) {
                return Some(data);
            }
        }
        #[cfg(not(windows))]
        {
            for root in ["/usr/share/fonts", "/usr/local/share/fonts"] {
                for entry in walkdir::WalkDir::new(root)
                    .max_depth(3)
                    .into_iter()
                    .filter_map(Result::ok)
                {
                    if !entry.file_type().is_file() {
                        continue;
                    }
                    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    let is_cjk = (name.contains("cjk")
                        || name.contains("sourcehansans")
                        || name.contains("wqy")
                        || name.contains("droidsansfallback")
                        || name.contains("ipa")
                        || name.contains("nanum"))
                        && (name.ends_with(".ttc")
                            || name.ends_with(".ttf")
                            || name.ends_with(".otf"))
                        && !name.contains("serif")
                        && !name.contains("bold");
                    if is_cjk && let Some(data) = read_checked(entry.path()) {
                        return Some(data);
                    }
                }
            }
        }
        None
    });
    CJK.clone()
}

/// Returns true if a system CJK fallback font was found and loaded.
pub fn has_cjk_fallback() -> bool {
    cached_cjk_fallback().is_some()
}

fn load_system_ui_fonts() -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    #[cfg(windows)]
    let (regular_candidates, bold_candidates): (&[&str], &[&str]) = (
        &[
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\arial.ttf",
        ],
        &[
            r"C:\Windows\Fonts\segoeuib.ttf",
            r"C:\Windows\Fonts\seguisb.ttf",
            r"C:\Windows\Fonts\arialbd.ttf",
        ],
    );
    #[cfg(not(windows))]
    let (regular_candidates, bold_candidates): (&[&str], &[&str]) = (
        &[
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
        ],
        &[
            "/usr/share/fonts/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
            "/usr/share/fonts/truetype/ubuntu/Ubuntu-B.ttf",
        ],
    );
    let read_first = |list: &[&str]| list.iter().find_map(|path| std::fs::read(path).ok());
    (read_first(regular_candidates), read_first(bold_candidates))
}

pub fn install(ctx: &egui::Context) {
    egui_extras::install_image_loaders(ctx);
    ctx.set_fonts(font_definitions(look::UiFont::Inter));
    ACTIVE_FONT.set(look::UiFont::Inter);
    FONT_SCALE.set(1.0);

    let mut style = egui::Style::default();
    style.interaction.selectable_labels = false;
    style.interaction.tooltip_delay = 0.25;
    style.spacing.button_padding = vec2(10.0, 6.0);
    style.spacing.menu_margin = egui::Margin::same(8);
    style.spacing.menu_spacing = 4.0;
    for (text, font) in [
        (egui::TextStyle::Body, Font::Regular.id(12.0)),
        (egui::TextStyle::Button, Font::Medium.id(12.0)),
        (egui::TextStyle::Small, Font::Regular.id(11.0)),
        (egui::TextStyle::Monospace, Font::Mono.id(11.0)),
    ] {
        style.text_styles.insert(text, font);
    }
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_style(style);
    apply_look(ctx, &look::Look::default());
}

/// Applies palette colours, text scale, and UI font family across the interface.
pub fn apply_look(ctx: &egui::Context, look: &look::Look) {
    FONT_SCALE.set(look.font_scale.factor());
    if ACTIVE_FONT.get() != look.ui_font {
        ctx.set_fonts(font_definitions(look.ui_font));
        ACTIVE_FONT.set(look.ui_font);
    }
    apply(ctx, &look.colors());
}

/// Colours everything from here on.
pub fn apply(ctx: &egui::Context, base: &look::Colors) {
    COLORS.set(Colors::new(base));
    let mut style = (*ctx.style()).clone();
    for (text, font) in [
        (egui::TextStyle::Body, Font::Regular.id(12.0)),
        (egui::TextStyle::Button, Font::Medium.id(12.0)),
        (egui::TextStyle::Small, Font::Regular.id(11.0)),
        (egui::TextStyle::Monospace, Font::Mono.id(11.0)),
    ] {
        style.text_styles.insert(text, font);
    }
    let visuals = &mut style.visuals;
    *visuals = egui::Visuals::dark();
    visuals.panel_fill = colors().canvas;
    visuals.window_fill = colors().surface;
    visuals.window_stroke = Stroke::new(1.0_f32, colors().border);
    visuals.window_corner_radius = RADIUS;
    visuals.menu_corner_radius = RADIUS;
    visuals.extreme_bg_color = colors().input;
    visuals.selection.bg_fill = color(look::mix(base.background, base.accent, 0.37));
    visuals.selection.stroke = Stroke::new(1.0_f32, colors().accent);
    visuals.text_cursor.stroke.color = colors().accent;
    for (widget, fill, stroke) in [
        (
            &mut visuals.widgets.noninteractive,
            colors().surface,
            colors().secondary,
        ),
        (
            &mut visuals.widgets.inactive,
            colors().surface,
            colors().text,
        ),
        (&mut visuals.widgets.hovered, colors().hover, colors().text),
        (&mut visuals.widgets.active, colors().hover, colors().accent),
        (&mut visuals.widgets.open, colors().input, colors().text),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::NONE;
        widget.fg_stroke = Stroke::new(1.0_f32, stroke);
        widget.corner_radius = RADIUS;
        widget.expansion = 0.0;
    }
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, colors().border);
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
        "arma3sync",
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
        "swifty",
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
    name.starts_with("repo-badge") || name == "stepoff"
}

pub fn icon(ui: &Ui, rect: Rect, name: &'static str, color: Color32) {
    let Some(bytes) = ICONS.get(name) else {
        debug_assert!(false, "unknown icon {name}");
        return;
    };
    let tint = if is_multicolour(name) {
        Color32::WHITE
    } else if name.starts_with("folder") {
        // Drawn in greys, so that it keeps its shading in every palette.
        colors().accent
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
    let translated = crate::i18n::tr(value);
    let galley = ui.fonts(|fonts| {
        fonts.layout(
            translated.into_owned(),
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
    let translated = crate::i18n::tr(value);
    let mut job = LayoutJob::single_section(
        translated.into_owned(),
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
    let translated = crate::i18n::tr(value);
    tracked(
        ui,
        rect,
        &translated.to_uppercase(),
        Font::Medium.id(11.0),
        colors().secondary,
        align,
        0.5,
    );
}

pub fn column(ui: &Ui, rect: Rect, value: &str, align: Align) {
    tracked(
        ui,
        rect,
        value,
        Font::Semi.id(10.5),
        colors().secondary,
        align,
        0.6,
    );
}

pub fn heading(ui: &Ui, rect: Rect, value: &str) {
    tracked(
        ui,
        rect,
        value,
        Font::Semi.id(11.5),
        colors().text,
        Align::Min,
        0.7,
    );
}

pub fn subheading(ui: &Ui, rect: Rect, value: &str) {
    tracked(
        ui,
        rect,
        value,
        Font::Semi.id(11.0),
        colors().secondary,
        Align::Min,
        0.7,
    );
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

/// Measures the rendered width of a compact removable chip (`label ×`).
pub fn chip_width(ui: &Ui, label: &str, max_width: f32) -> f32 {
    let font = Font::Medium.id(11.0);
    let label_w = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(label.to_owned(), font, colors().text)
            .size()
            .x
    });
    (label_w + 32.0).min(max_width).max(44.0)
}

/// Renders a compact removable chip (`label ×`) inside `area`.
/// Returns `true` when the `×` dismiss button is clicked.
#[allow(clippy::too_many_arguments)]
pub fn removable_chip(
    ui: &Ui,
    area: Rect,
    salt: impl std::hash::Hash,
    label: &str,
    border_color: Color32,
    dismiss_label: &str,
    body_tooltip: &str,
    dismiss_tooltip: &str,
) -> bool {
    let dismiss_rect = Rect::from_min_max(
        pos2((area.right() - 20.0).max(area.left()), area.top()),
        area.max,
    );
    let body_rect = Rect::from_min_max(area.min, pos2(dismiss_rect.left(), area.bottom()));
    let id = ui.id().with(("chip", salt));
    let dismiss_resp = clickable(ui, dismiss_rect, id.with("dismiss"), dismiss_label, true);
    let body_resp = ui.interact(body_rect, id.with("body"), Sense::hover());

    let fill_color = if dismiss_resp.hovered() || body_resp.hovered() {
        colors().hover
    } else {
        colors().input
    };
    fill(ui, area, fill_color);
    ui.painter().rect_stroke(
        area,
        RADIUS,
        Stroke::new(1.0_f32, border_color),
        StrokeKind::Inside,
    );

    let text_rect = Rect::from_min_max(
        pos2(area.left() + 8.0, area.top()),
        pos2(
            (dismiss_rect.left() - 2.0).max(area.left() + 8.0),
            area.bottom(),
        ),
    );
    text(
        ui,
        text_rect,
        label,
        Font::Medium.id(11.0),
        colors().text,
        Align::Min,
    );

    let x_color = if dismiss_resp.hovered() {
        border_color
    } else {
        colors().secondary
    };
    text(
        ui,
        dismiss_rect,
        "×",
        Font::Semi.id(12.5),
        x_color,
        Align::Center,
    );
    focus_ring(ui, area, &dismiss_resp);

    let _ = body_resp.on_hover_text(body_tooltip);
    dismiss_resp.on_hover_text(dismiss_tooltip).clicked()
}

pub fn focus_ring(ui: &Ui, rect: Rect, response: &Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            RADIUS,
            Stroke::new(1.5_f32, colors().accent),
            StrokeKind::Outside,
        );
    }
}

pub fn clickable(ui: &Ui, rect: Rect, id: Id, label: &str, enabled: bool) -> Response {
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
                (true, true) if self.danger => colors().danger_hover,
                (true, false) if self.danger => colors().danger,
                (true, true) => colors().accent_hover,
                (true, false) => colors().accent,
                (false, true) => colors().hover,
                (false, false) => colors().input,
            },
        );
        if !primary {
            ui.painter().rect_stroke(
                rect,
                RADIUS,
                Stroke::new(1.0_f32, colors().border),
                StrokeKind::Inside,
            );
        }
        let color = match (primary, self.enabled) {
            (true, _) if self.danger => colors().canvas,
            (true, _) => colors().on_accent,
            (false, true) => colors().text,
            (false, false) => colors().muted,
        };
        let shown_label = crate::i18n::tr(self.label);
        if self.icon_only {
            if let Some(name) = self.icon {
                let color = if self.enabled {
                    colors().secondary
                } else {
                    colors().border
                };
                icon(
                    ui,
                    Rect::from_center_size(rect.center(), Vec2::splat(14.0)),
                    name,
                    color,
                );
            }
            focus_ring(ui, rect, &response);
            return response.on_hover_text(shown_label.as_ref());
        }
        let font = if self.primary {
            Font::Semi.id(self.size + 0.5)
        } else {
            Font::Medium.id(self.size)
        };
        if let Some(name) = self.icon {
            let width = ui.fonts(|fonts| {
                fonts
                    .layout_no_wrap(shown_label.as_ref().into(), font.clone(), color)
                    .size()
                    .x
            });
            let left = rect.center().x - (width + 20.0) / 2.0;
            icon(
                ui,
                self::rect(left, rect.center().y - 6.5, 13.0, 13.0),
                name,
                if primary {
                    colors().on_accent
                } else {
                    colors().secondary
                },
            );
            let label = Rect::from_min_max(pos2(left + 20.0, rect.top()), rect.max);
            text(ui, label, shown_label.as_ref(), font, color, Align::Min);
        } else {
            text(ui, rect, shown_label.as_ref(), font, color, Align::Center);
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
            colors().input
        } else if response.hovered() {
            colors().row_hover
        } else {
            colors().surface
        },
    );
    let color = if active {
        colors().text
    } else {
        colors().secondary
    };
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
            colors().accent,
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
        fill(
            ui,
            rect,
            if enabled {
                colors().accent
            } else {
                colors().muted
            },
        );
        icon(ui, rect.shrink(2.0), "check", colors().on_accent);
    } else {
        fill(ui, rect, colors().input);
        let border = if !enabled {
            colors().border
        } else if response.hovered() {
            colors().accent
        } else {
            colors().muted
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
        ui.painter().rect_filled(
            rect,
            0.0,
            if selected {
                colors().input
            } else {
                colors().row_hover
            },
        );
    }
    if bar {
        let bar = self::rect(rect.left(), rect.top(), 2.0, rect.height());
        ui.painter().rect_filled(bar, 0.0, colors().accent);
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
    fill(
        ui,
        rect,
        if response.hovered() {
            colors().hover
        } else {
            colors().input
        },
    );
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
        colors().text,
        Align::Min,
    );
    icon(
        ui,
        inset_right(rect, 10.0, 12.0, 12.0),
        "chevron-down",
        colors().secondary,
    );
    focus_ring(ui, rect, &response);
    response
}

/// Gives popup and context menus comfortable breathing room instead of
/// egui's cramped default menu spacing (`button_padding = (2, 0)`).
pub fn style_menu(ui: &mut Ui) {
    let spacing = &mut ui.style_mut().spacing;
    spacing.button_padding = vec2(10.0, 5.0);
    spacing.item_spacing = vec2(8.0, 4.0);
    spacing.menu_margin = egui::Margin::same(8);
}

/// Opens a styled context menu on `response` with consistent Stepoff spacing.
pub fn context_menu(response: &Response, content: impl FnOnce(&mut Ui)) {
    response.context_menu(|ui| {
        style_menu(ui);
        content(ui);
    });
}

/// Subtle uppercase section label inside a popup menu, aligned with padded items.
pub fn menu_section(ui: &mut Ui, title: &str) {
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.weak(crate::i18n::tr(title).as_ref());
    });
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
    let menu_width = (rect.width() - 18.0).max(160.0);
    egui::Popup::menu(&response).width(menu_width).show(|ui| {
        style_menu(ui);
        ui.set_min_width(menu_width);
        let mut draw = |ui: &mut Ui| {
            for (index, option) in options.iter().enumerate() {
                let display = crate::i18n::tr(option);
                if ui
                    .selectable_label(option == value, display.as_ref())
                    .clicked()
                {
                    picked = Some(index);
                }
            }
        };
        if options.len() > 12 {
            egui::ScrollArea::vertical()
                .min_scrolled_height(320.0)
                .max_height(320.0)
                .show(ui, |ui| {
                    ui.set_min_width(menu_width);
                    draw(ui);
                });
        } else {
            draw(ui);
        }
    });
    picked
}

/// Six-dot vertical drag grip (`⋮⋮`), centred inside `area`.
pub fn drag_grip(ui: &Ui, area: Rect, hovered: bool) {
    let color = if hovered {
        colors().text
    } else {
        colors().muted
    };
    let center = area.center();
    for dx in [-2.5_f32, 2.5_f32] {
        for dy in [-4.5_f32, 0.0_f32, 4.5_f32] {
            dot(ui, pos2(center.x + dx, center.y + dy), 2.4, color);
        }
    }
}

pub fn input(
    ui: &mut Ui,
    rect: Rect,
    label: &str,
    value: &mut String,
    hint: &str,
    mono: bool,
) -> Response {
    text_input(ui, rect, label, value, hint, mono, false)
}

pub fn password_input(
    ui: &mut Ui,
    rect: Rect,
    label: &str,
    value: &mut String,
    hint: &str,
    visible: bool,
) -> Response {
    text_input(ui, rect, label, value, hint, true, !visible)
}

fn text_input(
    ui: &mut Ui,
    rect: Rect,
    label: &str,
    value: &mut String,
    hint: &str,
    mono: bool,
    masked: bool,
) -> Response {
    fill(ui, rect, colors().input);
    let font = if mono { Font::Mono } else { Font::Regular }.id(12.0);
    let response = ui.put(
        Rect::from_center_size(rect.center(), vec2(rect.width() - 24.0, 18.0)),
        egui::TextEdit::singleline(value)
            .password(masked)
            .frame(false)
            .margin(Vec2::ZERO)
            .vertical_align(Align::Center)
            .font(font)
            .text_color(colors().text)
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
    fill(ui, area, colors().input);
    let count = (area.width() / STEP) as usize;
    let recent = values.rev().take(count);
    let highest = recent.clone().fold(1.0, f32::max);
    for (index, value) in recent.enumerate() {
        let height = (area.height() * value / highest).max(1.0);
        let left = area.right() - (index + 1) as f32 * STEP;
        fill(
            ui,
            rect(left + 1.0, area.bottom() - height, STEP - 1.0, height),
            colors().accent,
        );
    }
}

pub fn progress(ui: &Ui, rect: Rect, fraction: Option<f32>) {
    fill(ui, rect, colors().input);
    let (start, width) = match fraction {
        Some(fraction) => (0.0, fraction.clamp(0.0, 1.0)),
        None => {
            // Unknown duration: a travelling segment, not an invented percentage.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
            let time = ui.input(|input| input.time) as f32;
            ((time * 0.6).fract() * 1.3 - 0.3, 0.3)
        }
    };
    let left = (rect.left() + rect.width() * start).max(rect.left());
    let right = (rect.left() + rect.width() * (start + width)).min(rect.right());
    if right > left {
        let bar = Rect::from_min_max(pos2(left, rect.top()), pos2(right, rect.bottom()));
        fill(ui, bar, colors().accent);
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
            fill(ui, rect, colors().surface);
            fill(
                ui,
                self::rect(rect.left(), rect.top(), rect.width(), 2.0),
                colors().accent,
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
