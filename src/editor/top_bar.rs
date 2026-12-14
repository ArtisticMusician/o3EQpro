use o3crust::gui::ParamHost;
use o3crust::history::AbSlot;
use o3crust::imgui::draw_list::DrawCmd;
use o3crust::imgui::layout::Rect;
use o3crust::imgui::widgets::{EditorKey, ImContext, widget_id};
use o3crust::svg::raster::Color;

use crate::shared::{CollisionSummary, UiPreferences};

use super::sprites::sprites;
use super::theme::{
    ACCENT_GOLD, ACCENT_RED, BORDER_POPUP, FontSet, SURFACE_CONTROL, SURFACE_POPUP, TEXT_DIM,
    TEXT_MUTED, TEXT_PRIMARY, draw_chevron_icon, draw_close_icon, draw_collision_icon,
    draw_expand_icon, draw_redo_icon, draw_text, draw_text_centered,
    draw_undo_icon, pointer_in, proq_button, push_cmd,
};
use super::{EqEditor, TOP_BAR_H};

impl EqEditor {
    pub(crate) fn draw_top_bar(
        &mut self,
        ui: &mut ImContext,
        params: &dyn ParamHost,
        fonts: FontSet,
        w: f32,
        h: f32,
        summary: &CollisionSummary,
    ) {
        let clip = ui.layout.current_clip();
        let bar_rect = Rect::new(0.0, 0.0, w, TOP_BAR_H);

        let _ = bar_rect;
        push_cmd(
            ui,
            false,
            DrawCmd::Image {
                rect: Rect::new(0.0, 0.0, w, 48.0),
                image: sprites().top_bar_fade.clone(),
                clip: Rect::new(0.0, 0.0, w, 50.0),
            },
        );

        // Concave S-curve sculpted brand wing positioned center-left like Pro-Q 4
        let wing_r = Rect::new(Self::brand_wing_x(w), 0.0, 228.0, TOP_BAR_H + 6.0);
        push_cmd(
            ui,
            false,
            DrawCmd::Image {
                rect: wing_r,
                image: sprites().brand_wing.clone(),
                clip: Rect::new(0.0, 0.0, w, TOP_BAR_H + 10.0),
            },
        );

        let (o3_w, _) = ui.fonts.measure_text("o3", fonts.semibold, 16.0);
        let (dot_w, _) = ui.fonts.measure_text("·", fonts.semibold, 16.0);
        let (eq_w, _) = ui.fonts.measure_text("EQpro", fonts.semibold, 16.0);
        let emblem_w = 13.0_f32;
        let total_brand_w = emblem_w + 8.0 + o3_w + 4.0 + dot_w + 4.0 + eq_w;
        let brand_x0 = wing_r.x + (wing_r.w - total_brand_w) * 0.5;

        for (i, bh) in [(0, 6.0_f32), (1, 12.0), (2, 8.0)] {
            let bx = brand_x0 + i as f32 * 4.5;
            let by = (TOP_BAR_H - bh) * 0.5;
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: Rect::new(bx, by, 2.5, bh),
                    radius: 1.0,
                    color: if i == 1 { ACCENT_GOLD } else { TEXT_MUTED },
                    clip,
                },
            );
        }

        let o3_x = brand_x0 + emblem_w + 8.0;
        let dot_x = o3_x + o3_w + 4.0;
        let eq_x = dot_x + dot_w + 4.0;
        draw_text(ui, false, fonts.semibold, 16.0, o3_x, 7.0, "o3", TEXT_PRIMARY, clip);
        draw_text(ui, false, fonts.semibold, 16.0, dot_x, 7.0, "·", TEXT_MUTED, clip);
        draw_text(ui, false, fonts.semibold, 16.0, eq_x, 7.0, "EQpro", ACCENT_GOLD, clip);

        // If Instance List is open, integrate Zoom / 4-bar Stack / Search / Collisions / Close cleanly in top bar
        if self.instance_view_open {
            let zoom_x = (wing_r.right() + 26.0).min(w - 340.0).max(200.0);
            let zoom_r = Rect::new(zoom_x, 15.0, 74.0, 3.0);
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: zoom_r,
                    radius: 1.5,
                    color: SURFACE_CONTROL,
                    clip,
                },
            );
            let kx = zoom_r.x + self.instance_zoom * zoom_r.w;
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: Rect::new(kx - 4.0, zoom_r.y - 2.5, 8.0, 8.0),
                    radius: 4.0,
                    color: TEXT_PRIMARY,
                    clip,
                },
            );
            let zoom_wid = widget_id("eq_inst_zoom");
            let zoom_hit = Rect::new(zoom_r.x - 4.0, 4.0, zoom_r.w + 8.0, 26.0);
            if pointer_in(ui, zoom_hit, false, clip) && ui.input().mouse_just_pressed {
                ui.active_id = Some(zoom_wid);
            }
            if ui.active_id == Some(zoom_wid) && ui.input().mouse_down {
                self.instance_zoom = ((ui.input().mouse_x - zoom_r.x) / zoom_r.w).clamp(0.0, 1.0);
            }

            // 4-bar stack density toggle icon
            let stack_r = Rect::new(zoom_r.right() + 18.0, 6.0, 22.0, 22.0);
            let (stack_clicked, _) = proq_button(
                ui,
                false,
                "eq_inst_stack",
                stack_r,
                self.instance_zoom > 0.65,
                Some(Color::rgba(0, 0, 0, 0)),
                clip,
            );
            for i in 0..4 {
                let bw = match i {
                    0 | 3 => 8.0,
                    _ => 12.0,
                };
                let bx = stack_r.x + (stack_r.w - bw) * 0.5;
                let by = stack_r.y + 5.0 + i as f32 * 3.5;
                push_cmd(
                    ui,
                    false,
                    DrawCmd::FilledRoundedRect {
                        rect: Rect::new(bx, by, bw, 1.8),
                        radius: 0.8,
                        color: TEXT_MUTED,
                        clip,
                    },
                );
            }
            if stack_clicked {
                self.instance_zoom = if self.instance_zoom > 0.65 { 0.45 } else { 0.85 };
            }

            // Centered Search pill
            let search_w = 172.0_f32;
            let search_x = ((w - search_w) * 0.5).max(stack_r.right() + 14.0);
            let search_r = Rect::new(search_x, 6.0, search_w, 22.0);
            push_cmd(
                ui,
                false,
                DrawCmd::FilledRoundedRect {
                    rect: search_r,
                    radius: 4.0,
                    color: Color::rgba(36, 35, 45, 235),
                    clip,
                },
            );
            let _ = ui.text_edit("eq_inst_search", search_r, &mut self.instance_search);
            if self.instance_search.text().is_empty() {
                draw_text_centered(
                    ui,
                    false,
                    fonts.regular,
                    10.5,
                    search_r,
                    "Search",
                    TEXT_DIM,
                    clip,
                );
            }

            // Overflow dots (⋮) + Collision filter icon
            let dots_x = search_r.right() + 14.0;
            for dy in [12.0_f32, 16.0, 20.0] {
                push_cmd(
                    ui,
                    false,
                    DrawCmd::FilledRoundedRect {
                        rect: Rect::new(dots_x, dy, 2.0, 2.0),
                        radius: 1.0,
                        color: TEXT_MUTED,
                        clip,
                    },
                );
            }
            let cf_r = Rect::new(search_r.right() + 30.0, 6.0, 24.0, 22.0);
            let (cf_clicked, _) = proq_button(
                ui,
                false,
                "eq_inst_coll_filter",
                cf_r,
                self.instance_filter_collisions,
                Some(Color::rgba(0, 0, 0, 0)),
                clip,
            );
            draw_collision_icon(
                ui,
                false,
                cf_r,
                if self.instance_filter_collisions { ACCENT_RED } else { TEXT_MUTED },
                clip,
            );
            if cf_clicked {
                self.instance_filter_collisions = !self.instance_filter_collisions;
            }
            let _ = summary;

            let close_r = Rect::new(w - 30.0, 6.0, 22.0, 22.0);
            let (close_clicked, _) = proq_button(ui, false, "eq_inst_close", close_r, false, Some(Color::rgba(0, 0, 0, 0)), clip);
            draw_close_icon(ui, false, close_r, TEXT_MUTED, clip);
            if close_clicked {
                self.instance_view_open = false;
            }
            return;
        }

        // Keyboard Undo / Redo shortcuts (when no TextEdit focused)
        let mut do_undo = false;
        let mut do_redo = false;
        let mut do_ab = false;
        let mut do_copy_ab = false;

        let text_focused = ui.focus_id == Some(widget_id("eq_instance_name"))
            || ui.focus_id == Some(widget_id("eq_preset_name"))
            || ui.focus_id == Some(widget_id("eq_inst_search"))
            || self.editing_knob.is_some();
        if !text_focused {
            for &key in &ui.input().keys_pressed {
                match key {
                    EditorKey::Undo => do_undo = true,
                    EditorKey::Redo => do_redo = true,
                    _ => {}
                }
            }
        }

        let (can_undo, can_redo, ab_slot, slots_differ, loaded_name, bank_len) =
            if let Ok(st) = self.shared_state.lock() {
                let name = self
                    .loaded_preset_idx
                    .and_then(|idx| st.bank().preset(idx))
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "Default Setting".to_string());
                (
                    st.history().can_undo(),
                    st.history().can_redo(),
                    st.history().active_slot(),
                    st.history().slots_differ(),
                    name,
                    st.bank().len(),
                )
            } else {
                (false, false, AbSlot::A, false, "Default Setting".to_string(), 0)
            };

        let undo_r = Self::undo_rect_for(w);
        let (undo_clicked, _) = proq_button(ui, false, "eq_undo", undo_r, false, Some(Color::rgba(0, 0, 0, 0)), clip);
        draw_undo_icon(
            ui,
            false,
            undo_r,
            if can_undo { TEXT_PRIMARY } else { TEXT_DIM },
            clip,
        );
        if undo_clicked {
            do_undo = true;
        }
        if self.tooltips_enabled {
            ui.tooltip("eq_undo_tip", undo_r, "Undo (Ctrl+Z)");
        }

        let redo_r = Self::redo_rect_for(w);
        let (redo_clicked, _) = proq_button(ui, false, "eq_redo", redo_r, false, Some(Color::rgba(0, 0, 0, 0)), clip);
        draw_redo_icon(
            ui,
            false,
            redo_r,
            if can_redo { TEXT_PRIMARY } else { TEXT_DIM },
            clip,
        );
        if redo_clicked {
            do_redo = true;
        }
        if self.tooltips_enabled {
            ui.tooltip("eq_redo_tip", redo_r, "Redo (Ctrl+Y)");
        }

        // A/B + Copy (borderless)
        let ab_r = Self::ab_rect_for(w);
        let (ab_clicked, _) = proq_button(ui, false, "eq_ab_toggle", ab_r, false, Some(Color::rgba(0, 0, 0, 0)), clip);
        if ab_clicked {
            do_ab = true;
        }
        let a_col = if ab_slot == AbSlot::A { ACCENT_GOLD } else { TEXT_MUTED };
        let b_col = if ab_slot == AbSlot::B { ACCENT_GOLD } else { TEXT_MUTED };
        draw_text(ui, false, fonts.semibold, 11.0, ab_r.x + 5.0, ab_r.y + 4.0, "A", a_col, clip);
        draw_text(ui, false, fonts.regular, 11.0, ab_r.x + 14.0, ab_r.y + 4.0, "/", TEXT_DIM, clip);
        draw_text(ui, false, fonts.semibold, 11.0, ab_r.x + 20.0, ab_r.y + 4.0, "B", b_col, clip);
        if self.tooltips_enabled {
            ui.tooltip("eq_ab_tip", ab_r, "Switch between A and B comparison slots");
        }

        let copy_r = Self::copy_ab_rect_for(w);
        let (copy_clicked, _) = proq_button(ui, false, "eq_ab_copy", copy_r, false, Some(Color::rgba(0, 0, 0, 0)), clip);
        if copy_clicked {
            do_copy_ab = true;
        }
        draw_text_centered(
            ui,
            false,
            fonts.regular,
            11.0,
            copy_r,
            "Copy",
            if slots_differ { TEXT_PRIMARY } else { TEXT_MUTED },
            clip,
        );
        if self.tooltips_enabled {
            ui.tooltip("eq_copy_tip", copy_r, "Copy active slot to inactive slot");
        }

        // Borderless Preset Selector: <   Default Setting   >
        let preset_r = Self::preset_btn_rect_for(w);
        let prev_r = Rect::new(preset_r.x - 24.0, preset_r.y, 22.0, preset_r.h);
        let next_r = Rect::new(preset_r.right() + 2.0, preset_r.y, 22.0, preset_r.h);

        let (prev_clicked, _) = proq_button(ui, false, "eq_preset_prev", prev_r, false, Some(Color::rgba(0, 0, 0, 0)), clip);
        draw_chevron_icon(
            ui,
            false,
            prev_r,
            false,
            if bank_len > 0 { TEXT_PRIMARY } else { TEXT_DIM },
            clip,
        );
        if prev_clicked && bank_len > 0 {
            let next_idx = match self.loaded_preset_idx {
                Some(i) if i > 0 => i - 1,
                _ => bank_len - 1,
            };
            if let Ok(mut st) = self.shared_state.lock() {
                if st.apply_preset(next_idx, &self.store) {
                    self.loaded_preset_idx = Some(next_idx);
                    self.preset_selected_row = next_idx;
                }
            }
            self.record_user_snapshot();
            self.resync_present_bands_from_params(params);
        }

        let (preset_clicked, p_hov) = proq_button(
            ui,
            false,
            "eq_preset_btn",
            preset_r,
            self.preset_browser_open,
            Some(if p_hov_check(ui, preset_r, clip) || self.preset_browser_open {
                Color::rgba(32, 31, 40, 220)
            } else {
                Color::rgba(0, 0, 0, 0)
            }),
            clip,
        );
        let _ = p_hov;
        draw_text_centered(
            ui,
            false,
            fonts.regular,
            11.5,
            preset_r,
            &loaded_name,
            TEXT_PRIMARY,
            clip,
        );
        if preset_clicked {
            if ui.is_popup_open("eq_preset_popup") {
                ui.close_popup("eq_preset_popup");
                self.preset_browser_open = false;
            } else {
                ui.open_popup("eq_preset_popup");
                self.preset_browser_open = true;
            }
        }

        let (next_clicked, _) = proq_button(ui, false, "eq_preset_next", next_r, false, Some(Color::rgba(0, 0, 0, 0)), clip);
        draw_chevron_icon(
            ui,
            false,
            next_r,
            true,
            if bank_len > 0 { TEXT_PRIMARY } else { TEXT_DIM },
            clip,
        );
        if next_clicked && bank_len > 0 {
            let next_idx = match self.loaded_preset_idx {
                Some(i) => (i + 1) % bank_len,
                None => 0,
            };
            if let Ok(mut st) = self.shared_state.lock() {
                if st.apply_preset(next_idx, &self.store) {
                    self.loaded_preset_idx = Some(next_idx);
                    self.preset_selected_row = next_idx;
                }
            }
            self.record_user_snapshot();
            self.resync_present_bands_from_params(params);
        }

        // Right cluster: Help (right after preset next_r), Expand at far top-right
        let exp_r = Self::resize_btn_rect_for(w, h);
        let help_r = Self::help_btn_rect_for(w, h);

        let help_open = ui.is_popup_open("eq_help_popup");
        let (help_clicked, _) = proq_button(
            ui,
            false,
            "eq_top_help",
            help_r,
            help_open || self.tooltips_enabled || self.help_quick_ref_open,
            Some(Color::rgba(0, 0, 0, 0)),
            clip,
        );
        draw_text_centered(
            ui,
            false,
            fonts.regular,
            11.0,
            help_r,
            "Help",
            if help_open || self.help_quick_ref_open {
                ACCENT_GOLD
            } else if self.tooltips_enabled {
                TEXT_PRIMARY
            } else {
                TEXT_DIM
            },
            clip,
        );
        if help_clicked {
            self.preset_browser_open = false;
            ui.close_popup("eq_preset_popup");
            ui.close_popup("eq_resize_popup");
            if help_open {
                ui.close_popup("eq_help_popup");
            } else {
                ui.open_popup("eq_help_popup");
            }
        }
        if self.tooltips_enabled && !help_open {
            ui.tooltip("eq_help_tip", help_r, "Help, Interactive Hints & Quick Reference");
        }

        if let Some(pop_r) = ui.begin_popup_sized("eq_help_popup", help_r, 212.0, 146.0) {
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
                "Help & Info",
                TEXT_MUTED,
                pop_r,
            );

            let hints_r = Rect::new(pop_r.x + 6.0, pop_r.y + 28.0, pop_r.w - 12.0, 22.0);
            let (hints_clicked, _) = proq_button(
                ui,
                true,
                "eq_help_hints",
                hints_r,
                self.tooltips_enabled,
                None,
                pop_r,
            );
            if self.tooltips_enabled {
                push_cmd(
                    ui,
                    true,
                    DrawCmd::FilledRoundedRect {
                        rect: Rect::new(hints_r.x + 6.0, hints_r.y + 8.5, 5.0, 5.0),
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
                hints_r.x + 16.0,
                hints_r.y + 4.0,
                "Show Interactive Hints",
                if self.tooltips_enabled { ACCENT_GOLD } else { TEXT_PRIMARY },
                pop_r,
            );
            if hints_clicked {
                self.tooltips_enabled = !self.tooltips_enabled;
            }

            let qref_r = Rect::new(pop_r.x + 6.0, pop_r.y + 54.0, pop_r.w - 12.0, 22.0);
            let (qref_clicked, _) = proq_button(
                ui,
                true,
                "eq_help_qref",
                qref_r,
                self.help_quick_ref_open,
                None,
                pop_r,
            );
            draw_text(
                ui,
                true,
                fonts.semibold,
                10.5,
                qref_r.x + 16.0,
                qref_r.y + 4.0,
                "Quick Reference & Shortcuts",
                if self.help_quick_ref_open { ACCENT_GOLD } else { TEXT_PRIMARY },
                pop_r,
            );
            if qref_clicked {
                self.help_quick_ref_open = !self.help_quick_ref_open;
                ui.close_popup("eq_help_popup");
            }

            push_cmd(
                ui,
                true,
                DrawCmd::Line {
                    x0: pop_r.x + 8.0,
                    y0: pop_r.y + 82.0,
                    x1: pop_r.right() - 8.0,
                    y1: pop_r.y + 82.0,
                    thickness: 1.0,
                    color: Color::rgba(255, 255, 255, 16),
                    clip: pop_r,
                },
            );

            let lat_smpl = self.latency_snapshot.samples();
            let sr = self.ui_chain_sr.max(44_100.0);
            let lat_ms = (lat_smpl as f32 / sr) * 1_000.0;
            let midi_count = self
                .shared_state
                .lock()
                .map(|st| st.control().bindings().len())
                .unwrap_or(0);
            draw_text(
                ui,
                true,
                fonts.regular,
                9.5,
                pop_r.x + 10.0,
                pop_r.y + 90.0,
                "o3EQpro v0.1.0",
                TEXT_PRIMARY,
                pop_r,
            );
            draw_text(
                ui,
                true,
                fonts.regular,
                9.5,
                pop_r.x + 10.0,
                pop_r.y + 107.0,
                &format!("Bands: {}/24  |  MIDI: {}", self.active_band_indices.len(), midi_count),
                TEXT_MUTED,
                pop_r,
            );
            draw_text(
                ui,
                true,
                fonts.regular,
                9.5,
                pop_r.x + 10.0,
                pop_r.y + 124.0,
                &format!("Latency: {} smpl ({:.1} ms)", lat_smpl, lat_ms),
                TEXT_MUTED,
                pop_r,
            );
            ui.end_popup();
        }

        if self.help_quick_ref_open {
            if ui.input().keys_pressed.contains(&EditorKey::Escape) {
                self.help_quick_ref_open = false;
            } else {
                let cw = 468.0_f32.min(w - 32.0);
                let ch = 282.0_f32.min(h - 48.0);
                let card = Rect::new((w - cw) * 0.5, (h - ch) * 0.5, cw, ch);
                push_cmd(
                    ui,
                    true,
                    DrawCmd::FilledRoundedRect {
                        rect: card,
                        radius: 8.0,
                        color: Color::rgba(22, 22, 28, 246),
                        clip: card,
                    },
                );
                push_cmd(
                    ui,
                    true,
                    DrawCmd::StrokedRoundedRect {
                        rect: card,
                        radius: 8.0,
                        thickness: 1.2,
                        color: BORDER_POPUP,
                        clip: card,
                    },
                );
                draw_text(
                    ui,
                    true,
                    fonts.semibold,
                    12.5,
                    card.x + 16.0,
                    card.y + 12.0,
                    "o3EQpro Quick Reference",
                    ACCENT_GOLD,
                    card,
                );
                let close_r = Rect::new(card.right() - 28.0, card.y + 10.0, 20.0, 20.0);
                let (close_clicked, _) = proq_button(ui, true, "eq_help_qref_close", close_r, false, None, card);
                draw_close_icon(ui, true, close_r, TEXT_MUTED, card);
                if close_clicked {
                    self.help_quick_ref_open = false;
                }

                let rows: [(&str, &str); 9] = [
                    ("Double-click Canvas", "Create EQ band (auto-shape at edges)"),
                    ("Drag Handle / Wheel", "Adjust Freq & Gain / Q bandwidth"),
                    ("Alt+Drag / Shift+Drag", "Dynamic EQ range / Fine precision"),
                    ("Right-click Band", "Shape, Slope, Placement & Speaker Matrix"),
                    ("Bottom-Left Pencil", "EQ Sketch freehand curve drawing"),
                    ("Analyzer -> Grab / Match", "Peak Grab & Spectrum EQ Match"),
                    ("Bottom-Center Instance", "Multi-instance collision & EQ copy/paste"),
                    ("Bottom-Right MIDI", "Arm HUD knobs for MIDI CC Learn"),
                    ("Top-Right 30 dB / Expand", "Auto Range, HUD toggle & UI Scaling"),
                ];
                for (i, &(k, v)) in rows.iter().enumerate() {
                    let ry = card.y + 42.0 + i as f32 * 25.0;
                    draw_text(ui, true, fonts.semibold, 10.0, card.x + 16.0, ry, k, TEXT_PRIMARY, card);
                    draw_text(ui, true, fonts.regular, 10.0, card.x + 186.0, ry, v, TEXT_MUTED, card);
                }
            }
        }

        let exp_open = ui.is_popup_open("eq_resize_popup");
        let (exp_clicked, _) = proq_button(
            ui,
            false,
            "eq_top_resize",
            exp_r,
            exp_open || self.fullscreen_mode,
            Some(Color::rgba(0, 0, 0, 0)),
            clip,
        );
        draw_expand_icon(
            ui,
            false,
            exp_r,
            if exp_open || self.fullscreen_mode { ACCENT_GOLD } else { TEXT_MUTED },
            clip,
        );
        if exp_clicked {
            self.preset_browser_open = false;
            ui.close_popup("eq_preset_popup");
            ui.close_popup("eq_help_popup");
            if exp_open {
                ui.close_popup("eq_resize_popup");
            } else {
                ui.open_popup("eq_resize_popup");
            }
        }
        if self.tooltips_enabled && !exp_open {
            ui.tooltip("eq_resize_tip", exp_r, "Interface Size & Full Screen");
        }

        if let Some(pop_r) = ui.begin_popup_sized("eq_resize_popup", exp_r, 164.0, 186.0) {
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
                10.0,
                pop_r.x + 10.0,
                pop_r.y + 8.0,
                "Interface Scaling",
                TEXT_MUTED,
                pop_r,
            );
            let presets: [(&str, u32, u32); 5] = [
                ("Mini (760 x 460)", 760, 460),
                ("Small (900 x 520)", 900, 520),
                ("Medium (1060 x 580)", 1060, 580),
                ("Large (1280 x 720)", 1280, 720),
                ("XL (1440 x 820)", 1440, 820),
            ];
            for (idx, &(lbl, pw, ph)) in presets.iter().enumerate() {
                let ir = Rect::new(pop_r.x + 6.0, pop_r.y + 26.0 + idx as f32 * 24.0, pop_r.w - 12.0, 22.0);
                let is_cur = !self.fullscreen_mode
                    && (w.round() as i32 - pw as i32).abs() <= 4
                    && (h.round() as i32 - ph as i32).abs() <= 4;
                let (clicked, _) = proq_button(
                    ui,
                    true,
                    &format!("eq_scale_{idx}"),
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
                    self.fullscreen_mode = false;
                    self.pre_fullscreen_size = (pw, ph);
                    UiPreferences::update(|p| {
                        p.preferred_size = (pw, ph);
                        p.fullscreen = false;
                    });
                    params.request_resize(pw, ph);
                    ui.close_popup("eq_resize_popup");
                }
            }
            push_cmd(
                ui,
                true,
                DrawCmd::Line {
                    x0: pop_r.x + 8.0,
                    y0: pop_r.y + 150.0,
                    x1: pop_r.right() - 8.0,
                    y1: pop_r.y + 150.0,
                    thickness: 1.0,
                    color: Color::rgba(255, 255, 255, 16),
                    clip: pop_r,
                },
            );
            let fs_r = Rect::new(pop_r.x + 6.0, pop_r.y + 155.0, pop_r.w - 12.0, 24.0);
            let (fs_clicked, _) = proq_button(
                ui,
                true,
                "eq_scale_fullscreen",
                fs_r,
                self.fullscreen_mode,
                None,
                pop_r,
            );
            if self.fullscreen_mode {
                push_cmd(
                    ui,
                    true,
                    DrawCmd::FilledRoundedRect {
                        rect: Rect::new(fs_r.x + 6.0, fs_r.y + 9.5, 5.0, 5.0),
                        radius: 2.5,
                        color: ACCENT_GOLD,
                        clip: pop_r,
                    },
                );
            }
            draw_text(
                ui,
                true,
                fonts.semibold,
                10.5,
                fs_r.x + 16.0,
                fs_r.y + 5.0,
                "Full Screen",
                if self.fullscreen_mode { ACCENT_GOLD } else { TEXT_PRIMARY },
                pop_r,
            );
            if fs_clicked {
                if !self.fullscreen_mode {
                    self.pre_fullscreen_size = (w.round().max(760.0) as u32, h.round().max(460.0) as u32);
                    self.fullscreen_mode = true;
                    UiPreferences::update(|p| p.fullscreen = true);
                    params.request_resize(1920, 1080);
                } else {
                    self.fullscreen_mode = false;
                    let (rw, rh) = self.pre_fullscreen_size;
                    UiPreferences::update(|p| {
                        p.fullscreen = false;
                        p.preferred_size = (rw, rh);
                    });
                    params.request_resize(rw, rh);
                }
                ui.close_popup("eq_resize_popup");
            }
            ui.end_popup();
        }

        // Apply Undo / Redo / A/B / Copy
        if do_undo {
            let applied = self
                .shared_state
                .lock()
                .map(|mut st| st.undo(&self.store))
                .unwrap_or(false);
            if applied {
                self.resync_present_bands_from_params(params);
            }
        }
        if do_redo {
            let applied = self
                .shared_state
                .lock()
                .map(|mut st| st.redo(&self.store))
                .unwrap_or(false);
            if applied {
                self.resync_present_bands_from_params(params);
            }
        }
        if do_ab {
            let toggled = self
                .shared_state
                .lock()
                .ok()
                .and_then(|mut st| st.toggle_ab(&self.store));
            if toggled.is_some() {
                self.resync_present_bands_from_params(params);
            }
        }
        if do_copy_ab {
            if let Ok(mut st) = self.shared_state.lock() {
                st.history_mut().copy_active_to_other(&self.store);
            }
        }

        self.preset_browser_open = ui.is_popup_open("eq_preset_popup");

        // Preset browser popup (rendered on overlay_draw_list)
        let pop_target = Self::preset_popup_rect_for(w, h);
        let anchor_for_popup = Rect::new(pop_target.x, 0.0, pop_target.w, TOP_BAR_H);
        if let Some(pop_rect) =
            ui.begin_popup_sized("eq_preset_popup", anchor_for_popup, pop_target.w, pop_target.h)
        {
            push_cmd(
                ui,
                true,
                DrawCmd::FilledRoundedRect {
                    rect: pop_rect,
                    radius: 6.0,
                    color: SURFACE_POPUP,
                    clip: pop_rect,
                },
            );
            push_cmd(
                ui,
                true,
                DrawCmd::StrokedRoundedRect {
                    rect: pop_rect,
                    radius: 6.0,
                    thickness: 1.0,
                    color: BORDER_POPUP,
                    clip: pop_rect,
                },
            );
            push_cmd(
                ui,
                true,
                DrawCmd::FilledRoundedRect {
                    rect: Rect::new(pop_rect.x + 12.0, pop_rect.y + 1.0, pop_rect.w - 24.0, 2.0),
                    radius: 1.0,
                    color: ACCENT_GOLD,
                    clip: pop_rect,
                },
            );
            draw_text(
                ui,
                true,
                fonts.semibold,
                10.5,
                pop_rect.x + 10.0,
                pop_rect.y + 8.0,
                "PRESET BANK",
                TEXT_MUTED,
                pop_rect,
            );
            let close_r = Rect::new(pop_rect.right() - 24.0, pop_rect.y + 6.0, 18.0, 18.0);
            let (close_clicked, _) = proq_button(ui, true, "eq_preset_close", close_r, false, Some(Color::rgba(0, 0, 0, 0)), pop_rect);
            draw_close_icon(ui, true, close_r, TEXT_MUTED, pop_rect);
            if close_clicked {
                ui.close_popup("eq_preset_popup");
                self.preset_browser_open = false;
            }

            let name_r = Rect::new(pop_rect.x + 10.0, pop_rect.y + 30.0, 134.0, 22.0);
            let _ = ui.text_edit("eq_preset_name", name_r, &mut self.preset_name_edit);

            let cap_r = Rect::new(pop_rect.x + 150.0, pop_rect.y + 30.0, 56.0, 22.0);
            let (save_clicked, _) = proq_button(ui, true, "eq_preset_capture", cap_r, false, Some(SURFACE_CONTROL), pop_rect);
            draw_text_centered(ui, true, fonts.semibold, 11.0, cap_r, "Save", TEXT_PRIMARY, pop_rect);
            if save_clicked {
                if let Ok(mut st) = self.shared_state.lock() {
                    let raw_name = self.preset_name_edit.text().trim();
                    let name = if raw_name.is_empty() {
                        format!("Preset {}", st.bank().len() + 1)
                    } else {
                        raw_name.to_string()
                    };
                    let idx = st.capture_preset(&name, "User", &self.store);
                    self.loaded_preset_idx = Some(idx);
                    self.preset_selected_row = idx;
                }
            }

            let apply_r = Rect::new(pop_rect.x + 210.0, pop_rect.y + 30.0, 56.0, 22.0);
            let (load_clicked, _) = proq_button(
                ui,
                true,
                "eq_preset_apply",
                apply_r,
                false,
                Some(Color::rgba(64, 54, 30, 255)),
                pop_rect,
            );
            draw_text_centered(ui, true, fonts.semibold, 11.0, apply_r, "Load", ACCENT_GOLD, pop_rect);
            let mut do_apply_selected = load_clicked;

            self.preset_labels.clear();
            if let Ok(st) = self.shared_state.lock() {
                for p in st.bank().presets() {
                    self.preset_labels.push(format!("{}  ({})", p.name, p.folder));
                }
            }
            let item_refs: Vec<&str> = self.preset_labels.iter().map(|s| s.as_str()).collect();
            let list_r = Rect::new(
                pop_rect.x + 10.0,
                pop_rect.y + 58.0,
                pop_rect.w - 20.0,
                pop_rect.h - 68.0,
            );
            if ui.scroll_list(
                "eq_preset_list",
                list_r,
                &item_refs,
                &mut self.preset_selected_row,
                22.0,
            ) {
                do_apply_selected = true;
            }
            if do_apply_selected {
                let applied = self
                    .shared_state
                    .lock()
                    .map(|mut st| st.apply_preset(self.preset_selected_row, &self.store))
                    .unwrap_or(false);
                if applied {
                    self.loaded_preset_idx = Some(self.preset_selected_row);
                    self.record_user_snapshot();
                    self.resync_present_bands_from_params(params);
                }
            }
            ui.end_popup();
        }
    }
}

#[inline]
fn p_hov_check(ui: &ImContext, rect: Rect, clip: Rect) -> bool {
    pointer_in(ui, rect, false, clip)
}
