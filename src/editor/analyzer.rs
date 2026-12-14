use o3crust::gui::ParamHost;
use o3crust::imgui::draw_list::DrawCmd;
use o3crust::imgui::graph_widgets::{
    GraphHandle, PlotTransform, format_note_with_cents, midi_to_freq,
};
use o3crust::imgui::layout::Rect;
use o3crust::imgui::widgets::{EditorKey, ImContext};
use o3crust::svg::raster::Color;
use o3dsp::synthesis::filters::{fit_eq_sketch, peak_to_filter};

use crate::params::{BAND_SHAPE_VARIANTS, BandField, EQ_BANDS, band_param};
use crate::shared::{COLLISION_THRESHOLD_DB, CollisionSummary, PEER_BINS, UiPreferences, peer_color};

use super::sprites::sprites;
use super::theme::{
    ACCENT_CYAN, ACCENT_GOLD, ACCENT_GOLD_SOFT, ACCENT_RED, BAND_COLORS, BORDER_POPUP, FontSet,
    GRID_MAJOR, GRID_MINOR, SURFACE_POPUP, TEXT_DIM, TEXT_MUTED, TEXT_PRIMARY, channel_color,
    draw_pencil_icon, draw_piano_icon, draw_text, draw_text_centered, draw_text_right,
    placement_badge, proq_button, push_cmd, with_alpha,
};
use super::{BOTTOM_BAR_H, EQ_RANGE_DB, EqEditor, format_freq_hz};

const MINOR_FREQS: &[f64] = &[
    30.0, 40.0, 60.0, 70.0, 80.0, 90.0, 300.0, 400.0, 600.0, 700.0, 800.0, 900.0, 3_000.0,
    4_000.0, 6_000.0, 7_000.0, 8_000.0, 9_000.0,
];

const MAJOR_FREQS: &[(f64, &str)] = &[
    (20.0, "20"),
    (50.0, "50"),
    (100.0, "100"),
    (200.0, "200"),
    (500.0, "500"),
    (1_000.0, "1k"),
    (2_000.0, "2k"),
    (5_000.0, "5k"),
    (10_000.0, "10k"),
    (20_000.0, "20k"),
];

