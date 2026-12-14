use std::sync::{Arc, Mutex};

use o3crust::gui::{ParamHost, PluginEditor};
use o3crust::history::AbSlot;
use o3crust::imgui::draw_list::DrawCmd;
use o3crust::imgui::graph_widgets::{
    GraphHandle, HandleInteractionState, KeyboardRulerConfig, PeakGrabState, PlotConfig,
    PlotCurve, PlotState, ReadoutValues, ResizeGripState, SpectrumDisplayConfig, SpectrumOverlay,
    SpectrumTraceState,
};
use o3crust::imgui::layout::Rect;
use o3crust::imgui::meter_widget::{MeterChannel, MeterConfig};
use o3crust::imgui::text_edit::TextEdit;
use o3crust::imgui::widgets::{EditorKey, ImContext, Theme, WidgetId, widget_id};
use o3crust::instance_registry::InstanceRegistry;
use o3crust::params::{LimitsInfo, ParamStore};
use o3crust::svg::raster::Color;
use o3dsp::synthesis::spectral::log_spectrum::SpectrumFeed;

use crate::params::{
    AUTO_GAIN_PARAM, AUTO_GAIN_TARGET_PARAM, BAND_SHAPE_VARIANTS, BandField, EQ_BANDS,
    MAX_ACTIVE_BANDS, MONO_PARAM, OUTPUT_GAIN_PARAM, PHASE_INVERT_PARAM, PLACEMENT_VARIANTS,
    band_param,
};
use crate::shared::{
    COLLISION_THRESHOLD_DB, CurveSnapshot, InstanceSharedState, LatencySnapshot, MeterSnapshot,
    PEER_BINS, SPECTRUM_BINS, compute_collisions, peer_color,
};
use crate::state::EqState;

const BAND_COLORS: [Color; 8] = [
    Color::rgba(45, 226, 166, 255),
    Color::rgba(96, 188, 255, 255),
    Color::rgba(255, 180, 64, 255),
    Color::rgba(235, 108, 176, 255),
    Color::rgba(164, 134, 255, 255),
    Color::rgba(120, 224, 96, 255),
    Color::rgba(255, 118, 96, 255),
    Color::rgba(80, 218, 224, 255),
];

const DARK_FLAT_THEME: Theme = Theme {
    background: Color::rgba(18, 20, 24, 255),
    surface: Color::rgba(32, 35, 42, 255),
    surface_hot: Color::rgba(46, 50, 60, 255),
    accent: Color::rgba(45, 226, 166, 255),
    border: Color::rgba(62, 68, 82, 255),
    focus_ring: Color::rgba(96, 188, 255, 255),
    text: Color::rgba(228, 232, 240, 255),
    text_muted: Color::rgba(140, 148, 164, 255),
};

const HEADER_H: f32 = 34.0;
const SIDEBAR_W: f32 = 156.0;
const METER_W: f32 = 72.0;
const RULER_H: f32 = 22.0;
const DECK_H: f32 = 148.0;
const OUTPUT_W: f32 = 212.0;

pub struct EqEditor {
    feed: Arc<SpectrumFeed>,
    feed_pre: Arc<SpectrumFeed>,
    spectrum_pre: bool,
    meter_snapshot: Arc<MeterSnapshot>,
    curve_snapshot: Arc<CurveSnapshot>,
    latency_snapshot: Arc<LatencySnapshot>,
    instance_shared: Arc<InstanceSharedState>,
    shared_state: Arc<Mutex<EqState>>,
    store: ParamStore,
    curve_freqs: [f64; SPECTRUM_BINS],
    infos: &'static [LimitsInfo],

    preset_browser_open: bool,
    preset_name_edit: TextEdit,
    loaded_preset_idx: Option<usize>,
    preset_selected_row: usize,
    preset_labels: Vec<String>,

    plot_cfg: PlotConfig,
    plot_state: PlotState,
    kb_cfg: KeyboardRulerConfig,
    meter_cfg: MeterConfig,
    spectrum_cfg: SpectrumDisplayConfig,
    spectrum_trace: SpectrumTraceState,
    peak_grab_state: PeakGrabState,

    spectrum_raw: [f32; SPECTRUM_BINS],
    spectrum_pts: Vec<(f64, f32)>,
    curve_raw: [f32; SPECTRUM_BINS],
    curve_pts: Vec<(f64, f32)>,
    peer_raw_bufs: Vec<[f32; PEER_BINS]>,
    peer_pts_bufs: Vec<Vec<(f64, f32)>>,
    peer_meta: Vec<(u64, String)>,
    collision_sums: [f32; PEER_BINS],
    name_edit: TextEdit,
    last_committed_name: String,
    collisions_expanded: bool,
    handles: Vec<GraphHandle>,
    band_present: [bool; EQ_BANDS],
    active_band_indices: Vec<usize>,
    selected_bands: [bool; EQ_BANDS],
    handle_state: HandleInteractionState,
    drag_band: Option<usize>,
    drag_freq_open: bool,
    drag_gain_open: bool,
    active_knob: Option<(usize, WidgetId)>,
    grip_state: ResizeGripState,
}

impl EqEditor {
    pub fn plot_config() -> PlotConfig {
        PlotConfig {
            min_freq_hz: 20.0,
            max_freq_hz: 20_000.0,
            min_db: -30.0,
            max_db: 30.0,
            db_step: 6.0,
            ..PlotConfig::default()
        }
    }

    pub fn sidebar_rect_for(_w: f32, h: f32) -> Rect {
        let top = HEADER_H + 2.0;
        let deck_y = (h - DECK_H - 8.0).max(top + 120.0);
        Rect::new(8.0, top, SIDEBAR_W, (deck_y - top - 6.0).max(100.0))
    }

    pub fn plot_rect_for(w: f32, h: f32) -> Rect {
        let top = HEADER_H + 2.0;
        let deck_y = (h - DECK_H - 8.0).max(top + 120.0);
        let plot_x = 8.0 + SIDEBAR_W + 8.0;
        let plot_w = (w - plot_x - METER_W - 16.0).max(120.0);
        let plot_h = (deck_y - top - RULER_H - 10.0).max(90.0);
        Rect::new(plot_x, top, plot_w, plot_h)
    }

