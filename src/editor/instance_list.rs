use o3crust::gui::ParamHost;
use o3crust::imgui::draw_list::DrawCmd;
use o3crust::imgui::layout::Rect;
use o3crust::imgui::widgets::{EditorKey, ImContext, widget_id};
use o3crust::svg::raster::Color;

use crate::params::{BandField, band_param};
use crate::shared::{COLLISION_THRESHOLD_DB, CollisionSummary, PeerExtrasRegistry};

use super::sprites::sprites;
use super::theme::{
    ACCENT_GOLD, ACCENT_RED, BAND_COLORS, BG_CANVAS, FontSet, GRID_MAJOR, GRID_MINOR, TEXT_DIM,
    TEXT_PRIMARY, ZERO_DB_LINE, channel_color, draw_collision_icon, draw_pencil_icon,
    draw_pin_icon, draw_text_centered, placement_badge, pointer_in, proq_button, push_cmd,
    with_alpha,
};
use super::{EqEditor, TOP_BAR_H};

const INST_GRID_FREQS: &[f64] = &[
    30.0, 40.0, 50.0, 60.0, 70.0, 80.0, 90.0, 100.0, 200.0, 300.0, 400.0, 500.0, 600.0, 700.0,
    800.0, 900.0, 1_000.0, 2_000.0, 3_000.0, 4_000.0, 5_000.0, 6_000.0, 7_000.0, 8_000.0,
    9_000.0, 10_000.0,
];