impl EqEditor {
    pub(crate) fn draw_analyzer_view(
        &mut self,
        ui: &mut ImContext,
        params: &dyn ParamHost,
        fonts: FontSet,
        w: f32,
        h: f32,
        summary: &CollisionSummary,
    ) {
        let clip = ui.layout.current_clip();
        let plot_rect = Self::plot_rect_for(w, h);

        // Full-bleed studio vertical vignette backdrop
        push_cmd(
            ui,
            false,
            DrawCmd::Image {
                rect: Rect::new(0.0, 0.0, w, h),
                image: sprites().canvas_bg.clone(),
                clip,
            },
        );

        let mut cfg = self.plot_cfg;
        let effective_range_idx = if self.auto_adjust_range {
            let max_abs_gain = self
                .active_band_indices
                .iter()
                .filter(|&&b| self.plain_param(params, band_param(b, BandField::Enabled)) >= 0.5)
                .map(|&b| self.plain_param(params, band_param(b, BandField::Gain)).abs())
                .fold(0.0_f32, f32::max);
            if max_abs_gain <= 2.5 {
                3
            } else if max_abs_gain <= 5.5 {
                2
            } else if max_abs_gain <= 11.5 {
                1
            } else {
                0
            }
        } else {
            self.eq_range_idx
        };
        let range_db = EQ_RANGE_DB[effective_range_idx];
        cfg.min_db = -range_db;
        cfg.max_db = range_db;
        cfg.db_step = match effective_range_idx {
            0 => 10.0,
            1 => 6.0,
            2 => 3.0,
            _ => 1.0,
        };

        let inner = Rect::new(
            plot_rect.x + cfg.padding_left,
            plot_rect.y + cfg.padding_top,
            (plot_rect.w - cfg.padding_left - cfg.padding_right).max(16.0),
            (plot_rect.h - cfg.padding_top - cfg.padding_bottom).max(16.0),
        );

        // Precompute interactive overlay bounds for click-through guard
        let selected_band = self
            .active_band_indices
            .iter()
            .copied()
            .find(|&b| self.selected_bands[b]);
        let dyn_expanded = selected_band
            .map(|b| self.plain_param(params, band_param(b, BandField::DynEnabled)) >= 0.5)
            .unwrap_or(false);
        let hud_extra_rows = selected_band
            .map(|b| {
                if !dyn_expanded {
                    return 0;
                }
                let shp = self.plain_param(params, band_param(b, BandField::Shape)).round() as usize;
                let spc = matches!(shp, 0 | 1 | 2 | 7 | 8)
                    && self.plain_param(params, band_param(b, BandField::SpectralEnabled)) >= 0.5;
                let free = self.plain_param(params, band_param(b, BandField::TriggerFree)) >= 0.5;
                usize::from(spc) + usize::from(free)
            })
            .unwrap_or(0);
        let sel_freq = selected_band
            .map(|b| self.plain_param(params, band_param(b, BandField::Frequency)) as f64);
        let hud_rect = selected_band.map(|_| {
            Self::band_hud_rect_for_freq_rows(
                w,
                h,
                dyn_expanded,
                self.keyboard_open,
                sel_freq,
                hud_extra_rows,
            )
        });
        let piano_btn_r = Self::keyboard_toggle_rect_for(w, h);
        let kb_rect = Self::keyboard_rect_for(w, h);
        let range_pill_r = Self::range_pill_rect_for(w, h);

        let mx = ui.input().mouse_x;
        let my = ui.input().mouse_y;
        let over_hud = self.show_param_display && hud_rect.map(|r| r.contains(mx, my)).unwrap_or(false);
        let over_kb = self.keyboard_open && kb_rect.contains(mx, my);
        let over_piano_btn = piano_btn_r.contains(mx, my);
        let over_range_pill = range_pill_r.contains(mx, my);
        let pointer_blocked = self.any_popup_open(ui)
            || over_hud
            || over_kb
            || over_piano_btn
            || over_range_pill;

        if !pointer_blocked && inner.contains(mx, my) {
            let scroll = ui.input().scroll_y;
            if scroll.abs() > 1e-4 && ui.input().ctrl_down {
                self.plot_state.horizontal_scroll_octaves =
                    (self.plot_state.horizontal_scroll_octaves - scroll as f64 * 0.15)
                        .clamp(-4.0, 4.0);
            }
        }

        let shift_factor = 2.0_f64.powf(self.plot_state.horizontal_scroll_octaves);
        let min_freq = (cfg.min_freq_hz.max(1.0) * shift_factor).clamp(1.0, 40_000.0);
        let max_freq = (cfg.max_freq_hz.max(min_freq * 1.1) * shift_factor).clamp(min_freq * 1.1, 96_000.0);
        let xf = PlotTransform {
            inner_rect: inner,
            min_freq,
            max_freq,
            min_db: cfg.min_db,
            max_db: cfg.max_db,
        };
        let inner_clip = inner.intersect(clip);
        let full_grid_clip = Rect::new(0.0, 0.0, plot_rect.right(), h).intersect(clip);

        // Minor vertical grid lines (full height 0..h)
        for &f in MINOR_FREQS {
            if f < min_freq || f > max_freq {
                continue;
            }
            let x = xf.freq_to_x(f);
            push_cmd(
                ui,
                false,
                DrawCmd::Line {
                    x0: x,
                    y0: 0.0,
                    x1: x,
                    y1: h,
                    thickness: 1.0,
                    color: GRID_MINOR,
                    clip: full_grid_clip,
                },
            );
        }

        // Major vertical grid lines (full height 0..h) + bottom frequency tick labels
        for &(f, lbl) in MAJOR_FREQS {
            if f < min_freq || f > max_freq {
                continue;
            }
            let x = xf.freq_to_x(f);
            push_cmd(
                ui,
                false,
                DrawCmd::Line {
                    x0: x,
                    y0: 0.0,
                    x1: x,
                    y1: h,
                    thickness: 1.0,
                    color: GRID_MAJOR,
                    clip: full_grid_clip,
                },
            );
            if !self.keyboard_open {
                let (tw, _) = ui.fonts.measure_text(lbl, fonts.regular, 9.5);
                draw_text(
                    ui,
                    false,
                    fonts.regular,
                    9.5,
                    (x - tw * 0.5).clamp(inner.x + 2.0, inner.right() - tw - 2.0),
                    inner.bottom() + 4.0,
                    lbl,
                    TEXT_DIM,
                    clip,
                );
            }
        }

        // Horizontal EQ dB grid + right-side Gold EQ scale
        let step = cfg.db_step.max(1.0);
        let first_db = (xf.min_db / step).ceil() * step;
        let mut db = first_db;
        while db <= xf.max_db + 0.01 {
            let y = xf.db_to_y(db);
            let is_zero = db.abs() < 0.05;
            if is_zero {
                push_cmd(
                    ui,
                    false,
                    DrawCmd::Line {
                        x0: inner.x,
                        y0: y,
                        x1: inner.right(),
                        y1: y,
                        thickness: 3.6,
                        color: Color::rgba(175, 210, 255, 34),
                        clip: inner_clip,
                    },
                );
                push_cmd(
                    ui,
                    false,
                    DrawCmd::Line {
                        x0: inner.x,
                        y0: y,
                        x1: inner.right(),
                        y1: y,
                        thickness: 1.2,
                        color: Color::rgba(232, 240, 255, 205),
                        clip: inner_clip,
                    },
                );
            } else {
                push_cmd(
                    ui,
                    false,
                    DrawCmd::Line {
                        x0: inner.x,
                        y0: y,
                        x1: inner.right(),
                        y1: y,
                        thickness: 1.0,
                        color: GRID_MAJOR,
                        clip: inner_clip,
                    },
                );
            }
            let lbl = if is_zero {
                "0".to_string()
            } else {
                format!("{db:+.0}")
            };
            if db < xf.max_db - 1.0 {
                draw_text_right(
                    ui,
                    false,
                    fonts.regular,
                    9.5,
                    inner.right() + 26.0,
                    (y - 5.5).clamp(inner.y, inner.bottom() - 12.0),
                    &lbl,
                    if is_zero { TEXT_PRIMARY } else { ACCENT_GOLD_SOFT },
                    clip,
                );
            }
            db += step;
        }

        // Right-side Grey Analyzer dB scale
        let spec_min = self.spectrum_cfg.min_db;
        let spec_max = self.spectrum_cfg.max_db;
        let spec_span = (spec_max - spec_min).max(1.0);
        let mut s_db = 0.0_f32;
        while s_db >= spec_min - 0.1 {
            let t = ((s_db - spec_min) / spec_span).clamp(0.0, 1.0);
            let y = inner.bottom() - t * inner.h;
            if y >= inner.y - 2.0 && y <= inner.bottom() + 2.0 {
                draw_text_right(
                    ui,
                    false,
                    fonts.regular,
                    8.5,
                    plot_rect.right() - 3.0,
                    (y - 4.5).clamp(inner.y, inner.bottom() - 9.0),
                    &format!("{s_db:.0}"),
                    TEXT_DIM,
                    clip,
                );
            }
            s_db -= 10.0;
        }

        // Restrained atmospheric Spectrum Overlays (Pre + Post)
        if self.show_pre && self.spectrum_pts_pre.len() >= 2 {
            self.draw_smoothed_spectrum(
                ui,
                &xf,
                &self.spectrum_pts_pre.clone(),
                Color::rgba(130, 145, 175, 28),
                11,
                1,
                1.0,
                inner_clip,
            );
        }
        if self.show_post && self.spectrum_pts.len() >= 2 {
            self.draw_smoothed_spectrum(
                ui,
                &xf,
                &self.spectrum_pts.clone(),
                Color::rgba(170, 180, 205, 42),
                16,
                2,
                1.0,
                inner_clip,
            );
        }

        // Peer Curves behind own EQ
        for (idx, &(peer_id, _)) in self.peer_meta.iter().enumerate() {
            if self.hidden_peers.contains(&peer_id) || idx >= self.peer_pts_bufs.len() {
                continue;
            }
            let pts = &self.peer_pts_bufs[idx];
            if pts.len() < 2 {
                continue;
            }
            self.scratch_poly.clear();
            for &(f, d) in pts {
                self.scratch_poly.push((xf.freq_to_x(f), xf.db_to_y(d)));
            }
            let is_focused = self.focused_peer == Some(peer_id);
            let col = with_alpha(peer_color(peer_id), if is_focused { 215 } else { 115 });
            push_cmd(
                ui,
                false,
                DrawCmd::Polyline {
                    points: self.scratch_poly.clone(),
                    thickness: if is_focused { 2.0 } else { 1.2 },
                    color: col,
                    clip: inner_clip,
                },
            );
        }

        // Localized Soft Collision Glow centered around 0 dB
        let zero_y = xf.db_to_y(0.0);
        if self.show_collisions {
            for i in 0..PEER_BINS {
                let sum = self.collision_sums[i];
                if sum >= COLLISION_THRESHOLD_DB {
                    let x_c = xf.freq_to_x(self.curve_freqs[i]);
                    let x_prev = if i > 0 {
                        0.5 * (xf.freq_to_x(self.curve_freqs[i - 1]) + x_c)
                    } else {
                        x_c - 3.0
                    };
                    let x_next = if i + 1 < PEER_BINS {
                        0.5 * (x_c + xf.freq_to_x(self.curve_freqs[i + 1]))
                    } else {
                        x_c + 3.0
                    };
                    let bar_w = (x_next - x_prev).max(3.0);
                    let intensity = ((sum - COLLISION_THRESHOLD_DB) / 12.0).clamp(0.25, 1.0);
                    for (half_h, alpha_mul) in [(42.0_f32, 14.0), (22.0, 22.0), (9.0, 28.0)] {
                        let ha = (intensity * alpha_mul) as u8;
                        push_cmd(
                            ui,
                            false,
                            DrawCmd::FilledRoundedRect {
                                rect: Rect::new(x_prev, zero_y - half_h, bar_w, half_h * 2.0),
                                radius: 0.0,
                                color: Color::rgba(236, 72, 64, ha),
                                clip: inner_clip,
                            },
                        );
                    }
                    if !self.keyboard_open {
                        push_cmd(
                            ui,
                            false,
                            DrawCmd::FilledRoundedRect {
                                rect: Rect::new(x_prev, inner.bottom() - 2.5, bar_w, 2.5),
                                radius: 1.0,
                                color: if sum >= 9.0 {
                                    Color::rgba(240, 80, 76, 175)
                                } else {
                                    Color::rgba(245, 168, 64, 155)
                                },
                                clip: inner_clip,
                            },
                        );
                    }
                }
            }
        }

        // Per-band translucent colored fills & curved dynamic-range bell fills
        for &b in &self.active_band_indices {
            let shape_idx = (self.plain_param(params, band_param(b, BandField::Shape)).round() as usize)
                .min(9);
            let is_cut = shape_idx == 3 || shape_idx == 4;
            let col = BAND_COLORS[b % BAND_COLORS.len()];
            let fill_col = if is_cut { ACCENT_GOLD } else { col };
            let is_sel = self.selected_bands[b];
            self.scratch_poly.clear();
            for i in 0..self.disp_freqs.len() {
                self.scratch_poly
                    .push((xf.freq_to_x(self.disp_freqs[i]), xf.db_to_y(self.band_curve_db[b][i])));
            }
            push_cmd(
                ui,
                false,
                DrawCmd::AlphaRampFill {
                    points: self.scratch_poly.clone(),
                    baseline_y: zero_y,
                    color: fill_col,
                    top_alpha: if is_sel { 138 } else if is_cut { 96 } else { 98 },
                    bottom_alpha: if is_sel { 22 } else { 10 },
                    clip: inner_clip,
                },
            );
            push_cmd(
                ui,
                false,
                DrawCmd::Polyline {
                    points: self.scratch_poly.clone(),
                    thickness: 1.0,
                    color: with_alpha(col, if is_sel { 140 } else { 64 }),
                    clip: inner_clip,
                },
            );

            // Curved dynamic-range bell fill & ▲/▼ tip arrows (no stick lines!)
            let dyn_on = self.plain_param(params, band_param(b, BandField::DynEnabled)) >= 0.5;
            if dyn_on {
                let is_spec = matches!(shape_idx, 0 | 1 | 2 | 7 | 8)
                    && self.plain_param(params, band_param(b, BandField::SpectralEnabled)) >= 0.5;
                self.scratch_poly.clear();
                for i in 0..self.disp_freqs.len() {
                    self.scratch_poly.push((
                        xf.freq_to_x(self.disp_freqs[i]),
                        xf.db_to_y(self.band_dyn_curve_db[b][i]),
                    ));
                }
                push_cmd(
                    ui,
                    false,
                    DrawCmd::AlphaRampFill {
                        points: self.scratch_poly.clone(),
                        baseline_y: zero_y,
                        color: if is_spec { ACCENT_CYAN } else { col },
                        top_alpha: 110,
                        bottom_alpha: 14,
                        clip: inner_clip,
                    },
                );
                push_cmd(
                    ui,
                    false,
                    DrawCmd::Polyline {
                        points: self.scratch_poly.clone(),
                        thickness: if is_spec { 1.6 } else { 1.3 },
                        color: with_alpha(if is_spec { ACCENT_CYAN } else { col }, 185),
                        clip: inner_clip,
                    },
                );

                let freq = self.plain_param(params, band_param(b, BandField::Frequency)) as f64;
                let gain = self.plain_param(params, band_param(b, BandField::Gain));
                let range = self.plain_param(params, band_param(b, BandField::DynRangeDb));
                let mode = self.plain_param(params, band_param(b, BandField::DynMode)).round() as usize;
                let target_db = if mode == 1 {
                    (gain + range).clamp(xf.min_db, xf.max_db)
                } else {
                    (gain - range).clamp(xf.min_db, xf.max_db)
                };
                let hx = xf.freq_to_x(freq);
                let hy = xf.db_to_y(gain);
                let ty = xf.db_to_y(target_db);
                let dir = if ty > hy { 1.0 } else { -1.0 };
                for stack in [1.5_f32, 6.5] {
                    let y_off = ty + stack * dir;
                    push_cmd(
                        ui,
                        false,
                        DrawCmd::FilledPolygon {
                            points: vec![
                                (hx, y_off + 2.4 * dir),
                                (hx - 2.4, y_off - 1.0 * dir),
                                (hx + 2.4, y_off - 1.0 * dir),
                            ],
                            color: Color::rgba(190, 194, 206, if stack < 2.0 { 205 } else { 135 }),
                            clip: inner_clip,
                        },
                    );
                }
            }
        }

        // Channel-split curves (Mid, Side, Left, Right) — only drawn where |db| > 0.08 dB
        for (ch_idx, plc_idx) in [(1usize, 3usize), (2, 4), (3, 1), (4, 2)] {
            if !self.channel_active[ch_idx] {
                continue;
            }
            let ch_col = with_alpha(channel_color(plc_idx), 220);
            self.scratch_poly.clear();
            for i in 0..self.disp_freqs.len() {
                let db_v = self.channel_curves_db[ch_idx][i];
                if db_v.abs() > 0.08 {
                    self.scratch_poly
                        .push((xf.freq_to_x(self.disp_freqs[i]), xf.db_to_y(db_v)));
                } else if self.scratch_poly.len() >= 2 {
                    push_cmd(
                        ui,
                        false,
                        DrawCmd::Polyline {
                            points: self.scratch_poly.clone(),
                            thickness: 1.4,
                            color: ch_col,
                            clip: inner_clip,
                        },
                    );
                    self.scratch_poly.clear();
                } else {
                    self.scratch_poly.clear();
                }
            }
            if self.scratch_poly.len() >= 2 {
                push_cmd(
                    ui,
                    false,
                    DrawCmd::Polyline {
                        points: self.scratch_poly.clone(),
                        thickness: 1.4,
                        color: ch_col,
                        clip: inner_clip,
                    },
                );
            }
        }

        // Main Composite Gold Curve (3-pass optical glow)
        if self.curve_pts.len() >= 2 {
            self.scratch_poly.clear();
            for &(f, d) in &self.curve_pts {
                self.scratch_poly.push((xf.freq_to_x(f), xf.db_to_y(d)));
            }
            push_cmd(
                ui,
                false,
                DrawCmd::Polyline {
                    points: self.scratch_poly.clone(),
                    thickness: 4.2,
                    color: Color::rgba(245, 186, 56, 16),
                    clip: inner_clip,
                },
            );
            push_cmd(
                ui,
                false,
                DrawCmd::Polyline {
                    points: self.scratch_poly.clone(),
                    thickness: 2.4,
                    color: Color::rgba(245, 186, 56, 42),
                    clip: inner_clip,
                },
            );
            push_cmd(
                ui,
                false,
                DrawCmd::Polyline {
                    points: self.scratch_poly.clone(),
                    thickness: 1.35,
                    color: Color::rgba(248, 204, 78, 255),
                    clip: inner_clip,
                },
            );
        }

        let _ = summary;

        // Top-right Range Pill & Display Intelligence Popover
        let range_lbl = if self.auto_adjust_range {
            format!("Auto {:.0} dB", range_db)
        } else {
            format!("{:.0} dB", range_db)
        };
        let range_open = ui.is_popup_open("eq_range_popup");
        let (range_clicked, _) = proq_button(
            ui,
            false,
            "eq_range_pill",
            range_pill_r,
            range_open || self.auto_adjust_range,
            Some(Color::rgba(44, 37, 26, 210)),
            clip,
        );
        draw_text_centered(
            ui,
            false,
            fonts.semibold,
            9.0,
            range_pill_r,
            &range_lbl,
            if self.auto_adjust_range { ACCENT_CYAN } else { ACCENT_GOLD },
            clip,
        );
        if range_clicked {
            if range_open {
                ui.close_popup("eq_range_popup");
            } else {
                ui.open_popup("eq_range_popup");
            }
        }
        if self.tooltips_enabled && !range_open {
            ui.tooltip("eq_range_tip", range_pill_r, "Display Range & Preferences");
        }

        if let Some(pop_r) = ui.begin_popup_sized("eq_range_popup", range_pill_r, 164.0, 206.0) {
            push_cmd(
                ui,
                true,
                DrawCmd::FilledRoundedRect {
                    rect: pop_r,
                    radius: 6.0,
                    color: SURFACE_POPUP,
                    clip: pop_r,
                },
            );
            push_cmd(
                ui,
                true,
                DrawCmd::StrokedRoundedRect {
                    rect: pop_r,
                    radius: 6.0,
                    thickness: 1.0,
                    color: BORDER_POPUP,
                    clip: pop_r,
                },
            );
            let auto_r = Rect::new(pop_r.x + 6.0, pop_r.y + 6.0, pop_r.w - 12.0, 22.0);
            let (auto_clicked, _) = proq_button(
                ui,
                true,
                "eq_range_auto",
                auto_r,
                self.auto_adjust_range,
                None,
                pop_r,
            );
            if self.auto_adjust_range {
                push_cmd(
                    ui,
                    true,
                    DrawCmd::FilledRoundedRect {
                        rect: Rect::new(auto_r.x + 6.0, auto_r.y + 8.5, 5.0, 5.0),
                        radius: 2.5,
                        color: ACCENT_CYAN,
                        clip: pop_r,
                    },
                );
            }
            draw_text(
                ui,
                true,
                fonts.semibold,
                10.5,
                auto_r.x + 16.0,
                auto_r.y + 4.0,
                "Auto Range",
                if self.auto_adjust_range { ACCENT_CYAN } else { TEXT_PRIMARY },
                pop_r,
            );
            if auto_clicked {
                self.auto_adjust_range = !self.auto_adjust_range;
                UiPreferences::update(|p| p.auto_adjust_range = self.auto_adjust_range);
            }

            let range_labels = ["±30 dB", "±12 dB", "±6 dB", "±3 dB"];
            for (idx, &lbl) in range_labels.iter().enumerate() {
                let ir = Rect::new(pop_r.x + 6.0, pop_r.y + 32.0 + idx as f32 * 24.0, pop_r.w - 12.0, 22.0);
                let is_cur = !self.auto_adjust_range && self.eq_range_idx == idx;
                let (clicked, _) = proq_button(
                    ui,
                    true,
                    &format!("eq_range_opt_{idx}"),
                    ir,
                    is_cur,
                    None,
                    pop_r,
                );
                if is_cur {
                    push_cmd(
                        ui,
                        true,
                        DrawCmd::FilledRoundedRect {
                            rect: Rect::new(ir.x + 6.0, ir.y + 8.5, 5.0, 5.0),
                            radius: 2.5,
                            color: ACCENT_GOLD,
                            clip: pop_r,
                        },
                    );
                }
                draw_text(
                    ui,
                    true,
                    fonts.regular,
                    10.5,
                    ir.x + 16.0,
                    ir.y + 4.0,
                    lbl,
                    if is_cur { ACCENT_GOLD } else { TEXT_PRIMARY },
                    pop_r,
                );
                if clicked {
                    self.eq_range_idx = idx;
                    self.auto_adjust_range = false;
                    UiPreferences::update(|p| p.auto_adjust_range = false);
                    ui.close_popup("eq_range_popup");
                }
            }

            push_cmd(
                ui,
                true,
                DrawCmd::Line {
                    x0: pop_r.x + 8.0,
                    y0: pop_r.y + 132.0,
                    x1: pop_r.right() - 8.0,
                    y1: pop_r.y + 132.0,
                    thickness: 1.0,
                    color: Color::rgba(255, 255, 255, 16),
                    clip: pop_r,
                },
            );

            let hud_tog_r = Rect::new(pop_r.x + 6.0, pop_r.y + 138.0, pop_r.w - 12.0, 24.0);
            let (hud_tog_clicked, _) = proq_button(
                ui,
                true,
                "eq_range_show_hud",
                hud_tog_r,
                self.show_param_display,
                None,
                pop_r,
            );
            if self.show_param_display {
                push_cmd(
                    ui,
                    true,
                    DrawCmd::FilledRoundedRect {
                        rect: Rect::new(hud_tog_r.x + 6.0, hud_tog_r.y + 9.5, 5.0, 5.0),
                        radius: 2.5,
                        color: ACCENT_GOLD,
                        clip: pop_r,
                    },
                );
            }
            draw_text(
                ui,
                true,
                fonts.regular,
                10.0,
                hud_tog_r.x + 16.0,
                hud_tog_r.y + 5.0,
                "Show Parameter HUD",
                if self.show_param_display { ACCENT_GOLD } else { TEXT_MUTED },
                pop_r,
            );
            if hud_tog_clicked {
                self.show_param_display = !self.show_param_display;
                UiPreferences::update(|p| p.show_param_display = self.show_param_display);
            }

            let prev_tog_r = Rect::new(pop_r.x + 6.0, pop_r.y + 166.0, pop_r.w - 12.0, 24.0);
            let (prev_tog_clicked, _) = proq_button(
                ui,
                true,
                "eq_range_curve_prev",
                prev_tog_r,
                self.show_curve_preview,
                None,
                pop_r,
            );
            if self.show_curve_preview {
                push_cmd(
                    ui,
                    true,
                    DrawCmd::FilledRoundedRect {
                        rect: Rect::new(prev_tog_r.x + 6.0, prev_tog_r.y + 9.5, 5.0, 5.0),
                        radius: 2.5,
                        color: ACCENT_GOLD,
                        clip: pop_r,
                    },
                );
            }
            draw_text(
                ui,
                true,
                fonts.regular,
                10.0,
                prev_tog_r.x + 16.0,
                prev_tog_r.y + 5.0,
                "Curve Previews",
                if self.show_curve_preview { ACCENT_GOLD } else { TEXT_MUTED },
                pop_r,
            );
            if prev_tog_clicked {
                self.show_curve_preview = !self.show_curve_preview;
                UiPreferences::update(|p| p.show_curve_preview = self.show_curve_preview);
            }
            ui.end_popup();
        }

        // Build handles
        self.handles.clear();
        let mut before = [(0.0_f64, 0.0_f32, 0.707_f32); EQ_BANDS];
        for b in 0..EQ_BANDS {
            if !self.band_present[b] {
                self.selected_bands[b] = false;
                continue;
            }
            let enabled = self.plain_param(params, band_param(b, BandField::Enabled)) >= 0.5;
            let freq_hz = self.plain_param(params, band_param(b, BandField::Frequency)) as f64;
            let gain_db = self.plain_param(params, band_param(b, BandField::Gain));
            let q = self.plain_param(params, band_param(b, BandField::Q));
            before[b] = (freq_hz, gain_db, q);
            self.handles.push(GraphHandle {
                id: b as u64,
                freq_hz,
                gain_db,
                q,
                color: BAND_COLORS[b % BAND_COLORS.len()],
                selected: self.selected_bands[b],
                enabled,
            });
        }

        // Band creation & EQ Sketch
        let can_sketch_drag = !pointer_blocked && ui.active_id.is_none() && !ui.input().ctrl_down;
        if self.sketch_active && !self.sketch_in_instance {
            if ui.input().keys_pressed.contains(&EditorKey::Escape)
                || ui.input().right_mouse_just_pressed
            {
                self.sketch_active = false;
                self.sketch_points.clear();
                self.sketch_preview.clear();
            } else if ui.input().mouse_down {
                let f = xf.x_to_freq(mx).clamp(10.0, 30_000.0);
                let g = xf.y_to_db(my).clamp(-30.0, 30.0);
                // Moving leftward trims earlier drawn points so user can redraw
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
                let avail = crate::params::MAX_ACTIVE_BANDS
                    .saturating_sub(self.band_present.iter().filter(|&&p| p).count());
                self.sketch_preview = fit_eq_sketch(&self.sketch_points, self.ui_chain_sr, avail);

                if self.sketch_points.len() >= 2 {
                    let stroke_pts: Vec<(f32, f32)> = self
                        .sketch_points
                        .iter()
                        .map(|&(pf, pg)| (xf.freq_to_x(pf), xf.db_to_y(pg)))
                        .collect();
                    push_cmd(
                        ui,
                        false,
                        DrawCmd::Polyline {
                            points: stroke_pts.clone(),
                            thickness: 4.5,
                            color: Color::rgba(245, 186, 56, 36),
                            clip: inner_clip,
                        },
                    );
                    push_cmd(
                        ui,
                        false,
                        DrawCmd::Polyline {
                            points: stroke_pts,
                            thickness: 2.0,
                            color: ACCENT_GOLD,
                            clip: inner_clip,
                        },
                    );
                }
                for sb in &self.sketch_preview {
                    let sx = xf.freq_to_x(sb.frequency_hz as f64);
                    let sy = xf.db_to_y(sb.gain_db);
                    push_cmd(
                        ui,
                        false,
                        DrawCmd::FilledRoundedRect {
                            rect: Rect::new(sx - 4.0, sy - 4.0, 8.0, 8.0),
                            radius: 4.0,
                            color: with_alpha(ACCENT_GOLD, 210),
                            clip: inner_clip,
                        },
                    );
                }
            } else {
                self.commit_sketch_bands(params);
                self.sketch_active = false;
            }
        } else if self.eq_sketch_mode && can_sketch_drag && inner.contains(mx, my) {
            if ui.input().mouse_just_pressed {
                let f = xf.x_to_freq(mx).clamp(10.0, 30_000.0);
                let g = xf.y_to_db(my).clamp(-30.0, 30.0);
                self.sketch_active = true;
                self.sketch_in_instance = false;
                self.sketch_points.clear();
                self.sketch_preview.clear();
                self.sketch_points.push((f, g));
            }
        } else if self.peak_grab_mode && !pointer_blocked {
            // Highlight top spectral peaks with glowing gold markers
            let mags = &self.spectrum_trace.smoothed_db;
            if mags.len() == self.curve_freqs.len() {
                for i in 2..(mags.len() - 2) {
                    let v = mags[i];
                    if v > -60.0
                        && v >= mags[i - 1]
                        && v >= mags[i + 1]
                        && v > mags[i - 2] + 3.0
                        && v > mags[i + 2] + 3.0
                    {
                        let px = xf.freq_to_x(self.curve_freqs[i]);
                        let t = ((v - self.spectrum_cfg.min_db)
                            / (self.spectrum_cfg.max_db - self.spectrum_cfg.min_db).max(1.0))
                        .clamp(0.0, 1.0);
                        let py = xf.inner_rect.bottom() - t * xf.inner_rect.h;
                        push_cmd(
                            ui,
                            false,
                            DrawCmd::FilledRoundedRect {
                                rect: Rect::new(px - 3.5, py - 3.5, 7.0, 7.0),
                                radius: 3.5,
                                color: with_alpha(ACCENT_GOLD, 210),
                                clip: inner_clip,
                            },
                        );
                    }
                }
            }
            if let Some(grab) = ui.spectrum_peak_grab(
                "eq_peak_grab",
                &xf,
                &self.spectrum_cfg,
                &self.curve_freqs,
                &self.spectrum_trace,
                &mut self.peak_grab_state,
            ) {
                if grab.committed {
                    if let Some(b) = self.add_band(params) {
                        let fitted = peak_to_filter(
                            &self.curve_freqs,
                            &self.spectrum_trace.smoothed_db,
                            grab.freq_hz,
                            grab.gain_db,
                        );
                        self.commit_instant_raw(params, band_param(b, BandField::Enabled), 1.0);
                        self.commit_instant_raw(
                            params,
                            band_param(b, BandField::Frequency),
                            fitted.map_or(grab.freq_hz as f32, |fb| fb.frequency_hz),
                        );
                        self.commit_instant_raw(params, band_param(b, BandField::Gain), grab.gain_db);
                        if let Some(fb) = fitted {
                            self.commit_instant_raw(params, band_param(b, BandField::Q), fb.q);
                        }
                        self.record_user_snapshot();
                    }
                }
            }
        } else if !pointer_blocked
            && inner.contains(mx, my)
            && ui.active_id.is_none()
            && !ui.input().ctrl_down
        {
            let hit_existing = self.handles.iter().any(|h_item| {
                let dx = mx - xf.freq_to_x(h_item.freq_hz);
                let dy = my - xf.db_to_y(h_item.gain_db);
                dx * dx + dy * dy <= 121.0
            });
            if self.show_curve_preview && !hit_existing && !self.sketch_active && self.drag_band.is_none() {
                let h_freq = xf.x_to_freq(mx).clamp(10.0, 30_000.0);
                let h_gain = xf.y_to_db(my).clamp(-30.0, 30.0);
                self.scratch_poly.clear();
                for s in 0..=64 {
                    let px = inner.x + (s as f32 / 64.0) * inner.w;
                    let f = xf.x_to_freq(px);
                    let oct = (f / h_freq).log2() as f32;
                    let db = h_gain / (1.0 + (oct * 2.2) * (oct * 2.2));
                    self.scratch_poly.push((px, xf.db_to_y(db)));
                }
                push_cmd(
                    ui,
                    false,
                    DrawCmd::Polyline {
                        points: self.scratch_poly.clone(),
                        thickness: 1.4,
                        color: Color::rgba(245, 200, 90, 72),
                        clip: inner_clip,
                    },
                );
                push_cmd(
                    ui,
                    false,
                    DrawCmd::StrokedRoundedRect {
                        rect: Rect::new(mx - 5.0, my - 5.0, 10.0, 10.0),
                        radius: 5.0,
                        thickness: 1.0,
                        color: Color::rgba(245, 200, 90, 110),
                        clip: inner_clip,
                    },
                );
            }
            let alt_shift_create =
                ui.input().alt_down && ui.input().shift_down && ui.input().mouse_just_pressed;
            if !hit_existing && !ui.input().shift_down && self.handles.is_empty() && ui.input().mouse_just_pressed {
                self.empty_press_origin = Some((mx, my));
            }
            let empty_drag_sketch = if let Some((ox, oy)) = self.empty_press_origin {
                if ui.input().mouse_down && mx - ox > 14.0 && self.handles.is_empty() {
                    self.empty_press_origin = None;
                    self.sketch_active = true;
                    self.sketch_in_instance = false;
                    self.sketch_points.clear();
                    self.sketch_points.push((
                        xf.x_to_freq(ox).clamp(10.0, 30_000.0),
                        xf.y_to_db(oy).clamp(-30.0, 30.0),
                    ));
                    self.sketch_points.push((
                        xf.x_to_freq(mx).clamp(10.0, 30_000.0),
                        xf.y_to_db(my).clamp(-30.0, 30.0),
                    ));
                    true
                } else {
                    false
                }
            } else {
                false
            };

            let empty_click_create = if let Some((ox, oy)) = self.empty_press_origin {
                if ui.input().mouse_just_released || !ui.input().mouse_down {
                    self.empty_press_origin = None;
                    let _ = (ox, oy);
                    true
                } else {
                    false
                }
            } else {
                false
            };

            let should_create = !empty_drag_sketch
                && (alt_shift_create
                    || (!ui.input().shift_down && (empty_click_create || ui.input().double_clicked)));
            if !hit_existing && should_create {
                let grab_freq = xf.x_to_freq(mx).clamp(10.0, 30_000.0) as f32;
                let grab_gain = xf.y_to_db(my).clamp(-30.0, 30.0);
                if let Some(b) = self.add_band(params) {
                    self.band_present[b] = true;
                    self.select_only_band(b);
                    self.commit_instant_raw(params, band_param(b, BandField::Enabled), 1.0);
                    self.commit_instant_raw(
                        params,
                        band_param(b, BandField::Frequency),
                        grab_freq,
                    );
                    self.commit_instant_raw(params, band_param(b, BandField::Gain), grab_gain);
                    if alt_shift_create {
                        self.commit_instant_raw(params, band_param(b, BandField::DynEnabled), 1.0);
                        self.commit_instant_raw(
                            params,
                            band_param(b, BandField::SpectralEnabled),
                            1.0,
                        );
                    }
                    self.record_user_snapshot();
                    before[b] = (
                        grab_freq as f64,
                        grab_gain,
                        self.plain_param(params, band_param(b, BandField::Q)),
                    );
                    self.handles.push(GraphHandle {
                        id: b as u64,
                        freq_hz: grab_freq as f64,
                        gain_db: grab_gain,
                        q: before[b].2,
                        color: BAND_COLORS[b % BAND_COLORS.len()],
                        selected: true,
                        enabled: true,
                    });
                }
            }
        }

        // Handle interaction (disabled while EQ Sketch is active so no marquee box is drawn)
        let was_dragging = self.handle_state.dragging;
        let prev_drag_band = self.drag_band;
        if (!pointer_blocked && !self.sketch_active && !self.eq_sketch_mode)
            || self.handle_state.dragging
        {
            let action =
                ui.graph_handles("eq_handles", &xf, &mut self.handles, &mut self.handle_state);

            for h_item in self.handles.iter() {
                let b = h_item.id as usize;
                if b < EQ_BANDS {
                    self.selected_bands[b] = h_item.selected;
                }
            }

            if !was_dragging && self.handle_state.dragging {
                if let Some(primary_slot) = self.handle_state.drag_primary {
                    if let Some(h_item) = self.handles.get(primary_slot) {
                        let b = h_item.id as usize;
                        self.drag_band = Some(b);
                        self.drag_freq_open = true;
                        self.drag_gain_open = false;
                        params.begin_edit(band_param(b, BandField::Frequency));
                    }
                }
            }

            if self.handle_state.dragging && action.moved {
                for h_item in self.handles.iter() {
                    let b = h_item.id as usize;
                    let (bf, bg, _) = before[b];
                    if (h_item.freq_hz - bf).abs() > 1e-4 {
                        let idx = band_param(b, BandField::Frequency);
                        let norm = self.norm_param(idx, h_item.freq_hz as f32);
                        params.perform_edit(idx, norm);
                    }
                    if (h_item.gain_db - bg).abs() > 1e-4 {
                        let idx = band_param(b, BandField::Gain);
                        let norm = self.norm_param(idx, h_item.gain_db);
                        if Some(b) == self.drag_band && !self.drag_gain_open {
                            params.begin_edit(idx);
                            self.drag_gain_open = true;
                        }
                        params.perform_edit(idx, norm);
                    }
                }
            }

            if action.q_changed {
                for h_item in self.handles.iter() {
                    let b = h_item.id as usize;
                    if (h_item.q - before[b].2).abs() > 1e-4 {
                        self.commit_instant(params, band_param(b, BandField::Q), h_item.q);
                    }
                }
            }

            if let Some(r_idx) = action.right_clicked_index {
                if let Some(h_item) = self.handles.get(r_idx) {
                    let b = h_item.id as usize;
                    self.select_only_band(b);
                    self.context_menu_band = Some(b);
                    ui.open_popup("eq_band_ctx");
                }
            }
        }

        if was_dragging && !self.handle_state.dragging {
            if let Some(primary) = prev_drag_band {
                if self.drag_gain_open {
                    params.end_edit(band_param(primary, BandField::Gain));
                    self.drag_gain_open = false;
                }
                if self.drag_freq_open {
                    params.end_edit(band_param(primary, BandField::Frequency));
                    self.drag_freq_open = false;
                }
                self.record_user_snapshot();
            }
            self.drag_band = None;
        }

        // Glassy 3D Jewel Band Nodes + Hugging Channel Badges
        let mut hovered_band: Option<usize> = None;
        let spr = sprites();
        for h_item in &self.handles {
            let b = h_item.id as usize;
            let hx = xf.freq_to_x(h_item.freq_hz);
            let hy = xf.db_to_y(h_item.gain_db);
            let is_hov = !pointer_blocked && ((mx - hx) * (mx - hx) + (my - hy) * (my - hy) <= 100.0);
            if is_hov {
                hovered_band = Some(b);
            }

            let plc = self.plain_param(params, band_param(b, BandField::Placement)).round() as usize;
            let sphere_img = if plc > 0 && plc < spr.channel_spheres.len() {
                &spr.channel_spheres[plc]
            } else {
                &spr.node_spheres[b % 8]
            };

            let sphere_sz = if h_item.selected || is_hov { 18.5 } else { 15.5 };
            let hs = sphere_sz * 0.5;

            // Merged Channel-split badge pill drawn BEFORE orb so the jewel orb overlaps its inner edge
            if let Some(badge) = placement_badge(plc) {
                let bw = if badge.len() > 1 { 24.0 } else { 17.0 };
                let on_left = plc == 3 || plc == 1;
                let bx = if on_left {
                    hx - bw - 1.5
                } else {
                    hx + 1.5
                };
                let by = hy - 5.5;
                let b_rect = Rect::new(bx, by, bw, 11.0);
                let b_col = channel_color(plc);
                push_cmd(
                    ui,
                    false,
                    DrawCmd::FilledRoundedRect {
                        rect: b_rect,
                        radius: 5.5,
                        color: with_alpha(b_col, 225),
                        clip: inner_clip,
                    },
                );
                let text_rect = if on_left {
                    Rect::new(bx, by, bw - 5.0, 11.0)
                } else {
                    Rect::new(bx + 5.0, by, bw - 5.0, 11.0)
                };
                draw_text_centered(
                    ui,
                    false,
                    fonts.semibold,
                    8.0,
                    text_rect,
                    badge,
                    Color::rgba(20, 19, 26, 255),
                    inner_clip,
                );
            }

            if h_item.enabled {
                push_cmd(
                    ui,
                    false,
                    DrawCmd::Image {
                        rect: Rect::new(hx - hs, hy - hs, sphere_sz, sphere_sz),
                        image: sphere_img.clone(),
                        clip: inner_clip,
                    },
                );
            } else {
                push_cmd(
                    ui,
                    false,
                    DrawCmd::StrokedRoundedRect {
                        rect: Rect::new(hx - 4.5, hy - 4.5, 9.0, 9.0),
                        radius: 4.5,
                        thickness: 1.5,
                        color: TEXT_DIM,
                        clip: inner_clip,
                    },
                );
            }
            if h_item.selected {
                let rs = 11.0_f32;
                push_cmd(
                    ui,
                    false,
                    DrawCmd::Image {
                        rect: Rect::new(hx - rs, hy - rs, rs * 2.0, rs * 2.0),
                        image: spr.node_selected_ring.clone(),
                        clip: inner_clip,
                    },
                );
            }
        }

        // Sleek Hover / Drag Micro-Tooltip
        let tip_band = self.drag_band.or(hovered_band);
        if let Some(tb) = tip_band {
            if let Some(h_item) = self.handles.iter().find(|h| h.id as usize == tb) {
                let hx = xf.freq_to_x(h_item.freq_hz);
                let hy = xf.db_to_y(h_item.gain_db);
                let note = format_note_with_cents(h_item.freq_hz, 440.0);
                let txt = format!(
                    "{} ({})  {:+.1} dB  Q {:.2}",
                    format_freq_hz(h_item.freq_hz as f32),
                    note,
                    h_item.gain_db,
                    h_item.q
                );
                let (tw, _) = ui.fonts.measure_text(&txt, fonts.regular, 10.0);
                let pw = tw + 14.0;
                let ph = 19.0;
                let px = (hx - pw * 0.5).clamp(inner.x + 4.0, inner.right() - pw - 4.0);
                let py = if hy - 32.0 >= inner.y + 4.0 {
                    hy - 32.0
                } else {
                    hy + 14.0
                };
                let tip_r = Rect::new(px, py, pw, ph);
                push_cmd(
                    ui,
                    false,
                    DrawCmd::FilledRoundedRect {
                        rect: tip_r,
                        radius: 4.0,
                        color: Color::rgba(20, 19, 26, 230),
                        clip: inner_clip,
                    },
                );
                push_cmd(
                    ui,
                    false,
                    DrawCmd::StrokedRoundedRect {
                        rect: tip_r,
                        radius: 4.0,
                        thickness: 1.0,
                        color: Color::rgba(76, 75, 92, 180),
                        clip: inner_clip,
                    },
                );
                draw_text_centered(ui, false, fonts.regular, 10.0, tip_r, &txt, TEXT_PRIMARY, inner_clip);
            }
        }

        // Borderless bottom-left EQ Sketch Pencil + Piano Toggle + Satin-Glass Piano Keyboard
        let sketch_btn_r = Self::sketch_btn_rect_for(w, h);
        let (sketch_clicked, _) = proq_button(
            ui,
            false,
            "eq_sketch_toggle",
            sketch_btn_r,
            self.eq_sketch_mode,
            Some(Color::rgba(0, 0, 0, 0)),
            clip,
        );
        draw_pencil_icon(
            ui,
            false,
            sketch_btn_r,
            if self.eq_sketch_mode { ACCENT_GOLD } else { TEXT_DIM },
            clip,
        );
        if sketch_clicked {
            self.eq_sketch_mode = !self.eq_sketch_mode;
            if self.eq_sketch_mode {
                self.peak_grab_mode = false;
            } else {
                self.sketch_active = false;
                self.sketch_points.clear();
                self.sketch_preview.clear();
            }
        }
        if self.tooltips_enabled {
            ui.tooltip("eq_sketch_tip", sketch_btn_r, "EQ Sketch Mode");
        }

        let (piano_clicked, _) = proq_button(
            ui,
            false,
            "eq_piano_toggle",
            piano_btn_r,
            self.keyboard_open,
            Some(Color::rgba(0, 0, 0, 0)),
            clip,
        );
        draw_piano_icon(
            ui,
            false,
            piano_btn_r,
            if self.keyboard_open { ACCENT_GOLD } else { TEXT_MUTED },
            clip,
        );
        if piano_clicked {
            self.keyboard_open = !self.keyboard_open;
        }
        if self.tooltips_enabled {
            ui.tooltip("eq_piano_tip", piano_btn_r, "Toggle Musical Keyboard");
        }

        if self.keyboard_open {
            self.draw_proq_keyboard(ui, params, fonts, kb_rect, &xf, clip);
        }

        // Right-click Band Context Menu
        if let Some(ctx_b) = self.context_menu_band {
            let hx = xf.freq_to_x(self.plain_param(params, band_param(ctx_b, BandField::Frequency)) as f64);
            let hy = xf.db_to_y(self.plain_param(params, band_param(ctx_b, BandField::Gain)));
            if let Some(pop_r) =
                ui.begin_popup_sized("eq_band_ctx", Rect::new(hx, hy, 4.0, 4.0), 148.0, 198.0)
            {
                push_cmd(
                    ui,
                    true,
                    DrawCmd::FilledRoundedRect {
                        rect: pop_r,
                        radius: 6.0,
                        color: SURFACE_POPUP,
                        clip: pop_r,
                    },
                );
                push_cmd(
                    ui,
                    true,
                    DrawCmd::StrokedRoundedRect {
                        rect: pop_r,
                        radius: 6.0,
                        thickness: 1.0,
                        color: BORDER_POPUP,
                        clip: pop_r,
                    },
                );
                let dyn_on = self.plain_param(params, band_param(ctx_b, BandField::DynEnabled)) >= 0.5;
                let spc_on = dyn_on
                    && self.plain_param(params, band_param(ctx_b, BandField::SpectralEnabled)) >= 0.5;
                let solo_on = self.plain_param(params, band_param(ctx_b, BandField::Solo)) >= 0.5;
                let en_on = self.plain_param(params, band_param(ctx_b, BandField::Enabled)) >= 0.5;

                let items = [
                    ("Make Dynamic", dyn_on),
                    ("Make Spectral", spc_on),
                    ("Solo Band", solo_on),
                    ("Split Mid/Side", false),
                    ("Split Left/Right", false),
                    (if en_on { "Bypass Band" } else { "Enable Band" }, false),
                    ("Delete Band", false),
                ];
                for (i, &(label, is_act)) in items.iter().enumerate() {
                    let ir = Rect::new(pop_r.x + 4.0, pop_r.y + 6.0 + i as f32 * 26.0, pop_r.w - 8.0, 24.0);
                    let (clicked, _) = proq_button(ui, true, &format!("eq_ctx_{i}"), ir, is_act, None, pop_r);
                    draw_text(
                        ui,
                        true,
                        fonts.regular,
                        11.0,
                        ir.x + 8.0,
                        ir.y + 5.0,
                        label,
                        if i == 6 {
                            ACCENT_RED
                        } else if is_act {
                            if i == 1 { ACCENT_CYAN } else { ACCENT_GOLD }
                        } else {
                            TEXT_PRIMARY
                        },
                        pop_r,
                    );
                    if clicked {
                        match i {
                            0 => self.commit_instant(
                                params,
                                band_param(ctx_b, BandField::DynEnabled),
                                if dyn_on { 0.0 } else { 1.0 },
                            ),
                            1 => {
                                let next = !spc_on;
                                self.commit_instant_raw(
                                    params,
                                    band_param(ctx_b, BandField::SpectralEnabled),
                                    if next { 1.0 } else { 0.0 },
                                );
                                if next && !dyn_on {
                                    self.commit_instant_raw(
                                        params,
                                        band_param(ctx_b, BandField::DynEnabled),
                                        1.0,
                                    );
                                }
                                self.record_user_snapshot();
                            }
                            2 => self.commit_instant(
                                params,
                                band_param(ctx_b, BandField::Solo),
                                if solo_on { 0.0 } else { 1.0 },
                            ),
                            3 => self.split_band_pair(params, ctx_b, 3, 4),
                            4 => self.split_band_pair(params, ctx_b, 1, 2),
                            5 => self.commit_instant(
                                params,
                                band_param(ctx_b, BandField::Enabled),
                                if en_on { 0.0 } else { 1.0 },
                            ),
                            _ => self.remove_band(params, ctx_b),
                        }
                        ui.close_popup("eq_band_ctx");
                    }
                }
                let _ = BAND_SHAPE_VARIANTS;
                ui.end_popup();
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_smoothed_spectrum(
        &self,
        ui: &mut ImContext,
        xf: &PlotTransform,
        raw_pts: &[(f64, f32)],
        color: Color,
        fill_top: u8,
        fill_bot: u8,
        thickness: f32,
        clip: Rect,
    ) {
        let spec_min = self.spectrum_cfg.min_db;
        let spec_span = (self.spectrum_cfg.max_db - spec_min).max(1.0);
        let n = raw_pts.len();
        let mut pts = Vec::with_capacity(n);
        for i in 0..n {
            let (f, d0) = raw_pts[i];
            let dm2 = raw_pts[i.saturating_sub(2)].1;
            let dm1 = raw_pts[i.saturating_sub(1)].1;
            let dp1 = raw_pts[(i + 1).min(n - 1)].1;
            let dp2 = raw_pts[(i + 2).min(n - 1)].1;
            let db = 0.08 * dm2 + 0.22 * dm1 + 0.40 * d0 + 0.22 * dp1 + 0.08 * dp2;
            let x = xf.freq_to_x(f);
            let t = if db.is_finite() {
                ((db - spec_min) / spec_span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let y = xf.inner_rect.bottom() - t * xf.inner_rect.h;
            pts.push((x, y));
        }
        push_cmd(
            ui,
            false,
            DrawCmd::AlphaRampFill {
                points: pts.clone(),
                baseline_y: xf.inner_rect.bottom(),
                color,
                top_alpha: fill_top,
                bottom_alpha: fill_bot,
                clip,
            },
        );
        push_cmd(
            ui,
            false,
            DrawCmd::Polyline {
                points: pts,
                thickness,
                color,
                clip,
            },
        );
    }

    fn draw_proq_keyboard(
        &mut self,
        ui: &mut ImContext,
        params: &dyn ParamHost,
        fonts: FontSet,
        rect: Rect,
        xf: &PlotTransform,
        clip: Rect,
    ) {
        let kb_clip = clip.intersect(rect);
        let spr = sprites();

        let mx = ui.input().mouse_x;
        let my = ui.input().mouse_y;
        let pointer_in = !self.any_popup_open(ui) && rect.contains(mx, my);
        let mut hovered_midi: Option<(u8, f32, f32)> = None;

        let min_kb_midi = self.kb_cfg.min_midi.min(12);
        let max_kb_midi = self.kb_cfg.max_midi.max(136);

        // Pass 1: White keys (full width 0..plot_rect.right())
        for midi in min_kb_midi..=max_kb_midi {
            let semi = midi % 12;
            if matches!(semi, 1 | 3 | 6 | 8 | 10) {
                continue;
            }
            let f_lo = midi_to_freq(midi as f64 - 0.5, self.kb_cfg.a4_hz);
            let f_hi = midi_to_freq(midi as f64 + 0.5, self.kb_cfg.a4_hz);
            if f_hi < xf.min_freq || f_lo > xf.max_freq {
                continue;
            }
            let x0 = xf.freq_to_x(f_lo.max(xf.min_freq));
            let x1 = xf.freq_to_x(f_hi.min(xf.max_freq));
            let w = (x1 - x0).max(1.2);
            let is_hov = pointer_in && mx >= x0 && mx <= x0 + w;
            if is_hov {
                hovered_midi = Some((midi, x0, x1));
            }
            let kr = Rect::new(x0, rect.y, (w - 0.6).max(1.0), rect.h);
            if is_hov {
                let sh = kr.h / 8.0;
                for s in 0..8 {
                    let t = (s as f32 + 0.5) / 8.0;
                    let fade = (t / 0.45).clamp(0.0, 1.0);
                    let a = (20.0 + fade * fade * (3.0 - 2.0 * fade) * 205.0) as u8;
                    push_cmd(
                        ui,
                        false,
                        DrawCmd::FilledRoundedRect {
                            rect: Rect::new(kr.x, kr.y + s as f32 * sh, kr.w, sh + 0.5),
                            radius: 0.0,
                            color: Color::rgba(202, 204, 216, a),
                            clip: kb_clip,
                        },
                    );
                }
            } else {
                push_cmd(
                    ui,
                    false,
                    DrawCmd::Image {
                        rect: kr,
                        image: spr.piano_white_key.clone(),
                        clip: kb_clip,
                    },
                );
            }
            push_cmd(
                ui,
                false,
                DrawCmd::Line {
                    x0: kr.right(),
                    y0: rect.y + rect.h * 0.22,
                    x1: kr.right(),
                    y1: rect.bottom(),
                    thickness: 1.0,
                    color: Color::rgba(10, 9, 14, 150),
                    clip: kb_clip,
                },
            );
        }

        // Pass 2: Smoky translucent charcoal-slate Black keys on top
        for midi in min_kb_midi..=max_kb_midi {
            let semi = midi % 12;
            if !matches!(semi, 1 | 3 | 6 | 8 | 10) {
                continue;
            }
            let f_lo = midi_to_freq(midi as f64 - 0.5, self.kb_cfg.a4_hz);
            let f_hi = midi_to_freq(midi as f64 + 0.5, self.kb_cfg.a4_hz);
            if f_hi < xf.min_freq || f_lo > xf.max_freq {
                continue;
            }
            let x0 = xf.freq_to_x(f_lo.max(xf.min_freq));
            let x1 = xf.freq_to_x(f_hi.min(xf.max_freq));
            let w = (x1 - x0).max(1.2);
            let is_hov = pointer_in && mx >= x0 && mx <= x0 + w && my <= rect.y + rect.h * 0.65;
            if is_hov {
                hovered_midi = Some((midi, x0, x1));
            }
            let kr = Rect::new(x0, rect.y, (w - 0.4).max(1.0), rect.h * 0.62);
            if is_hov {
                let sh = kr.h / 8.0;
                for s in 0..8 {
                    let t = (s as f32 + 0.5) / 8.0;
                    let fade = (t / 0.45).clamp(0.0, 1.0);
                    let a = (20.0 + fade * fade * (3.0 - 2.0 * fade) * 205.0) as u8;
                    push_cmd(
                        ui,
                        false,
                        DrawCmd::FilledRoundedRect {
                            rect: Rect::new(kr.x, kr.y + s as f32 * sh, kr.w, sh + 0.5),
                            radius: 0.0,
                            color: Color::rgba(218, 220, 232, a),
                            clip: kb_clip,
                        },
                    );
                }
            } else {
                push_cmd(
                    ui,
                    false,
                    DrawCmd::Image {
                        rect: kr,
                        image: spr.piano_black_key.clone(),
                        clip: kb_clip,
                    },
                );
            }
        }

        // Glowing band orbs projected onto keyboard (above floating bottom console, stacked when sharing freq)
        let mut placed_x = [0.0_f32; 24];
        let mut placed_n = 0usize;
        let base_by = (rect.bottom() - BOTTOM_BAR_H - 7.0).max(rect.y + 24.0);
        for &b in &self.active_band_indices {
            let freq = self.plain_param(params, band_param(b, BandField::Frequency)) as f64;
            let bx = xf.freq_to_x(freq).clamp(rect.x + 6.0, rect.right() - 6.0);
            let mut by = base_by;
            for i in 0..placed_n {
                if (placed_x[i] - bx).abs() < 8.0 {
                    by -= 7.0;
                }
            }
            if placed_n < placed_x.len() {
                placed_x[placed_n] = bx;
                placed_n += 1;
            }
            let plc = self.plain_param(params, band_param(b, BandField::Placement)).round() as usize;
            let sphere = if plc > 0 && plc < spr.channel_spheres.len() {
                &spr.channel_spheres[plc]
            } else {
                &spr.node_spheres[b % 8]
            };
            push_cmd(
                ui,
                false,
                DrawCmd::Image {
                    rect: Rect::new(bx - 5.75, by - 5.75, 11.5, 11.5),
                    image: sphere.clone(),
                    clip: kb_clip,
                },
            );
        }

        // Sleek side-positioned metallic note badge ("F4", "A4") beside hovered key
        if let Some((midi, _x0, x1)) = hovered_midi {
            let note_names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
            let name = format!("{}{}", note_names[(midi % 12) as usize], (midi as i32 / 12) - 1);
            let badge_r = Rect::new(
                (x1 + 5.0).clamp(rect.x + 6.0, rect.right() - 32.0),
                rect.y + 5.0,
                30.0,
                16.0,
            );
            push_cmd(
                ui,
                false,
                DrawCmd::FilledPolygon {
                    points: vec![
                        (badge_r.x - 4.0, badge_r.y + badge_r.h * 0.5),
                        (badge_r.x + 1.0, badge_r.y + 4.0),
                        (badge_r.x + 1.0, badge_r.y + badge_r.h - 4.0),
                    ],
                    color: Color::rgba(196, 198, 210, 245),
                    clip,
                },
            );
            push_cmd(
                ui,
                false,
                DrawCmd::Image {
                    rect: badge_r,
                    image: spr.note_badge.clone(),
                    clip,
                },
            );
            draw_text_centered(
                ui,
                false,
                fonts.semibold,
                9.5,
                badge_r,
                &name,
                Color::rgba(20, 20, 26, 255),
                clip,
            );

            if ui.input().mouse_just_pressed || ui.input().mouse_down {
                if let Some(sel_b) = self
                    .active_band_indices
                    .iter()
                    .copied()
                    .find(|&b| self.selected_bands[b])
                {
                    let snap_hz = midi_to_freq(midi as f64, self.kb_cfg.a4_hz) as f32;
                    self.commit_instant(params, band_param(sel_b, BandField::Frequency), snap_hz);
                }
            }
        }
    }

    pub(crate) fn split_band_pair(
        &mut self,
        params: &dyn ParamHost,
        band: usize,
        plc_a: usize,
        plc_b: usize,
    ) {
        let freq = self.plain_param(params, band_param(band, BandField::Frequency));
        let shape = self.plain_param(params, band_param(band, BandField::Shape));
        let q = self.plain_param(params, band_param(band, BandField::Q));
        let gain = self.plain_param(params, band_param(band, BandField::Gain));
        self.commit_instant_raw(params, band_param(band, BandField::Placement), plc_a as f32);
        if let Some(b2) = self.add_band(params) {
            self.commit_instant_raw(params, band_param(b2, BandField::Shape), shape);
            self.commit_instant_raw(params, band_param(b2, BandField::Frequency), freq);
            self.commit_instant_raw(params, band_param(b2, BandField::Q), q);
            self.commit_instant_raw(params, band_param(b2, BandField::Gain), -gain * 0.5);
            self.commit_instant_raw(params, band_param(b2, BandField::Placement), plc_b as f32);
            self.select_only_band(b2);
        }
        self.record_user_snapshot();
    }
}
