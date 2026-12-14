use o3crust::gui::ParamHost;
use o3crust::imgui::draw_list::DrawCmd;
use o3crust::imgui::layout::Rect;
use o3crust::imgui::widgets::{EditorKey, ImContext, widget_id};
use o3crust::svg::raster::Color;

use crate::params::{
    AUTO_GAIN_PARAM, BYPASS_PARAM, BandField, CHARACTER_MODE_PARAM, CHARACTER_MODE_VARIANTS,
    GAIN_Q_INTERACTION_PARAM, LINEAR_PHASE_RES_VARIANTS, LP_RESOLUTION_PARAM, MAX_ACTIVE_BANDS,
    MONO_PARAM, OUTPUT_GAIN_PARAM, PHASE_INVERT_PARAM, PROCESSING_MODE_PARAM,
    PROCESSING_MODE_VARIANTS, band_param,
};
use crate::shared::{CollisionSummary, UiPreferences};

use super::sprites::sprites;
use super::theme::{
    ACCENT_CYAN, ACCENT_GOLD, ACCENT_RED, BORDER_POPUP, FontSet, SURFACE_CONTROL, SURFACE_POPUP,
    TEXT_DIM, TEXT_MUTED, TEXT_PRIMARY, draw_character_icon, draw_collision_icon,
    draw_freeze_icon, draw_peak_grab_icon, draw_phase_invert_icon, draw_power_icon, draw_text,
    draw_text_centered, draw_text_right, proq_button, proq_knob, push_cmd,
};
use super::{
    ANALYZER_RANGE_DB, ANALYZER_SPEED_DB_S, ANALYZER_TILT_OPTS, BOTTOM_BAR_H, EqEditor,
};

