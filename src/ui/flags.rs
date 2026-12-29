//! Crisp vector flag icons painted directly with `egui::Painter` so language
//! flags render sharply at any DPI without emoji font dependencies.

use eframe::egui::{Color32, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

const WHITE: Color32 = Color32::from_rgb(245, 245, 245);

/// Paints a small crisp vector flag for `lang_code` inside `rect`.
pub fn paint(ui: &Ui, rect: Rect, lang_code: &str) {
    let p = ui.painter();
    let clip = p.with_clip_rect(rect);
    let r = rect;
    let w = r.width();
    let h = r.height();

    match lang_code {
        "en" => {
            // Union Jack
            let navy = Color32::from_rgb(1, 33, 105);
            let red = Color32::from_rgb(200, 16, 46);
            clip.rect_filled(r, 1.0, navy);
            // White diagonals
            clip.line_segment(
                [r.left_top(), r.right_bottom()],
                Stroke::new(h * 0.22, WHITE),
            );
            clip.line_segment(
                [r.left_bottom(), r.right_top()],
                Stroke::new(h * 0.22, WHITE),
            );
            // Red diagonals
            clip.line_segment([r.left_top(), r.right_bottom()], Stroke::new(h * 0.09, red));
            clip.line_segment([r.left_bottom(), r.right_top()], Stroke::new(h * 0.09, red));
            // White cross
            clip.rect_filled(
                Rect::from_center_size(r.center(), vec2(w, h * 0.34)),
                0.0,
                WHITE,
            );
            clip.rect_filled(
                Rect::from_center_size(r.center(), vec2(w * 0.24, h)),
                0.0,
                WHITE,
            );
            // Red cross
            clip.rect_filled(
                Rect::from_center_size(r.center(), vec2(w, h * 0.2)),
                0.0,
                red,
            );
            clip.rect_filled(
                Rect::from_center_size(r.center(), vec2(w * 0.14, h)),
                0.0,
                red,
            );
        }
        "nl" => h_stripes(
            &clip,
            r,
            &[
                Color32::from_rgb(174, 28, 40),
                WHITE,
                Color32::from_rgb(33, 70, 139),
            ],
        ),
        "de" => h_stripes(
            &clip,
            r,
            &[
                Color32::from_rgb(18, 18, 18),
                Color32::from_rgb(221, 0, 0),
                Color32::from_rgb(255, 206, 0),
            ],
        ),
        "fr" => v_stripes(
            &clip,
            r,
            &[
                Color32::from_rgb(0, 35, 149),
                WHITE,
                Color32::from_rgb(237, 41, 57),
            ],
        ),
        "es" => {
            let red = Color32::from_rgb(170, 21, 27);
            let gold = Color32::from_rgb(241, 191, 0);
            clip.rect_filled(r, 1.0, red);
            clip.rect_filled(
                Rect::from_min_max(
                    pos2(r.left(), r.top() + h * 0.25),
                    pos2(r.right(), r.bottom() - h * 0.25),
                ),
                0.0,
                gold,
            );
            // Minimal coat-of-arms accent
            clip.rect_filled(
                Rect::from_center_size(
                    pos2(r.left() + w * 0.30, r.center().y),
                    vec2(w * 0.14, h * 0.28),
                ),
                1.0,
                red,
            );
        }
        "pl" => h_stripes(&clip, r, &[WHITE, Color32::from_rgb(220, 20, 60)]),
        "ru" => h_stripes(
            &clip,
            r,
            &[
                WHITE,
                Color32::from_rgb(0, 57, 166),
                Color32::from_rgb(213, 43, 30),
            ],
        ),
        "cs" => {
            h_stripes(&clip, r, &[WHITE, Color32::from_rgb(215, 20, 26)]);
            let tri = vec![
                r.left_top(),
                pos2(r.left() + w * 0.48, r.center().y),
                r.left_bottom(),
            ];
            clip.add(Shape::convex_polygon(
                tri,
                Color32::from_rgb(17, 69, 126),
                Stroke::NONE,
            ));
        }
        "pt-BR" => {
            let green = Color32::from_rgb(0, 155, 58);
            let yellow = Color32::from_rgb(255, 223, 0);
            let blue = Color32::from_rgb(0, 39, 118);
            clip.rect_filled(r, 1.0, green);
            let diamond = vec![
                pos2(r.center().x, r.top() + h * 0.12),
                pos2(r.right() - w * 0.12, r.center().y),
                pos2(r.center().x, r.bottom() - h * 0.12),
                pos2(r.left() + w * 0.12, r.center().y),
            ];
            clip.add(Shape::convex_polygon(diamond, yellow, Stroke::NONE));
            clip.circle_filled(r.center(), h * 0.22, blue);
            clip.line_segment(
                [
                    pos2(r.center().x - h * 0.20, r.center().y),
                    pos2(r.center().x + h * 0.20, r.center().y),
                ],
                Stroke::new(1.0_f32, WHITE),
            );
        }
        "it" => v_stripes(
            &clip,
            r,
            &[
                Color32::from_rgb(0, 146, 70),
                WHITE,
                Color32::from_rgb(206, 43, 55),
            ],
        ),
        "tr" => {
            let red = Color32::from_rgb(227, 10, 23);
            clip.rect_filled(r, 1.0, red);
            let c = pos2(r.left() + w * 0.42, r.center().y);
            clip.circle_filled(c, h * 0.27, WHITE);
            clip.circle_filled(pos2(c.x + h * 0.08, c.y), h * 0.21, red);
            clip.circle_filled(pos2(r.left() + w * 0.64, r.center().y), h * 0.10, WHITE);
        }
        "uk" => h_stripes(
            &clip,
            r,
            &[
                Color32::from_rgb(0, 87, 183),
                Color32::from_rgb(255, 215, 0),
            ],
        ),
        "zh-CN" => {
            let red = Color32::from_rgb(222, 41, 16);
            let gold = Color32::from_rgb(255, 222, 0);
            clip.rect_filled(r, 1.0, red);
            clip.circle_filled(
                pos2(r.left() + w * 0.22, r.top() + h * 0.32),
                h * 0.15,
                gold,
            );
            for (dx, dy) in [(0.38, 0.18), (0.43, 0.30), (0.42, 0.44), (0.36, 0.54)] {
                clip.circle_filled(pos2(r.left() + w * dx, r.top() + h * dy), h * 0.055, gold);
            }
        }
        "zh-TW" => {
            let red = Color32::from_rgb(254, 0, 0);
            let navy = Color32::from_rgb(0, 0, 149);
            clip.rect_filled(r, 1.0, red);
            let canton = Rect::from_min_size(r.min, vec2(w * 0.5, h * 0.52));
            clip.rect_filled(canton, 0.0, navy);
            clip.circle_filled(canton.center(), h * 0.14, WHITE);
        }
        "ja" => {
            clip.rect_filled(r, 1.0, WHITE);
            clip.circle_filled(r.center(), h * 0.29, Color32::from_rgb(188, 0, 45));
        }
        "ko" => {
            clip.rect_filled(r, 1.0, WHITE);
            let radius = h * 0.24;
            let red = Color32::from_rgb(205, 46, 58);
            let blue = Color32::from_rgb(0, 71, 160);
            clip.circle_filled(r.center(), radius, blue);
            // Upper half red for Taegeuk
            let top_clip =
                p.with_clip_rect(Rect::from_min_max(r.min, pos2(r.right(), r.center().y)));
            top_clip.circle_filled(r.center(), radius, red);
            // Subtle corner trigram strokes
            let bar = Stroke::new(1.2_f32, Color32::from_rgb(25, 25, 25));
            for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let a = pos2(r.center().x + sx * w * 0.30, r.center().y + sy * h * 0.24);
                let b = pos2(r.center().x + sx * w * 0.20, r.center().y + sy * h * 0.36);
                clip.line_segment([a, b], bar);
            }
        }
        _ => {
            // Custom translation pack globe badge
            let bg = Color32::from_rgb(48, 56, 62);
            let stroke = Stroke::new(1.0_f32, Color32::from_rgb(190, 200, 205));
            clip.rect_filled(r, 1.0, bg);
            clip.circle_stroke(r.center(), h * 0.34, stroke);
            clip.line_segment(
                [
                    pos2(r.center().x - h * 0.34, r.center().y),
                    pos2(r.center().x + h * 0.34, r.center().y),
                ],
                stroke,
            );
            clip.line_segment(
                [
                    pos2(r.center().x, r.center().y - h * 0.34),
                    pos2(r.center().x, r.center().y + h * 0.34),
                ],
                stroke,
            );
        }
    }

    p.rect_stroke(
        r,
        1.0,
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 36)),
        StrokeKind::Inside,
    );
}

fn h_stripes(painter: &eframe::egui::Painter, rect: Rect, colors: &[Color32]) {
    let band = rect.height() / colors.len() as f32;
    for (i, &color) in colors.iter().enumerate() {
        let top = rect.top() + band * i as f32;
        let bottom = if i + 1 == colors.len() {
            rect.bottom()
        } else {
            top + band + 0.5
        };
        painter.rect_filled(
            Rect::from_min_max(Pos2::new(rect.left(), top), Pos2::new(rect.right(), bottom)),
            0.0,
            color,
        );
    }
}

fn v_stripes(painter: &eframe::egui::Painter, rect: Rect, colors: &[Color32]) {
    let band = rect.width() / colors.len() as f32;
    for (i, &color) in colors.iter().enumerate() {
        let left = rect.left() + band * i as f32;
        let right = if i + 1 == colors.len() {
            rect.right()
        } else {
            left + band + 0.5
        };
        painter.rect_filled(
            Rect::from_min_max(Pos2::new(left, rect.top()), Pos2::new(right, rect.bottom())),
            0.0,
            color,
        );
    }
}
