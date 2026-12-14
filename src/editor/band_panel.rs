use o3crust::gui::ParamHost;
use o3crust::imgui::draw_list::DrawCmd;
use o3crust::imgui::layout::Rect;
use o3crust::imgui::widgets::{ImContext, WidgetId, widget_id};
use o3crust::svg::raster::Color;

use crate::params::{BAND_SHAPE_VARIANTS, BandField, PLACEMENT_VARIANTS, band_param};

use super::sprites::sprites;
use super::theme::{
    ACCENT_CYAN, ACCENT_GOLD, ACCENT_RED, BAND_COLORS, BORDER_POPUP, FontSet,
    SURFACE_POPUP, TEXT_DIM, TEXT_MUTED, TEXT_PRIMARY, channel_color, draw_ar_dial_glyph,
    draw_chevron_icon, draw_close_icon, draw_dyn_bars_icon, draw_headphones_icon, draw_phase_icon,
    draw_power_icon, draw_scissors_icon, draw_shape_icon, draw_stereo_ring_icon, draw_text,
    draw_text_centered, pointer_in, proq_button, proq_knob, push_cmd, with_alpha,
};
use super::{EqEditor, format_freq_hz};

const SHAPE_SHORT: [&str; 10] = [
    "Bell", "LoShlf", "HiShlf", "LoCut", "HiCut", "Notch", "Band", "Tilt", "Flat", "AllP",
];
const SLOPE_STEPS: [f32; 8] = [6.0, 12.0, 18.0, 24.0, 36.0, 48.0, 72.0, 96.0];

impl EqEditor {
    #[allow(clippy::too_many_arguments)]
    fn knob_param_hud(
        &mut self,
        ui: &mut ImContext,
        params: &dyn ParamHost,
        fonts: FontSet,
        id_str: &str,
        caption: &str,
        rect: Rect,
        param_idx: usize,
        ring_color: Color,
        bipolar: bool,
        dyn_arc: Option<(f32, Color)>,
        value_text: &str,
        is_freq_hz: bool,
        clip: Rect,
    ) {
        let wid = widget_id(id_str);
        let mut norm = params.get_normalized(param_idx);
        let def_norm = self.infos[param_idx].default_normalized();
        let plain_cur = self.plain_param(params, param_idx) as f64;

        let hovered = pointer_in(ui, rect, false, clip);
        let is_editing_this = self.editing_knob == Some((param_idx, wid));
        let is_active_this = self.active_knob == Some((param_idx, wid));
        let show_val = if hovered || is_active_this || is_editing_this {
            value_text
        } else {
            ""
        };

        let pid = self.infos[param_idx].id;
        let is_armed_midi = self.midi_learn_active
            && self.midi_armed_param_id.as_deref() == Some(pid);

        let (changed, is_active, typed) = proq_knob(
            ui,
            false,
            fonts,
            id_str,
            caption,
            rect,
            &mut norm,
            def_norm,
            ring_color,
            bipolar,
            dyn_arc,
            show_val,
            &mut self.editing_knob,
            &mut self.knob_drag_y,
            param_idx,
            &mut self.knob_edit_buf,
            is_freq_hz,
            plain_cur,
            clip,
        );

        if self.midi_learn_active {
            let ring_col = if is_armed_midi {
                Color::rgba(92, 200, 255, 240)
            } else {
                Color::rgba(92, 200, 255, 110)
            };
            push_cmd(
                ui,
                false,
                DrawCmd::StrokedRoundedRect {
                    rect: Rect::new(rect.x - 2.0, rect.y - 2.0, rect.w + 4.0, rect.h + 4.0),
                    radius: (rect.w + 4.0) * 0.5,
                    thickness: if is_armed_midi { 1.6 } else { 1.0 },
                    color: ring_col,
                    clip,
                },
            );
            if hovered && ui.input().mouse_just_pressed {
                if let Ok(mut st) = self.shared_state.lock() {
                    st.control_mut().start_learn(pid);
                }
                self.midi_armed_param_id = Some(pid.to_string());
                return;
            }
        }

        if is_active && self.active_knob != Some((param_idx, wid)) {
            if let Some((prev_idx, _)) = self.active_knob.take() {
                params.end_edit(prev_idx);
            }
            params.begin_edit(param_idx);
            self.active_knob = Some((param_idx, wid));
        }

        if changed {
            if self.active_knob == Some((param_idx, wid)) {
                params.perform_edit(param_idx, norm);
            } else {
                params.begin_edit(param_idx);
                params.perform_edit(param_idx, norm);
                params.end_edit(param_idx);
                self.record_user_snapshot();
            }
        }

        if let Some((active_idx, active_wid)) = self.active_knob {
            if active_wid == wid && (!is_active || ui.input().mouse_just_released) {
                params.end_edit(active_idx);
                self.active_knob = None;
                self.record_user_snapshot();
            }
        }

        if let Some(val) = typed {
            self.commit_instant(params, param_idx, val as f32);
        }
    }