    pub fn meter_rect_for(w: f32, h: f32) -> Rect {
        let top = HEADER_H + 2.0;
        let deck_y = (h - DECK_H - 8.0).max(top + 120.0);
        let total_h = (deck_y - top - 6.0).max(100.0);
        Rect::new(w - METER_W - 8.0, top, METER_W, (total_h - 68.0).max(60.0))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        feed: Arc<SpectrumFeed>,
        feed_pre: Arc<SpectrumFeed>,
        meter_snapshot: Arc<MeterSnapshot>,
        curve_snapshot: Arc<CurveSnapshot>,
        latency_snapshot: Arc<LatencySnapshot>,
        instance_shared: Arc<InstanceSharedState>,
        shared_state: Arc<Mutex<EqState>>,
        store: ParamStore,
        curve_freqs: [f64; SPECTRUM_BINS],
        infos: &'static [LimitsInfo],
    ) -> Self {
        let mut spectrum_trace = SpectrumTraceState::default();
        spectrum_trace.smoothed_db = vec![-144.0; SPECTRUM_BINS];
        let initial_name = instance_shared.name();
        let mut name_edit = TextEdit::with_text(&initial_name);
        name_edit.set_wrap(false);
        let mut preset_name_edit = TextEdit::with_text("User Preset");
        preset_name_edit.set_wrap(false);
        Self {
            feed,
            feed_pre,
            spectrum_pre: false,
            meter_snapshot,
            curve_snapshot,
            latency_snapshot,
            instance_shared,
            shared_state,
            store,
            curve_freqs,
            infos,
            preset_browser_open: false,
            preset_name_edit,
            loaded_preset_idx: None,
            preset_selected_row: 0,
            preset_labels: Vec::new(),
            plot_cfg: Self::plot_config(),
            plot_state: PlotState::default(),
            kb_cfg: KeyboardRulerConfig::default(),
            meter_cfg: MeterConfig::default(),
            spectrum_cfg: SpectrumDisplayConfig::default(),
            spectrum_trace,
            peak_grab_state: PeakGrabState::default(),
            spectrum_raw: [-144.0; SPECTRUM_BINS],
            spectrum_pts: Vec::with_capacity(SPECTRUM_BINS),
            curve_raw: [0.0; SPECTRUM_BINS],
            curve_pts: Vec::with_capacity(SPECTRUM_BINS),
            peer_raw_bufs: Vec::new(),
            peer_pts_bufs: Vec::new(),
            peer_meta: Vec::new(),
            collision_sums: [0.0; PEER_BINS],
            name_edit,
            last_committed_name: initial_name,
            collisions_expanded: false,
            handles: Vec::with_capacity(EQ_BANDS),
            band_present: [false; EQ_BANDS],
            active_band_indices: Vec::with_capacity(EQ_BANDS),
            selected_bands: [false; EQ_BANDS],
            handle_state: HandleInteractionState::default(),
            drag_band: None,
            drag_freq_open: false,
            drag_gain_open: false,
            active_knob: None,
            grip_state: ResizeGripState::default(),
        }
    }

    #[inline]
    pub fn set_spectrum_pre(&mut self, pre: bool) {
        self.spectrum_pre = pre;
    }

    #[inline]
    pub fn is_spectrum_pre(&self) -> bool {
        self.spectrum_pre
    }

    #[inline]
    fn plain_param(&self, params: &dyn ParamHost, index: usize) -> f32 {
        let norm = params.get_normalized(index);
        self.infos[index].range.unnormalize(norm)
    }

    #[inline]
    fn norm_param(&self, index: usize, plain: f32) -> f32 {
        let range = self.infos[index].range;
        range.normalize(range.clamp_plain(plain))
    }

    fn record_user_snapshot(&self) {
        if let Ok(mut st) = self.shared_state.lock() {
            st.snapshot(&self.store);
        }
    }

    fn resync_present_bands_from_params(&mut self, params: &dyn ParamHost) {
        for b in 0..EQ_BANDS {
            let en = self.plain_param(params, band_param(b, BandField::Enabled)) >= 0.5;
            self.band_present[b] = en;
            if !en {
                self.selected_bands[b] = false;
            }
        }
        if self.selected_bands.iter().all(|&s| !s) {
            if let Some(first) = (0..EQ_BANDS).find(|&b| self.band_present[b]) {
                self.selected_bands[first] = true;
            }
        }
    }

    fn commit_instant_raw(&self, params: &dyn ParamHost, index: usize, plain: f32) {
        let norm = self.norm_param(index, plain);
        params.begin_edit(index);
        params.perform_edit(index, norm);
        params.end_edit(index);
    }

    fn commit_instant(&self, params: &dyn ParamHost, index: usize, plain: f32) {
        self.commit_instant_raw(params, index, plain);
        self.record_user_snapshot();
    }

    fn select_only_band(&mut self, band: usize) {
        for b in 0..EQ_BANDS {
            self.selected_bands[b] = b == band;
        }
    }

    fn add_band(&mut self, params: &dyn ParamHost) -> Option<usize> {
        let active_count = self.band_present.iter().filter(|&&p| p).count();
        if active_count >= MAX_ACTIVE_BANDS {
            return None;
        }
        let slot = (0..EQ_BANDS).find(|&b| !self.band_present[b])?;
        self.band_present[slot] = true;
        self.commit_instant(params, band_param(slot, BandField::Enabled), 1.0);
        self.select_only_band(slot);
        Some(slot)
    }

    fn remove_band(&mut self, params: &dyn ParamHost, slot: usize) {
        if slot >= EQ_BANDS {
            return;
        }
        self.band_present[slot] = false;
        self.selected_bands[slot] = false;
        self.commit_instant_raw(params, band_param(slot, BandField::Enabled), 0.0);
        self.commit_instant_raw(params, band_param(slot, BandField::Solo), 0.0);
        self.record_user_snapshot();
        if self.selected_bands.iter().all(|&s| !s) {
            if let Some(next) = (0..EQ_BANDS).find(|&b| self.band_present[b]) {
                self.selected_bands[next] = true;
            }
        }
    }