impl EqEditor {
    pub(crate) fn draw_instance_list(
        &mut self,
        ui: &mut ImContext,
        params: &dyn ParamHost,
        fonts: FontSet,
        w: f32,
        h: f32,
        summary: &CollisionSummary,
    ) {
        let clip = ui.layout.current_clip();
        let view_r = Rect::new(0.0, 0.0, w, h);
        push_cmd(
            ui,
            false,
            DrawCmd::FilledRoundedRect {
                rect: view_r,
                radius: 0.0,
                color: BG_CANVAS,
                clip,
            },
        );

        let list_r = Rect::new(
            20.0,
            TOP_BAR_H + 38.0,
            w - 40.0,
            (h - TOP_BAR_H - 52.0).max(60.0),
        );
        let list_clip = clip.intersect(list_r);
        let query = self.instance_search.text().trim().to_ascii_lowercase();

        let cols = if self.instance_zoom < 0.35 && list_r.w >= 720.0 { 2 } else { 1 };
        let card_h = (114.0 + self.instance_zoom * 44.0).round();
        let col_gap = 18.0;
        let row_gap = 16.0;
        let card_w = if cols == 1 {
            (list_r.w * 0.72).max(520.0).min(list_r.w)
        } else {
            (list_r.w - col_gap) * 0.5
        };
        let list_x_offset = if cols == 1 { (list_r.w - card_w) * 0.35 } else { 0.0 };

        // Quick Jump bar above cards
        let qj_y = TOP_BAR_H + 8.0;
        let mut qj_x = list_r.x;
        let self_name = self.instance_shared.name();
        for (qj_idx, (qj_lbl, target_slot)) in std::iter::once((self_name.clone(), 0usize))
            .chain(
                self.peer_meta
                    .iter()
                    .enumerate()
                    .map(|(idx, (_, nm))| (nm.clone(), idx + 1)),
            )
            .take(8)
            .enumerate()
        {
            let (tw, _) = ui.fonts.measure_text(&qj_lbl, fonts.regular, 9.0);
            let pw = (tw + 14.0).min(110.0);
            if qj_x + pw > list_r.right() {
                break;
            }
            let jr = Rect::new(qj_x, qj_y, pw, 20.0);
            let (j_clk, _) = proq_button(
                ui,
                false,
                &format!("eq_qj_{qj_idx}"),
                jr,
                false,
                Some(Color::rgba(32, 31, 42, 230)),
                clip,
            );
            draw_text_centered(ui, false, fonts.regular, 9.0, jr, &qj_lbl, TEXT_PRIMARY, clip);
            if j_clk {
                let row = target_slot / cols;
                self.instance_scroll_y = (row as f32 * (card_h + row_gap)).max(0.0);
            }
            qj_x += pw + 6.0;
        }

        // Self Copy / Paste / Emphasize pills at top-right of Quick Jump bar
        let emph_r = Rect::new(list_r.right() - 62.0, qj_y, 62.0, 20.0);
        let emph_wid = widget_id("eq_inst_emphasize");
        if pointer_in(ui, emph_r, false, clip) && ui.input().mouse_just_pressed && ui.active_id.is_none() {
            ui.active_id = Some(emph_wid);
        }
        let emph_held = ui.active_id == Some(emph_wid) && ui.input().mouse_down;
        self.emphasize.set_active(emph_held);
        if !emph_held && ui.active_id == Some(emph_wid) {
            ui.active_id = None;
        }
        push_cmd(
            ui,
            false,
            DrawCmd::FilledRoundedRect {
                rect: emph_r,
                radius: 4.0,
                color: if emph_held {
                    Color::rgba(74, 58, 28, 245)
                } else {
                    Color::rgba(32, 31, 42, 230)
                },
                clip,
            },
        );
        draw_text_centered(
            ui,
            false,
            fonts.semibold,
            9.0,
            emph_r,
            "Emph +6",
            if emph_held { ACCENT_GOLD } else { TEXT_PRIMARY },
            clip,
        );

        let paste_r = Rect::new(emph_r.x - 52.0, qj_y, 46.0, 20.0);
        let (paste_clk, _) = proq_button(
            ui,
            false,
            "eq_inst_paste",
            paste_r,
            false,
            Some(Color::rgba(32, 31, 42, 230)),
            clip,
        );
        draw_text_centered(ui, false, fonts.regular, 9.0, paste_r, "Paste", TEXT_PRIMARY, clip);
        if paste_clk {
            let _ = self.paste_eq_from_clipboard(params);
        }

        let copy_r = Rect::new(paste_r.x - 50.0, qj_y, 44.0, 20.0);
        let (copy_clk, _) = proq_button(
            ui,
            false,
            "eq_inst_copy",
            copy_r,
            false,
            Some(Color::rgba(32, 31, 42, 230)),
            clip,
        );
        draw_text_centered(ui, false, fonts.regular, 9.0, copy_r, "Copy", TEXT_PRIMARY, clip);
        if copy_clk {
            self.copy_full_eq_to_clipboard(params);
        }

        let total_cards = 1 + self.peer_meta.len();
        let total_rows = (total_cards + cols - 1) / cols;
        let content_h = total_rows as f32 * (card_h + row_gap);
        let max_scroll = (content_h - list_r.h).max(0.0);
        self.instance_scroll_y = self.instance_scroll_y.clamp(0.0, max_scroll);
        if list_r.contains(ui.input().mouse_x, ui.input().mouse_y) && ui.input().scroll_y.abs() > 1e-4 {
            self.instance_scroll_y = (self.instance_scroll_y - ui.input().scroll_y * 36.0).clamp(0.0, max_scroll);
        }
        let scroll_y = self.instance_scroll_y;

        let mut card_slot = 0usize;

        // Card 0: Self
        let self_name = self.instance_shared.name();
        let self_matches = query.is_empty() || self_name.to_ascii_lowercase().contains(&query);
        let self_colliding = summary.count > 0;
        if self_matches && (!self.instance_filter_collisions || self_colliding) {
            let r_idx = card_slot / cols;
            let c_idx = card_slot % cols;
            let cx = list_r.x + list_x_offset + c_idx as f32 * (card_w + col_gap);
            let cy = list_r.y + r_idx as f32 * (card_h + row_gap) - scroll_y;
            let card_r = Rect::new(cx, cy, card_w, card_h);
            if card_r.bottom() >= list_clip.y && card_r.y <= list_clip.bottom() {
                self.draw_instance_card(
                    ui,
                    params,
                    fonts,
                    card_r,
                    &self_name,
                    true,
                    true,
                    self_colliding,
                    ACCENT_GOLD,
                    &self.curve_pts.clone(),
                    None,
                    list_clip,
                );
            }
            card_slot += 1;
        }

        // Peer cards (pinned peers sorted first)
        let mut peers_snapshot: Vec<(usize, u64, String)> = self
            .peer_meta
            .iter()
            .enumerate()
            .map(|(idx, (id, nm))| (idx, *id, nm.clone()))
            .collect();
        peers_snapshot.sort_by_key(|(_, id, _)| !self.pinned_peers.contains(id));
        for (p_idx, peer_id, peer_name) in &peers_snapshot {
            let p_idx = *p_idx;
            let matches = query.is_empty() || peer_name.to_ascii_lowercase().contains(&query);
            if !matches {
                continue;
            }
            let has_coll = p_idx < self.peer_raw_bufs.len()
                && self.peer_raw_bufs[p_idx]
                    .iter()
                    .enumerate()
                    .any(|(i, &pv)| {
                        pv > 0.0
                            && self.curve_raw[i] > 0.0
                            && pv + self.curve_raw[i] >= COLLISION_THRESHOLD_DB
                    });
            if self.instance_filter_collisions && !has_coll {
                continue;
            }
            let r_idx = card_slot / cols;
            let c_idx = card_slot % cols;
            let cx = list_r.x + list_x_offset + c_idx as f32 * (card_w + col_gap);
            let cy = list_r.y + r_idx as f32 * (card_h + row_gap) - scroll_y;
            let card_r = Rect::new(cx, cy, card_w, card_h);
            if card_r.bottom() >= list_clip.y && card_r.y <= list_clip.bottom() {
                let is_pinned = self.pinned_peers.contains(peer_id);
                let pts = self.peer_pts_bufs.get(p_idx).cloned().unwrap_or_default();
                let (card_clicked, pin_clicked) = self.draw_instance_card(
                    ui,
                    params,
                    fonts,
                    card_r,
                    peer_name,
                    false,
                    is_pinned,
                    has_coll,
                    ACCENT_GOLD,
                    &pts,
                    Some(*peer_id),
                    list_clip,
                );
                if pin_clicked {
                    if let Some(pos) = self.pinned_peers.iter().position(|&id| id == *peer_id) {
                        self.pinned_peers.remove(pos);
                    } else {
                        self.pinned_peers.push(*peer_id);
                    }
                } else if card_clicked {
                    if self.focused_peer == Some(*peer_id) {
                        self.focused_peer = None;
                    } else {
                        self.focused_peer = Some(*peer_id);
                    }
                }
                if self.instance_zoom >= 0.35 {
                    let m_r = Rect::new(card_r.x + 12.0, card_r.y + 8.0, 54.0, 18.0);
                    let (m_clk, _) = proq_button(
                        ui,
                        false,
                        &format!("eq_ic_match_{}", peer_id),
                        m_r,
                        false,
                        Some(Color::rgba(40, 39, 52, 235)),
                        list_clip,
                    );
                    draw_text_centered(
                        ui,
                        false,
                        fonts.semibold,
                        8.5,
                        m_r,
                        "Match",
                        ACCENT_GOLD,
                        list_clip,
                    );
                    if m_clk {
                        self.match_ref_peer = Some(*peer_id);
                        self.match_ref_label = peer_name.clone();
                        if let Some(live) = PeerExtrasRegistry::read_spectrum(*peer_id) {
                            self.set_match_reference_spectrum(peer_name, &live);
                        }
                        self.eq_match_open = true;
                        self.instance_view_open = false;
                        ui.open_popup("eq_match_popup");
                    }
                }
            }
            card_slot += 1;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_instance_card(
        &mut self,
        ui: &mut ImContext,
        params: &dyn ParamHost,
        fonts: FontSet,
        rect: Rect,
        name: &str,
        is_self: bool,
        is_pinned: bool,
        has_collision: bool,
        curve_col: Color,
        pts: &[(f64, f32)],
        peer_id: Option<u64>,
        clip: Rect,
    ) -> (bool, bool) {
        let left_w = 112.0_f32.min(rect.w * 0.22);
        let tab_w = 16.0;
        let graph_r = Rect::new(
            rect.x + left_w + tab_w,
            rect.y,
            (rect.w - left_w - tab_w).max(80.0),
            rect.h,
        );

        // Left info column: Pin, Collision, compact dynamic-width Name pill flush 8px left of rail
        let (name_tw, _) = ui.fonts.measure_text(name, fonts.semibold, 10.0);
        let pill_w = (name_tw + 18.0).clamp(58.0, (left_w - 8.0).max(58.0));
        let name_r = Rect::new(rect.x + left_w - pill_w - 8.0, rect.bottom() - 24.0, pill_w, 19.0);
        let pin_r = Rect::new(name_r.right() - 16.0, name_r.y - 19.0, 16.0, 16.0);
        let coll_r = Rect::new(pin_r.x - 18.0, pin_r.y, 16.0, 16.0);

        let (pin_clicked, _) = proq_button(
            ui,
            false,
            &format!("eq_ic_pin_{name}_{}", peer_id.unwrap_or(0)),
            pin_r,
            is_pinned,
            Some(Color::rgba(0, 0, 0, 0)),
            clip,
        );
        draw_pin_icon(
            ui,
            false,
            pin_r,
            if is_pinned { TEXT_PRIMARY } else { TEXT_DIM },
            clip,
        );
        if has_collision {
            draw_collision_icon(ui, false, coll_r, ACCENT_RED, clip);
        }

        let name_wid = widget_id("eq_instance_name");
        if is_self && ui.focus_id == Some(name_wid) {
            if ui.text_edit("eq_instance_name", name_r, &mut self.name_edit) {
                let clean: String = self
                    .name_edit
                    .text()
                    .chars()
                    .filter(|&c| c != '\n' && c != '\r')
                    .collect();
                if clean != self.name_edit.text() {
                    self.name_edit.set_text(&clean);
                }
                if clean != self.last_committed_name && !clean.is_empty() {
                    self.last_committed_name = clean.clone();
                    self.instance_shared.set_name(clean);
                }
            }
            if ui.input().keys_pressed.contains(&EditorKey::Enter)
                || ui.input().keys_pressed.contains(&EditorKey::Escape)
            {
                ui.clear_focus();
            }
        } else {
            if is_self {
                let (name_clicked, _) = proq_button(
                    ui,
                    false,
                    "eq_ic_self_name",
                    name_r,
                    false,
                    Some(Color::rgba(0, 0, 0, 0)),
                    clip,
                );
                if name_clicked {
                    ui.set_focus(Some("eq_instance_name"));
                }
            }
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: name_r,
                    radius: 8.0,
                    color: if is_self {
                        Color::rgba(232, 234, 242, 255)
                    } else {
                        Color::rgba(44, 43, 54, 255)
                    },
                    clip,
                },
            );
            draw_text_centered(
                ui,
                false,
                fonts.semibold,
                10.0,
                name_r,
                name,
                if is_self {
                    Color::rgba(20, 20, 26, 255)
                } else {
                    TEXT_PRIMARY
                },
                clip,
            );
        }

        // Sculpted lower-left chamfered EQ rail tab (tucks 2px behind graph_r rounded corner)
        let tab_x = rect.x + left_w;
        let tab_top = rect.y + rect.h * 0.36;
        let tab_bot = rect.bottom();
        push_cmd(
            ui,
            false,
            DrawCmd::FilledPolygon {
                points: vec![
                    (tab_x, tab_top + 12.0),
                    (tab_x + tab_w + 2.0, tab_top),
                    (tab_x + tab_w + 2.0, tab_bot),
                    (tab_x, tab_bot),
                ],
                color: Color::rgba(31, 30, 39, 255),
                clip,
            },
        );
        // Vertical stacked "o / 3 / E / Q" lettering inside the chamfered rail
        let letter_area_top = tab_top + 13.0;
        let letter_area_h = (tab_bot - letter_area_top - 4.0).max(24.0);
        let step_y = (letter_area_h / 4.0).min(11.0);
        let start_y = letter_area_top + (letter_area_h - step_y * 4.0) * 0.5;
        for (li, ch) in ["o", "3", "E", "Q"].iter().enumerate() {
            draw_text_centered(
                ui,
                false,
                fonts.semibold,
                7.0,
                Rect::new(tab_x, start_y + li as f32 * step_y, tab_w, step_y),
                ch,
                TEXT_DIM,
                clip,
            );
        }

        // Mini EQ graph card
        let is_focused = peer_id.is_some() && self.focused_peer == peer_id;
        let (card_clicked, _) = proq_button(
            ui,
            false,
            &format!("eq_ic_card_{name}_{}", peer_id.unwrap_or(0)),
            graph_r,
            is_focused,
            Some(Color::rgba(25, 24, 31, 255)),
            clip,
        );
        push_cmd(
            ui,
            false,
            DrawCmd::StrokedRoundedRect {
                rect: graph_r,
                radius: 4.0,
                thickness: if is_focused { 1.4 } else { 1.0 },
                color: if is_focused {
                    ACCENT_GOLD
                } else if is_self {
                    Color::rgba(58, 57, 72, 145)
                } else {
                    Color::rgba(44, 43, 56, 130)
                },
                clip,
            },
        );

        let g_clip = clip.intersect(graph_r);
        let lo_ln = 20.0_f64.ln();
        let span_ln = (20_000.0_f64 / 20.0).ln();
        for &f in INST_GRID_FREQS {
            let t = ((f.ln() - lo_ln) / span_ln) as f32;
            let gx = graph_r.x + 8.0 + t * (graph_r.w - 16.0);
            let is_maj = matches!(f as u32, 100 | 1000 | 10000);
            push_cmd(
                ui,
                false,
                DrawCmd::Line {
                    x0: gx,
                    y0: graph_r.y + 4.0,
                    x1: gx,
                    y1: graph_r.bottom() - 4.0,
                    thickness: 1.0,
                    color: if is_maj { GRID_MAJOR } else { GRID_MINOR },
                    clip: g_clip,
                },
            );
        }
        let zero_y = graph_r.y + graph_r.h * 0.5;
        push_cmd(
            ui,
            false,
            DrawCmd::Line {
                x0: graph_r.x + 4.0,
                y0: zero_y,
                x1: graph_r.right() - 4.0,
                y1: zero_y,
                thickness: 1.0,
                color: with_alpha(ZERO_DB_LINE, 85),
                clip: g_clip,
            },
        );

        let map_pt = |f: f64, db: f32| -> (f32, f32) {
            let t = ((f.clamp(20.0, 20_000.0).ln() - lo_ln) / span_ln) as f32;
            let x = graph_r.x + 8.0 + t * (graph_r.w - 16.0);
            let y = zero_y - (db.clamp(-24.0, 24.0) / 24.0) * (graph_r.h * 0.42);
            (x, y)
        };

        // On self card: draw per-band colored translucent fills + channel-split curves
        if is_self {
            for &b in &self.active_band_indices {
                let shape_idx = (self.plain_param(params, band_param(b, BandField::Shape)).round() as usize)
                    .min(9);
                let col = if shape_idx == 3 || shape_idx == 4 {
                    ACCENT_GOLD
                } else {
                    BAND_COLORS[b % BAND_COLORS.len()]
                };
                let poly: Vec<(f32, f32)> = (0..self.disp_freqs.len())
                    .map(|i| map_pt(self.disp_freqs[i], self.band_curve_db[b][i]))
                    .collect();
                push_cmd(
                    ui,
                    false,
                    DrawCmd::AlphaRampFill {
                        points: poly,
                        baseline_y: zero_y,
                        color: col,
                        top_alpha: 68,
                        bottom_alpha: 10,
                        clip: g_clip,
                    },
                );
                if self.plain_param(params, band_param(b, BandField::DynEnabled)) >= 0.5 {
                    let dyn_poly: Vec<(f32, f32)> = (0..self.disp_freqs.len())
                        .map(|i| map_pt(self.disp_freqs[i], self.band_dyn_curve_db[b][i]))
                        .collect();
                    push_cmd(
                        ui,
                        false,
                        DrawCmd::AlphaRampFill {
                            points: dyn_poly.clone(),
                            baseline_y: zero_y,
                            color: col,
                            top_alpha: 78,
                            bottom_alpha: 10,
                            clip: g_clip,
                        },
                    );
                    push_cmd(
                        ui,
                        false,
                        DrawCmd::Polyline {
                            points: dyn_poly,
                            thickness: 1.0,
                            color: with_alpha(col, 155),
                            clip: g_clip,
                        },
                    );
                }
            }
            for (ch_idx, plc_idx) in [(1usize, 3usize), (2, 4), (3, 1), (4, 2)] {
                if !self.channel_active[ch_idx] {
                    continue;
                }
                let poly: Vec<(f32, f32)> = (0..self.disp_freqs.len())
                    .map(|i| map_pt(self.disp_freqs[i], self.channel_curves_db[ch_idx][i]))
                    .collect();
                push_cmd(
                    ui,
                    false,
                    DrawCmd::Polyline {
                        points: poly,
                        thickness: 1.2,
                        color: with_alpha(channel_color(plc_idx), 210),
                        clip: g_clip,
                    },
                );
            }
        }

        if pts.len() >= 2 {
            let poly: Vec<(f32, f32)> = pts.iter().map(|&(f, db)| map_pt(f, db)).collect();
            if !is_self {
                push_cmd(
                    ui,
                    false,
                    DrawCmd::AlphaRampFill {
                        points: poly.clone(),
                        baseline_y: zero_y,
                        color: curve_col,
                        top_alpha: 72,
                        bottom_alpha: 8,
                        clip: g_clip,
                    },
                );
            }
            push_cmd(
                ui,
                false,
                DrawCmd::Polyline {
                    points: poly,
                    thickness: 1.6,
                    color: curve_col,
                    clip: g_clip,
                },
            );
        }

        // Glassy 3D band orbs on self card, or peak orb on peer cards
        let spr = sprites();
        if is_self {
            // EQ Sketch inside Instance List self card at higher zoom (>= 0.65)
            if self.instance_zoom >= 0.65 {
                let pencil_r = Rect::new(graph_r.right() - 22.0, graph_r.y + 4.0, 16.0, 16.0);
                draw_pencil_icon(
                    ui,
                    false,
                    pencil_r,
                    if self.sketch_active && self.sketch_in_instance {
                        ACCENT_GOLD
                    } else {
                        TEXT_DIM
                    },
                    g_clip,
                );
                let mx = ui.input().mouse_x;
                let my = ui.input().mouse_y;
                let unmap_pt = |px: f32, py: f32| -> (f64, f32) {
                    let tx = ((px - (graph_r.x + 8.0)) / (graph_r.w - 16.0).max(1.0)).clamp(0.0, 1.0)
                        as f64;
                    let f = 20.0 * (20_000.0_f64 / 20.0).powf(tx);
                    let db = (((zero_y - py) / (graph_r.h * 0.42).max(1.0)) * 24.0).clamp(-24.0, 24.0);
                    (f, db)
                };
                if !self.sketch_active && graph_r.contains(mx, my) && ui.input().mouse_just_pressed {
                    self.sketch_active = true;
                    self.sketch_in_instance = true;
                    self.sketch_points.clear();
                    self.sketch_points.push(unmap_pt(mx, my));
                } else if self.sketch_active && self.sketch_in_instance {
                    if ui.input().keys_pressed.contains(&EditorKey::Escape)
                        || ui.input().right_mouse_just_pressed
                    {
                        self.sketch_active = false;
                        self.sketch_in_instance = false;
                        self.sketch_points.clear();
                    } else if ui.input().mouse_down {
                        let (f, g) = unmap_pt(mx, my);
                        while let Some(&(last_f, _)) = self.sketch_points.last() {
                            if f < last_f {
                                self.sketch_points.pop();
                            } else {
                                break;
                            }
                        }
                        let push_it = match self.sketch_points.last() {
                            None => true,
                            Some(&(lf, lg)) => (f / lf).ln().abs() > 0.015 || (g - lg).abs() > 0.35,
                        };
                        if push_it && self.sketch_points.len() < 512 {
                            self.sketch_points.push((f, g));
                        }
                        if self.sketch_points.len() >= 2 {
                            let stroke_pts: Vec<(f32, f32)> = self
                                .sketch_points
                                .iter()
                                .map(|&(pf, pg)| map_pt(pf, pg))
                                .collect();
                            push_cmd(
                                ui,
                                false,
                                DrawCmd::Polyline {
                                    points: stroke_pts,
                                    thickness: 1.8,
                                    color: ACCENT_GOLD,
                                    clip: g_clip,
                                },
                            );
                        }
                    } else {
                        self.commit_sketch_bands(params);
                        self.sketch_active = false;
                        self.sketch_in_instance = false;
                    }
                }
            }
            for &b in &self.active_band_indices {
                let freq = self.plain_param(params, band_param(b, BandField::Frequency)) as f64;
                let gain = self.plain_param(params, band_param(b, BandField::Gain));
                let plc = self.plain_param(params, band_param(b, BandField::Placement)).round() as usize;
                let sphere = if plc > 0 && plc < spr.channel_spheres.len() {
                    &spr.channel_spheres[plc]
                } else {
                    &spr.node_spheres[b % 8]
                };
                let (bx, by) = map_pt(freq, gain);
                if let Some(badge) = placement_badge(plc) {
                    let bw = if badge.len() > 1 { 20.0 } else { 14.0 };
                    let on_left = plc == 3 || plc == 1;
                    let pill_x = if on_left { bx - bw - 1.0 } else { bx + 1.0 };
                    let pill_r = Rect::new(pill_x, by - 4.5, bw, 9.0);
                    let b_col = channel_color(plc);
                    push_cmd(
                        ui,
                        false,
                        DrawCmd::FilledRoundedRect {
                            rect: pill_r,
                            radius: 4.5,
                            color: with_alpha(b_col, 220),
                            clip: g_clip,
                        },
                    );
                    let text_r = if on_left {
                        Rect::new(pill_x, by - 4.5, bw - 4.0, 9.0)
                    } else {
                        Rect::new(pill_x + 4.0, by - 4.5, bw - 4.0, 9.0)
                    };
                    draw_text_centered(
                        ui,
                        false,
                        fonts.semibold,
                        6.8,
                        text_r,
                        badge,
                        Color::rgba(20, 19, 26, 255),
                        g_clip,
                    );
                }
                push_cmd(
                    ui,
                    false,
                    DrawCmd::Image {
                        rect: Rect::new(bx - 7.0, by - 7.0, 14.0, 14.0),
                        image: sphere.clone(),
                        clip: g_clip,
                    },
                );
                if self.plain_param(params, band_param(b, BandField::DynEnabled)) >= 0.5 {
                    let range = self.plain_param(params, band_param(b, BandField::DynRangeDb));
                    let mode = self.plain_param(params, band_param(b, BandField::DynMode)).round() as usize;
                    let target_db = if mode == 1 { gain + range } else { gain - range };
                    let (_, ty) = map_pt(freq, target_db);
                    let dir = if ty > by { 1.0 } else { -1.0 };
                    push_cmd(
                        ui,
                        false,
                        DrawCmd::FilledPolygon {
                            points: vec![
                                (bx, ty + 2.4 * dir),
                                (bx - 2.4, ty - 1.2 * dir),
                                (bx + 2.4, ty - 1.2 * dir),
                            ],
                            color: Color::rgba(190, 194, 206, 195),
                            clip: g_clip,
                        },
                    );
                }
            }
        } else if pts.len() >= 3 {
            let mut orbs: Vec<(usize, f64, f32)> = Vec::new();
            for i in 1..(pts.len() - 1) {
                let (_, d0) = pts[i - 1];
                let (f, d) = pts[i];
                let (_, d1) = pts[i + 1];
                let is_ext = (d > d0 && d >= d1 && d > 1.2) || (d < d0 && d <= d1 && d < -1.2);
                if is_ext && orbs.last().map_or(true, |&(li, _, _)| i - li >= 10) {
                    orbs.push((i, f, d));
                }
            }
            if orbs.is_empty() {
                if let Some(&(pf, pdb)) = pts
                    .iter()
                    .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
                {
                    if pdb.abs() > 0.5 {
                        orbs.push((0, pf, pdb));
                    }
                }
            }
            let orb_palette = [2usize, 0, 1];
            for (o_idx, &(_, pf, pdb)) in orbs.iter().take(3).enumerate() {
                let (bx, by) = map_pt(pf, pdb);
                push_cmd(
                    ui,
                    false,
                    DrawCmd::Image {
                        rect: Rect::new(bx - 7.0, by - 7.0, 14.0, 14.0),
                        image: spr.node_spheres[orb_palette[o_idx % orb_palette.len()]].clone(),
                        clip: g_clip,
                    },
                );
            }
        }

        (card_clicked, pin_clicked)
    }
}
