use std::f32::consts::PI;

use o3crust::imgui::draw_list::DrawCmd;
use o3crust::imgui::font::{FontFace, FontId};
use o3crust::imgui::graph_widgets::parse_shorthand_value;
use o3crust::imgui::layout::Rect;
use o3crust::imgui::text_edit::TextEdit;
use o3crust::imgui::widgets::{EditorKey, ImContext, Theme, WidgetId, widget_id};
use o3crust::svg::raster::Color;

use super::sprites::sprites;

const INTER_REGULAR_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
const INTER_SEMIBOLD_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");

// Pro-Q 4 Palette
pub const BG_CANVAS: Color = Color::rgba(22, 21, 27, 255);
pub const SURFACE_POPUP: Color = Color::rgba(28, 27, 35, 248);
pub const BORDER_POPUP: Color = Color::rgba(78, 77, 94, 235);
pub const SURFACE_CONTROL: Color = Color::rgba(38, 37, 46, 255);
pub const SURFACE_CONTROL_HOT: Color = Color::rgba(52, 51, 66, 255);

pub const ACCENT_GOLD: Color = Color::rgba(245, 186, 56, 255);
pub const ACCENT_GOLD_SOFT: Color = Color::rgba(214, 168, 62, 255);
pub const ACCENT_CYAN: Color = Color::rgba(82, 206, 232, 255);
pub const ACCENT_RED: Color = Color::rgba(236, 78, 78, 255);

pub const TEXT_PRIMARY: Color = Color::rgba(232, 234, 242, 255);
pub const TEXT_MUTED: Color = Color::rgba(138, 140, 154, 255);
pub const TEXT_DIM: Color = Color::rgba(98, 100, 114, 255);

pub const ZERO_DB_LINE: Color = Color::rgba(218, 226, 240, 175);
pub const GRID_MAJOR: Color = Color::rgba(255, 255, 255, 18);
pub const GRID_MINOR: Color = Color::rgba(255, 255, 255, 8);

pub const BAND_COLORS: [Color; 8] = [
    Color::rgba(208, 76, 224, 255), // Orchid-Magenta
    Color::rgba(74, 218, 118, 255), // Emerald-Mint
    Color::rgba(72, 198, 248, 255), // Electric Sky-Cyan
    Color::rgba(232, 78, 78, 255),  // Warm Crimson-Red
    Color::rgba(68, 198, 92, 255),  // Lush Forest-Green
    Color::rgba(132, 92, 242, 255), // Royal-Violet
    Color::rgba(76, 168, 248, 255), // Crisp Sky-Blue
    Color::rgba(238, 182, 58, 255), // Warm Gold
];

pub const PROQ_THEME: Theme = Theme {
    background: BG_CANVAS,
    surface: SURFACE_CONTROL,
    surface_hot: SURFACE_CONTROL_HOT,
    accent: ACCENT_GOLD,
    border: Color::rgba(66, 65, 80, 255),
    focus_ring: Color::rgba(104, 186, 255, 255),
    text: TEXT_PRIMARY,
    text_muted: TEXT_MUTED,
};

#[inline]
pub fn channel_color(placement_idx: usize) -> Color {
    match placement_idx {
        1 => Color::rgba(236, 236, 220, 255), // Left
        2 => Color::rgba(246, 118, 128, 255), // Right
        3 => Color::rgba(92, 228, 124, 255),  // Mid
        4 => Color::rgba(88, 198, 248, 255),  // Side
        5 => Color::rgba(120, 216, 220, 255), // M/S Split
        _ => ACCENT_GOLD,
    }
}