    fn knob_param(
        &mut self,
        ui: &mut ImContext,
        params: &dyn ParamHost,
        id_str: &str,
        label: &str,
        rect: Rect,
        param_idx: usize,
        value_text: &str,
    ) {
        let wid = widget_id(id_str);
        let mut norm = params.get_normalized(param_idx);
        let def_norm = self.infos[param_idx].default_normalized();
        let knob_rect = Rect::new(rect.x, rect.y, rect.w, (rect.h - 14.0).max(24.0));
        let changed = ui.knob(id_str, label, knob_rect, &mut norm, def_norm);

        let is_active = ui.active_id == Some(wid);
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

        let clip = ui.layout.current_clip();
        let (tw, _) = ui.measure_ui_text(value_text);
        let vx = rect.x + ((rect.w - tw) * 0.5).max(0.0);
        let vy = knob_rect.bottom() + 2.0;
        ui.draw_list.push(DrawCmd::Text {
            x: vx,
            y: vy,
            text: value_text.to_string(),
            scale: 1,
            color: ui.theme.text,
            clip,
            italic: false,
        });
    }
}

fn format_freq_short(hz: f32) -> String {
    if hz >= 1_000.0 {
        format!("{:.1}k", hz / 1_000.0)
    } else {
        format!("{:.0}", hz)
    }
}