impl EqEditor {
    pub(crate) fn draw_right_meter(&self, ui: &mut ImContext, fonts: FontSet, w: f32, h: f32) {
        let clip = ui.layout.current_clip();
        let mr = Self::meter_rect_for(w, h);
        push_cmd(
            ui,
            false,
            DrawCmd::Line {
                x0: mr.x - 1.0,
                y0: super::TOP_BAR_H,
                x1: mr.x - 1.0,
                y1: h - 8.0,
                thickness: 1.0,
                color: Color::rgba(255, 255, 255, 10),
                clip,
            },
        );

        let l_pk = self.meter_snapshot.left_peak_db();
        let r_pk = self.meter_snapshot.right_peak_db();
        let l_hold = self.meter_snapshot.left_hold_db();
        let r_hold = self.meter_snapshot.right_hold_db();
        let max_pk = l_pk.max(r_pk);
        let pk_lbl = if max_pk <= -90.0 || !max_pk.is_finite() {
            "-INF".to_string()
        } else {
            format!("{:.0}", max_pk)
        };
        let pk_col = if max_pk >= -0.5 { ACCENT_RED } else { TEXT_DIM };
        draw_text_right(
            ui,
            false,
            fonts.regular,
            7.5,
            w - 2.0,
            mr.y + 1.0,
            &pk_lbl,
            pk_col,
            clip,
        );

        let bar_top = mr.y + 15.0;
        let bar_h = (h - 14.0 - bar_top).max(12.0);
        let bar_w = 2.5_f32;
        let lx = mr.x + 1.5;
        let rx = lx + bar_w + 1.5;

        let to_frac = |db: f32| -> f32 {
            if !db.is_finite() {
                0.0
            } else {
                ((db + 60.0) / 60.0).clamp(0.0, 1.0)
            }
        };

        for (bx, pk, hold) in [(lx, l_pk, l_hold), (rx, r_pk, r_hold)] {
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: Rect::new(bx, bar_top, bar_w, bar_h),
                    radius: 1.0,
                    color: Color::rgba(32, 31, 40, 255),
                    clip,
                },
            );
            let frac = to_frac(pk);
            if frac > 0.005 {
                let fh = bar_h * frac;
                let fy = bar_top + bar_h - fh;
                let col = if pk >= -0.5 {
                    Color::rgba(176, 62, 62, 225)
                } else if pk >= -6.0 {
                    Color::rgba(196, 152, 54, 220)
                } else {
                    Color::rgba(60, 148, 92, 210)
                };
                push_cmd(
                    ui,
                    false,
                    DrawCmd::FilledRoundedRect {
                        rect: Rect::new(bx, fy, bar_w, fh),
                        radius: 1.0,
                        color: col,
                        clip,
                    },
                );
            }
            let hold_f = to_frac(hold);
            if hold_f > 0.01 {
                let hy = bar_top + bar_h - bar_h * hold_f;
                push_cmd(
                    ui,
                    false,
                    DrawCmd::FilledRoundedRect {
                        rect: Rect::new(bx, hy, bar_w, 1.5),
                        radius: 0.5,
                        color: if hold >= -0.5 { ACCENT_RED } else { TEXT_PRIMARY },
                        clip,
                    },
                );
            }
        }
    }

    pub(crate) fn draw_bottom_bar(
        &mut self,
        ui: &mut ImContext,
        params: &dyn ParamHost,
        fonts: FontSet,
        w: f32,
        h: f32,
        summary: &CollisionSummary,
    ) {
        let clip = ui.layout.current_clip();
        let bar_y = (h - BOTTOM_BAR_H).max(100.0);

        let tray = Self::bottom_tray_rect_for(w, h);
        push_cmd(
            ui,
            false,
            DrawCmd::Image {
                rect: Rect::new(tray.x, tray.y - 4.0, tray.w, tray.h + 5.0),
                image: sprites().bottom_console.clone(),
                clip,
            },
        );

        // 1. Borderless Add Band / Band Count (+ N/24)
        let add_r = Self::add_band_rect_for(w, h);
        let (add_clicked, _) = proq_button(ui, false, "eq_add_band", add_r, false, Some(Color::rgba(0, 0, 0, 0)), clip);
        draw_text_centered(
            ui,
            false,
            fonts.semibold,
            10.0,
            add_r,
            &format!("+ {}/{}", self.active_band_indices.len(), MAX_ACTIVE_BANDS),
            TEXT_MUTED,
            clip,
        );
        if add_clicked {
            let _ = self.add_band(params);
        }
        if self.tooltips_enabled {
            ui.tooltip("eq_add_tip", add_r, "Add EQ Band");
        }

        // 2. Global Processing Mode selector (Zero Latency | Natural Phase | Linear Phase)
        let inst_r = Self::instance_btn_rect_for(w, h);
        let mode_idx = (self.plain_param(params, PROCESSING_MODE_PARAM).round() as usize)
            .min(PROCESSING_MODE_VARIANTS.len() - 1);
        let lp_res_idx = (self.plain_param(params, LP_RESOLUTION_PARAM).round() as usize)
            .min(LINEAR_PHASE_RES_VARIANTS.len() - 1);
        let any_dyn_or_spectral = self.active_band_indices.iter().any(|&b| {
            self.plain_param(params, band_param(b, BandField::Enabled)) >= 0.5
                && self.plain_param(params, band_param(b, BandField::DynEnabled)) >= 0.5
        });
        let any_linear_band = mode_idx == 2
            || self.active_band_indices.iter().any(|&b| {
                self.plain_param(params, band_param(b, BandField::Enabled)) >= 0.5
                    && (self.plain_param(params, band_param(b, BandField::Phase)).round() as usize == 1
                        || (self.plain_param(params, band_param(b, BandField::DynEnabled)) >= 0.5
                            && self.plain_param(params, band_param(b, BandField::SpectralEnabled)) >= 0.5))
            });
        let eff_res_idx = if any_dyn_or_spectral { lp_res_idx.min(2) } else { lp_res_idx };
        let mode_lbl_owned;
        let mode_lbl = if mode_idx == 2 {
            mode_lbl_owned = format!("Linear · {}", LINEAR_PHASE_RES_VARIANTS[eff_res_idx]);
            mode_lbl_owned.as_str()
        } else {
            PROCESSING_MODE_VARIANTS[mode_idx]
        };
        let mode_r = Self::proc_mode_btn_rect_for(w, h);
        let mode_open = ui.is_popup_open("eq_proc_mode_popup");
        let (mode_clicked, _) = proq_button(
            ui,
            false,
            "eq_bar_proc_mode",
            mode_r,
            mode_open,
            Some(Color::rgba(0, 0, 0, 0)),
            clip,
        );
        let mode_col = if mode_open {
            ACCENT_GOLD
        } else if mode_idx == 2 {
            ACCENT_CYAN
        } else {
            TEXT_PRIMARY
        };
        draw_text_centered(
            ui,
            false,
            fonts.regular,
            10.0,
            mode_r,
            mode_lbl,
            mode_col,
            clip,
        );
        let any_spectral = mode_idx != 2
            && self.active_band_indices.iter().any(|&b| {
                let dyn_on = self.plain_param(params, band_param(b, BandField::DynEnabled)) >= 0.5;
                let spc_on =
                    self.plain_param(params, band_param(b, BandField::SpectralEnabled)) >= 0.5;
                let shp = self.plain_param(params, band_param(b, BandField::Shape)).round() as usize;
                dyn_on && spc_on && matches!(shp, 0 | 1 | 2 | 7 | 8)
            });
        if any_spectral {
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: Rect::new(mode_r.right() - 7.0, mode_r.y + 7.5, 5.0, 5.0),
                    radius: 2.5,
                    color: ACCENT_CYAN,
                    clip,
                },
            );
        }
        if mode_clicked {
            self.output_popover_open = false;
            ui.close_popup("eq_analyzer_popup");
            ui.close_popup("eq_char_mode_popup");
            ui.close_popup("eq_midi_popup");
            if mode_open {
                ui.close_popup("eq_proc_mode_popup");
            } else {
                ui.open_popup("eq_proc_mode_popup");
            }
        }
        if self.tooltips_enabled && !ui.is_popup_open("eq_proc_mode_popup") {
            ui.tooltip("eq_proc_mode_tip", mode_r, "Processing Mode");
        }

        // 3. Borderless Center Instance Label inside Trapezoid Cradle
        let (inst_clicked, _) = proq_button(
            ui,
            false,
            "eq_bar_instance",
            inst_r,
            self.instance_view_open,
            Some(Color::rgba(0, 0, 0, 0)),
            clip,
        );
        let inst_name = self.instance_shared.name();
        draw_text_centered(
            ui,
            false,
            fonts.semibold,
            10.0,
            inst_r,
            &inst_name,
            if self.instance_view_open { ACCENT_GOLD } else { TEXT_PRIMARY },
            clip,
        );
        if summary.count > 0 {
            let (name_w, _) = ui.fonts.measure_text(&inst_name, fonts.semibold, 10.0);
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: Rect::new(
                        inst_r.x + (inst_r.w + name_w) * 0.5 + 6.0,
                        inst_r.y + 8.0,
                        4.0,
                        4.0,
                    ),
                    radius: 2.0,
                    color: ACCENT_RED,
                    clip,
                },
            );
        }
        if inst_clicked {
            self.instance_view_open = !self.instance_view_open;
        }

        // 4. Analyzer Popover Trigger
        let ana_r = Self::analyzer_btn_rect_for(w, h);
        let ana_open = ui.is_popup_open("eq_analyzer_popup");
        let (ana_clicked, _) = proq_button(
            ui,
            false,
            "eq_bar_analyzer",
            ana_r,
            ana_open,
            Some(Color::rgba(0, 0, 0, 0)),
            clip,
        );
        let mode_str = match (self.show_pre, self.show_post, self.show_sidechain) {
            (true, true, true) => "Pre+Post+SC",
            (true, true, false) => "Pre+Post",
            (true, false, _) => "Pre",
            (false, true, _) => "Post",
            _ => "Off",
        };
        let prefix = "Analyzer: ";
        let suffix = if self.spectrum_cfg.freeze {
            format!("{mode_str} *")
        } else {
            mode_str.to_string()
        };
        let (pw, _) = ui.fonts.measure_text(prefix, fonts.regular, 10.0);
        let (sw, _) = ui.fonts.measure_text(&suffix, fonts.regular, 10.0);
        let tx = ana_r.x + (ana_r.w - (pw + sw)) * 0.5;
        let ty = ana_r.y + (ana_r.h - 12.0) * 0.5;
        draw_text(ui, false, fonts.regular, 10.0, tx, ty, prefix, TEXT_MUTED, clip);
        draw_text(
            ui,
            false,
            fonts.regular,
            10.0,
            tx + pw,
            ty,
            &suffix,
            if ana_open || self.spectrum_cfg.freeze { ACCENT_GOLD } else { TEXT_PRIMARY },
            clip,
        );
        if ana_clicked {
            self.output_popover_open = false;
            ui.close_popup("eq_proc_mode_popup");
            ui.close_popup("eq_char_mode_popup");
            ui.close_popup("eq_midi_popup");
            if ana_open {
                ui.close_popup("eq_analyzer_popup");
            } else {
                ui.open_popup("eq_analyzer_popup");
            }
        }

        // Character Mode button (Clean | Subtle | Warm)
        let char_idx = (self.plain_param(params, CHARACTER_MODE_PARAM).round() as usize)
            .min(CHARACTER_MODE_VARIANTS.len() - 1);
        let char_r = Self::char_mode_btn_rect_for(w, h);
        let char_open = ui.is_popup_open("eq_char_mode_popup");
        let out_r = Self::output_btn_rect_for(w, h);
        if char_r.right() < out_r.x - 22.0 {
            if char_idx > 0 {
                push_cmd(
                    ui,
                    false,
                    DrawCmd::FilledRoundedRect {
                        rect: Rect::new(char_r.x + 3.0, tray.y + 1.5, 14.0, 2.0),
                        radius: 1.0,
                        color: if char_idx == 2 {
                            Color::rgba(255, 148, 56, 235)
                        } else {
                            ACCENT_GOLD
                        },
                        clip,
                    },
                );
            }
            let (char_clicked, _) = proq_button(
                ui,
                false,
                "eq_bar_char_mode",
                char_r,
                char_open || char_idx > 0,
                Some(Color::rgba(0, 0, 0, 0)),
                clip,
            );
            draw_character_icon(ui, false, char_r, char_idx, clip);
            if char_clicked {
                self.output_popover_open = false;
                ui.close_popup("eq_proc_mode_popup");
                ui.close_popup("eq_analyzer_popup");
                ui.close_popup("eq_midi_popup");
                if char_open {
                    ui.close_popup("eq_char_mode_popup");
                } else {
                    ui.open_popup("eq_char_mode_popup");
                }
            }
            if self.tooltips_enabled && !ui.is_popup_open("eq_char_mode_popup") {
                ui.tooltip(
                    "eq_char_mode_tip",
                    char_r,
                    &format!("Character: {}", CHARACTER_MODE_VARIANTS[char_idx]),
                );
            }
        }

        // Compact LED status icons (Bypass + warm-amber top-rim LED accent) between Character & Output
        let bypassed = self.plain_param(params, BYPASS_PARAM) >= 0.5;
        let led_r = Rect::new(out_r.x - 24.0, bar_y + 5.0, 18.0, 18.0);
        if led_r.right() < out_r.x {
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: Rect::new(led_r.x + 2.0, tray.y + 1.5, 14.0, 2.0),
                    radius: 1.0,
                    color: if bypassed { ACCENT_RED } else { ACCENT_GOLD },
                    clip,
                },
            );
            let (byp_led_clicked, _) = proq_button(ui, false, "eq_bar_bypass_led", led_r, bypassed, Some(Color::rgba(0, 0, 0, 0)), clip);
            let icon_r = Rect::new(led_r.x + 2.0, led_r.y + 2.0, 14.0, 14.0);
            draw_power_icon(ui, false, icon_r, if bypassed { ACCENT_RED } else { TEXT_MUTED }, clip);
            if byp_led_clicked {
                self.commit_instant(params, BYPASS_PARAM, if bypassed { 0.0 } else { 1.0 });
            }
        }

        // 5. Output Dome Trigger + subtle pale silver-white top-rim highlight bar
        push_cmd(
            ui,
            false,
            DrawCmd::FilledRoundedRect {
                rect: Rect::new(out_r.x + out_r.w * 0.42, tray.y + 1.5, 22.0, 1.5),
                radius: 0.75,
                color: Color::rgba(180, 184, 202, 165),
                clip,
            },
        );
        let (out_clicked, _) = proq_button(
            ui,
            false,
            "eq_bar_output",
            out_r,
            self.output_popover_open,
            Some(Color::rgba(0, 0, 0, 0)),
            clip,
        );
        let out_gain = self.plain_param(params, OUTPUT_GAIN_PARAM);
        let out_lbl = if bypassed {
            "Bypassed".to_string()
        } else if out_gain.abs() < 0.05 {
            "100%  0.0 dB".to_string()
        } else {
            format!("100%  {:+.1} dB", out_gain)
        };
        draw_text_centered(
            ui,
            false,
            fonts.regular,
            10.0,
            out_r,
            &out_lbl,
            if bypassed { ACCENT_RED } else if self.output_popover_open { ACCENT_GOLD } else { TEXT_PRIMARY },
            clip,
        );
        if out_clicked {
            ui.close_popup("eq_analyzer_popup");
            ui.close_popup("eq_proc_mode_popup");
            ui.close_popup("eq_char_mode_popup");
            ui.close_popup("eq_midi_popup");
            self.output_popover_open = !self.output_popover_open;
        }

        // 6. MIDI Learn Trigger & Popover
        let midi_r = Self::midi_btn_rect_for(w, h);
        let midi_open = ui.is_popup_open("eq_midi_popup");
        let midi_bindings: Vec<(u8, u8, String)> = self
            .shared_state
            .lock()
            .map(|st| {
                st.control()
                    .bindings()
                    .iter()
                    .map(|b| (b.control.channel + 1, b.control.cc, b.param_id.clone()))
                    .collect()
            })
            .unwrap_or_default();
        if self.midi_armed_param_id.as_ref().is_some_and(|armed| {
            midi_bindings.iter().any(|(_, _, pid)| pid == armed)
        }) {
            self.midi_armed_param_id = None;
        }
        let (midi_clicked, _) = proq_button(
            ui,
            false,
            "eq_bar_midi",
            midi_r,
            midi_open || self.midi_learn_active,
            Some(Color::rgba(0, 0, 0, 0)),
            clip,
        );
        draw_text_centered(
            ui,
            false,
            fonts.semibold,
            8.5,
            midi_r,
            "MIDI",
            if self.midi_learn_active || midi_open {
                ACCENT_CYAN
            } else if !midi_bindings.is_empty() {
                ACCENT_GOLD
            } else {
                TEXT_DIM
            },
            clip,
        );
        if !midi_bindings.is_empty() {
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: Rect::new(midi_r.x + 7.0, tray.y + 1.5, 9.0, 2.0),
                    radius: 1.0,
                    color: if self.midi_learn_active { ACCENT_CYAN } else { ACCENT_GOLD },
                    clip,
                },
            );
        }
        if midi_clicked {
            self.output_popover_open = false;
            ui.close_popup("eq_analyzer_popup");
            ui.close_popup("eq_proc_mode_popup");
            ui.close_popup("eq_char_mode_popup");
            if midi_open {
                ui.close_popup("eq_midi_popup");
            } else {
                ui.open_popup("eq_midi_popup");
            }
        }
        if self.tooltips_enabled && !midi_open {
            ui.tooltip("eq_midi_tip", midi_r, "MIDI Learn & CC Mappings");
        }

        let shown_bindings = midi_bindings.len().min(4);
        let midi_pop_h = (98.0 + shown_bindings as f32 * 18.0).clamp(98.0, 180.0);
        if let Some(pop_r) = ui.begin_popup_sized("eq_midi_popup", midi_r, 212.0, midi_pop_h) {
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
            draw_text(
                ui,
                true,
                fonts.semibold,
                10.5,
                pop_r.x + 10.0,
                pop_r.y + 8.0,
                "MIDI Learn",
                TEXT_PRIMARY,
                pop_r,
            );
            draw_text_right(
                ui,
                true,
                fonts.regular,
                9.5,
                pop_r.right() - 10.0,
                pop_r.y + 9.0,
                &format!("{} mapped", midi_bindings.len()),
                if midi_bindings.is_empty() { TEXT_DIM } else { ACCENT_GOLD },
                pop_r,
            );

            let learn_btn_r = Rect::new(pop_r.x + 8.0, pop_r.y + 28.0, pop_r.w - 16.0, 22.0);
            let (learn_clicked, _) = proq_button(
                ui,
                true,
                "eq_midi_learn_toggle",
                learn_btn_r,
                self.midi_learn_active,
                None,
                pop_r,
            );
            draw_text_centered(
                ui,
                true,
                fonts.semibold,
                10.0,
                learn_btn_r,
                if self.midi_learn_active {
                    "MIDI Learn: Active"
                } else {
                    "Enable MIDI Learn"
                },
                if self.midi_learn_active { ACCENT_CYAN } else { TEXT_PRIMARY },
                pop_r,
            );
            if learn_clicked {
                self.midi_learn_active = !self.midi_learn_active;
                if !self.midi_learn_active {
                    self.midi_armed_param_id = None;
                    if let Ok(mut st) = self.shared_state.lock() {
                        st.control_mut().cancel_learn();
                    }
                }
            }

            let status_txt = if let Some(armed) = &self.midi_armed_param_id {
                format!("Armed: {armed}")
            } else if self.midi_learn_active {
                "Click any HUD knob to arm".to_string()
            } else {
                "Send MIDI CC to control mapped knobs".to_string()
            };
            draw_text(
                ui,
                true,
                fonts.regular,
                9.0,
                pop_r.x + 10.0,
                pop_r.y + 54.0,
                &status_txt,
                if self.midi_armed_param_id.is_some() {
                    ACCENT_CYAN
                } else {
                    TEXT_MUTED
                },
                pop_r,
            );

            for (row, (ch, cc, pid)) in midi_bindings.iter().take(4).enumerate() {
                let ry = pop_r.y + 72.0 + row as f32 * 18.0;
                draw_text(
                    ui,
                    true,
                    fonts.regular,
                    9.0,
                    pop_r.x + 10.0,
                    ry,
                    &format!("Ch{ch} CC{cc} -> {pid}"),
                    TEXT_PRIMARY,
                    pop_r,
                );
            }

            let clr_r = Rect::new(pop_r.x + 8.0, pop_r.bottom() - 26.0, pop_r.w - 16.0, 20.0);
            let (clr_clicked, _) = proq_button(
                ui,
                true,
                "eq_midi_clear_all",
                clr_r,
                false,
                None,
                pop_r,
            );
            draw_text_centered(
                ui,
                true,
                fonts.regular,
                9.5,
                clr_r,
                "Clear All Mappings",
                if midi_bindings.is_empty() { TEXT_DIM } else { TEXT_PRIMARY },
                pop_r,
            );
            if clr_clicked && !midi_bindings.is_empty() {
                if let Ok(mut st) = self.shared_state.lock() {
                    st.control_mut().clear_all();
                }
            }
            ui.end_popup();
        }

        // Floating Character Mode Popup (Clean | Subtle | Warm)
        if let Some(pop_r) = ui.begin_popup_sized("eq_char_mode_popup", char_r, 98.0, 84.0) {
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
            for (idx, &label) in CHARACTER_MODE_VARIANTS.iter().enumerate() {
                let ir = Rect::new(
                    pop_r.x + 4.0,
                    pop_r.y + 6.0 + idx as f32 * 24.0,
                    pop_r.w - 8.0,
                    22.0,
                );
                let is_cur = idx == char_idx;
                let (clicked, _) = proq_button(
                    ui,
                    true,
                    &format!("eq_cmode_{idx}"),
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
                            color: if idx == 2 {
                                Color::rgba(255, 148, 56, 255)
                            } else {
                                ACCENT_GOLD
                            },
                            clip: pop_r,
                        },
                    );
                }
                draw_text(
                    ui,
                    true,
                    fonts.regular,
                    11.0,
                    ir.x + 16.0,
                    ir.y + 4.0,
                    label,
                    if is_cur { ACCENT_GOLD } else { TEXT_PRIMARY },
                    pop_r,
                );
                if clicked {
                    self.commit_instant(params, CHARACTER_MODE_PARAM, idx as f32);
                    ui.close_popup("eq_char_mode_popup");
                }
            }
            ui.end_popup();
        }

        // Floating Processing Mode + Linear Phase Resolution Popup
        let pop_w = if any_linear_band { 152.0 } else { 124.0 };
        let pop_h = if any_linear_band { 222.0 } else { 84.0 };
        if let Some(pop_r) = ui.begin_popup_sized("eq_proc_mode_popup", mode_r, pop_w, pop_h) {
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
            for (idx, &label) in PROCESSING_MODE_VARIANTS.iter().enumerate() {
                let ir = Rect::new(
                    pop_r.x + 4.0,
                    pop_r.y + 6.0 + idx as f32 * 24.0,
                    pop_r.w - 8.0,
                    22.0,
                );
                let is_cur = idx == mode_idx;
                let (clicked, _) = proq_button(
                    ui,
                    true,
                    &format!("eq_pmode_{idx}"),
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
                    11.0,
                    ir.x + 16.0,
                    ir.y + 4.0,
                    label,
                    if is_cur { ACCENT_GOLD } else { TEXT_PRIMARY },
                    pop_r,
                );
                if clicked {
                    self.commit_instant(params, PROCESSING_MODE_PARAM, idx as f32);
                    if !any_linear_band && idx != 2 {
                        ui.close_popup("eq_proc_mode_popup");
                    }
                }
            }
            if any_linear_band {
                let div_y = pop_r.y + 82.0;
                push_cmd(
                    ui,
                    true,
                    DrawCmd::Line {
                        x0: pop_r.x + 8.0,
                        y0: div_y,
                        x1: pop_r.right() - 8.0,
                        y1: div_y,
                        thickness: 1.0,
                        color: Color::rgba(60, 59, 74, 180),
                        clip: pop_r,
                    },
                );
                draw_text(
                    ui,
                    true,
                    fonts.semibold,
                    8.5,
                    pop_r.x + 12.0,
                    div_y + 5.0,
                    "LINEAR RESOLUTION",
                    TEXT_MUTED,
                    pop_r,
                );
                for (r_idx, &r_lbl) in LINEAR_PHASE_RES_VARIANTS.iter().enumerate() {
                    let disabled = any_dyn_or_spectral && r_idx > 2;
                    let ir = Rect::new(
                        pop_r.x + 4.0,
                        div_y + 18.0 + r_idx as f32 * 23.0,
                        pop_r.w - 8.0,
                        21.0,
                    );
                    let is_cur = r_idx == eff_res_idx;
                    let (r_clicked, _) = proq_button(
                        ui,
                        true,
                        &format!("eq_lpres_{r_idx}"),
                        ir,
                        is_cur && !disabled,
                        None,
                        pop_r,
                    );
                    if is_cur && !disabled {
                        push_cmd(
                            ui,
                            true,
                            DrawCmd::FilledRoundedRect {
                                rect: Rect::new(ir.x + 6.0, ir.y + 8.0, 5.0, 5.0),
                                radius: 2.5,
                                color: ACCENT_CYAN,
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
                        ir.y + 3.5,
                        r_lbl,
                        if disabled {
                            TEXT_DIM
                        } else if is_cur {
                            ACCENT_CYAN
                        } else {
                            TEXT_PRIMARY
                        },
                        pop_r,
                    );
                    if r_clicked && !disabled {
                        self.commit_instant(params, LP_RESOLUTION_PARAM, r_idx as f32);
                        ui.close_popup("eq_proc_mode_popup");
                    }
                }
            }
            ui.end_popup();
        }

        // Floating Analyzer Popover (Screenshot 4)
        if let Some(pop_r) = ui.begin_popup_sized("eq_analyzer_popup", ana_r, 196.0, 202.0) {
            push_cmd(
                ui,
                true,
                DrawCmd::FilledRoundedRect {
                    rect: pop_r,
                    radius: 7.0,
                    color: SURFACE_POPUP,
                    clip: pop_r,
                },
            );
            push_cmd(
                ui,
                true,
                DrawCmd::StrokedRoundedRect {
                    rect: pop_r,
                    radius: 7.0,
                    thickness: 1.0,
                    color: BORDER_POPUP,
                    clip: pop_r,
                },
            );

            let seg_r = Rect::new(pop_r.x + 10.0, pop_r.y + 10.0, pop_r.w - 20.0, 22.0);
            push_cmd(
                ui,
                true,
                DrawCmd::FilledRoundedRect {
                    rect: seg_r,
                    radius: 4.0,
                    color: Color::rgba(28, 27, 36, 255),
                    clip: pop_r,
                },
            );
            let tw = seg_r.w / 3.0;
            let pre_r = Rect::new(seg_r.x, seg_r.y, tw, seg_r.h);
            let post_r = Rect::new(pre_r.right(), seg_r.y, tw, seg_r.h);
            let sc_r = Rect::new(post_r.right(), seg_r.y, tw, seg_r.h);
            for (idx, (id_s, r, lbl, active, acc)) in [
                ("eq_ana_pre", pre_r, "Pre", self.show_pre, ACCENT_GOLD),
                ("eq_ana_post", post_r, "Post", self.show_post, ACCENT_GOLD),
                ("eq_ana_sc", sc_r, "SC", self.show_sidechain, ACCENT_CYAN),
            ]
            .iter()
            .enumerate()
            {
                let (clicked, _) = proq_button(
                    ui,
                    true,
                    id_s,
                    *r,
                    *active,
                    Some(if *active {
                        Color::rgba(44, 42, 54, 255)
                    } else {
                        Color::rgba(0, 0, 0, 0)
                    }),
                    pop_r,
                );
                if *active {
                    push_cmd(
                        ui,
                        true,
                        DrawCmd::FilledRoundedRect {
                            rect: Rect::new(r.x + 2.0, r.y + 4.0, 2.5, r.h - 8.0),
                            radius: 1.0,
                            color: *acc,
                            clip: pop_r,
                        },
                    );
                }
                if idx > 0 {
                    push_cmd(
                        ui,
                        true,
                        DrawCmd::Line {
                            x0: r.x,
                            y0: r.y + 2.0,
                            x1: r.x,
                            y1: r.bottom() - 2.0,
                            thickness: 1.0,
                            color: Color::rgba(56, 55, 70, 175),
                            clip: pop_r,
                        },
                    );
                }
                draw_text_centered(
                    ui,
                    true,
                    fonts.semibold,
                    10.5,
                    *r,
                    lbl,
                    if *active { TEXT_PRIMARY } else { TEXT_MUTED },
                    pop_r,
                );
                if clicked {
                    match idx {
                        0 => self.show_pre = !self.show_pre,
                        1 => self.show_post = !self.show_post,
                        _ => self.show_sidechain = !self.show_sidechain,
                    }
                }
            }
            push_cmd(
                ui,
                true,
                DrawCmd::StrokedRoundedRect {
                    rect: seg_r,
                    radius: 4.0,
                    thickness: 1.0,
                    color: Color::rgba(56, 55, 70, 200),
                    clip: pop_r,
                },
            );
            // Tiny 'v' chevron on right edge of SC tab
            let vx = seg_r.right() - 8.5;
            let vy = seg_r.y + seg_r.h * 0.5;
            push_cmd(
                ui,
                true,
                DrawCmd::Polyline {
                    points: vec![(vx - 2.5, vy - 1.5), (vx, vy + 1.5), (vx + 2.5, vy - 1.5)],
                    thickness: 1.1,
                    color: TEXT_MUTED,
                    clip: pop_r,
                },
            );

            let rng_val = format!("{:.0} dB", ANALYZER_RANGE_DB[self.analyzer_range_idx]);
            let spd_val = ["Slow", "Medium", "Fast"][self.analyzer_speed_idx];
            let tilt_val = format!("{:.1} dB/oct", ANALYZER_TILT_OPTS[self.analyzer_tilt_idx]);

            for (idx, (k, v)) in [
                ("Range:", rng_val.as_str()),
                ("Resolution:", "High"),
                ("Speed:", spd_val),
                ("Tilt:", tilt_val.as_str()),
            ]
            .iter()
            .enumerate()
            {
                let ry = pop_r.y + 40.0 + idx as f32 * 22.0;
                let row_r = Rect::new(pop_r.x + 10.0, ry, pop_r.w - 20.0, 20.0);
                let (clicked, _) = proq_button(ui, true, &format!("eq_ana_row_{idx}"), row_r, false, Some(Color::rgba(0, 0, 0, 0)), pop_r);
                draw_text(ui, true, fonts.regular, 10.0, row_r.x + 2.0, ry + 3.0, *k, TEXT_MUTED, pop_r);
                let (vw, _) = ui.fonts.measure_text(v, fonts.semibold, 10.0);
                draw_text(ui, true, fonts.semibold, 10.0, pop_r.x + pop_r.w * 0.74 - vw * 0.5, ry + 3.0, *v, TEXT_PRIMARY, pop_r);
                if clicked {
                    match idx {
                        0 => self.analyzer_range_idx = (self.analyzer_range_idx + 1) % ANALYZER_RANGE_DB.len(),
                        2 => self.analyzer_speed_idx = (self.analyzer_speed_idx + 1) % ANALYZER_SPEED_DB_S.len(),
                        3 => self.analyzer_tilt_idx = (self.analyzer_tilt_idx + 1) % ANALYZER_TILT_OPTS.len(),
                        _ => {}
                    }
                }
            }

            let by = pop_r.bottom() - 60.0;
            let coll_r = Rect::new(pop_r.x + 10.0, by, 34.0, 22.0);
            let grab_r = Rect::new(coll_r.right() + 5.0, by, 34.0, 22.0);
            let frz_r = Rect::new(grab_r.right() + 5.0, by, pop_r.right() - grab_r.right() - 15.0, 22.0);

            let (coll_clicked, _) = proq_button(
                ui,
                true,
                "eq_ana_coll",
                coll_r,
                self.show_collisions,
                Some(if self.show_collisions {
                    Color::rgba(68, 42, 84, 255)
                } else {
                    SURFACE_CONTROL
                }),
                pop_r,
            );
            push_cmd(
                ui,
                true,
                DrawCmd::StrokedRoundedRect {
                    rect: coll_r,
                    radius: 4.0,
                    thickness: 1.0,
                    color: Color::rgba(56, 55, 70, 170),
                    clip: pop_r,
                },
            );
            draw_collision_icon(
                ui,
                true,
                coll_r,
                if self.show_collisions { ACCENT_RED } else { TEXT_MUTED },
                pop_r,
            );
            if coll_clicked {
                self.show_collisions = !self.show_collisions;
            }

            let (grab_clicked, _) = proq_button(ui, true, "eq_ana_grab", grab_r, self.peak_grab_mode, None, pop_r);
            push_cmd(
                ui,
                true,
                DrawCmd::StrokedRoundedRect {
                    rect: grab_r,
                    radius: 4.0,
                    thickness: 1.0,
                    color: Color::rgba(56, 55, 70, 170),
                    clip: pop_r,
                },
            );
            draw_peak_grab_icon(
                ui,
                true,
                grab_r,
                if self.peak_grab_mode { ACCENT_GOLD } else { TEXT_MUTED },
                pop_r,
            );
            if grab_clicked {
                self.peak_grab_mode = !self.peak_grab_mode;
                if self.peak_grab_mode {
                    self.eq_sketch_mode = false;
                }
            }

            let (frz_clicked, _) = proq_button(
                ui,
                true,
                "eq_ana_freeze",
                frz_r,
                self.spectrum_cfg.freeze,
                Some(if self.spectrum_cfg.freeze {
                    Color::rgba(34, 52, 66, 255)
                } else {
                    SURFACE_CONTROL
                }),
                pop_r,
            );
            push_cmd(
                ui,
                true,
                DrawCmd::StrokedRoundedRect {
                    rect: frz_r,
                    radius: 4.0,
                    thickness: 1.0,
                    color: Color::rgba(56, 55, 70, 170),
                    clip: pop_r,
                },
            );
            let (frz_tw, _) = ui.fonts.measure_text("Freeze", fonts.semibold, 10.5);
            let frz_group_w = 18.0 + frz_tw;
            let frz_gx = frz_r.x + (frz_r.w - frz_group_w) * 0.5;
            draw_freeze_icon(
                ui,
                true,
                Rect::new(frz_gx, frz_r.y + 3.0, 16.0, 16.0),
                if self.spectrum_cfg.freeze { ACCENT_CYAN } else { TEXT_MUTED },
                pop_r,
            );
            draw_text(
                ui,
                true,
                fonts.semibold,
                10.5,
                frz_gx + 18.0,
                frz_r.y + 4.0,
                "Freeze",
                if self.spectrum_cfg.freeze { ACCENT_CYAN } else { TEXT_PRIMARY },
                pop_r,
            );
            if frz_clicked {
                self.spectrum_cfg.freeze = !self.spectrum_cfg.freeze;
            }

            let match_btn_r = Rect::new(pop_r.x + 10.0, pop_r.bottom() - 32.0, pop_r.w - 20.0, 22.0);
            let (match_clicked, _) = proq_button(
                ui,
                true,
                "eq_ana_eq_match",
                match_btn_r,
                self.eq_match_open,
                Some(SURFACE_CONTROL),
                pop_r,
            );
            push_cmd(
                ui,
                true,
                DrawCmd::StrokedRoundedRect {
                    rect: match_btn_r,
                    radius: 4.0,
                    thickness: 1.0,
                    color: Color::rgba(76, 75, 92, 180),
                    clip: pop_r,
                },
            );
            draw_text_centered(
                ui,
                true,
                fonts.semibold,
                10.5,
                match_btn_r,
                "EQ Match...",
                ACCENT_GOLD,
                pop_r,
            );
            if match_clicked {
                self.eq_match_open = true;
                ui.close_popup("eq_analyzer_popup");
                ui.open_popup("eq_match_popup");
            }

            ui.end_popup();
        }

        // Floating EQ Match Panel (only when Analyzer popup is closed so they never overlap)
        if self.eq_match_open && !ui.is_popup_open("eq_analyzer_popup") {
            if let Some(pop_r) = ui.begin_popup_sized("eq_match_popup", ana_r, 236.0, 182.0) {
                push_cmd(
                    ui,
                    true,
                    DrawCmd::FilledRoundedRect {
                        rect: pop_r,
                        radius: 7.0,
                        color: SURFACE_POPUP,
                        clip: pop_r,
                    },
                );
                push_cmd(
                    ui,
                    true,
                    DrawCmd::StrokedRoundedRect {
                        rect: pop_r,
                        radius: 7.0,
                        thickness: 1.0,
                        color: BORDER_POPUP,
                        clip: pop_r,
                    },
                );
                draw_text(
                    ui,
                    true,
                    fonts.semibold,
                    11.0,
                    pop_r.x + 12.0,
                    pop_r.y + 10.0,
                    "EQ MATCH",
                    ACCENT_GOLD,
                    pop_r,
                );
                draw_text(
                    ui,
                    true,
                    fonts.regular,
                    9.5,
                    pop_r.x + 12.0,
                    pop_r.y + 30.0,
                    &format!("Ref: {}", self.match_ref_label),
                    TEXT_PRIMARY,
                    pop_r,
                );
                let rec_in_r = Rect::new(pop_r.x + 12.0, pop_r.y + 50.0, 102.0, 22.0);
                let rec_ref_r = Rect::new(rec_in_r.right() + 8.0, pop_r.y + 50.0, 102.0, 22.0);
                let (ri_clk, _) = proq_button(
                    ui,
                    true,
                    "eq_match_rec_in",
                    rec_in_r,
                    self.match_recording_input,
                    Some(SURFACE_CONTROL),
                    pop_r,
                );
                draw_text_centered(
                    ui,
                    true,
                    fonts.semibold,
                    9.5,
                    rec_in_r,
                    if self.match_recording_input { "Stop Input" } else { "Rec Input" },
                    if self.match_recording_input { ACCENT_RED } else { TEXT_PRIMARY },
                    pop_r,
                );
                if ri_clk {
                    if !self.match_recording_input {
                        self.match_input_acc.reset();
                    }
                    self.match_recording_input = !self.match_recording_input;
                }
                let (rr_clk, _) = proq_button(
                    ui,
                    true,
                    "eq_match_rec_ref",
                    rec_ref_r,
                    self.match_recording_ref,
                    Some(SURFACE_CONTROL),
                    pop_r,
                );
                draw_text_centered(
                    ui,
                    true,
                    fonts.semibold,
                    9.5,
                    rec_ref_r,
                    if self.match_recording_ref { "Stop Ref" } else { "Rec Ref" },
                    if self.match_recording_ref { ACCENT_CYAN } else { TEXT_PRIMARY },
                    pop_r,
                );
                if rr_clk {
                    if !self.match_recording_ref {
                        self.match_ref_acc.reset();
                    }
                    self.match_recording_ref = !self.match_recording_ref;
                }

                let bands_r = Rect::new(pop_r.x + 12.0, pop_r.y + 82.0, 102.0, 22.0);
                let amt_r = Rect::new(bands_r.right() + 8.0, pop_r.y + 82.0, 102.0, 22.0);
                let (b_clk, _) = proq_button(ui, true, "eq_match_bands", bands_r, false, Some(SURFACE_CONTROL), pop_r);
                draw_text_centered(
                    ui,
                    true,
                    fonts.regular,
                    9.5,
                    bands_r,
                    &format!("Bands: {}", self.match_band_count),
                    TEXT_PRIMARY,
                    pop_r,
                );
                if b_clk {
                    self.match_band_count = match self.match_band_count {
                        4 => 8,
                        8 => 12,
                        12 => 18,
                        _ => 4,
                    };
                }
                let (a_clk, _) = proq_button(ui, true, "eq_match_amt", amt_r, false, Some(SURFACE_CONTROL), pop_r);
                draw_text_centered(
                    ui,
                    true,
                    fonts.regular,
                    9.5,
                    amt_r,
                    &format!("Amount: {:.0}%", self.match_amount * 100.0),
                    TEXT_PRIMARY,
                    pop_r,
                );
                if a_clk {
                    self.match_amount = if self.match_amount >= 0.95 {
                        0.5
                    } else if self.match_amount >= 0.45 {
                        0.75
                    } else {
                        1.0
                    };
                }

                let apply_r = Rect::new(pop_r.x + 12.0, pop_r.bottom() - 34.0, pop_r.w - 24.0, 24.0);
                let (ap_clk, _) = proq_button(
                    ui,
                    true,
                    "eq_match_apply",
                    apply_r,
                    false,
                    Some(Color::rgba(64, 54, 30, 255)),
                    pop_r,
                );
                draw_text_centered(ui, true, fonts.semibold, 10.5, apply_r, "Match", ACCENT_GOLD, pop_r);
                if ap_clk {
                    self.match_recording_input = false;
                    self.match_recording_ref = false;
                    let _ = self.apply_eq_match(params);
                    self.eq_match_open = false;
                    ui.close_popup("eq_match_popup");
                }
                ui.end_popup();
            } else {
                self.eq_match_open = false;
            }
        }
    }

    /// Sculpted teardrop Output Popover (`sprites().output_dome`, Screenshot 5)
    pub(crate) fn draw_output_dome(
        &mut self,
        ui: &mut ImContext,
        params: &dyn ParamHost,
        fonts: FontSet,
        w: f32,
        h: f32,
    ) {
        if !self.output_popover_open {
            return;
        }
        let out_r = Self::output_btn_rect_for(w, h);
        let dome_w = 84.0_f32;
        let dome_h = 118.0_f32;
        let dome_x = (out_r.x + (out_r.w - dome_w) * 0.5).clamp(8.0, (w - dome_w - 8.0).max(8.0));
        let dome_y = (h - BOTTOM_BAR_H - 116.0).max(36.0);
        let dome_r = Rect::new(dome_x, dome_y, dome_w, dome_h);
        let vp = Rect::new(0.0, 0.0, w, h);

        // Dismiss on Escape or click outside both dome and trigger
        if ui.input().keys_pressed.contains(&EditorKey::Escape) {
            self.output_popover_open = false;
            return;
        }
        if ui.input().mouse_just_pressed {
            let mx = ui.input().mouse_x;
            let my = ui.input().mouse_y;
            if !dome_r.contains(mx, my) && !out_r.contains(mx, my) {
                self.output_popover_open = false;
                return;
            }
        }

        // Draw teardrop dome sprite in overlay layer (zero rectangular corners!)
        push_cmd(
            ui,
            true,
            DrawCmd::Image {
                rect: dome_r,
                image: sprites().output_dome.clone(),
                clip: vp,
            },
        );

        // Centered 62px metallic Output Gain knob in the circular dome crest
        let out_wid = widget_id("eq_k_out_gain");
        let mut out_norm = params.get_normalized(OUTPUT_GAIN_PARAM);
        let out_def = self.infos[OUTPUT_GAIN_PARAM].default_normalized();
        let out_plain = self.plain_param(params, OUTPUT_GAIN_PARAM);
        let knob_r = Rect::new(dome_r.x + (dome_r.w - 62.0) * 0.5, dome_r.y + 7.0, 62.0, 62.0);
        let (changed, is_active, typed) = proq_knob(
            ui,
            true,
            fonts,
            "eq_k_out_gain",
            "",
            knob_r,
            &mut out_norm,
            out_def,
            ACCENT_GOLD,
            true,
            None,
            "",
            &mut self.editing_knob,
            &mut self.knob_drag_y,
            OUTPUT_GAIN_PARAM,
            &mut self.knob_edit_buf,
            false,
            out_plain as f64,
            dome_r,
        );
        // Tiny warm gold 12-o'clock dot in dark collar groove + matching indicator dot on dish
        let k_cx = knob_r.x + knob_r.w * 0.5;
        let k_cy = knob_r.y + knob_r.h * 0.5;
        push_cmd(
            ui,
            true,
            DrawCmd::FilledRoundedRect {
                rect: Rect::new(k_cx - 1.3, knob_r.y + 4.0, 2.6, 2.6),
                radius: 1.3,
                color: ACCENT_GOLD,
                clip: dome_r,
            },
        );
        let out_rad = 0.75 * std::f32::consts::PI + out_norm * 1.5 * std::f32::consts::PI;
        let dot_r = (knob_r.w * 0.5 - 6.0) * 0.62;
        push_cmd(
            ui,
            true,
            DrawCmd::FilledRoundedRect {
                rect: Rect::new(
                    k_cx + out_rad.cos() * dot_r - 1.6,
                    k_cy + out_rad.sin() * dot_r - 1.6,
                    3.2,
                    3.2,
                ),
                radius: 1.6,
                color: ACCENT_GOLD,
                clip: dome_r,
            },
        );
        if is_active && self.active_knob != Some((OUTPUT_GAIN_PARAM, out_wid)) {
            params.begin_edit(OUTPUT_GAIN_PARAM);
            self.active_knob = Some((OUTPUT_GAIN_PARAM, out_wid));
        }
        if changed {
            if self.active_knob == Some((OUTPUT_GAIN_PARAM, out_wid)) {
                params.perform_edit(OUTPUT_GAIN_PARAM, out_norm);
            } else {
                params.begin_edit(OUTPUT_GAIN_PARAM);
                params.perform_edit(OUTPUT_GAIN_PARAM, out_norm);
                params.end_edit(OUTPUT_GAIN_PARAM);
                self.record_user_snapshot();
            }
        }
        if let Some((a_idx, a_wid)) = self.active_knob {
            if a_wid == out_wid && (!is_active || ui.input().mouse_just_released) {
                params.end_edit(a_idx);
                self.active_knob = None;
                self.record_user_snapshot();
            }
        }
        if let Some(v) = typed {
            self.commit_instant(params, OUTPUT_GAIN_PARAM, v as f32);
        }

        draw_text_right(
            ui,
            true,
            fonts.regular,
            8.0,
            dome_r.right() - 10.0,
            dome_r.y + 66.0,
            "L/R",
            Color::rgba(148, 152, 170, 225),
            dome_r,
        );

        // Sleek inset bottom 4-icon bar (Ø | A | M | Q)
        let bar_inset = Rect::new(dome_r.x + 10.0, dome_r.bottom() - 28.0, dome_r.w - 20.0, 20.0);
        push_cmd(
            ui,
            true,
            DrawCmd::FilledRoundedRect {
                rect: bar_inset,
                radius: 4.0,
                color: Color::rgba(20, 19, 26, 235),
                clip: dome_r,
            },
        );
        push_cmd(
            ui,
            true,
            DrawCmd::StrokedRoundedRect {
                rect: bar_inset,
                radius: 4.0,
                thickness: 1.0,
                color: Color::rgba(56, 55, 70, 190),
                clip: dome_r,
            },
        );
        let bw = bar_inset.w / 4.0;
        let by = bar_inset.y;
        let inv_r = Rect::new(bar_inset.x, by, bw, bar_inset.h);
        let ag_r = Rect::new(inv_r.right(), by, bw, bar_inset.h);
        let mono_r = Rect::new(ag_r.right(), by, bw, bar_inset.h);
        let gq_r = Rect::new(mono_r.right(), by, bw, bar_inset.h);
        for div_x in [inv_r.right(), ag_r.right(), mono_r.right()] {
            push_cmd(
                ui,
                true,
                DrawCmd::Line {
                    x0: div_x,
                    y0: by + 3.0,
                    x1: div_x,
                    y1: bar_inset.bottom() - 3.0,
                    thickness: 1.0,
                    color: Color::rgba(56, 55, 70, 150),
                    clip: dome_r,
                },
            );
        }

        let inv_on = self.plain_param(params, PHASE_INVERT_PARAM) >= 0.5;
        let (inv_clicked, _) = proq_button(ui, true, "eq_out_invert", inv_r, inv_on, Some(Color::rgba(0, 0, 0, 0)), dome_r);
        draw_phase_invert_icon(ui, true, inv_r, if inv_on { ACCENT_GOLD } else { TEXT_MUTED }, dome_r);
        if inv_clicked {
            self.commit_instant(params, PHASE_INVERT_PARAM, if inv_on { 0.0 } else { 1.0 });
        }

        let ag_on = self.plain_param(params, AUTO_GAIN_PARAM) >= 0.5;
        let (ag_clicked, _) = proq_button(ui, true, "eq_out_autogain", ag_r, ag_on, Some(Color::rgba(0, 0, 0, 0)), dome_r);
        draw_text_centered(
            ui,
            true,
            fonts.semibold,
            10.5,
            ag_r,
            "A",
            if ag_on { ACCENT_GOLD } else { TEXT_MUTED },
            dome_r,
        );
        if ag_clicked {
            self.commit_instant(params, AUTO_GAIN_PARAM, if ag_on { 0.0 } else { 1.0 });
        }

        let mono_on = self.plain_param(params, MONO_PARAM) >= 0.5;
        let (mono_clicked, _) = proq_button(ui, true, "eq_out_mono", mono_r, mono_on, Some(Color::rgba(0, 0, 0, 0)), dome_r);
        draw_text_centered(
            ui,
            true,
            fonts.semibold,
            10.5,
            mono_r,
            "M",
            if mono_on { ACCENT_GOLD } else { TEXT_MUTED },
            dome_r,
        );
        if mono_clicked {
            self.commit_instant(params, MONO_PARAM, if mono_on { 0.0 } else { 1.0 });
        }

        let gq_on = self.plain_param(params, GAIN_Q_INTERACTION_PARAM) >= 0.5;
        let (gq_clicked, _) = proq_button(ui, true, "eq_out_gain_q", gq_r, gq_on, Some(Color::rgba(0, 0, 0, 0)), dome_r);
        draw_text_centered(
            ui,
            true,
            fonts.semibold,
            10.5,
            gq_r,
            "Q",
            if gq_on { ACCENT_GOLD } else { TEXT_MUTED },
            dome_r,
        );
        if gq_clicked {
            let next = !gq_on;
            self.commit_instant(params, GAIN_Q_INTERACTION_PARAM, if next { 1.0 } else { 0.0 });
            UiPreferences::update(|p| p.gain_q_default = next);
        }
    }
}