#[inline]
pub fn placement_badge(placement_idx: usize) -> Option<&'static str> {
    match placement_idx {
        1 => Some("L"),
        2 => Some("R"),
        3 => Some("M"),
        4 => Some("S"),
        5 => Some("M/S"),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FontSet {
    pub regular: FontId,
    pub semibold: FontId,
}

impl Default for FontSet {
    fn default() -> Self {
        Self {
            regular: FontId::BITMAP,
            semibold: FontId::BITMAP,
        }
    }
}

pub fn ensure_fonts(ui: &mut ImContext, cached: &mut Option<FontSet>) -> FontSet {
    if let Some(fs) = *cached {
        return fs;
    }
    let regular = FontFace::from_bytes(INTER_REGULAR_TTF)
        .map(|f| ui.fonts.register_font(f))
        .unwrap_or(FontId::BITMAP);
    let semibold = FontFace::from_bytes(INTER_SEMIBOLD_TTF)
        .map(|f| ui.fonts.register_font(f))
        .unwrap_or(regular);
    if regular != FontId::BITMAP {
        ui.set_default_font(regular, 11.5);
    }
    let fs = FontSet { regular, semibold };
    *cached = Some(fs);
    fs
}

#[inline]
pub fn push_cmd(ui: &mut ImContext, overlay: bool, cmd: DrawCmd) {
    if overlay {
        ui.overlay_draw_list.push(cmd);
    } else {
        ui.draw_list.push(cmd);
    }
}

pub fn draw_text(
    ui: &mut ImContext,
    overlay: bool,
    font: FontId,
    px_size: f32,
    x: f32,
    y: f32,
    text: impl Into<String>,
    color: Color,
    clip: Rect,
) {
    push_cmd(
        ui,
        overlay,
        DrawCmd::StyledText {
            x,
            y,
            text: text.into(),
            font,
            px_size,
            color,
            clip,
            italic: false,
        },
    );
}

pub fn draw_text_centered(
    ui: &mut ImContext,
    overlay: bool,
    font: FontId,
    px_size: f32,
    rect: Rect,
    text: &str,
    color: Color,
    clip: Rect,
) {
    let (tw, th) = ui.fonts.measure_text(text, font, px_size);
    let x = rect.x + (rect.w - tw) * 0.5;
    let y = rect.y + (rect.h - th) * 0.5;
    draw_text(ui, overlay, font, px_size, x, y, text, color, clip);
}

pub fn draw_text_right(
    ui: &mut ImContext,
    overlay: bool,
    font: FontId,
    px_size: f32,
    right_x: f32,
    y: f32,
    text: &str,
    color: Color,
    clip: Rect,
) {
    let (tw, _) = ui.fonts.measure_text(text, font, px_size);
    draw_text(ui, overlay, font, px_size, right_x - tw, y, text, color, clip);
}

#[inline]
pub fn with_alpha(c: Color, a: u8) -> Color {
    Color::rgba(c.r, c.g, c.b, a)
}

#[inline]
pub fn pointer_in(ui: &ImContext, rect: Rect, overlay: bool, clip: Rect) -> bool {
    let blocked = if overlay {
        false
    } else {
        let mx = ui.input().mouse_x;
        let my = ui.input().mouse_y;
        // If any popup is open, don't let underlying controls react unless inside overlay
        ui.is_popup_open("eq_preset_popup")
            || ui.is_popup_open("eq_proc_mode_popup")
            || ui.is_popup_open("eq_analyzer_popup")
            || ui.is_popup_open("eq_output_popup")
            || ui.is_popup_open("eq_shape_popup")
            || ui.is_popup_open("eq_slope_popup")
            || ui.is_popup_open("eq_placement_popup")
            || ui.is_popup_open("eq_band_ctx")
            || !rect.intersect(clip).contains(mx, my)
    };
    if overlay {
        rect.intersect(clip)
            .contains(ui.input().mouse_x, ui.input().mouse_y)
    } else {
        !blocked
            && rect
                .intersect(clip)
                .contains(ui.input().mouse_x, ui.input().mouse_y)
    }
}

/// Minimal flat Pro-Q 4 button; returns true on click-release inside rect.
pub fn proq_button(
    ui: &mut ImContext,
    overlay: bool,
    id_str: &str,
    rect: Rect,
    active: bool,
    bg_override: Option<Color>,
    clip: Rect,
) -> (bool, bool) {
    let id = widget_id(id_str);
    let hovered = pointer_in(ui, rect, overlay, clip);
    if hovered && (ui.active_id.is_none() || ui.active_id == Some(id)) {
        ui.hot_id = Some(id);
    }
    let mut clicked = false;
    if hovered && ui.input().mouse_just_pressed && ui.active_id.is_none() {
        ui.active_id = Some(id);
        ui.focus_id = Some(id);
    }
    if ui.active_id == Some(id) && ui.input().mouse_just_released {
        if hovered {
            clicked = true;
        }
        ui.active_id = None;
    }

    let bg = if let Some(c) = bg_override {
        c
    } else if active {
        Color::rgba(56, 53, 68, 255)
    } else if hovered {
        SURFACE_CONTROL_HOT
    } else {
        SURFACE_CONTROL
    };
    push_cmd(
        ui,
        overlay,
        DrawCmd::FilledRoundedRect {
            rect,
            radius: 4.0,
            color: bg,
            clip,
        },
    );
    (clicked, hovered)
}

/// Custom Pro-Q 4 metallic rotary knob with optional bipolar sweep, dynamic outer arc,
/// tracked uppercase caption, value readout, and click-to-type shorthand entry.
#[allow(clippy::too_many_arguments)]
pub fn proq_knob(
    ui: &mut ImContext,
    overlay: bool,
    fonts: FontSet,
    id_str: &str,
    caption: &str,
    rect: Rect,
    norm_val: &mut f32,
    default_norm: f32,
    ring_color: Color,
    bipolar: bool,
    dyn_arc: Option<(f32, Color)>,
    value_text: &str,
    editing_knob: &mut Option<(usize, WidgetId)>,
    knob_drag_y: &mut f32,
    param_idx: usize,
    edit_buf: &mut TextEdit,
    is_freq_hz: bool,
    plain_current: f64,
    clip: Rect,
) -> (bool, bool, Option<f64>) {
    let wid = widget_id(id_str);
    let label_h = if caption.is_empty() { 0.0 } else { 12.0 };
    let val_h = if value_text.is_empty() { 0.0 } else { 12.0 };
    let dial_area_h = (rect.h - label_h - val_h).max(20.0);
    let radius = (rect.w.min(dial_area_h) * 0.5 - 4.0).max(8.0);
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + dial_area_h * 0.5;
    let dial_rect = Rect::new(cx - radius - 3.0, cy - radius - 3.0, (radius + 3.0) * 2.0, (radius + 3.0) * 2.0);
    let val_rect = Rect::new(rect.x, cy + radius + 3.0 + label_h, rect.w, 13.0);

    // Click on value text to open inline numeric entry
    let mut typed_plain: Option<f64> = None;
    let val_hovered = !value_text.is_empty() && pointer_in(ui, val_rect, overlay, clip);
    if val_hovered && ui.input().mouse_just_pressed && ui.active_id.is_none() {
        *editing_knob = Some((param_idx, wid));
        edit_buf.set_text("");
        ui.set_focus(Some(&format!("{id_str}#edit")));
    }

    let is_editing = *editing_knob == Some((param_idx, wid));

    // Knob drag interaction (only over dial_rect)
    let mut changed = false;
    let dial_hovered = !is_editing && pointer_in(ui, dial_rect, overlay, clip);
    if dial_hovered && (ui.active_id.is_none() || ui.active_id == Some(wid)) {
        ui.hot_id = Some(wid);
    }

    let clamped_def = default_norm.clamp(0.0, 1.0);
    *norm_val = if norm_val.is_finite() {
        norm_val.clamp(0.0, 1.0)
    } else {
        clamped_def
    };

    if dial_hovered && ui.input().double_clicked {
        if (*norm_val - clamped_def).abs() > f32::EPSILON {
            *norm_val = clamped_def;
            changed = true;
        }
        ui.active_id = None;
        ui.focus_id = Some(wid);
    } else if dial_hovered && ui.input().mouse_just_pressed && ui.active_id.is_none() {
        ui.active_id = Some(wid);
        ui.focus_id = Some(wid);
        *knob_drag_y = ui.input().mouse_y;
    } else if ui.active_id == Some(wid) && ui.input().mouse_down {
        let dy = *knob_drag_y - ui.input().mouse_y;
        let sens = if ui.input().shift_down { 1.0 / 750.0 } else { 1.0 / 150.0 };
        let next = (*norm_val + dy * sens).clamp(0.0, 1.0);
        *knob_drag_y = ui.input().mouse_y;
        if (next - *norm_val).abs() > 1e-6 {
            *norm_val = next;
            changed = true;
        }
    }

    let is_active = ui.active_id == Some(wid);

    let dial_img = if radius >= 24.0 {
        &sprites().knob_hero
    } else if radius >= 17.0 {
        &sprites().knob_med
    } else {
        &sprites().knob_small
    };
    let img_r = radius + 3.0;
    push_cmd(
        ui,
        overlay,
        DrawCmd::Image {
            rect: Rect::new(cx - img_r, cy - img_r, img_r * 2.0, img_r * 2.0),
            image: dial_img.clone(),
            clip,
        },
    );

    // Arc track (270 deg: 0.75*PI to 2.25*PI)
    let start_rad = 0.75 * PI;
    let end_rad = 2.25 * PI;
    let val_rad = start_rad + (*norm_val) * (end_rad - start_rad);
    push_cmd(
        ui,
        overlay,
        DrawCmd::Arc {
            cx,
            cy,
            radius: radius + 1.1,
            start_rad,
            end_rad,
            thickness: 1.3,
            color: Color::rgba(42, 42, 54, 150),
            clip,
        },
    );

    let draw_glow_arc = |ui: &mut ImContext, a0: f32, a1: f32, r_arc: f32, col: Color, core_t: f32, glow_t: f32, glow_a: u8| {
        if (a1 - a0).abs() > 0.01 && col.a > 0 {
            push_cmd(
                ui,
                overlay,
                DrawCmd::Arc {
                    cx,
                    cy,
                    radius: r_arc,
                    start_rad: a0,
                    end_rad: a1,
                    thickness: glow_t,
                    color: with_alpha(col, glow_a),
                    clip,
                },
            );
            push_cmd(
                ui,
                overlay,
                DrawCmd::Arc {
                    cx,
                    cy,
                    radius: r_arc,
                    start_rad: a0,
                    end_rad: a1,
                    thickness: core_t,
                    color: col,
                    clip,
                },
            );
        }
    };

    if ring_color.a > 0 {
        if bipolar {
            let mid_rad = 1.5 * PI;
            let (a0, a1) = if val_rad >= mid_rad {
                (mid_rad, val_rad)
            } else {
                (val_rad, mid_rad)
            };
            draw_glow_arc(ui, a0, a1, radius + 1.1, ring_color, 1.6, 3.4, 20);
        } else {
            draw_glow_arc(ui, start_rad, val_rad, radius + 1.1, ring_color, 1.6, 3.4, 20);
        }
    }

    // Optional outer dynamic range crescent
    if let Some((dyn_end_norm, dyn_col)) = dyn_arc {
        let dyn_rad = start_rad + dyn_end_norm.clamp(0.0, 1.0) * (end_rad - start_rad);
        let (da0, da1) = if dyn_rad >= val_rad {
            (val_rad, dyn_rad)
        } else {
            (dyn_rad, val_rad)
        };
        draw_glow_arc(ui, da0, da1, radius + 3.4, dyn_col, 3.8, 6.5, 52);
    }

    // Tiny crisp bright endpoint highlight dot at val_rad when active arc is shown (without dyn_arc collision)
    if ring_color.a > 0 && dyn_arc.is_none() {
        let dot_r = radius + 1.1;
        let dx = cx + val_rad.cos() * dot_r;
        let dy = cy + val_rad.sin() * dot_r;
        push_cmd(
            ui,
            overlay,
            DrawCmd::FilledRoundedRect {
                rect: Rect::new(dx - 1.3, dy - 1.3, 2.6, 2.6),
                radius: 1.3,
                color: if is_active || dial_hovered {
                    Color::rgba(255, 255, 255, 245)
                } else {
                    Color::rgba(235, 238, 248, 210)
                },
                clip,
            },
        );
    }

    // Caption below knob
    if !caption.is_empty() {
        let cap_y = cy + radius + 3.0;
        let (cw, _) = ui.fonts.measure_text(caption, fonts.semibold, 9.5);
        draw_text(
            ui,
            overlay,
            fonts.semibold,
            9.5,
            cx - cw * 0.5,
            cap_y,
            caption,
            TEXT_MUTED,
            clip,
        );
    }

    // Value readout or inline edit
    if is_editing {
        let edit_r = Rect::new(cx - 28.0, val_rect.y - 1.0, 56.0, 15.0);
        let _ = ui.text_edit(&format!("{id_str}#edit"), edit_r, edit_buf);
        if ui.input().keys_pressed.contains(&EditorKey::Enter) {
            let txt = edit_buf.text().trim();
            if let Some(v) = parse_shorthand_value(txt, plain_current, 440.0) {
                let _ = is_freq_hz;
                typed_plain = Some(v);
            }
            *editing_knob = None;
            ui.clear_focus();
        } else if ui.input().keys_pressed.contains(&EditorKey::Escape) {
            *editing_knob = None;
            ui.clear_focus();
        }
    } else if !value_text.is_empty() {
        let (vw, _) = ui.fonts.measure_text(value_text, fonts.regular, 9.5);
        let vcol = if val_hovered { ACCENT_GOLD } else { TEXT_PRIMARY };
        draw_text(
            ui,
            overlay,
            fonts.regular,
            9.5,
            cx - vw * 0.5,
            val_rect.y,
            value_text,
            vcol,
            clip,
        );
    }

    (changed, is_active, typed_plain)
}

/// Draws the 10 Pro-Q 4 filter shape vector glyphs inside `rect`.
pub fn draw_shape_icon(
    ui: &mut ImContext,
    overlay: bool,
    rect: Rect,
    shape_idx: usize,
    color: Color,
    clip: Rect,
) {
    let x0 = rect.x + 2.0;
    let x1 = rect.right() - 2.0;
    let w = (x1 - x0).max(8.0);
    let cy = rect.y + rect.h * 0.55;
    let amp = (rect.h * 0.34).max(3.0);

    let pts: Vec<(f32, f32)> = match shape_idx {
        // Bell
        0 => (0..=10)
            .map(|i| {
                let t = i as f32 / 10.0;
                let d = (t - 0.5) * 3.0;
                (x0 + t * w, cy + amp * 0.35 - amp * (-d * d).exp())
            })
            .collect(),
        // LowShelf
        1 => vec![
            (x0, cy - amp * 0.6),
            (x0 + w * 0.35, cy - amp * 0.6),
            (x0 + w * 0.65, cy + amp * 0.4),
            (x1, cy + amp * 0.4),
        ],
        // HighShelf
        2 => vec![
            (x0, cy + amp * 0.4),
            (x0 + w * 0.35, cy + amp * 0.4),
            (x0 + w * 0.65, cy - amp * 0.6),
            (x1, cy - amp * 0.6),
        ],
        // LowCut
        3 => vec![
            (x0 + w * 0.1, rect.bottom() - 2.0),
            (x0 + w * 0.38, cy - amp * 0.35),
            (x1, cy - amp * 0.35),
        ],
        // HighCut
        4 => vec![
            (x0, cy - amp * 0.35),
            (x0 + w * 0.62, cy - amp * 0.35),
            (x0 + w * 0.9, rect.bottom() - 2.0),
        ],
        // Notch
        5 => (0..=10)
            .map(|i| {
                let t = i as f32 / 10.0;
                let d = (t - 0.5) * 4.0;
                (x0 + t * w, cy - amp * 0.4 + amp * 1.1 * (-d * d).exp())
            })
            .collect(),
        // BandPass
        6 => vec![
            (x0 + w * 0.1, rect.bottom() - 2.0),
            (x0 + w * 0.38, cy - amp * 0.5),
            (x0 + w * 0.62, cy - amp * 0.5),
            (x0 + w * 0.9, rect.bottom() - 2.0),
        ],
        // TiltShelf
        7 => vec![
            (x0, cy - amp * 0.55),
            (x0 + w * 0.3, cy - amp * 0.55),
            (x0 + w * 0.7, cy + amp * 0.55),
            (x1, cy + amp * 0.55),
        ],
        // FlatTilt
        8 => vec![(x0, cy + amp * 0.55), (x1, cy - amp * 0.55)],
        // AllPass
        _ => vec![
            (x0, cy),
            (x0 + w * 0.35, cy - amp * 0.6),
            (x0 + w * 0.65, cy + amp * 0.6),
            (x1, cy),
        ],
    };

    push_cmd(
        ui,
        overlay,
        DrawCmd::Polyline {
            points: pts,
            thickness: 1.5,
            color,
            clip,
        },
    );
}

pub fn draw_undo_icon(ui: &mut ImContext, overlay: bool, rect: Rect, color: Color, clip: Rect) {
    let cx = rect.x + rect.w * 0.52;
    let cy = rect.y + rect.h * 0.55;
    let r = (rect.w.min(rect.h) * 0.23).max(3.0);
    push_cmd(
        ui,
        overlay,
        DrawCmd::Arc {
            cx,
            cy,
            radius: r,
            start_rad: PI * 0.9,
            end_rad: PI * 2.15,
            thickness: 1.4,
            color,
            clip,
        },
    );
    let ax = cx - r;
    let ay = cy - 1.0;
    push_cmd(
        ui,
        overlay,
        DrawCmd::Polyline {
            points: vec![(ax - 2.5, ay - 2.0), (ax, ay + 1.0), (ax + 2.8, ay - 1.5)],
            thickness: 1.4,
            color,
            clip,
        },
    );
}

pub fn draw_redo_icon(ui: &mut ImContext, overlay: bool, rect: Rect, color: Color, clip: Rect) {
    let cx = rect.x + rect.w * 0.48;
    let cy = rect.y + rect.h * 0.55;
    let r = (rect.w.min(rect.h) * 0.23).max(3.0);
    push_cmd(
        ui,
        overlay,
        DrawCmd::Arc {
            cx,
            cy,
            radius: r,
            start_rad: PI * 0.85,
            end_rad: PI * 2.1,
            thickness: 1.4,
            color,
            clip,
        },
    );
    let ax = cx + r;
    let ay = cy - 1.0;
    push_cmd(
        ui,
        overlay,
        DrawCmd::Polyline {
            points: vec![(ax - 2.8, ay - 1.5), (ax, ay + 1.0), (ax + 2.5, ay - 2.0)],
            thickness: 1.4,
            color,
            clip,
        },
    );
}

pub fn draw_power_icon(ui: &mut ImContext, overlay: bool, rect: Rect, color: Color, clip: Rect) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.54;
    let r = (rect.w.min(rect.h) * 0.30).max(3.5);
    push_cmd(
        ui,
        overlay,
        DrawCmd::Arc {
            cx,
            cy,
            radius: r,
            start_rad: -PI * 0.3,
            end_rad: PI * 1.3,
            thickness: 1.4,
            color,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::Line {
            x0: cx,
            y0: cy - r - 1.5,
            x1: cx,
            y1: cy,
            thickness: 1.5,
            color,
            clip,
        },
    );
}

pub fn draw_headphones_icon(
    ui: &mut ImContext,
    overlay: bool,
    rect: Rect,
    color: Color,
    clip: Rect,
) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.52;
    let r = (rect.w.min(rect.h) * 0.30).max(3.5);
    push_cmd(
        ui,
        overlay,
        DrawCmd::Arc {
            cx,
            cy,
            radius: r,
            start_rad: PI,
            end_rad: 2.0 * PI,
            thickness: 1.3,
            color,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::FilledRoundedRect {
            rect: Rect::new(cx - r - 1.2, cy, 2.6, 4.5),
            radius: 1.0,
            color,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::FilledRoundedRect {
            rect: Rect::new(cx + r - 1.4, cy, 2.6, 4.5),
            radius: 1.0,
            color,
            clip,
        },
    );
}

pub fn draw_scissors_icon(
    ui: &mut ImContext,
    overlay: bool,
    rect: Rect,
    color: Color,
    clip: Rect,
) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    push_cmd(
        ui,
        overlay,
        DrawCmd::Arc {
            cx: cx - 2.6,
            cy: cy + 3.0,
            radius: 1.9,
            start_rad: 0.0,
            end_rad: 2.0 * PI,
            thickness: 1.1,
            color,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::Arc {
            cx: cx + 2.6,
            cy: cy + 3.0,
            radius: 1.9,
            start_rad: 0.0,
            end_rad: 2.0 * PI,
            thickness: 1.1,
            color,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::Line {
            x0: cx - 2.0,
            y0: cy + 1.4,
            x1: cx + 2.8,
            y1: cy - 4.2,
            thickness: 1.15,
            color,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::Line {
            x0: cx + 2.0,
            y0: cy + 1.4,
            x1: cx - 2.8,
            y1: cy - 4.2,
            thickness: 1.15,
            color,
            clip,
        },
    );
}

pub fn draw_peak_grab_icon(
    ui: &mut ImContext,
    overlay: bool,
    rect: Rect,
    color: Color,
    clip: Rect,
) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    push_cmd(
        ui,
        overlay,
        DrawCmd::Polyline {
            points: vec![
                (cx - 5.5, cy + 3.5),
                (cx - 2.5, cy + 2.0),
                (cx, cy - 3.5),
                (cx + 2.5, cy + 2.0),
                (cx + 5.5, cy + 3.5),
            ],
            thickness: 1.2,
            color,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::FilledRoundedRect {
            rect: Rect::new(cx - 1.5, cy - 5.0, 3.0, 3.0),
            radius: 1.5,
            color,
            clip,
        },
    );
}

pub fn draw_piano_icon(ui: &mut ImContext, overlay: bool, rect: Rect, color: Color, clip: Rect) {
    let r = Rect::new(rect.x + 3.0, rect.y + 3.0, rect.w - 6.0, rect.h - 6.0);
    push_cmd(
        ui,
        overlay,
        DrawCmd::StrokedRoundedRect {
            rect: r,
            radius: 1.5,
            thickness: 1.1,
            color,
            clip,
        },
    );
    let step = r.w / 4.0;
    for i in 1..4 {
        let kx = r.x + step * i as f32;
        push_cmd(
            ui,
            overlay,
            DrawCmd::Line {
                x0: kx,
                y0: r.y,
                x1: kx,
                y1: r.bottom(),
                thickness: 1.0,
                color,
                clip,
            },
        );
        if i != 2 {
            push_cmd(
                ui,
                overlay,
                DrawCmd::FilledRoundedRect {
                    rect: Rect::new(kx - 1.2, r.y, 2.4, r.h * 0.55),
                    radius: 0.0,
                    color,
                    clip,
                },
            );
        }
    }
}

pub fn draw_freeze_icon(ui: &mut ImContext, overlay: bool, rect: Rect, color: Color, clip: Rect) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let r = (rect.w.min(rect.h) * 0.34).max(3.5);
    for angle in [0.0_f32, PI / 3.0, 2.0 * PI / 3.0] {
        let dx = angle.cos() * r;
        let dy = angle.sin() * r;
        push_cmd(
            ui,
            overlay,
            DrawCmd::Line {
                x0: cx - dx,
                y0: cy - dy,
                x1: cx + dx,
                y1: cy + dy,
                thickness: 1.1,
                color,
                clip,
            },
        );
    }
}

pub fn draw_phase_invert_icon(
    ui: &mut ImContext,
    overlay: bool,
    rect: Rect,
    color: Color,
    clip: Rect,
) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let r = (rect.w.min(rect.h) * 0.23).max(3.0);
    push_cmd(
        ui,
        overlay,
        DrawCmd::Arc {
            cx,
            cy,
            radius: r,
            start_rad: 0.0,
            end_rad: 2.0 * PI,
            thickness: 1.2,
            color,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::Line {
            x0: cx - r - 1.0,
            y0: cy + r + 1.0,
            x1: cx + r + 1.0,
            y1: cy - r - 1.0,
            thickness: 1.2,
            color,
            clip,
        },
    );
}

pub fn draw_chevron_icon(
    ui: &mut ImContext,
    overlay: bool,
    rect: Rect,
    right: bool,
    color: Color,
    clip: Rect,
) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let dir = if right { 1.0 } else { -1.0 };
    push_cmd(
        ui,
        overlay,
        DrawCmd::Polyline {
            points: vec![
                (cx - 2.0 * dir, cy - 3.5),
                (cx + 2.0 * dir, cy),
                (cx - 2.0 * dir, cy + 3.5),
            ],
            thickness: 1.3,
            color,
            clip,
        },
    );
}

pub fn draw_close_icon(ui: &mut ImContext, overlay: bool, rect: Rect, color: Color, clip: Rect) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let d = 3.2;
    push_cmd(
        ui,
        overlay,
        DrawCmd::Line {
            x0: cx - d,
            y0: cy - d,
            x1: cx + d,
            y1: cy + d,
            thickness: 1.3,
            color,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::Line {
            x0: cx - d,
            y0: cy + d,
            x1: cx + d,
            y1: cy - d,
            thickness: 1.3,
            color,
            clip,
        },
    );
}

pub fn draw_pin_icon(ui: &mut ImContext, overlay: bool, rect: Rect, color: Color, clip: Rect) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    push_cmd(
        ui,
        overlay,
        DrawCmd::Line {
            x0: cx - 3.0,
            y0: cy + 3.0,
            x1: cx + 2.5,
            y1: cy - 2.5,
            thickness: 1.3,
            color,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::FilledRoundedRect {
            rect: Rect::new(cx + 0.5, cy - 4.5, 4.0, 4.0),
            radius: 1.5,
            color,
            clip,
        },
    );
}

pub fn draw_collision_icon(
    ui: &mut ImContext,
    overlay: bool,
    rect: Rect,
    color: Color,
    clip: Rect,
) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    push_cmd(
        ui,
        overlay,
        DrawCmd::Arc {
            cx: cx - 1.5,
            cy,
            radius: 3.5,
            start_rad: PI * 0.3,
            end_rad: PI * 1.7,
            thickness: 1.3,
            color,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::Arc {
            cx: cx + 1.5,
            cy,
            radius: 3.5,
            start_rad: -PI * 0.7,
            end_rad: PI * 0.7,
            thickness: 1.3,
            color,
            clip,
        },
    );
}

pub fn draw_expand_icon(ui: &mut ImContext, overlay: bool, rect: Rect, color: Color, clip: Rect) {
    let r = Rect::new(rect.x + 4.0, rect.y + 4.0, rect.w - 8.0, rect.h - 8.0);
    push_cmd(
        ui,
        overlay,
        DrawCmd::Polyline {
            points: vec![(r.x, r.y + 3.5), (r.x, r.y), (r.x + 3.5, r.y)],
            thickness: 1.2,
            color,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::Polyline {
            points: vec![(r.right() - 3.5, r.bottom()), (r.right(), r.bottom()), (r.right(), r.bottom() - 3.5)],
            thickness: 1.2,
            color,
            clip,
        },
    );
}

pub fn draw_ar_dial_glyph(
    ui: &mut ImContext,
    overlay: bool,
    cx: f32,
    cy: f32,
    r: f32,
    is_attack: bool,
    color: Color,
    clip: Rect,
) {
    let w = r * 0.85;
    let h = r * 0.65;
    let (poly, line) = if is_attack {
        (
            vec![
                (cx - w, cy + h),
                (cx - w * 0.25, cy - h * 0.35),
                (cx + w * 0.25, cy - h * 0.8),
                (cx + w, cy - h * 0.8),
                (cx + w, cy + h),
            ],
            vec![
                (cx - w, cy + h),
                (cx - w * 0.25, cy - h * 0.35),
                (cx + w * 0.25, cy - h * 0.8),
                (cx + w, cy - h * 0.8),
            ],
        )
    } else {
        (
            vec![
                (cx - w, cy + h),
                (cx - w, cy - h * 0.8),
                (cx - w * 0.25, cy - h * 0.8),
                (cx + w * 0.25, cy - h * 0.2),
                (cx + w, cy + h),
            ],
            vec![
                (cx - w, cy - h * 0.8),
                (cx - w * 0.25, cy - h * 0.8),
                (cx + w * 0.25, cy - h * 0.2),
                (cx + w, cy + h),
            ],
        )
    };
    push_cmd(
        ui,
        overlay,
        DrawCmd::FilledPolygon {
            points: poly,
            color: with_alpha(color, 72),
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::Polyline {
            points: line,
            thickness: 1.0,
            color: with_alpha(color, 175),
            clip,
        },
    );
}

pub fn draw_stereo_ring_icon(
    ui: &mut ImContext,
    overlay: bool,
    rect: Rect,
    color: Color,
    clip: Rect,
) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let r = (rect.w.min(rect.h) * 0.28).max(3.0);
    push_cmd(
        ui,
        overlay,
        DrawCmd::Arc {
            cx: cx - r * 0.55,
            cy,
            radius: r,
            start_rad: 0.0,
            end_rad: 2.0 * PI,
            thickness: 1.1,
            color,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::Arc {
            cx: cx + r * 0.55,
            cy,
            radius: r,
            start_rad: 0.0,
            end_rad: 2.0 * PI,
            thickness: 1.1,
            color,
            clip,
        },
    );
}

pub fn draw_dyn_bars_icon(
    ui: &mut ImContext,
    overlay: bool,
    rect: Rect,
    color: Color,
    clip: Rect,
) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let heights = [4.0_f32, 8.0, 11.0, 7.0, 4.0];
    let step = 3.0_f32;
    let start_x = cx - 2.0 * step;
    for (i, &h) in heights.iter().enumerate() {
        let x = start_x + i as f32 * step;
        push_cmd(
            ui,
            overlay,
            DrawCmd::Line {
                x0: x,
                y0: cy + h * 0.5,
                x1: x,
                y1: cy - h * 0.5,
                thickness: 1.5,
                color,
                clip,
            },
        );
    }
}

pub fn draw_pencil_icon(
    ui: &mut ImContext,
    overlay: bool,
    rect: Rect,
    color: Color,
    clip: Rect,
) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    push_cmd(
        ui,
        overlay,
        DrawCmd::Line {
            x0: cx - 3.5,
            y0: cy + 3.5,
            x1: cx + 3.5,
            y1: cy - 3.5,
            thickness: 1.5,
            color,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::FilledPolygon {
            points: vec![
                (cx - 4.8, cy + 4.8),
                (cx - 4.0, cy + 2.2),
                (cx - 2.2, cy + 4.0),
            ],
            color,
            clip,
        },
    );
}

pub fn draw_phase_icon(
    ui: &mut ImContext,
    overlay: bool,
    rect: Rect,
    color: Color,
    clip: Rect,
) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let w = 6.5_f32;
    let h = 4.2_f32;
    let mut pts = Vec::with_capacity(13);
    for i in 0..=12 {
        let t = i as f32 / 12.0;
        let x = cx - w + t * (w * 2.0);
        let y = cy - (t * 2.0 * PI).sin() * h;
        pts.push((x, y));
    }
    push_cmd(
        ui,
        overlay,
        DrawCmd::Polyline {
            points: pts,
            thickness: 1.3,
            color,
            clip,
        },
    );
}

pub fn draw_character_icon(
    ui: &mut ImContext,
    overlay: bool,
    rect: Rect,
    mode_idx: usize,
    clip: Rect,
) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let col = match mode_idx {
        1 => ACCENT_GOLD,
        2 => Color::rgba(255, 148, 56, 255),
        _ => TEXT_MUTED,
    };
    // Vacuum tube glass envelope + internal filament
    let tube_r = Rect::new(cx - 4.0, cy - 5.5, 8.0, 9.5);
    push_cmd(
        ui,
        overlay,
        DrawCmd::StrokedRoundedRect {
            rect: tube_r,
            radius: 3.5,
            thickness: 1.2,
            color: col,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::Line {
            x0: cx - 3.0,
            y0: cy + 4.5,
            x1: cx + 3.0,
            y1: cy + 4.5,
            thickness: 1.4,
            color: col,
            clip,
        },
    );
    push_cmd(
        ui,
        overlay,
        DrawCmd::Polyline {
            points: vec![
                (cx - 1.8, cy + 2.0),
                (cx, cy - 1.8),
                (cx + 1.8, cy + 2.0),
            ],
            thickness: 1.2,
            color: col,
            clip,
        },
    );
}