impl PluginEditor for EqEditor {
    fn draw_imgui(&mut self, ui: &mut ImContext, params: &dyn ParamHost) {
        ui.theme = DARK_FLAT_THEME;
        if self.latency_snapshot.take_dirty() {
            let _ = params.set_latency_samples(self.latency_snapshot.samples());
        }

        let vp = ui.layout.current_clip();
        let w = vp.w.max(640.0);
        let h = vp.h.max(380.0);

        // Sync band presence with externally/host-enabled bands
        for b in 0..EQ_BANDS {
            if self.plain_param(params, band_param(b, BandField::Enabled)) >= 0.5 {
                self.band_present[b] = true;
            }
        }
        self.active_band_indices.clear();
        for b in 0..EQ_BANDS {
            if self.band_present[b] {
                self.active_band_indices.push(b);
            }
        }

        // Header bar background
        ui.draw_list.push(DrawCmd::FilledRoundedRect {
            rect: Rect::new(0.0, 0.0, w, HEADER_H),
            radius: 0.0,
            color: ui.theme.surface,
            clip: vp,
        });
        ui.draw_list.push(DrawCmd::Line {
            x0: 0.0,
            y0: HEADER_H,
            x1: w,
            y1: HEADER_H,
            thickness: 1.0,
            color: ui.theme.border,
            clip: vp,
        });

        // Header: title + instance name
        ui.draw_list.push(DrawCmd::Text {
            x: 10.0,
            y: 10.0,
            text: "o3EQpro".to_string(),
            scale: 2,
            color: ui.theme.text,
            clip: vp,
            italic: false,
        });

        let name_rect = Rect::new(98.0, 6.0, 114.0, 22.0);
        if ui.text_edit("eq_instance_name", name_rect, &mut self.name_edit) {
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

        // Header: Undo / Redo / A-B / Presets / Save
        let mut do_undo = false;
        let mut do_redo = false;
        let mut do_ab = false;

        let text_focused = ui.focus_id == Some(widget_id("eq_instance_name"))
            || ui.focus_id == Some(widget_id("eq_preset_name"));
        if !text_focused {
            for &key in &ui.input().keys_pressed {
                match key {
                    EditorKey::Undo => do_undo = true,
                    EditorKey::Redo => do_redo = true,
                    _ => {}
                }
            }
        }

        if ui.button("eq_undo", "Undo", Rect::new(218.0, 6.0, 40.0, 22.0)) {
            do_undo = true;
        }
        if ui.button("eq_redo", "Redo", Rect::new(262.0, 6.0, 40.0, 22.0)) {
            do_redo = true;
        }

        let (ab_slot, loaded_name) = if let Ok(st) = self.shared_state.lock() {
            let name = self
                .loaded_preset_idx
                .and_then(|idx| st.bank().preset(idx))
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "Presets".to_string());
            (st.history().active_slot(), name)
        } else {
            (AbSlot::A, "Presets".to_string())
        };
        let ab_label = match ab_slot {
            AbSlot::A => "A/B:A",
            AbSlot::B => "A/B:B",
        };
        if ui.button("eq_ab_toggle", ab_label, Rect::new(306.0, 6.0, 42.0, 22.0)) {
            do_ab = true;
        }

        let preset_btn_rect = Rect::new(352.0, 6.0, 104.0, 22.0);
        if ui.button("eq_preset_btn", &loaded_name, preset_btn_rect) {
            if ui.is_popup_open("eq_preset_popup") {
                ui.close_popup("eq_preset_popup");
                self.preset_browser_open = false;
            } else {
                ui.open_popup("eq_preset_popup");
                self.preset_browser_open = true;
            }
        }
        if ui.button("eq_save_preset", "Save", Rect::new(460.0, 6.0, 44.0, 22.0)) {
            ui.open_popup("eq_preset_popup");
            self.preset_browser_open = true;
        }
        self.preset_browser_open = ui.is_popup_open("eq_preset_popup");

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

        let sidebar_rect = Self::sidebar_rect_for(w, h);
        let plot_rect = Self::plot_rect_for(w, h);
        let meter_rect = Self::meter_rect_for(w, h);
        let deck_y = (h - DECK_H - 8.0).max(HEADER_H + 122.0);

        // Spectrum behind the EQ curve
        if self.spectrum_pre {
            let _ = self.feed_pre.read_into(&mut self.spectrum_raw);
        } else {
            let _ = self.feed.read_into(&mut self.spectrum_raw);
        }
        let dt = ui.input().delta_time.max(1.0 / 60.0);
        self.spectrum_trace
            .update(&self.spectrum_raw, dt, &self.spectrum_cfg);
        self.spectrum_trace
            .tilted_points(&self.curve_freqs, &self.spectrum_cfg, &mut self.spectrum_pts);

        // Analytic curve published by DSP
        let _ = self.curve_snapshot.read_into(&mut self.curve_raw);
        self.curve_pts.clear();
        for i in 0..SPECTRUM_BINS {
            self.curve_pts.push((self.curve_freqs[i], self.curve_raw[i]));
        }

        // Discover same-process peers and read their curves
        let my_id = self.instance_shared.id();
        let peers = InstanceRegistry::list_peers(my_id);
        self.peer_raw_bufs.clear();
        self.peer_meta.clear();
        for (p_idx, peer) in peers.iter().enumerate() {
            let mut raw = [0.0_f32; PEER_BINS];
            if let Some((count, _seq)) = InstanceRegistry::read_stream(peer.id, &mut raw) {
                if count > 0 {
                    if p_idx >= self.peer_pts_bufs.len() {
                        self.peer_pts_bufs.push(Vec::with_capacity(PEER_BINS));
                    }
                    let pts = &mut self.peer_pts_bufs[p_idx];
                    pts.clear();
                    for i in 0..count.min(PEER_BINS) {
                        pts.push((self.curve_freqs[i], raw[i]));
                    }
                    self.peer_raw_bufs.push(raw);
                    self.peer_meta.push((peer.id, peer.name.clone()));
                }
            }
        }

        let summary = compute_collisions(
            &self.curve_freqs,
            &self.curve_raw,
            &self.peer_raw_bufs,
            &mut self.collision_sums,
        );

        // Header right-side controls: Collisions | Freeze | Pre/Post | Latency
        let coll_rect = Rect::new((w - 380.0).max(220.0), 6.0, 88.0, 22.0);
        let coll_label = format!("Coll: {}", summary.count);
        if summary.count > 0 {
            ui.draw_list.push(DrawCmd::StrokedRoundedRect {
                rect: Rect::new(
                    coll_rect.x - 1.0,
                    coll_rect.y - 1.0,
                    coll_rect.w + 2.0,
                    coll_rect.h + 2.0,
                ),
                radius: 4.0,
                thickness: 1.5,
                color: Color::rgba(255, 168, 64, 240),
                clip: vp,
            });
        }
        if ui.button("eq_collisions_btn", &coll_label, coll_rect) {
            self.collisions_expanded = !self.collisions_expanded;
        }

        let freeze_rect = Rect::new(coll_rect.right() + 6.0, 6.0, 58.0, 22.0);
        let _ = ui.toggle_pill(
            "eq_spec_freeze",
            "Freeze",
            freeze_rect,
            &mut self.spectrum_cfg.freeze,
        );

        let tap_rect = Rect::new(freeze_rect.right() + 6.0, 6.0, 76.0, 22.0);
        let mut tap_idx = if self.spectrum_pre { 0 } else { 1 };
        if ui.segmented_row("eq_spec_tap", tap_rect, &["Pre", "Post"], &mut tap_idx) {
            self.spectrum_pre = tap_idx == 0;
        }

        let lat_samples = self.latency_snapshot.samples();
        let lat_text = format!("Lat: {lat_samples} smp");
        ui.draw_list.push(DrawCmd::Text {
            x: tap_rect.right() + 8.0,
            y: 13.0,
            text: lat_text,
            scale: 1,
            color: ui.theme.text_muted,
            clip: vp,
            italic: false,
        });

        // Left Band List Sidebar
        ui.draw_list.push(DrawCmd::FilledRoundedRect {
            rect: sidebar_rect,
            radius: 4.0,
            color: ui.theme.surface,
            clip: vp,
        });
        ui.draw_list.push(DrawCmd::StrokedRoundedRect {
            rect: sidebar_rect,
            radius: 4.0,
            thickness: 1.0,
            color: ui.theme.border,
            clip: vp,
        });

        let band_count_text = format!("BANDS {}/{}", self.active_band_indices.len(), MAX_ACTIVE_BANDS);
        ui.draw_list.push(DrawCmd::Text {
            x: sidebar_rect.x + 8.0,
            y: sidebar_rect.y + 8.0,
            text: band_count_text,
            scale: 1,
            color: ui.theme.text_muted,
            clip: sidebar_rect,
            italic: false,
        });
        let add_rect = Rect::new(sidebar_rect.right() - 48.0, sidebar_rect.y + 4.0, 42.0, 18.0);
        if ui.button("eq_add_band", "+ Add", add_rect) {
            let _ = self.add_band(params);
        }

        let list_rect = Rect::new(
            sidebar_rect.x + 4.0,
            sidebar_rect.y + 26.0,
            sidebar_rect.w - 8.0,
            (sidebar_rect.h - 30.0).max(20.0),
        );
        let row_h = 22.0_f32;
        let max_rows = ((list_rect.h / row_h).floor() as usize).max(1);
        let mut removed_slot: Option<usize> = None;
        let mut selected_slot: Option<usize> = None;
        let visible_count = self.active_band_indices.len().min(max_rows);
        for row_idx in 0..visible_count {
            let b = self.active_band_indices[row_idx];
            let ry = list_rect.y + row_idx as f32 * row_h;
            let row_rect = Rect::new(list_rect.x, ry, list_rect.w, row_h - 2.0);
            let is_sel = self.selected_bands[b];
            if is_sel {
                ui.draw_list.push(DrawCmd::FilledRoundedRect {
                    rect: row_rect,
                    radius: 3.0,
                    color: ui.theme.surface_hot,
                    clip: list_rect,
                });
            }

            // Color tag
            let col = BAND_COLORS[b % BAND_COLORS.len()];
            ui.draw_list.push(DrawCmd::FilledRoundedRect {
                rect: Rect::new(row_rect.x + 2.0, row_rect.y + 4.0, 6.0, row_rect.h - 8.0),
                radius: 2.0,
                color: col,
                clip: list_rect,
            });

            let freq = self.plain_param(params, band_param(b, BandField::Frequency));
            let lbl = format!("B{} {}", b + 1, format_freq_short(freq));
            let sel_btn = Rect::new(row_rect.x + 10.0, row_rect.y, 70.0, row_rect.h);
            if ui.button(&format!("eq_band_sel_{b}"), &lbl, sel_btn) {
                selected_slot = Some(b);
            }

            let mut en = self.plain_param(params, band_param(b, BandField::Enabled)) >= 0.5;
            let en_rect = Rect::new(row_rect.right() - 62.0, row_rect.y + 1.0, 18.0, row_rect.h - 2.0);
            if ui.toggle_pill(&format!("eq_band_en_{b}"), "E", en_rect, &mut en) {
                self.commit_instant(params, band_param(b, BandField::Enabled), if en { 1.0 } else { 0.0 });
            }

            let mut solo = self.plain_param(params, band_param(b, BandField::Solo)) >= 0.5;
            let solo_rect = Rect::new(row_rect.right() - 41.0, row_rect.y + 1.0, 18.0, row_rect.h - 2.0);
            if ui.toggle_pill(&format!("eq_band_solo_{b}"), "S", solo_rect, &mut solo) {
                self.commit_instant(params, band_param(b, BandField::Solo), if solo { 1.0 } else { 0.0 });
            }

            let rm_rect = Rect::new(row_rect.right() - 20.0, row_rect.y + 1.0, 18.0, row_rect.h - 2.0);
            if ui.button(&format!("eq_band_rm_{b}"), "X", rm_rect) {
                removed_slot = Some(b);
            }
        }
        if let Some(slot) = selected_slot {
            self.select_only_band(slot);
        }
        if let Some(slot) = removed_slot {
            self.remove_band(params, slot);
        }

        // Build curves: peers behind, own curve on top
        let spectrum_overlay = SpectrumOverlay {
            points: &self.spectrum_pts,
            color: if self.spectrum_pre {
                Color::rgba(148, 176, 255, 190)
            } else {
                Color::rgba(96, 188, 255, 200)
            },
            thickness: 1.5,
            fill_top_alpha: 75,
            fill_bottom_alpha: 10,
            visible: true,
        };
        let mut curves: Vec<PlotCurve<'_>> = Vec::with_capacity(self.peer_meta.len() + 1);
        for (idx, &(peer_id, _)) in self.peer_meta.iter().enumerate() {
            curves.push(PlotCurve {
                points: &self.peer_pts_bufs[idx],
                color: peer_color(peer_id),
                thickness: 1.6,
                fill_to_zero_db: false,
                fill_top_alpha: 0,
                fill_bottom_alpha: 0,
            });
        }
        curves.push(PlotCurve {
            points: &self.curve_pts,
            color: Color::rgba(45, 226, 166, 255),
            thickness: 2.2,
            fill_to_zero_db: true,
            fill_top_alpha: 95,
            fill_bottom_alpha: 10,
        });

        let xf = ui.plot_with_spectrum(
            "eq_plot",
            plot_rect,
            &self.plot_cfg,
            &mut self.plot_state,
            &self.spectrum_cfg,
            &[spectrum_overlay],
            &curves,
        );

        // Collision markers along the bottom of the plot
        let inner_clip = xf.inner_rect.intersect(vp);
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
                let col = if sum >= 9.0 {
                    Color::rgba(255, 86, 86, 210)
                } else {
                    Color::rgba(255, 178, 64, 195)
                };
                ui.draw_list.push(DrawCmd::FilledRoundedRect {
                    rect: Rect::new(x_prev, xf.inner_rect.bottom() - 6.0, bar_w, 6.0),
                    radius: 1.0,
                    color: col,
                    clip: inner_clip,
                });
            }
        }

        // Peer names at the right edge of the plot
        for (idx, &(peer_id, ref peer_name)) in self.peer_meta.iter().enumerate() {
            let (tw, _) = ui.measure_ui_text(peer_name);
            let lx = (xf.inner_rect.right() - tw - 8.0).max(xf.inner_rect.x + 4.0);
            let ly = xf.inner_rect.y + 8.0 + idx as f32 * 14.0;
            ui.draw_list.push(DrawCmd::Text {
                x: lx,
                y: ly,
                text: peer_name.clone(),
                scale: 1,
                color: peer_color(peer_id),
                clip: inner_clip,
                italic: false,
            });
        }

        // Build handles for present bands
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

        // Spectrum peak grab when frozen, or click-to-place spectrum grab when clicking empty plot
        let preset_panel_rect = Rect::new(352.0, HEADER_H + 2.0, 248.0, 220.0);
        let click_in_preset_overlay = self.preset_browser_open
            && preset_panel_rect.contains(ui.input().mouse_x, ui.input().mouse_y);

        if self.spectrum_cfg.freeze {
            if let Some(grab) = ui.spectrum_peak_grab(
                "eq_peak_grab",
                &xf,
                &self.spectrum_cfg,
                &self.curve_freqs,
                &self.spectrum_trace,
                &mut self.peak_grab_state,
            ) {
                if grab.committed {
                    let target = self
                        .handles
                        .iter()
                        .find(|h_item| h_item.selected)
                        .map(|h_item| h_item.id as usize)
                        .or_else(|| self.add_band(params));
                    if let Some(b) = target {
                        self.commit_instant_raw(params, band_param(b, BandField::Enabled), 1.0);
                        self.commit_instant_raw(
                            params,
                            band_param(b, BandField::Frequency),
                            grab.freq_hz as f32,
                        );
                        self.commit_instant_raw(params, band_param(b, BandField::Gain), grab.gain_db);
                        self.record_user_snapshot();
                    }
                }
            }
        } else {
            let mx = ui.input().mouse_x;
            let my = ui.input().mouse_y;
            let modifier = ui.input().shift_down || ui.input().ctrl_down;
            if !click_in_preset_overlay
                && ui.is_rect_hovered(xf.inner_rect)
                && ui.input().mouse_just_pressed
                && ui.active_id.is_none()
                && !modifier
            {
                let hit_existing = self.handles.iter().any(|h_item| {
                    let dx = mx - xf.freq_to_x(h_item.freq_hz);
                    let dy = my - xf.db_to_y(h_item.gain_db);
                    dx * dx + dy * dy <= 100.0
                });
                if !hit_existing {
                    let grab_freq = xf.x_to_freq(mx).clamp(10.0, 30_000.0) as f32;
                    let grab_gain = xf.y_to_db(my).clamp(-30.0, 30.0);
                    let target = self
                        .handles
                        .iter()
                        .find(|h_item| h_item.selected)
                        .map(|h_item| h_item.id as usize)
                        .or_else(|| self.add_band(params));
                    if let Some(b) = target {
                        self.band_present[b] = true;
                        self.select_only_band(b);
                        self.commit_instant_raw(params, band_param(b, BandField::Enabled), 1.0);
                        self.commit_instant_raw(
                            params,
                            band_param(b, BandField::Frequency),
                            grab_freq,
                        );
                        self.commit_instant_raw(params, band_param(b, BandField::Gain), grab_gain);
                        self.record_user_snapshot();
                        before[b] = (
                            grab_freq as f64,
                            grab_gain,
                            self.plain_param(params, band_param(b, BandField::Q)),
                        );
                        if let Some(existing) =
                            self.handles.iter_mut().find(|h_item| h_item.id as usize == b)
                        {
                            existing.freq_hz = grab_freq as f64;
                            existing.gain_db = grab_gain;
                            existing.selected = true;
                            existing.enabled = true;
                        } else {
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
            }
        }

        let was_dragging = self.handle_state.dragging;
        let prev_drag_band = self.drag_band;
        let action = ui.graph_handles("eq_handles", &xf, &mut self.handles, &mut self.handle_state);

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

        // Keyboard ruler aligned with plot inner rect
        let ruler_rect = Rect::new(
            xf.inner_rect.x,
            plot_rect.bottom() + 4.0,
            xf.inner_rect.w,
            RULER_H,
        );
        if let Some(drag_b) = self.drag_band {
            if let Some(h_item) = self.handles.iter().find(|h| h.id as usize == drag_b) {
                let mut snap_freq = h_item.freq_hz;
                let before_snap = snap_freq;
                let snapped = ui.keyboard_ruler(
                    "eq_kb_ruler",
                    ruler_rect,
                    &xf,
                    &self.kb_cfg,
                    Some(&mut snap_freq),
                );
                if snapped.is_some() && (snap_freq - before_snap).abs() > 1e-4 {
                    let idx = band_param(drag_b, BandField::Frequency);
                    let norm = self.norm_param(idx, snap_freq as f32);
                    params.perform_edit(idx, norm);
                }
            }
        } else {
            ui.keyboard_ruler("eq_kb_ruler", ruler_rect, &xf, &self.kb_cfg, None);
        }

        // Readout under pointer while dragging, or beside first selected band
        let readout_handle = if let Some(drag_b) = self.drag_band {
            self.handles.iter().find(|h| h.id as usize == drag_b)
        } else {
            self.handles.iter().find(|h| h.selected)
        };
        if let Some(h_item) = readout_handle {
            let b = h_item.id as usize;
            let mut ro = ReadoutValues {
                freq_hz: h_item.freq_hz,
                gain_db: h_item.gain_db,
                q: h_item.q,
            };
            let (ax, ay) = if self.drag_band.is_some() {
                (ui.input().mouse_x, ui.input().mouse_y)
            } else {
                (xf.freq_to_x(h_item.freq_hz), xf.db_to_y(h_item.gain_db))
            };
            let res = ui.handle_readout("eq_readout", ax, ay, xf.inner_rect, &mut ro);
            if res.changed {
                if (ro.freq_hz - h_item.freq_hz).abs() > 1e-4 {
                    self.commit_instant(
                        params,
                        band_param(b, BandField::Frequency),
                        ro.freq_hz as f32,
                    );
                }
                if (ro.gain_db - h_item.gain_db).abs() > 1e-4 {
                    self.commit_instant(params, band_param(b, BandField::Gain), ro.gain_db);
                }
                if (ro.q - h_item.q).abs() > 1e-4 {
                    self.commit_instant(params, band_param(b, BandField::Q), ro.q);
                }
            }
        }

        // Stereo level meter + Dynamic GR / Detector readout
        let channels = [
            MeterChannel {
                label: "L",
                peak_db: self.meter_snapshot.left_peak_db(),
                rms_db: self.meter_snapshot.left_rms_db(),
                peak_hold_db: self.meter_snapshot.left_hold_db(),
            },
            MeterChannel {
                label: "R",
                peak_db: self.meter_snapshot.right_peak_db(),
                rms_db: self.meter_snapshot.right_rms_db(),
                peak_hold_db: self.meter_snapshot.right_hold_db(),
            },
        ];
        ui.meter_widget("eq_meter", meter_rect, &channels, &self.meter_cfg);

        let gr_box = Rect::new(
            meter_rect.x,
            meter_rect.bottom() + 4.0,
            meter_rect.w,
            58.0,
        );
        ui.draw_list.push(DrawCmd::FilledRoundedRect {
            rect: gr_box,
            radius: 3.0,
            color: ui.theme.surface,
            clip: vp,
        });
        ui.draw_list.push(DrawCmd::StrokedRoundedRect {
            rect: gr_box,
            radius: 3.0,
            thickness: 1.0,
            color: ui.theme.border,
            clip: vp,
        });
        let gr_l = self.meter_snapshot.gain_reduction_left_db();
        let det_db = self.meter_snapshot.detector_level_db();
        let gr_frac = (gr_l.abs() / 24.0).clamp(0.0, 1.0);
        ui.progress_bar(
            "eq_gr_bar",
            Rect::new(gr_box.x + 4.0, gr_box.y + 6.0, gr_box.w - 8.0, 12.0),
            gr_frac,
            None,
        );
        ui.draw_list.push(DrawCmd::Text {
            x: gr_box.x + 6.0,
            y: gr_box.y + 24.0,
            text: format!("GR {:+.1}dB", gr_l),
            scale: 1,
            color: ui.theme.text,
            clip: gr_box,
            italic: false,
        });
        ui.draw_list.push(DrawCmd::Text {
            x: gr_box.x + 6.0,
            y: gr_box.y + 40.0,
            text: if det_db > -140.0 {
                format!("DT {:.0}dB", det_db)
            } else {
                "DT ---".to_string()
            },
            scale: 1,
            color: ui.theme.text_muted,
            clip: gr_box,
            italic: false,
        });

        // Bottom Deck: Per-Band Control Panel + Output Section
        let band_panel_rect = Rect::new(8.0, deck_y, (w - OUTPUT_W - 24.0).max(320.0), DECK_H);
        let out_panel_rect = Rect::new(band_panel_rect.right() + 8.0, deck_y, OUTPUT_W, DECK_H);

        ui.draw_list.push(DrawCmd::FilledRoundedRect {
            rect: band_panel_rect,
            radius: 4.0,
            color: ui.theme.surface,
            clip: vp,
        });
        ui.draw_list.push(DrawCmd::StrokedRoundedRect {
            rect: band_panel_rect,
            radius: 4.0,
            thickness: 1.0,
            color: ui.theme.border,
            clip: vp,
        });

        let selected_band = self
            .active_band_indices
            .iter()
            .copied()
            .find(|&b| self.selected_bands[b]);

        if let Some(b) = selected_band {
            let top_y = band_panel_rect.y + 6.0;
            let row_h_ctl = 20.0;
            let mut cx = band_panel_rect.x + 8.0;

            ui.draw_list.push(DrawCmd::Text {
                x: cx,
                y: top_y + 5.0,
                text: format!("B{}", b + 1),
                scale: 1,
                color: BAND_COLORS[b % BAND_COLORS.len()],
                clip: band_panel_rect,
                italic: false,
            });
            cx += 26.0;

            let mut shape_idx =
                (self.plain_param(params, band_param(b, BandField::Shape)).round() as isize)
                    .clamp(0, (BAND_SHAPE_VARIANTS.len() - 1) as isize) as usize;
            if ui.dropdown(
                "eq_sel_shape",
                Rect::new(cx, top_y, 84.0, row_h_ctl),
                BAND_SHAPE_VARIANTS,
                &mut shape_idx,
            ) {
                self.commit_instant(params, band_param(b, BandField::Shape), shape_idx as f32);
            }
            cx += 88.0;

            let mut plc_idx =
                (self.plain_param(params, band_param(b, BandField::Placement)).round() as isize)
                    .clamp(0, (PLACEMENT_VARIANTS.len() - 1) as isize) as usize;
            if ui.dropdown(
                "eq_sel_placement",
                Rect::new(cx, top_y, 88.0, row_h_ctl),
                PLACEMENT_VARIANTS,
                &mut plc_idx,
            ) {
                self.commit_instant(params, band_param(b, BandField::Placement), plc_idx as f32);
            }
            cx += 92.0;

            let mut phs_idx =
                (self.plain_param(params, band_param(b, BandField::Phase)).round() as isize)
                    .clamp(0, 1) as usize;
            if ui.segmented_row(
                "eq_sel_phase",
                Rect::new(cx, top_y, 76.0, row_h_ctl),
                &["Zero", "Lin"],
                &mut phs_idx,
            ) {
                self.commit_instant(params, band_param(b, BandField::Phase), phs_idx as f32);
            }
            cx += 80.0;

            let mut solo = self.plain_param(params, band_param(b, BandField::Solo)) >= 0.5;
            if ui.toggle_pill(
                "eq_sel_solo",
                "Solo",
                Rect::new(cx, top_y, 42.0, row_h_ctl),
                &mut solo,
            ) {
                self.commit_instant(params, band_param(b, BandField::Solo), if solo { 1.0 } else { 0.0 });
            }
            cx += 46.0;

            let mut brk = self.plain_param(params, band_param(b, BandField::Brickwall)) >= 0.5;
            if ui.toggle_pill(
                "eq_sel_brickwall",
                "Brk",
                Rect::new(cx, top_y, 38.0, row_h_ctl),
                &mut brk,
            ) {
                self.commit_instant(params, band_param(b, BandField::Brickwall), if brk { 1.0 } else { 0.0 });
            }
            cx += 42.0;

            let mut dyn_on = self.plain_param(params, band_param(b, BandField::DynEnabled)) >= 0.5;
            if ui.toggle_pill(
                "eq_sel_dyn_en",
                "Dyn",
                Rect::new(cx, top_y, 40.0, row_h_ctl),
                &mut dyn_on,
            ) {
                self.commit_instant(
                    params,
                    band_param(b, BandField::DynEnabled),
                    if dyn_on { 1.0 } else { 0.0 },
                );
            }
            cx += 44.0;

            let mut dyn_mode =
                (self.plain_param(params, band_param(b, BandField::DynMode)).round() as isize)
                    .clamp(0, 1) as usize;
            if ui.segmented_row(
                "eq_sel_dyn_mode",
                Rect::new(cx, top_y, 68.0, row_h_ctl),
                &["Cmp", "Exp"],
                &mut dyn_mode,
            ) {
                self.commit_instant(params, band_param(b, BandField::DynMode), dyn_mode as f32);
            }
            cx += 72.0;

            let mut trig =
                (self.plain_param(params, band_param(b, BandField::TriggerSource)).round() as isize)
                    .clamp(0, 1) as usize;
            if ui.segmented_row(
                "eq_sel_trig",
                Rect::new(cx, top_y, 72.0, row_h_ctl),
                &["Main", "SC"],
                &mut trig,
            ) {
                self.commit_instant(params, band_param(b, BandField::TriggerSource), trig as f32);
            }

            // 10 knobs row
            let knobs_y = band_panel_rect.y + 34.0;
            let knobs_h = DECK_H - 42.0;
            let avail_w = band_panel_rect.w - 16.0;
            let col_w = (avail_w / 10.0).max(48.0);

            let freq = self.plain_param(params, band_param(b, BandField::Frequency));
            let gain = self.plain_param(params, band_param(b, BandField::Gain));
            let q = self.plain_param(params, band_param(b, BandField::Q));
            let slope = self.plain_param(params, band_param(b, BandField::Slope));
            let thr = self.plain_param(params, band_param(b, BandField::DynThresholdDb));
            let rat = self.plain_param(params, band_param(b, BandField::DynRatio));
            let rng = self.plain_param(params, band_param(b, BandField::DynRangeDb));
            let knee = self.plain_param(params, band_param(b, BandField::DynKneeDb));
            let atk = self.plain_param(params, band_param(b, BandField::DynAttackMs));
            let rel = self.plain_param(params, band_param(b, BandField::DynReleaseMs));

            let knob_specs = [
                ("eq_k_freq", "FREQ", band_param(b, BandField::Frequency), format_freq_short(freq)),
                ("eq_k_gain", "GAIN", band_param(b, BandField::Gain), format!("{:+.1}", gain)),
                ("eq_k_q", "Q", band_param(b, BandField::Q), format!("{:.2}", q)),
                ("eq_k_slp", "SLOPE", band_param(b, BandField::Slope), format!("{:.0}", slope)),
                ("eq_k_thr", "THR", band_param(b, BandField::DynThresholdDb), format!("{:.0}", thr)),
                ("eq_k_rat", "RATIO", band_param(b, BandField::DynRatio), format!("{:.1}:1", rat)),
                ("eq_k_rng", "RANGE", band_param(b, BandField::DynRangeDb), format!("{:.1}", rng)),
                ("eq_k_knee", "KNEE", band_param(b, BandField::DynKneeDb), format!("{:.1}", knee)),
                ("eq_k_atk", "ATK", band_param(b, BandField::DynAttackMs), format!("{:.1}", atk)),
                ("eq_k_rel", "REL", band_param(b, BandField::DynReleaseMs), format!("{:.0}", rel)),
            ];

            for (idx, (kid, klbl, pidx, val_str)) in knob_specs.iter().enumerate() {
                let kr = Rect::new(
                    band_panel_rect.x + 8.0 + idx as f32 * col_w,
                    knobs_y,
                    col_w - 4.0,
                    knobs_h,
                );
                self.knob_param(ui, params, kid, klbl, kr, *pidx, val_str);
            }
        } else {
            ui.draw_list.push(DrawCmd::Text {
                x: band_panel_rect.x + 16.0,
                y: band_panel_rect.y + 62.0,
                text: "Click '+ Add' or click the spectrum plot to add an EQ band".to_string(),
                scale: 1,
                color: ui.theme.text_muted,
                clip: band_panel_rect,
                italic: false,
            });
        }

        // Output Section (Bottom Right)
        ui.draw_list.push(DrawCmd::FilledRoundedRect {
            rect: out_panel_rect,
            radius: 4.0,
            color: ui.theme.surface,
            clip: vp,
        });
        ui.draw_list.push(DrawCmd::StrokedRoundedRect {
            rect: out_panel_rect,
            radius: 4.0,
            thickness: 1.0,
            color: ui.theme.border,
            clip: vp,
        });
        ui.draw_list.push(DrawCmd::Text {
            x: out_panel_rect.x + 10.0,
            y: out_panel_rect.y + 8.0,
            text: "OUTPUT".to_string(),
            scale: 1,
            color: ui.theme.text_muted,
            clip: out_panel_rect,
            italic: false,
        });

        let out_gain = self.plain_param(params, OUTPUT_GAIN_PARAM);
        let ag_tgt = self.plain_param(params, AUTO_GAIN_TARGET_PARAM);
        self.knob_param(
            ui,
            params,
            "eq_k_out_gain",
            "GAIN",
            Rect::new(out_panel_rect.x + 8.0, out_panel_rect.y + 26.0, 90.0, 82.0),
            OUTPUT_GAIN_PARAM,
            &format!("{:+.1}dB", out_gain),
        );
        self.knob_param(
            ui,
            params,
            "eq_k_ag_tgt",
            "TARGET",
            Rect::new(out_panel_rect.x + 108.0, out_panel_rect.y + 26.0, 90.0, 82.0),
            AUTO_GAIN_TARGET_PARAM,
            &format!("{:.0}LU", ag_tgt),
        );

        let toggle_y = out_panel_rect.bottom() - 28.0;
        let mut ag_on = self.plain_param(params, AUTO_GAIN_PARAM) >= 0.5;
        if ui.toggle_pill(
            "eq_out_autogain",
            "AutoG",
            Rect::new(out_panel_rect.x + 8.0, toggle_y, 62.0, 20.0),
            &mut ag_on,
        ) {
            self.commit_instant(params, AUTO_GAIN_PARAM, if ag_on { 1.0 } else { 0.0 });
        }

        let mut inv_on = self.plain_param(params, PHASE_INVERT_PARAM) >= 0.5;
        if ui.toggle_pill(
            "eq_out_invert",
            "Inv",
            Rect::new(out_panel_rect.x + 74.0, toggle_y, 56.0, 20.0),
            &mut inv_on,
        ) {
            self.commit_instant(params, PHASE_INVERT_PARAM, if inv_on { 1.0 } else { 0.0 });
        }

        let mut mono_on = self.plain_param(params, MONO_PARAM) >= 0.5;
        if ui.toggle_pill(
            "eq_out_mono",
            "Mono",
            Rect::new(out_panel_rect.x + 134.0, toggle_y, 62.0, 20.0),
            &mut mono_on,
        ) {
            self.commit_instant(params, MONO_PARAM, if mono_on { 1.0 } else { 0.0 });
        }

        // Preset browser overlay (drawn via ImContext popup stack so it blocks underlying plot/handles)
        if let Some(pop_rect) =
            ui.begin_popup_sized("eq_preset_popup", preset_btn_rect, 248.0, 220.0)
        {
            ui.overlay_draw_list.push(DrawCmd::StrokedRoundedRect {
                rect: pop_rect,
                radius: 4.0,
                thickness: 1.5,
                color: ui.theme.accent,
                clip: vp,
            });
            ui.overlay_draw_list.push(DrawCmd::Text {
                x: pop_rect.x + 8.0,
                y: pop_rect.y + 8.0,
                text: "PRESET BANK".to_string(),
                scale: 1,
                color: ui.theme.text_muted,
                clip: pop_rect,
                italic: false,
            });
            if ui.button(
                "eq_preset_close",
                "Close",
                Rect::new(pop_rect.right() - 48.0, pop_rect.y + 5.0, 42.0, 18.0),
            ) {
                ui.close_popup("eq_preset_popup");
                self.preset_browser_open = false;
            }

            let name_r = Rect::new(pop_rect.x + 8.0, pop_rect.y + 28.0, 122.0, 22.0);
            let _ = ui.text_edit("eq_preset_name", name_r, &mut self.preset_name_edit);

            let cap_r = Rect::new(name_r.right() + 4.0, pop_rect.y + 28.0, 54.0, 22.0);
            if ui.button("eq_preset_capture", "Save", cap_r) {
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

            let apply_r = Rect::new(cap_r.right() + 4.0, pop_rect.y + 28.0, 48.0, 22.0);
            let mut do_apply_selected = ui.button("eq_preset_apply", "Load", apply_r);

            self.preset_labels.clear();
            if let Ok(st) = self.shared_state.lock() {
                for p in st.bank().presets() {
                    self.preset_labels.push(format!("{} ({})", p.name, p.folder));
                }
            }
            let item_refs: Vec<&str> = self.preset_labels.iter().map(|s| s.as_str()).collect();
            let list_r = Rect::new(
                pop_rect.x + 8.0,
                pop_rect.y + 56.0,
                pop_rect.w - 16.0,
                pop_rect.h - 64.0,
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

        // Resize grip
        if let Some((nw, nh)) =
            ui.resize_grip("eq_resize", vp, w as u32, h as u32, &mut self.grip_state)
        {
            params.request_resize(nw, nh);
        }
    }
}