    pub(crate) fn draw_band_hud(
        &mut self,
        ui: &mut ImContext,
        params: &dyn ParamHost,
        fonts: FontSet,
        w: f32,
        h: f32,
    ) {
        let Some(b) = self
            .active_band_indices
            .iter()
            .copied()
            .find(|&b| self.selected_bands[b])
        else {
            self.audition.set_band(None);
            return;
        };

        let clip = ui.layout.current_clip();
        let dyn_on = self.plain_param(params, band_param(b, BandField::DynEnabled)) >= 0.5;
        let shape_idx = (self.plain_param(params, band_param(b, BandField::Shape)).round() as usize)
            .min(BAND_SHAPE_VARIANTS.len() - 1);
        let spectral_shape_ok = matches!(shape_idx, 0 | 1 | 2 | 7 | 8);
        let spectral_on = spectral_shape_ok
            && dyn_on
            && self.plain_param(params, band_param(b, BandField::SpectralEnabled)) >= 0.5;
        let trig_free =
            dyn_on && self.plain_param(params, band_param(b, BandField::TriggerFree)) >= 0.5;
        if !trig_free {
            self.audition.set_band(None);
        }
        let extra_rows = usize::from(spectral_on) + usize::from(trig_free);
        let sel_freq = self.plain_param(params, band_param(b, BandField::Frequency)) as f64;
        let hud = Self::band_hud_rect_for_freq_rows(
            w,
            h,
            dyn_on,
            self.keyboard_open,
            Some(sel_freq),
            extra_rows,
        );
        let band_col = BAND_COLORS[b % BAND_COLORS.len()];
        let spr = sprites();

        // Floating cyan sidechain/dynamic range bar + tall luminous curtain + faint horizontal guide hairline
        if dyn_on {
            let plot_r = Self::plot_rect_for(w, h);
            let cfg = Self::plot_config();
            let inner_x = plot_r.x + cfg.padding_left;
            let inner_w = (plot_r.w - cfg.padding_left - cfg.padding_right).max(16.0);
            let freq_to_px = |f_hz: f32| -> f32 {
                let t = (((f_hz as f64).clamp(cfg.min_freq_hz, cfg.max_freq_hz) / cfg.min_freq_hz)
                    .ln()
                    / (cfg.max_freq_hz / cfg.min_freq_hz).ln())
                .clamp(0.0, 1.0) as f32;
                inner_x + t * inner_w
            };
            let px_to_freq = |px: f32| -> f32 {
                let t = ((px - inner_x) / inner_w.max(1.0)).clamp(0.0, 1.0) as f64;
                (cfg.min_freq_hz * (cfg.max_freq_hz / cfg.min_freq_hz).powf(t)) as f32
            };

            let (bar_x, bar_w) = if trig_free {
                let lo_hz = self.plain_param(params, band_param(b, BandField::TriggerLowHz));
                let hi_hz = self.plain_param(params, band_param(b, BandField::TriggerHighHz));
                let x0 = freq_to_px(lo_hz.min(hi_hz));
                let x1 = freq_to_px(lo_hz.max(hi_hz)).max(x0 + 18.0);
                (x0, (x1 - x0).max(18.0))
            } else {
                let bw = 420.0_f32.min(plot_r.w - 80.0);
                let bx = (hud.x + (hud.w - bw) * 0.5).clamp(plot_r.x + 28.0, plot_r.right() - bw - 28.0);
                (bx, bw)
            };
            let bar_y = hud.y - 10.0;

            if trig_free {
                let lo_idx = band_param(b, BandField::TriggerLowHz);
                let hi_idx = band_param(b, BandField::TriggerHighHz);
                let lo_cap = Rect::new(bar_x - 8.0, bar_y - 7.0, 16.0, 16.0);
                let hi_cap = Rect::new(bar_x + bar_w - 8.0, bar_y - 7.0, 16.0, 16.0);
                let lo_wid = widget_id("eq_sc_bar_lo");
                let hi_wid = widget_id("eq_sc_bar_hi");
                if pointer_in(ui, lo_cap, false, clip) && ui.input().mouse_just_pressed && ui.active_id.is_none() {
                    ui.active_id = Some(lo_wid);
                    params.begin_edit(lo_idx);
                }
                if ui.active_id == Some(lo_wid) && ui.input().mouse_down {
                    let f = px_to_freq(ui.input().mouse_x).clamp(10.0, 29_000.0);
                    params.perform_edit(lo_idx, self.norm_param(lo_idx, f));
                    if ui.input().mouse_just_released {
                        params.end_edit(lo_idx);
                        self.record_user_snapshot();
                    }
                }
                if pointer_in(ui, hi_cap, false, clip) && ui.input().mouse_just_pressed && ui.active_id.is_none() {
                    ui.active_id = Some(hi_wid);
                    params.begin_edit(hi_idx);
                }
                if ui.active_id == Some(hi_wid) && ui.input().mouse_down {
                    let f = px_to_freq(ui.input().mouse_x).clamp(12.0, 30_000.0);
                    params.perform_edit(hi_idx, self.norm_param(hi_idx, f));
                    if ui.input().mouse_just_released {
                        params.end_edit(hi_idx);
                        self.record_user_snapshot();
                    }
                }
            }
            push_cmd(
                ui,
                false,
                DrawCmd::Line {
                    x0: plot_r.x + 24.0,
                    y0: bar_y + 1.2,
                    x1: plot_r.right() - 24.0,
                    y1: bar_y + 1.2,
                    thickness: 1.0,
                    color: Color::rgba(140, 146, 165, 36),
                    clip,
                },
            );
            push_cmd(
                ui,
                false,
                DrawCmd::Image {
                    rect: Rect::new(bar_x, bar_y - 104.0, bar_w, 104.0),
                    image: spr.sc_mist.clone(),
                    clip,
                },
            );
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: Rect::new(bar_x, bar_y - 1.2, bar_w, 5.0),
                    radius: 2.5,
                    color: with_alpha(ACCENT_CYAN, 38),
                    clip,
                },
            );
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: Rect::new(bar_x, bar_y, bar_w, 2.2),
                    radius: 1.1,
                    color: with_alpha(ACCENT_CYAN, 235),
                    clip,
                },
            );
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: Rect::new(bar_x + bar_w * 0.5 - 0.75, bar_y - 2.0, 1.5, 6.5),
                    radius: 0.7,
                    color: Color::rgba(195, 204, 220, 180),
                    clip,
                },
            );
            // Solid filled outward-facing half-circle end-caps
            for (idx, &cx) in [bar_x, bar_x + bar_w].iter().enumerate() {
                let mut pts = Vec::with_capacity(9);
                let a0 = if idx == 0 {
                    std::f32::consts::FRAC_PI_2
                } else {
                    -std::f32::consts::FRAC_PI_2
                };
                for i in 0..=8 {
                    let a = a0 + (i as f32 / 8.0) * std::f32::consts::PI;
                    pts.push((cx + a.cos() * 4.0, bar_y + 1.1 + a.sin() * 4.0));
                }
                push_cmd(
                    ui,
                    false,
                    DrawCmd::FilledPolygon {
                        points: pts,
                        color: Color::rgba(176, 182, 196, 235),
                        clip,
                    },
                );
            }
        }

        // Sculpted curved-wing HUD backdrop sprite
        let hud_img = if dyn_on {
            &spr.hud_dynamic
        } else {
            &spr.hud_compact
        };
        let img_r = Rect::new(hud.x - 10.0, hud.y - 14.0, hud.w + 20.0, hud.h + 26.0);
        push_cmd(
            ui,
            false,
            DrawCmd::Image {
                rect: img_r,
                image: hud_img.clone(),
                clip,
            },
        );

        let gain_cx = hud.x + 12.0 + 72.0 + (if dyn_on { 8.0 } else { 12.0 }) + 58.0 + 36.0;
        // Soft feathered band-colored ambient dome glow inside upper dome crest
        for (gw, gh, gr, ga) in [(130.0_f32, 32.0, 16.0, 5u8), (96.0, 24.0, 12.0, 5), (64.0, 16.0, 8.0, 5)] {
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: Rect::new(gain_cx - gw * 0.5, hud.y + 1.0, gw, gh),
                    radius: gr,
                    color: with_alpha(band_col, ga),
                    clip: hud,
                },
            );
        }

        // Top curved-dome micro-toolbar
        let en = self.plain_param(params, band_param(b, BandField::Enabled)) >= 0.5;
        let pwr_r = Rect::new(hud.x + 8.0, hud.y + 14.0, 18.0, 16.0);
        let (pwr_clicked, _) = proq_button(ui, false, "eq_hud_pwr", pwr_r, false, Some(Color::rgba(0, 0, 0, 0)), hud);
        draw_power_icon(ui, false, pwr_r, if en { TEXT_PRIMARY } else { TEXT_DIM }, hud);
        if pwr_clicked {
            self.commit_instant(params, band_param(b, BandField::Enabled), if en { 0.0 } else { 1.0 });
        }

        // Centered crest brow buttons: Solo | Dyn | Phase | Brk (aligned over hero GAIN knob)
        let brow_cx = gain_cx;
        let solo = self.plain_param(params, band_param(b, BandField::Solo)) >= 0.5;
        let solo_r = Rect::new(brow_cx - 42.0, hud.y + 4.0, 20.0, 16.0);
        let (solo_clicked, _) = proq_button(ui, false, "eq_hud_solo", solo_r, solo, Some(Color::rgba(0, 0, 0, 0)), hud);
        draw_headphones_icon(ui, false, solo_r, if solo { ACCENT_GOLD } else { TEXT_MUTED }, hud);
        if solo_clicked {
            self.commit_instant(params, band_param(b, BandField::Solo), if solo { 0.0 } else { 1.0 });
        }

        let dyn_r = Rect::new(solo_r.right() + 6.0, hud.y + 4.0, 24.0, 16.0);
        let (dyn_clicked, _) = proq_button(
            ui,
            false,
            "eq_hud_dyn",
            dyn_r,
            dyn_on,
            Some(Color::rgba(0, 0, 0, 0)),
            hud,
        );
        draw_dyn_bars_icon(
            ui,
            false,
            dyn_r,
            if dyn_on { TEXT_PRIMARY } else { TEXT_MUTED },
            hud,
        );
        if dyn_clicked {
            self.commit_instant(
                params,
                band_param(b, BandField::DynEnabled),
                if dyn_on { 0.0 } else { 1.0 },
            );
        }

        let phs = self.plain_param(params, band_param(b, BandField::Phase)).round() as usize;
        let phs_r = Rect::new(dyn_r.right() + 6.0, hud.y + 4.0, 24.0, 16.0);
        let (phs_clicked, _) = proq_button(
            ui,
            false,
            "eq_hud_phase",
            phs_r,
            phs == 1,
            Some(Color::rgba(0, 0, 0, 0)),
            hud,
        );
        draw_phase_icon(
            ui,
            false,
            phs_r,
            if phs == 1 { ACCENT_CYAN } else { TEXT_MUTED },
            hud,
        );
        if phs_clicked {
            self.commit_instant(params, band_param(b, BandField::Phase), if phs == 1 { 0.0 } else { 1.0 });
        }

        if spectral_shape_ok {
            let spc_r = Rect::new(phs_r.right() + 4.0, hud.y + 4.0, 28.0, 16.0);
            let (spc_clicked, _) = proq_button(
                ui,
                false,
                "eq_hud_spectral",
                spc_r,
                spectral_on,
                Some(Color::rgba(0, 0, 0, 0)),
                hud,
            );
            draw_text_centered(
                ui,
                false,
                fonts.semibold,
                8.5,
                spc_r,
                "Spc",
                if spectral_on { ACCENT_CYAN } else { TEXT_MUTED },
                hud,
            );
            if spc_clicked {
                let next = !spectral_on;
                self.commit_instant_raw(
                    params,
                    band_param(b, BandField::SpectralEnabled),
                    if next { 1.0 } else { 0.0 },
                );
                if next && !dyn_on {
                    self.commit_instant_raw(params, band_param(b, BandField::DynEnabled), 1.0);
                }
                self.record_user_snapshot();
            }
            if self.tooltips_enabled {
                ui.tooltip("eq_spc_tip", spc_r, "Toggle Spectral Dynamics");
            }
        }

        if matches!(shape_idx, 3 | 4) {
            let brk = self.plain_param(params, band_param(b, BandField::Brickwall)) >= 0.5;
            let brk_r = Rect::new(phs_r.right() + 4.0, hud.y + 4.0, 26.0, 16.0);
            let (brk_clicked, _) = proq_button(ui, false, "eq_hud_brk", brk_r, brk, Some(Color::rgba(0, 0, 0, 0)), hud);
            draw_text_centered(
                ui,
                false,
                fonts.semibold,
                9.0,
                brk_r,
                "Brk",
                if brk { ACCENT_GOLD } else { TEXT_MUTED },
                hud,
            );
            if brk_clicked {
                self.commit_instant(params, band_param(b, BandField::Brickwall), if brk { 0.0 } else { 1.0 });
            }
        }

        // Right-shoulder band stepper & close (X)
        let close_r = Rect::new(hud.right() - 24.0, hud.y + 14.0, 16.0, 16.0);
        let next_r = Rect::new(close_r.x - 16.0, close_r.y, 14.0, 16.0);
        let num_r = Rect::new(next_r.x - 18.0, close_r.y, 18.0, 16.0);
        let prev_r = Rect::new(num_r.x - 14.0, close_r.y, 14.0, 16.0);

        let (prev_clicked, _) = proq_button(ui, false, "eq_hud_prev", prev_r, false, Some(Color::rgba(0, 0, 0, 0)), hud);
        draw_chevron_icon(ui, false, prev_r, false, TEXT_MUTED, hud);
        if prev_clicked && self.active_band_indices.len() > 1 {
            if let Some(pos) = self.active_band_indices.iter().position(|&x| x == b) {
                let prev_pos = if pos == 0 {
                    self.active_band_indices.len() - 1
                } else {
                    pos - 1
                };
                self.select_only_band(self.active_band_indices[prev_pos]);
            }
        }

        draw_text_centered(
            ui,
            false,
            fonts.semibold,
            10.0,
            num_r,
            &format!("{}", b + 1),
            TEXT_MUTED,
            hud,
        );

        let (next_clicked, _) = proq_button(ui, false, "eq_hud_next", next_r, false, Some(Color::rgba(0, 0, 0, 0)), hud);
        draw_chevron_icon(ui, false, next_r, true, TEXT_MUTED, hud);
        if next_clicked && self.active_band_indices.len() > 1 {
            if let Some(pos) = self.active_band_indices.iter().position(|&x| x == b) {
                let target = self.active_band_indices[(pos + 1) % self.active_band_indices.len()];
                self.select_only_band(target);
            }
        }

        let (close_clicked, _) = proq_button(ui, false, "eq_hud_close", close_r, false, Some(Color::rgba(0, 0, 0, 0)), hud);
        draw_close_icon(ui, false, close_r, TEXT_MUTED, hud);
        if close_clicked {
            self.remove_band(params, b);
            return;
        }

        // Main row geometry (fixed height so extra spectral/SC strips below never squeeze knobs)
        let row_y = hud.y + 24.0;
        let row_h = (hud.h - 30.0 - extra_rows as f32 * 24.0).max(74.0);

        // Left column: sleek inset dark Shape pill + borderless Slope text
        let shape_r = Rect::new(hud.x + 12.0, row_y + 12.0, 72.0, 24.0);
        let (shape_clicked, _) = proq_button(
            ui,
            false,
            "eq_hud_shape",
            shape_r,
            ui.is_popup_open("eq_shape_popup"),
            Some(Color::rgba(31, 31, 41, 210)),
            hud,
        );
        push_cmd(
            ui,
            false,
            DrawCmd::StrokedRoundedRect {
                rect: shape_r,
                radius: 4.0,
                thickness: 1.0,
                color: Color::rgba(255, 255, 255, 16),
                clip: hud,
            },
        );
        draw_shape_icon(
            ui,
            false,
            Rect::new(shape_r.x + 5.0, shape_r.y + 4.0, 18.0, 16.0),
            shape_idx,
            TEXT_PRIMARY,
            hud,
        );
        draw_text(
            ui,
            false,
            fonts.regular,
            10.5,
            shape_r.x + 26.0,
            shape_r.y + 5.0,
            SHAPE_SHORT[shape_idx],
            TEXT_PRIMARY,
            hud,
        );
        if shape_clicked {
            if ui.is_popup_open("eq_shape_popup") {
                ui.close_popup("eq_shape_popup");
            } else {
                ui.open_popup("eq_shape_popup");
            }
        }

        let slope = self.plain_param(params, band_param(b, BandField::Slope));
        let slope_r = Rect::new(hud.x + 12.0, shape_r.bottom() + 6.0, 72.0, 20.0);
        let (slope_clicked, _) = proq_button(
            ui,
            false,
            "eq_hud_slope",
            slope_r,
            ui.is_popup_open("eq_slope_popup"),
            Some(Color::rgba(0, 0, 0, 0)),
            hud,
        );
        draw_text_centered(
            ui,
            false,
            fonts.regular,
            10.0,
            slope_r,
            &format!("{:.0} dB/oct", slope),
            TEXT_MUTED,
            hud,
        );
        if slope_clicked {
            if ui.is_popup_open("eq_slope_popup") {
                ui.close_popup("eq_slope_popup");
            } else {
                ui.open_popup("eq_slope_popup");
            }
        }

        // Center Knobs: FREQ (44px) | GAIN (56px Hero) | [Dynamic Section] | Q (44px)
        let freq = self.plain_param(params, band_param(b, BandField::Frequency));
        let gain = self.plain_param(params, band_param(b, BandField::Gain));
        let q = self.plain_param(params, band_param(b, BandField::Q));

        let mut cx = shape_r.right() + if dyn_on { 8.0 } else { 12.0 };
        let freq_r = Rect::new(cx, row_y + 4.0, 58.0, row_h - 6.0);
        self.knob_param_hud(
            ui,
            params,
            fonts,
            "eq_k_freq",
            "FREQ",
            freq_r,
            band_param(b, BandField::Frequency),
            with_alpha(band_col, 195),
            false,
            None,
            &format_freq_hz(freq),
            true,
            hud,
        );
        cx += 58.0;

        let dyn_range = self.plain_param(params, band_param(b, BandField::DynRangeDb));
        let dyn_mode = self.plain_param(params, band_param(b, BandField::DynMode)).round() as usize;
        let dyn_arc = if dyn_on {
            let target_gain = if dyn_mode == 1 {
                gain + dyn_range
            } else {
                gain - dyn_range
            };
            Some((
                self.norm_param(band_param(b, BandField::Gain), target_gain),
                if dyn_mode == 1 { ACCENT_CYAN } else { ACCENT_RED },
            ))
        } else {
            None
        };

        let gain_r = Rect::new(cx, row_y - 2.0, 72.0, row_h + 2.0);
        self.knob_param_hud(
            ui,
            params,
            fonts,
            "eq_k_gain",
            "GAIN",
            gain_r,
            band_param(b, BandField::Gain),
            with_alpha(band_col, 240),
            true,
            dyn_arc,
            &format!("{:+.1} dB", gain),
            false,
            hud,
        );
        cx += 74.0;

        // Refined Dynamic Section (smooth 16-step threshold meter + A cap + Cmp/Exp + Free over A/R)
        if dyn_on {
            let det_r = Rect::new(cx, row_y + 10.0, 6.0, row_h - 16.0);
            let cap_r = Rect::new(det_r.x - 2.5, det_r.y - 11.5, det_r.w + 5.0, 10.0);
            let auto_thr = self.plain_param(params, band_param(b, BandField::DynAutoThreshold)) >= 0.5;
            let (cap_clicked, _) = proq_button(
                ui,
                false,
                "eq_hud_auto_thr",
                cap_r,
                auto_thr,
                Some(Color::rgba(32, 32, 42, 245)),
                hud,
            );
            draw_text_centered(
                ui,
                false,
                fonts.semibold,
                7.5,
                cap_r,
                "A",
                if auto_thr { ACCENT_GOLD } else { TEXT_PRIMARY },
                hud,
            );
            if cap_clicked {
                self.commit_instant(
                    params,
                    band_param(b, BandField::DynAutoThreshold),
                    if auto_thr { 0.0 } else { 1.0 },
                );
            }
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: det_r,
                    radius: 2.5,
                    color: Color::rgba(12, 11, 16, 255),
                    clip: hud,
                },
            );
            let det_db = self.meter_snapshot.detector_level_db();
            let det_t = ((det_db + 90.0) / 114.0).clamp(0.0, 1.0);
            if det_t > 0.01 {
                let fh = det_r.h * det_t;
                let fill_top = det_r.bottom() - fh;
                for step in 0..16 {
                    let s0 = step as f32 / 16.0;
                    let s1 = (step + 1) as f32 / 16.0;
                    let sy1 = det_r.bottom() - s0 * det_r.h;
                    let sy0 = det_r.bottom() - s1 * det_r.h;
                    let clipped_top = sy0.max(fill_top);
                    if sy1 > clipped_top + 0.4 {
                        let t_mid = (s0 + s1) * 0.5;
                        let (r, g, b) = if t_mid < 0.6 {
                            let u = t_mid / 0.6;
                            (74.0 + u * 155.0, 204.0 - u * 25.0, 118.0 - u * 61.0)
                        } else {
                            let u = (t_mid - 0.6) / 0.4;
                            (229.0 + u * 5.0, 179.0 - u * 94.0, 57.0 + u * 15.0)
                        };
                        push_cmd(
                            ui,
                            false,
                            DrawCmd::FilledRoundedRect {
                                rect: Rect::new(
                                    det_r.x + 1.0,
                                    clipped_top,
                                    det_r.w - 2.0,
                                    sy1 - clipped_top,
                                ),
                                radius: 0.5,
                                color: Color::rgba(r as u8, g as u8, b as u8, 225),
                                clip: hud,
                            },
                        );
                    }
                }
            }
            let thr_idx = band_param(b, BandField::DynThresholdDb);
            let mut thr_norm = params.get_normalized(thr_idx);
            let thr_y = det_r.bottom() - thr_norm * det_r.h;
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: Rect::new(det_r.x - 2.0, thr_y - 1.1, det_r.w + 4.0, 2.2),
                    radius: 1.0,
                    color: Color::rgba(242, 214, 130, 240),
                    clip: hud,
                },
            );
            let thr_hit = Rect::new(det_r.x - 5.0, det_r.y, det_r.w + 10.0, det_r.h);
            let thr_wid = widget_id("eq_dyn_thr_bar");
            if pointer_in(ui, thr_hit, false, hud) && ui.input().mouse_just_pressed && ui.active_id.is_none() {
                ui.active_id = Some(thr_wid);
                params.begin_edit(thr_idx);
            }
            if ui.active_id == Some(thr_wid) && ui.input().mouse_down {
                thr_norm = ((det_r.bottom() - ui.input().mouse_y) / det_r.h.max(1.0)).clamp(0.0, 1.0);
                params.perform_edit(thr_idx, thr_norm);
                if ui.input().mouse_just_released {
                    params.end_edit(thr_idx);
                    self.record_user_snapshot();
                }
            }

            let trig = self.plain_param(params, band_param(b, BandField::TriggerSource)).round() as usize;
            let free_r = Rect::new(det_r.right() + 8.0, row_y + 6.0, 44.0, 18.0);
            let (free_clicked, _) = proq_button(
                ui,
                false,
                "eq_hud_trig_free",
                free_r,
                trig_free,
                Some(Color::rgba(31, 31, 41, 210)),
                hud,
            );
            push_cmd(
                ui,
                false,
                DrawCmd::StrokedRoundedRect {
                    rect: free_r,
                    radius: 4.0,
                    thickness: 1.0,
                    color: if trig_free { with_alpha(ACCENT_CYAN, 115) } else { Color::rgba(255, 255, 255, 16) },
                    clip: hud,
                },
            );
            draw_text_centered(
                ui,
                false,
                fonts.semibold,
                8.5,
                free_r,
                if trig_free { "↔ Free" } else { "Band" },
                if trig_free { ACCENT_CYAN } else { TEXT_PRIMARY },
                hud,
            );
            if free_clicked {
                self.commit_instant(
                    params,
                    band_param(b, BandField::TriggerFree),
                    if trig_free { 0.0 } else { 1.0 },
                );
            }

            let trig_r = Rect::new(free_r.right() + 2.0, row_y + 6.0, 22.0, 18.0);
            let (trig_clicked, _) = proq_button(
                ui,
                false,
                "eq_hud_trig",
                trig_r,
                trig == 1,
                Some(Color::rgba(31, 31, 41, 210)),
                hud,
            );
            push_cmd(
                ui,
                false,
                DrawCmd::StrokedRoundedRect {
                    rect: trig_r,
                    radius: 4.0,
                    thickness: 1.0,
                    color: Color::rgba(255, 255, 255, 16),
                    clip: hud,
                },
            );
            draw_text_centered(
                ui,
                false,
                fonts.semibold,
                8.0,
                trig_r,
                "SC",
                if trig == 1 { ACCENT_CYAN } else { TEXT_MUTED },
                hud,
            );
            if trig_clicked {
                self.commit_instant(
                    params,
                    band_param(b, BandField::TriggerSource),
                    if trig == 1 { 0.0 } else { 1.0 },
                );
            }

            // Sleek Cmp/Exp mini-pill flush beside SC (44 + 2 + 22 + 2 + 24 = 94px)
            let mode_r = Rect::new(trig_r.right() + 2.0, free_r.y, 24.0, 18.0);
            let (mode_clicked, _) = proq_button(
                ui,
                false,
                "eq_hud_dmode",
                mode_r,
                false,
                Some(Color::rgba(31, 31, 41, 210)),
                hud,
            );
            push_cmd(
                ui,
                false,
                DrawCmd::StrokedRoundedRect {
                    rect: mode_r,
                    radius: 4.0,
                    thickness: 1.0,
                    color: Color::rgba(255, 255, 255, 16),
                    clip: hud,
                },
            );
            draw_text_centered(
                ui,
                false,
                fonts.semibold,
                8.0,
                mode_r,
                if dyn_mode == 1 { "Exp" } else { "Cmp" },
                if dyn_mode == 1 { with_alpha(ACCENT_CYAN, 215) } else { TEXT_MUTED },
                hud,
            );
            if mode_clicked {
                self.commit_instant(
                    params,
                    band_param(b, BandField::DynMode),
                    if dyn_mode == 1 { 0.0 } else { 1.0 },
                );
            }

            let atk = self.plain_param(params, band_param(b, BandField::DynAttackMs));
            let rel = self.plain_param(params, band_param(b, BandField::DynReleaseMs));
            let atk_r = Rect::new(free_r.x + 4.0, row_y + 26.0, 40.0, row_h - 26.0);
            let rel_r = Rect::new(atk_r.right() + 6.0, row_y + 26.0, 40.0, row_h - 26.0);
            let ar_ring = Color::rgba(0, 0, 0, 0);
            self.knob_param_hud(
                ui,
                params,
                fonts,
                "eq_k_atk",
                "A",
                atk_r,
                band_param(b, BandField::DynAttackMs),
                ar_ring,
                false,
                None,
                &format!("{:.0}ms", atk),
                false,
                hud,
            );
            draw_ar_dial_glyph(
                ui,
                false,
                atk_r.x + atk_r.w * 0.5,
                atk_r.y + (atk_r.h - 12.0) * 0.5,
                5.6,
                true,
                TEXT_MUTED,
                hud,
            );

            self.knob_param_hud(
                ui,
                params,
                fonts,
                "eq_k_rel",
                "R",
                rel_r,
                band_param(b, BandField::DynReleaseMs),
                ar_ring,
                false,
                None,
                &format!("{:.0}ms", rel),
                false,
                hud,
            );
            draw_ar_dial_glyph(
                ui,
                false,
                rel_r.x + rel_r.w * 0.5,
                rel_r.y + (rel_r.h - 12.0) * 0.5,
                5.6,
                false,
                TEXT_MUTED,
                hud,
            );
            cx += 116.0;
        }

        let q_r = Rect::new(cx, row_y + 4.0, 58.0, row_h - 6.0);
        draw_text(
            ui,
            false,
            fonts.regular,
            8.0,
            q_r.x + q_r.w * 0.5 - 2.5,
            q_r.y - 6.0,
            "1",
            TEXT_MUTED,
            hud,
        );
        self.knob_param_hud(
            ui,
            params,
            fonts,
            "eq_k_q",
            "Q",
            q_r,
            band_param(b, BandField::Q),
            Color::rgba(0, 0, 0, 0),
            false,
            None,
            &format!("{:.2}", q),
            false,
            hud,
        );

        // Right column: Placement pill with stereo rings + borderless scissors icon
        let plc_idx = (self.plain_param(params, band_param(b, BandField::Placement)).round() as usize)
            .min(PLACEMENT_VARIANTS.len() - 1);
        let plc_r = Rect::new(hud.right() - 84.0, row_y + 12.0, 72.0, 24.0);
        let (plc_clicked, _) = proq_button(
            ui,
            false,
            "eq_hud_plc",
            plc_r,
            ui.is_popup_open("eq_placement_popup"),
            Some(Color::rgba(31, 31, 41, 210)),
            hud,
        );
        push_cmd(
            ui,
            false,
            DrawCmd::StrokedRoundedRect {
                rect: plc_r,
                radius: 4.0,
                thickness: 1.0,
                color: Color::rgba(255, 255, 255, 16),
                clip: hud,
            },
        );
        let plc_col = channel_color(plc_idx);
        draw_stereo_ring_icon(
            ui,
            false,
            Rect::new(plc_r.x + 4.0, plc_r.y + 5.0, 14.0, 14.0),
            TEXT_MUTED,
            hud,
        );
        push_cmd(
            ui,
            false,
            DrawCmd::FilledRoundedRect {
                rect: Rect::new(plc_r.x + 20.5, plc_r.y + 10.25, 3.5, 3.5),
                radius: 1.75,
                color: plc_col,
                clip: hud,
            },
        );
        let plc_short = match plc_idx {
            1 => "Left",
            2 => "Right",
            3 => "Mid",
            4 => "Side",
            5 => "M/S",
            _ => "Stereo",
        };
        draw_text(
            ui,
            false,
            fonts.regular,
            10.5,
            plc_r.x + 28.0,
            plc_r.y + 5.0,
            plc_short,
            TEXT_PRIMARY,
            hud,
        );
        if plc_clicked {
            if ui.is_popup_open("eq_placement_popup") {
                ui.close_popup("eq_placement_popup");
            } else {
                ui.open_popup("eq_placement_popup");
            }
        }

        let split_r = Rect::new(hud.right() - 84.0, plc_r.bottom() + 6.0, 72.0, 20.0);
        let (split_clicked, _) = proq_button(
            ui,
            false,
            "eq_hud_split",
            split_r,
            false,
            Some(Color::rgba(0, 0, 0, 0)),
            hud,
        );
        draw_scissors_icon(ui, false, split_r, TEXT_MUTED, hud);
        if split_clicked {
            self.split_band_pair(params, b, 3, 4);
        }
        if self.tooltips_enabled {
            ui.tooltip("eq_split_tip", split_r, "Split band into Mid/Side pair");
        }

        // Extra bottom strip for Spectral Dynamics (Density slider + Tilt 3 dB/oct toggle)
        if spectral_on {
            let strip_y = if trig_free {
                hud.bottom() - 48.0
            } else {
                hud.bottom() - 24.0
            };
            let strip_r = Rect::new(hud.x + 14.0, strip_y, hud.w - 28.0, 20.0);
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: strip_r,
                    radius: 4.0,
                    color: Color::rgba(20, 22, 30, 215),
                    clip: hud,
                },
            );
            push_cmd(
                ui,
                false,
                DrawCmd::StrokedRoundedRect {
                    rect: strip_r,
                    radius: 4.0,
                    thickness: 1.0,
                    color: with_alpha(ACCENT_CYAN, 70),
                    clip: hud,
                },
            );
            draw_text(
                ui,
                false,
                fonts.semibold,
                8.5,
                strip_r.x + 8.0,
                strip_r.y + 4.5,
                "SPECTRAL",
                ACCENT_CYAN,
                hud,
            );

            let den_idx = band_param(b, BandField::SpectralDensity);
            let mut den_norm = params.get_normalized(den_idx);
            let den_pct = self.plain_param(params, den_idx);
            let slider_r = Rect::new(strip_r.x + 74.0, strip_r.y + 3.0, (strip_r.w - 158.0).max(120.0), 14.0);
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: slider_r,
                    radius: 3.0,
                    color: Color::rgba(34, 36, 48, 255),
                    clip: hud,
                },
            );
            if den_norm > 0.01 {
                push_cmd(
                    ui,
                    false,
                    DrawCmd::FilledRoundedRect {
                        rect: Rect::new(slider_r.x, slider_r.y, slider_r.w * den_norm, slider_r.h),
                        radius: 3.0,
                        color: with_alpha(ACCENT_CYAN, 115),
                        clip: hud,
                    },
                );
            }
            let den_wid = widget_id("eq_hud_spec_density");
            if pointer_in(ui, slider_r, false, hud) && ui.input().mouse_just_pressed && ui.active_id.is_none() {
                ui.active_id = Some(den_wid);
                params.begin_edit(den_idx);
            }
            if ui.active_id == Some(den_wid) && ui.input().mouse_down {
                den_norm = ((ui.input().mouse_x - slider_r.x) / slider_r.w.max(1.0)).clamp(0.0, 1.0);
                params.perform_edit(den_idx, den_norm);
                if ui.input().mouse_just_released {
                    params.end_edit(den_idx);
                    self.record_user_snapshot();
                }
            }
            draw_text_centered(
                ui,
                false,
                fonts.regular,
                8.5,
                slider_r,
                &format!("Density {:.0}%", den_pct),
                TEXT_PRIMARY,
                hud,
            );

            let tilt_on = self.plain_param(params, band_param(b, BandField::SpectralTilt)) >= 0.5;
            let tilt_r = Rect::new(strip_r.right() - 74.0, strip_r.y + 2.0, 68.0, 16.0);
            let (tilt_clicked, _) = proq_button(
                ui,
                false,
                "eq_hud_spec_tilt",
                tilt_r,
                tilt_on,
                Some(Color::rgba(31, 31, 41, 220)),
                hud,
            );
            draw_text_centered(
                ui,
                false,
                fonts.semibold,
                8.5,
                tilt_r,
                "Tilt 3dB",
                if tilt_on { ACCENT_GOLD } else { TEXT_MUTED },
                hud,
            );
            if tilt_clicked {
                self.commit_instant(
                    params,
                    band_param(b, BandField::SpectralTilt),
                    if tilt_on { 0.0 } else { 1.0 },
                );
            }
        }

        // Extra bottom strip for Free Side-Chain Filter (LC, HC, Momentary Audition)
        if trig_free {
            let strip_y = hud.bottom() - 24.0;
            let strip_r = Rect::new(hud.x + 14.0, strip_y, hud.w - 28.0, 20.0);
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: strip_r,
                    radius: 4.0,
                    color: Color::rgba(20, 22, 30, 215),
                    clip: hud,
                },
            );
            push_cmd(
                ui,
                false,
                DrawCmd::StrokedRoundedRect {
                    rect: strip_r,
                    radius: 4.0,
                    thickness: 1.0,
                    color: with_alpha(ACCENT_CYAN, 70),
                    clip: hud,
                },
            );
            draw_text(
                ui,
                false,
                fonts.semibold,
                8.5,
                strip_r.x + 8.0,
                strip_r.y + 4.5,
                "SC FILTER",
                ACCENT_CYAN,
                hud,
            );

            let mut drag_freq_pill = |id_s: &str, pill_r: Rect, label_prefix: &str, p_idx: usize| {
                let val_hz = self.plain_param(params, p_idx);
                push_cmd(
                    ui,
                    false,
                    DrawCmd::FilledRoundedRect {
                        rect: pill_r,
                        radius: 3.0,
                        color: Color::rgba(34, 36, 48, 255),
                        clip: hud,
                    },
                );
                let wid = widget_id(id_s);
                if pointer_in(ui, pill_r, false, hud) && ui.input().mouse_just_pressed && ui.active_id.is_none() {
                    ui.active_id = Some(wid);
                    self.knob_drag_y = ui.input().mouse_y;
                    params.begin_edit(p_idx);
                }
                if ui.active_id == Some(wid) && ui.input().mouse_down {
                    let dy = self.knob_drag_y - ui.input().mouse_y;
                    self.knob_drag_y = ui.input().mouse_y;
                    let norm = (params.get_normalized(p_idx) + dy * 0.004).clamp(0.0, 1.0);
                    params.perform_edit(p_idx, norm);
                    if ui.input().mouse_just_released {
                        params.end_edit(p_idx);
                        self.record_user_snapshot();
                    }
                }
                draw_text_centered(
                    ui,
                    false,
                    fonts.regular,
                    8.5,
                    pill_r,
                    &format!("{label_prefix} {}", format_freq_hz(val_hz)),
                    TEXT_PRIMARY,
                    hud,
                );
            };

            let lc_r = Rect::new(strip_r.x + 76.0, strip_r.y + 2.5, 118.0, 15.0);
            let hc_r = Rect::new(lc_r.right() + 8.0, strip_r.y + 2.5, 118.0, 15.0);
            drag_freq_pill("eq_hud_sc_lc", lc_r, "LC", band_param(b, BandField::TriggerLowHz));
            drag_freq_pill("eq_hud_sc_hc", hc_r, "HC", band_param(b, BandField::TriggerHighHz));

            let aud_r = Rect::new(strip_r.right() - 68.0, strip_r.y + 2.0, 62.0, 16.0);
            let aud_wid = widget_id("eq_hud_sc_audition");
            if pointer_in(ui, aud_r, false, hud) && ui.input().mouse_just_pressed && ui.active_id.is_none() {
                ui.active_id = Some(aud_wid);
            }
            let aud_held = ui.active_id == Some(aud_wid) && ui.input().mouse_down;
            if aud_held {
                self.audition.set_band(Some(b));
            } else {
                self.audition.set_band(None);
                if ui.active_id == Some(aud_wid) {
                    ui.active_id = None;
                }
            }
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: aud_r,
                    radius: 3.0,
                    color: if aud_held {
                        Color::rgba(32, 68, 86, 255)
                    } else {
                        Color::rgba(31, 31, 41, 220)
                    },
                    clip: hud,
                },
            );
            draw_headphones_icon(
                ui,
                false,
                Rect::new(aud_r.x + 4.0, aud_r.y + 1.0, 14.0, 14.0),
                if aud_held { ACCENT_CYAN } else { TEXT_MUTED },
                hud,
            );
            draw_text(
                ui,
                false,
                fonts.semibold,
                8.5,
                aud_r.x + 22.0,
                aud_r.y + 2.5,
                "Aud",
                if aud_held { ACCENT_CYAN } else { TEXT_PRIMARY },
                hud,
            );
        }

        // Popups anchored to Shape / Slope / Placement
        if let Some(pop_r) = ui.begin_popup_sized("eq_shape_popup", shape_r, 128.0, 250.0) {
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
            for (idx, &name) in BAND_SHAPE_VARIANTS.iter().enumerate() {
                let ir = Rect::new(pop_r.x + 4.0, pop_r.y + 6.0 + idx as f32 * 24.0, pop_r.w - 8.0, 22.0);
                let (clicked, _) = proq_button(ui, true, &format!("eq_shp_{idx}"), ir, idx == shape_idx, None, pop_r);
                let col = if idx == shape_idx { ACCENT_GOLD } else { TEXT_PRIMARY };
                draw_shape_icon(ui, true, Rect::new(ir.x + 4.0, ir.y + 3.0, 18.0, 16.0), idx, col, pop_r);
                draw_text(ui, true, fonts.regular, 11.0, ir.x + 26.0, ir.y + 4.0, name, col, pop_r);
                if clicked {
                    self.commit_instant(params, band_param(b, BandField::Shape), idx as f32);
                    ui.close_popup("eq_shape_popup");
                }
            }
            ui.end_popup();
        }

        if let Some(pop_r) = ui.begin_popup_sized("eq_slope_popup", slope_r, 108.0, 204.0) {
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
            for (idx, &slp) in SLOPE_STEPS.iter().enumerate() {
                let ir = Rect::new(pop_r.x + 4.0, pop_r.y + 6.0 + idx as f32 * 24.0, pop_r.w - 8.0, 22.0);
                let is_cur = (slope - slp).abs() < 1.0;
                let (clicked, _) = proq_button(ui, true, &format!("eq_slp_{idx}"), ir, is_cur, None, pop_r);
                draw_text(
                    ui,
                    true,
                    fonts.regular,
                    11.0,
                    ir.x + 8.0,
                    ir.y + 4.0,
                    &format!("{slp:.0} dB/oct"),
                    if is_cur { ACCENT_GOLD } else { TEXT_PRIMARY },
                    pop_r,
                );
                if clicked {
                    self.commit_instant(params, band_param(b, BandField::Slope), slp);
                    ui.close_popup("eq_slope_popup");
                }
            }
            ui.end_popup();
        }

        if let Some(pop_r) = ui.begin_popup_sized("eq_placement_popup", plc_r, 156.0, 220.0) {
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
            for (idx, &name) in PLACEMENT_VARIANTS.iter().enumerate() {
                let ir = Rect::new(pop_r.x + 4.0, pop_r.y + 6.0 + idx as f32 * 24.0, pop_r.w - 8.0, 22.0);
                let (clicked, _) = proq_button(ui, true, &format!("eq_plc_{idx}"), ir, idx == plc_idx, None, pop_r);
                let col = channel_color(idx);
                push_cmd(
                    ui,
                    true,
                    DrawCmd::FilledRoundedRect {
                        rect: Rect::new(ir.x + 6.0, ir.y + 8.0, 6.0, 6.0),
                        radius: 3.0,
                        color: col,
                        clip: pop_r,
                    },
                );
                draw_text(
                    ui,
                    true,
                    fonts.regular,
                    11.0,
                    ir.x + 18.0,
                    ir.y + 4.0,
                    name,
                    if idx == plc_idx { ACCENT_GOLD } else { TEXT_PRIMARY },
                    pop_r,
                );
                if clicked {
                    self.commit_instant(params, band_param(b, BandField::Placement), idx as f32);
                    ui.close_popup("eq_placement_popup");
                }
            }
            // Surround / Immersive Speaker Selection Matrix
            let spk_y = pop_r.y + 154.0;
            draw_text(
                ui,
                true,
                fonts.semibold,
                8.0,
                pop_r.x + 8.0,
                spk_y,
                "SPEAKERS",
                TEXT_MUTED,
                pop_r,
            );
            let mut mask = self
                .plain_param(params, band_param(b, BandField::SpeakerMask))
                .round()
                .clamp(0.0, 65535.0) as u16;
            const SPK_LABELS: [&str; 8] = ["L", "R", "C", "LFE", "Ls", "Rs", "Lrs", "Rrs"];
            let cell_w = 34.0_f32;
            let cell_h = 18.0_f32;
            for (ch, &lbl) in SPK_LABELS.iter().enumerate() {
                let row = ch / 4;
                let col_i = ch % 4;
                let cr = Rect::new(
                    pop_r.x + 6.0 + col_i as f32 * (cell_w + 3.0),
                    spk_y + 13.0 + row as f32 * (cell_h + 4.0),
                    cell_w,
                    cell_h,
                );
                let active = ((mask >> ch) & 1) != 0;
                let (c_clk, _) = proq_button(
                    ui,
                    true,
                    &format!("eq_spk_{ch}"),
                    cr,
                    active,
                    Some(if active {
                        Color::rgba(46, 52, 68, 230)
                    } else {
                        Color::rgba(24, 23, 31, 220)
                    }),
                    pop_r,
                );
                draw_text_centered(
                    ui,
                    true,
                    fonts.semibold,
                    8.5,
                    cr,
                    lbl,
                    if active { ACCENT_CYAN } else { TEXT_DIM },
                    pop_r,
                );
                if c_clk {
                    mask ^= 1 << ch;
                    self.commit_instant(params, band_param(b, BandField::SpeakerMask), mask as f32);
                }
            }
            ui.end_popup();
        }
    }

    #[allow(dead_code)]
    fn _unused_widget_id_check(_id: WidgetId) {}
}
