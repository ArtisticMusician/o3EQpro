mod analyzer;
mod band_panel;
mod instance_list;
mod output_section;
mod sprites;
mod theme;
mod top_bar;

use std::sync::{Arc, Mutex};

use o3crust::gui::{ParamHost, PluginEditor};
use o3crust::imgui::graph_widgets::{
    GraphHandle, HandleInteractionState, KeyboardRulerConfig, PeakGrabState, PlotConfig,
    PlotState, ResizeGripState, SpectrumDisplayConfig, SpectrumTraceState,
};
use o3crust::imgui::layout::Rect;
use o3crust::imgui::text_edit::TextEdit;
use o3crust::imgui::widgets::{ImContext, WidgetId};
use o3crust::instance_registry::InstanceRegistry;
use o3crust::params::{LimitsInfo, ParamStore};
use o3dsp::synthesis::filters::{
    ChannelPlacement, FilterChain, FilterShape, SketchBand, SpectrumAccumulator,
    analyze_audio_buffer_spectrum, compute_eq_match, fit_eq_sketch,
};
use o3dsp::synthesis::spectral::log_spectrum::SpectrumFeed;

use crate::params::{
    BandField, EQ_BANDS, GAIN_Q_INTERACTION_PARAM, MAX_ACTIVE_BANDS, PROCESSING_MODE_PARAM,
    band_param,
};
use crate::shared::{
    AuditionState, CollisionSummary, CurveSnapshot, EmphasizeState, EqClipboard,
    EqClipboardPayload, InstanceSharedState, LatencySnapshot, MeterSnapshot, PEER_BINS,
    PeerExtrasRegistry, SPECTRUM_BINS, compute_collisions,
};
use crate::state::EqState;
use theme::{FontSet, PROQ_THEME, ensure_fonts};

pub const TOP_BAR_H: f32 = 34.0;
pub const BOTTOM_BAR_H: f32 = 19.0;
pub const METER_W: f32 = 21.0;
/// Dense log-spaced display grid used for every curve drawn in the editor.
pub const DISP_BINS: usize = 480;
/// Pro-Q 4 places 0 dB at ~37% of the display height: the visible gain span is
/// `+0.966 * range` .. `-1.65 * range` while only `±range` is labelled.
pub const DB_TOP_FACTOR: f32 = 0.966;
pub const DB_BOTTOM_FACTOR: f32 = 1.65;
pub const PIANO_H: f32 = 62.0;

pub const EQ_RANGE_DB: [f32; 4] = [30.0, 12.0, 6.0, 3.0];
pub const ANALYZER_RANGE_DB: [f32; 3] = [60.0, 90.0, 120.0];
pub const ANALYZER_SPEED_DB_S: [f32; 3] = [12.0, 24.0, 48.0];
pub const ANALYZER_TILT_OPTS: [f32; 5] = [0.0, 1.5, 3.0, 4.5, 6.0];

pub struct EqEditor {
    feed: Arc<SpectrumFeed>,
    feed_pre: Arc<SpectrumFeed>,
    meter_snapshot: Arc<MeterSnapshot>,
    curve_snapshot: Arc<CurveSnapshot>,
    latency_snapshot: Arc<LatencySnapshot>,
    audition: Arc<AuditionState>,
    emphasize: Arc<EmphasizeState>,
    instance_shared: Arc<InstanceSharedState>,
    shared_state: Arc<Mutex<EqState>>,
    store: ParamStore,
    curve_freqs: [f64; SPECTRUM_BINS],
    disp_freqs: Vec<f64>,
    infos: &'static [LimitsInfo],

    fonts: Option<FontSet>,

    // Top bar / preset browser
    preset_browser_open: bool,
    preset_name_edit: TextEdit,
    loaded_preset_idx: Option<usize>,
    preset_selected_row: usize,
    preset_labels: Vec<String>,
    tooltips_enabled: bool,

    // Plot & Spectrum
    plot_cfg: PlotConfig,
    plot_state: PlotState,
    kb_cfg: KeyboardRulerConfig,
    spectrum_cfg: SpectrumDisplayConfig,
    spectrum_trace: SpectrumTraceState,
    spectrum_trace_pre: SpectrumTraceState,
    peak_grab_state: PeakGrabState,
    show_pre: bool,
    show_post: bool,
    show_sidechain: bool,
    show_collisions: bool,
    peak_grab_mode: bool,
    eq_sketch_mode: bool,
    sketch_active: bool,
    sketch_in_instance: bool,
    sketch_points: Vec<(f64, f32)>,
    sketch_preview: Vec<SketchBand>,
    empty_press_origin: Option<(f32, f32)>,
    eq_range_idx: usize,
    analyzer_range_idx: usize,
    analyzer_speed_idx: usize,
    analyzer_tilt_idx: usize,
    keyboard_open: bool,

    // Pre-allocated plot buffers
    spectrum_raw: [f32; SPECTRUM_BINS],
    spectrum_raw_pre: [f32; SPECTRUM_BINS],
    spectrum_pts: Vec<(f64, f32)>,
    spectrum_pts_pre: Vec<(f64, f32)>,
    curve_raw: [f32; SPECTRUM_BINS],
    curve_pts: Vec<(f64, f32)>,
    peer_raw_bufs: Vec<[f32; PEER_BINS]>,
    peer_pts_bufs: Vec<Vec<(f64, f32)>>,
    peer_meta: Vec<(u64, String)>,
    collision_sums: [f32; PEER_BINS],

    // UI-side per-band & per-channel curve evaluation
    ui_chain: FilterChain,
    ui_chain_sr: f32,
    ui_gain_q: bool,
    band_curve_db: Vec<Vec<f32>>,
    band_dyn_curve_db: Vec<Vec<f32>>,
    channel_curves_db: Vec<Vec<f32>>,
    channel_active: [bool; 5],
    last_band_sig: Vec<u64>,
    scratch_poly: Vec<(f32, f32)>,
    scratch_f64: Vec<f64>,
    output_popover_open: bool,

    // Band handles & selection
    handles: Vec<GraphHandle>,
    band_present: [bool; EQ_BANDS],
    active_band_indices: Vec<usize>,
    selected_bands: [bool; EQ_BANDS],
    handle_state: HandleInteractionState,
    drag_band: Option<usize>,
    drag_freq_open: bool,
    drag_gain_open: bool,
    active_knob: Option<(usize, WidgetId)>,
    knob_drag_y: f32,
    editing_knob: Option<(usize, WidgetId)>,
    knob_edit_buf: TextEdit,
    context_menu_band: Option<usize>,

    // Instance window
    instance_view_open: bool,
    instance_zoom: f32,
    instance_scroll_y: f32,
    instance_search: TextEdit,
    instance_filter_collisions: bool,
    hidden_peers: Vec<u64>,
    pinned_peers: Vec<u64>,
    focused_peer: Option<u64>,
    name_edit: TextEdit,
    last_committed_name: String,

    // EQ Match
    eq_match_open: bool,
    match_ref_peer: Option<u64>,
    match_ref_label: String,
    match_ref_spectrum: [f32; SPECTRUM_BINS],
    match_has_ref: bool,
    match_input_acc: SpectrumAccumulator,
    match_ref_acc: SpectrumAccumulator,
    match_recording_input: bool,
    match_recording_ref: bool,
    match_band_count: usize,
    match_amount: f32,

    // MIDI Learn
    midi_learn_active: bool,
    midi_armed_param_id: Option<String>,

    // Interface scaling & Full-Screen
    fullscreen_mode: bool,
    pre_fullscreen_size: (u32, u32),

    // Display intelligence
    auto_adjust_range: bool,
    show_param_display: bool,
    show_curve_preview: bool,

    // Interactive Help
    help_quick_ref_open: bool,

    grip_state: ResizeGripState,
}

impl EqEditor {
    pub fn plot_config() -> PlotConfig {
        PlotConfig {
            min_freq_hz: 9.1,
            max_freq_hz: 33_700.0,
            min_db: -30.0 * DB_BOTTOM_FACTOR,
            max_db: 30.0 * DB_TOP_FACTOR,
            db_step: 10.0,
            padding_left: 0.0,
            padding_right: 0.0,
            padding_top: 12.0,
            padding_bottom: 16.0,
            ..PlotConfig::default()
        }
    }

    pub fn plot_rect_for(w: f32, h: f32) -> Rect {
        Rect::new(
            0.0,
            TOP_BAR_H,
            (w - METER_W).max(200.0),
            (h - TOP_BAR_H - BOTTOM_BAR_H).max(160.0),
        )
    }

    pub fn meter_rect_for(w: f32, h: f32) -> Rect {
        Rect::new(
            (w - METER_W).max(0.0),
            TOP_BAR_H,
            METER_W,
            (h - TOP_BAR_H - BOTTOM_BAR_H).max(100.0),
        )
    }

    pub fn brand_wing_x(w: f32) -> f32 {
        (w * 0.11).clamp(12.0, 130.0)
    }

    // Deterministic button rects for UI and tests
    pub fn undo_rect_for(w: f32) -> Rect {
        Rect::new(Self::brand_wing_x(w) + 234.0, 6.0, 26.0, 22.0)
    }

    pub fn redo_rect_for(w: f32) -> Rect {
        Rect::new(Self::brand_wing_x(w) + 262.0, 6.0, 26.0, 22.0)
    }

    pub fn ab_rect_for(w: f32) -> Rect {
        Rect::new(Self::brand_wing_x(w) + 296.0, 6.0, 36.0, 22.0)
    }

    pub fn copy_ab_rect_for(w: f32) -> Rect {
        Rect::new(Self::brand_wing_x(w) + 334.0, 6.0, 34.0, 22.0)
    }

    pub fn preset_btn_rect_for(w: f32) -> Rect {
        let right_reserve = (w * 0.20).clamp(90.0, 210.0);
        let center_left = Self::brand_wing_x(w) + 404.0;
        let avail = (w - right_reserve - center_left).max(116.0);
        let btn_w = avail.min(200.0);
        let x = center_left + ((avail - btn_w) * 0.5).max(0.0);
        Rect::new(x, 6.0, btn_w, 22.0)
    }

    pub fn preset_popup_rect_for(w: f32, _h: f32) -> Rect {
        let anchor = Self::preset_btn_rect_for(w);
        let pw = 276.0_f32;
        let x = anchor.x.clamp(8.0, (w - pw - 8.0).max(8.0));
        Rect::new(x, anchor.bottom(), pw, 236.0)
    }

    pub fn preset_save_rect_for(w: f32, h: f32) -> Rect {
        let pop = Self::preset_popup_rect_for(w, h);
        Rect::new(pop.x + 150.0, pop.y + 30.0, 56.0, 22.0)
    }

    pub fn preset_load_rect_for(w: f32, h: f32) -> Rect {
        let pop = Self::preset_popup_rect_for(w, h);
        Rect::new(pop.x + 210.0, pop.y + 30.0, 56.0, 22.0)
    }

    pub fn add_band_rect_for(w: f32, h: f32) -> Rect {
        let tray = Self::bottom_tray_rect_for(w, h);
        Rect::new(tray.x + 26.0, tray.y + 3.0, 52.0, 20.0)
    }

    pub fn proc_mode_btn_rect_for(w: f32, h: f32) -> Rect {
        let tray = Self::bottom_tray_rect_for(w, h);
        let add_r = Self::add_band_rect_for(w, h);
        let inst_r = Self::instance_btn_rect_for(w, h);
        let left_zone_w = (inst_r.x - add_r.right()).max(80.0);
        let mode_w = 110.0_f32.min(left_zone_w);
        Rect::new(
            add_r.right() + (left_zone_w - mode_w).max(4.0) * 0.5,
            tray.y + 3.0,
            mode_w,
            20.0,
        )
    }

    pub fn instance_btn_rect_for(w: f32, h: f32) -> Rect {
        let tray = Self::bottom_tray_rect_for(w, h);
        let bw = 128.0_f32.min((tray.w * 0.24).max(80.0));
        Rect::new(tray.x + (tray.w - bw) * 0.5, tray.y + 3.0, bw, 20.0)
    }

    pub fn analyzer_btn_rect_for(w: f32, h: f32) -> Rect {
        let tray = Self::bottom_tray_rect_for(w, h);
        let out_r = Self::output_btn_rect_for(w, h);
        let bw = 132.0_f32.min((out_r.x - 52.0 - (tray.x + tray.w * 0.5 + 68.0)).max(96.0));
        Rect::new(out_r.x - bw - 52.0, tray.y + 3.0, bw, 20.0)
    }

    pub fn char_mode_btn_rect_for(w: f32, h: f32) -> Rect {
        let tray = Self::bottom_tray_rect_for(w, h);
        let out_r = Self::output_btn_rect_for(w, h);
        Rect::new(out_r.x - 48.0, tray.y + 3.0, 20.0, 20.0)
    }

    pub fn output_btn_rect_for(w: f32, h: f32) -> Rect {
        let tray = Self::bottom_tray_rect_for(w, h);
        Rect::new(tray.right() - 122.0, tray.y + 3.0, 96.0, 20.0)
    }

    pub fn midi_btn_rect_for(w: f32, h: f32) -> Rect {
        let tray = Self::bottom_tray_rect_for(w, h);
        Rect::new(tray.right() - 25.0, tray.y + 3.0, 23.0, 20.0)
    }

    pub fn resize_btn_rect_for(w: f32, _h: f32) -> Rect {
        Rect::new(w - 28.0, 6.0, 22.0, 22.0)
    }

    pub fn range_pill_rect_for(w: f32, h: f32) -> Rect {
        let pr = Self::plot_rect_for(w, h);
        Rect::new(pr.right() - 56.0, pr.y + 4.0, 52.0, 16.0)
    }

    pub fn help_btn_rect_for(w: f32, h: f32) -> Rect {
        let preset_r = Self::preset_btn_rect_for(w);
        let next_right = preset_r.right() + 24.0;
        let exp_r = Self::resize_btn_rect_for(w, h);
        Rect::new((next_right + 18.0).min(exp_r.x - 42.0), 6.0, 34.0, 22.0)
    }

    pub fn bottom_tray_rect_for(w: f32, h: f32) -> Rect {
        let y = (h - BOTTOM_BAR_H).max(TOP_BAR_H + 100.0);
        let side = ((w - 720.0) * 0.5).clamp(18.0, 152.0);
        Rect::new(side, y + 1.0, (w - side * 2.0).max(400.0), BOTTOM_BAR_H - 2.0)
    }

    pub fn keyboard_toggle_rect_for(_w: f32, h: f32) -> Rect {
        Rect::new(6.0, (h - 22.0).max(TOP_BAR_H + 20.0), 20.0, 16.0)
    }

    pub fn sketch_btn_rect_for(_w: f32, h: f32) -> Rect {
        let piano_btn_r = Self::keyboard_toggle_rect_for(_w, h);
        Rect::new(4.0, piano_btn_r.y - 20.0, 18.0, 16.0)
    }

    pub fn keyboard_rect_for(w: f32, h: f32) -> Rect {
        Rect::new(
            0.0,
            (h - PIANO_H).max(TOP_BAR_H + 100.0),
            (w - METER_W).max(200.0),
            PIANO_H,
        )
    }

    pub fn band_hud_rect_for_freq(
        w: f32,
        h: f32,
        dyn_expanded: bool,
        keyboard_open: bool,
        anchor_freq_hz: Option<f64>,
    ) -> Rect {
        Self::band_hud_rect_for_freq_rows(w, h, dyn_expanded, keyboard_open, anchor_freq_hz, 0)
    }

    pub fn band_hud_rect_for_freq_rows(
        w: f32,
        h: f32,
        dyn_expanded: bool,
        keyboard_open: bool,
        anchor_freq_hz: Option<f64>,
        extra_rows: usize,
    ) -> Rect {
        let plot_rect = Self::plot_rect_for(w, h);
        let cfg = Self::plot_config();
        let base_w: f32 = if dyn_expanded { 508.0 } else { 380.0 };
        let hud_w = base_w.min((plot_rect.w - 24.0).max(320.0));
        let hud_h = (if dyn_expanded { 114.0 } else { 108.0 }) + (extra_rows as f32 * 24.0);
        let bottom_offset = if keyboard_open { PIANO_H + 10.0 } else { 32.0 };
        let center_x = if let Some(f) = anchor_freq_hz {
            let inner_x = plot_rect.x + cfg.padding_left;
            let inner_w = (plot_rect.w - cfg.padding_left - cfg.padding_right).max(16.0);
            let t = ((f.clamp(cfg.min_freq_hz, cfg.max_freq_hz) / cfg.min_freq_hz).ln()
                / (cfg.max_freq_hz / cfg.min_freq_hz).ln())
                .clamp(0.0, 1.0) as f32;
            inner_x + t * inner_w
        } else {
            plot_rect.x + plot_rect.w * 0.5
        };
        let min_x = plot_rect.x + 28.0;
        let max_x = (plot_rect.right() - hud_w - 28.0).max(min_x);
        let x = (center_x - hud_w * 0.5).clamp(min_x, max_x);
        let y = (plot_rect.bottom() - bottom_offset - hud_h).max(plot_rect.y + 18.0);
        Rect::new(x, y, hud_w, hud_h)
    }

    pub fn band_hud_rect_for(w: f32, h: f32, dyn_expanded: bool, keyboard_open: bool) -> Rect {
        Self::band_hud_rect_for_freq(w, h, dyn_expanded, keyboard_open, None)
    }

    pub fn band_hud_close_rect_for(w: f32, h: f32, dyn_expanded: bool, keyboard_open: bool) -> Rect {
        let hud = Self::band_hud_rect_for_freq(w, h, dyn_expanded, keyboard_open, Some(1_000.0));
        Rect::new(hud.right() - 24.0, hud.y + 14.0, 16.0, 16.0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        feed: Arc<SpectrumFeed>,
        feed_pre: Arc<SpectrumFeed>,
        meter_snapshot: Arc<MeterSnapshot>,
        curve_snapshot: Arc<CurveSnapshot>,
        latency_snapshot: Arc<LatencySnapshot>,
        audition: Arc<AuditionState>,
        emphasize: Arc<EmphasizeState>,
        instance_shared: Arc<InstanceSharedState>,
        shared_state: Arc<Mutex<EqState>>,
        store: ParamStore,
        curve_freqs: [f64; SPECTRUM_BINS],
        infos: &'static [LimitsInfo],
    ) -> Self {
        let mut spectrum_trace = SpectrumTraceState::default();
        spectrum_trace.smoothed_db = vec![-144.0; SPECTRUM_BINS];
        let mut spectrum_trace_pre = SpectrumTraceState::default();
        spectrum_trace_pre.smoothed_db = vec![-144.0; SPECTRUM_BINS];

        let initial_name = instance_shared.name();
        let mut name_edit = TextEdit::with_text(&initial_name);
        name_edit.set_wrap(false);
        let mut preset_name_edit = TextEdit::with_text("User Preset");
        preset_name_edit.set_wrap(false);
        let mut instance_search = TextEdit::with_text("");
        instance_search.set_wrap(false);
        let mut knob_edit_buf = TextEdit::with_text("");
        knob_edit_buf.set_wrap(false);

        let mut spectrum_cfg = SpectrumDisplayConfig::default();
        spectrum_cfg.min_db = -90.0;
        spectrum_cfg.max_db = 0.0;
        spectrum_cfg.release_db_per_sec = ANALYZER_SPEED_DB_S[1];
        spectrum_cfg.tilt_db_per_oct = ANALYZER_TILT_OPTS[3]; // 4.5 dB/oct default like Pro-Q 4

        let mut ui_chain = FilterChain::new(48_000.0, EQ_BANDS);
        for b in ui_chain.bands_mut() {
            b.set_enabled(false);
            b.snap_ramp();
        }

        let prefs = crate::shared::UiPreferences::get();

        Self {
            feed,
            feed_pre,
            meter_snapshot,
            curve_snapshot,
            latency_snapshot,
            audition,
            emphasize,
            instance_shared,
            shared_state,
            store,
            curve_freqs,
            disp_freqs: (0..DISP_BINS)
                .map(|i| {
                    let t = i as f64 / (DISP_BINS - 1) as f64;
                    8.0 * (36_000.0_f64 / 8.0).powf(t)
                })
                .collect(),
            infos,
            fonts: None,
            preset_browser_open: false,
            preset_name_edit,
            loaded_preset_idx: None,
            preset_selected_row: 0,
            preset_labels: Vec::with_capacity(32),
            tooltips_enabled: true,
            plot_cfg: Self::plot_config(),
            plot_state: PlotState::default(),
            kb_cfg: KeyboardRulerConfig::default(),
            spectrum_cfg,
            spectrum_trace,
            spectrum_trace_pre,
            peak_grab_state: PeakGrabState::default(),
            show_pre: true,
            show_post: true,
            show_sidechain: false,
            show_collisions: true,
            peak_grab_mode: false,
            eq_sketch_mode: false,
            sketch_active: false,
            sketch_in_instance: false,
            sketch_points: Vec::with_capacity(512),
            sketch_preview: Vec::with_capacity(MAX_ACTIVE_BANDS),
            empty_press_origin: None,
            eq_range_idx: 0,
            analyzer_range_idx: 1,
            analyzer_speed_idx: 1,
            analyzer_tilt_idx: 3,
            keyboard_open: false,
            spectrum_raw: [-144.0; SPECTRUM_BINS],
            spectrum_raw_pre: [-144.0; SPECTRUM_BINS],
            spectrum_pts: Vec::with_capacity(SPECTRUM_BINS),
            spectrum_pts_pre: Vec::with_capacity(SPECTRUM_BINS),
            curve_raw: [0.0; SPECTRUM_BINS],
            curve_pts: Vec::with_capacity(DISP_BINS),
            peer_raw_bufs: Vec::with_capacity(16),
            peer_pts_bufs: Vec::with_capacity(16),
            peer_meta: Vec::with_capacity(16),
            collision_sums: [0.0; PEER_BINS],
            ui_chain,
            ui_chain_sr: 48_000.0,
            ui_gain_q: false,
            band_curve_db: vec![vec![0.0; DISP_BINS]; EQ_BANDS],
            band_dyn_curve_db: vec![vec![0.0; DISP_BINS]; EQ_BANDS],
            channel_curves_db: vec![vec![0.0; DISP_BINS]; 5],
            channel_active: [false; 5],
            last_band_sig: vec![u64::MAX; EQ_BANDS],
            scratch_poly: Vec::with_capacity(SPECTRUM_BINS + 4),
            scratch_f64: vec![0.0; DISP_BINS],
            output_popover_open: false,
            handles: Vec::with_capacity(EQ_BANDS),
            band_present: [false; EQ_BANDS],
            active_band_indices: Vec::with_capacity(EQ_BANDS),
            selected_bands: [false; EQ_BANDS],
            handle_state: HandleInteractionState::default(),
            drag_band: None,
            drag_freq_open: false,
            drag_gain_open: false,
            active_knob: None,
            knob_drag_y: 0.0,
            editing_knob: None,
            knob_edit_buf,
            context_menu_band: None,
            instance_view_open: false,
            instance_zoom: 0.65,
            instance_scroll_y: 0.0,
            instance_search,
            instance_filter_collisions: false,
            hidden_peers: Vec::with_capacity(16),
            pinned_peers: Vec::with_capacity(16),
            focused_peer: None,
            name_edit,
            last_committed_name: initial_name,
            eq_match_open: false,
            match_ref_peer: None,
            match_ref_label: "None".to_string(),
            match_ref_spectrum: [-144.0; SPECTRUM_BINS],
            match_has_ref: false,
            match_input_acc: SpectrumAccumulator::new(SPECTRUM_BINS),
            match_ref_acc: SpectrumAccumulator::new(SPECTRUM_BINS),
            match_recording_input: false,
            match_recording_ref: false,
            match_band_count: 8,
            match_amount: 1.0,
            midi_learn_active: false,
            midi_armed_param_id: None,
            fullscreen_mode: prefs.fullscreen,
            pre_fullscreen_size: prefs.preferred_size,
            auto_adjust_range: prefs.auto_adjust_range,
            show_param_display: prefs.show_param_display,
            show_curve_preview: prefs.show_curve_preview,
            help_quick_ref_open: false,
            grip_state: ResizeGripState::default(),
        }
    }

    #[inline]
    pub fn set_spectrum_pre(&mut self, pre: bool) {
        self.show_pre = pre;
        self.show_post = !pre;
    }

    #[inline]
    pub fn is_spectrum_pre(&self) -> bool {
        self.show_pre && !self.show_post
    }

    #[inline]
    pub fn set_keyboard_open(&mut self, open: bool) {
        self.keyboard_open = open;
    }

    #[inline]
    pub fn set_instance_view_open(&mut self, open: bool) {
        self.instance_view_open = open;
    }

    #[inline]
    pub(crate) fn plain_param(&self, params: &dyn ParamHost, index: usize) -> f32 {
        let norm = params.get_normalized(index);
        self.infos[index].range.unnormalize(norm)
    }

    #[inline]
    pub(crate) fn norm_param(&self, index: usize, plain: f32) -> f32 {
        let range = self.infos[index].range;
        range.normalize(range.clamp_plain(plain))
    }

    pub(crate) fn record_user_snapshot(&self) {
        if let Ok(mut st) = self.shared_state.lock() {
            st.snapshot(&self.store);
        }
    }

    pub(crate) fn resync_present_bands_from_params(&mut self, params: &dyn ParamHost) {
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

    pub(crate) fn commit_instant_raw(&self, params: &dyn ParamHost, index: usize, plain: f32) {
        let norm = self.norm_param(index, plain);
        params.begin_edit(index);
        params.perform_edit(index, norm);
        params.end_edit(index);
    }

    pub(crate) fn commit_instant(&self, params: &dyn ParamHost, index: usize, plain: f32) {
        self.commit_instant_raw(params, index, plain);
        self.record_user_snapshot();
    }

    pub(crate) fn select_only_band(&mut self, band: usize) {
        for b in 0..EQ_BANDS {
            self.selected_bands[b] = b == band;
        }
    }

    pub(crate) fn add_band(&mut self, params: &dyn ParamHost) -> Option<usize> {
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

    pub(crate) fn remove_band(&mut self, params: &dyn ParamHost, slot: usize) {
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

    pub(crate) fn commit_sketch_bands(&mut self, params: &dyn ParamHost) {
        let active_count = self.band_present.iter().filter(|&&p| p).count();
        let avail = MAX_ACTIVE_BANDS.saturating_sub(active_count);
        if avail == 0 || self.sketch_points.len() < 2 {
            self.sketch_points.clear();
            self.sketch_preview.clear();
            return;
        }
        let fitted = fit_eq_sketch(&self.sketch_points, self.ui_chain_sr, avail);
        let mut last_created: Option<usize> = None;
        for sb in fitted {
            let Some(slot) = (0..EQ_BANDS).find(|&b| !self.band_present[b]) else {
                break;
            };
            self.band_present[slot] = true;
            let shape_idx = FilterShape::ALL
                .iter()
                .position(|&s| s == sb.shape)
                .unwrap_or(0) as f32;
            self.commit_instant_raw(params, band_param(slot, BandField::Enabled), 1.0);
            self.commit_instant_raw(params, band_param(slot, BandField::Shape), shape_idx);
            self.commit_instant_raw(
                params,
                band_param(slot, BandField::Frequency),
                sb.frequency_hz,
            );
            self.commit_instant_raw(params, band_param(slot, BandField::Gain), sb.gain_db);
            self.commit_instant_raw(params, band_param(slot, BandField::Q), sb.q);
            self.commit_instant_raw(
                params,
                band_param(slot, BandField::Slope),
                sb.slope_db_per_oct,
            );
            last_created = Some(slot);
        }
        if let Some(slot) = last_created {
            self.select_only_band(slot);
            self.record_user_snapshot();
        }
        self.sketch_points.clear();
        self.sketch_preview.clear();
    }

    pub fn set_match_reference_spectrum(&mut self, label: &str, spec: &[f32]) {
        let n = self.match_ref_spectrum.len().min(spec.len());
        self.match_ref_spectrum[..n].copy_from_slice(&spec[..n]);
        self.match_ref_label = label.to_string();
        self.match_has_ref = true;
    }

    pub fn load_match_reference_wav_bytes(&mut self, label: &str, bytes: &[u8]) -> bool {
        let decoded = match o3dsp::audio::wav::decode(bytes)
            .or_else(|_| o3dsp::audio::aiff::decode(bytes))
        {
            Ok(b) => b,
            Err(_) => return false,
        };
        let Some(ch0) = decoded.channels().first() else {
            return false;
        };
        let spec = analyze_audio_buffer_spectrum(ch0, decoded.sample_rate(), &self.curve_freqs);
        self.set_match_reference_spectrum(label, &spec);
        true
    }

    pub fn load_match_reference_file(&mut self, path: &std::path::Path) -> bool {
        let Ok(bytes) = std::fs::read(path) else {
            return false;
        };
        let label = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Audio File");
        self.load_match_reference_wav_bytes(label, &bytes)
    }

    pub fn apply_eq_match(&mut self, params: &dyn ParamHost) -> usize {
        let mut inp_db = [-144.0_f32; SPECTRUM_BINS];
        if self.match_input_acc.frame_count() > 0 {
            self.match_input_acc.averaged_db(&mut inp_db);
        } else {
            inp_db.copy_from_slice(&self.spectrum_raw);
        }

        let mut ref_db = [-144.0_f32; SPECTRUM_BINS];
        if let Some(pid) = self.match_ref_peer {
            if let Some(live) = PeerExtrasRegistry::read_spectrum(pid) {
                ref_db = live;
            } else if self.match_has_ref {
                ref_db = self.match_ref_spectrum;
            }
        } else if self.match_ref_acc.frame_count() > 0 {
            self.match_ref_acc.averaged_db(&mut ref_db);
        } else if self.match_has_ref {
            ref_db = self.match_ref_spectrum;
        } else {
            return 0;
        }

        let active_count = self.band_present.iter().filter(|&&p| p).count();
        let avail = MAX_ACTIVE_BANDS.saturating_sub(active_count);
        let target_n = self.match_band_count.clamp(1, avail.max(1)).min(avail);
        if target_n == 0 {
            return 0;
        }
        let res = compute_eq_match(
            &inp_db,
            &ref_db,
            &self.curve_freqs,
            self.ui_chain_sr,
            target_n,
            self.match_amount,
        );
        let mut created = 0usize;
        let mut last_slot = None;
        for fb in res.bands {
            let Some(slot) = (0..EQ_BANDS).find(|&b| !self.band_present[b]) else {
                break;
            };
            self.band_present[slot] = true;
            let shape_idx = FilterShape::ALL
                .iter()
                .position(|&s| s == fb.shape)
                .unwrap_or(0) as f32;
            self.commit_instant_raw(params, band_param(slot, BandField::Enabled), 1.0);
            self.commit_instant_raw(params, band_param(slot, BandField::Shape), shape_idx);
            self.commit_instant_raw(
                params,
                band_param(slot, BandField::Frequency),
                fb.frequency_hz,
            );
            self.commit_instant_raw(params, band_param(slot, BandField::Gain), fb.gain_db);
            self.commit_instant_raw(params, band_param(slot, BandField::Q), fb.q);
            created += 1;
            last_slot = Some(slot);
        }
        if let Some(slot) = last_slot {
            self.select_only_band(slot);
            self.record_user_snapshot();
        }
        created
    }

    pub fn copy_full_eq_to_clipboard(&self, params: &dyn ParamHost) {
        let total = EQ_BANDS * crate::params::PARAMS_PER_BAND;
        let mut vals = Vec::with_capacity(total);
        for i in 0..total {
            vals.push(self.plain_param(params, i));
        }
        EqClipboard::set(EqClipboardPayload::FullEq(vals));
    }

    pub fn copy_band_to_clipboard(&self, params: &dyn ParamHost, band: usize) {
        if band >= EQ_BANDS {
            return;
        }
        let mut vals = Vec::with_capacity(crate::params::PARAMS_PER_BAND);
        for f in 0..crate::params::PARAMS_PER_BAND {
            vals.push(self.plain_param(params, band * crate::params::PARAMS_PER_BAND + f));
        }
        EqClipboard::set(EqClipboardPayload::SingleBand(vals));
    }

    pub fn paste_eq_from_clipboard(&mut self, params: &dyn ParamHost) -> bool {
        let Some(payload) = EqClipboard::get() else {
            return false;
        };
        match payload {
            EqClipboardPayload::FullEq(vals) => {
                let n = vals.len().min(EQ_BANDS * crate::params::PARAMS_PER_BAND);
                for (i, &v) in vals.iter().take(n).enumerate() {
                    self.commit_instant_raw(params, i, v);
                }
                self.resync_present_bands_from_params(params);
                self.record_user_snapshot();
                true
            }
            EqClipboardPayload::SingleBand(vals) => {
                let Some(slot) = self.add_band(params) else {
                    return false;
                };
                for (f, &v) in vals.iter().take(crate::params::PARAMS_PER_BAND).enumerate() {
                    self.commit_instant_raw(params, slot * crate::params::PARAMS_PER_BAND + f, v);
                }
                self.commit_instant_raw(params, band_param(slot, BandField::Enabled), 1.0);
                self.resync_present_bands_from_params(params);
                self.select_only_band(slot);
                self.record_user_snapshot();
                true
            }
        }
    }

    /// Handles drag-and-drop of WAV/AIFF audio files (for EQ Match).
    pub fn handle_dropped_file(&mut self, path: &std::path::Path, params: &dyn ParamHost) -> bool {
        if self.load_match_reference_file(path) {
            return self.apply_eq_match(params) > 0;
        }
        false
    }

    #[inline]
    pub(crate) fn any_popup_open(&self, ui: &ImContext) -> bool {
        self.output_popover_open
            || ui.is_popup_open("eq_preset_popup")
            || ui.is_popup_open("eq_proc_mode_popup")
            || ui.is_popup_open("eq_char_mode_popup")
            || ui.is_popup_open("eq_analyzer_popup")
            || ui.is_popup_open("eq_match_popup")
            || ui.is_popup_open("eq_shape_popup")
            || ui.is_popup_open("eq_slope_popup")
            || ui.is_popup_open("eq_placement_popup")
            || ui.is_popup_open("eq_band_ctx")
            || ui.is_popup_open("eq_midi_popup")
            || ui.is_popup_open("eq_resize_popup")
            || ui.is_popup_open("eq_range_popup")
            || ui.is_popup_open("eq_help_popup")
            || self.help_quick_ref_open
    }

    fn sync_ui_curves(&mut self, params: &dyn ParamHost) {
        let mode_idx = (self.plain_param(params, PROCESSING_MODE_PARAM).round() as usize).min(2);
        let target_sr = if mode_idx == 1 { 192_000.0 } else { 48_000.0 };
        let gq = self.plain_param(params, GAIN_Q_INTERACTION_PARAM) >= 0.5;
        if (target_sr - self.ui_chain_sr).abs() > 1.0 || gq != self.ui_gain_q {
            self.ui_chain_sr = target_sr;
            self.ui_gain_q = gq;
            self.ui_chain.set_sample_rate(target_sr);
            self.ui_chain.set_gain_q_interaction(gq);
            self.last_band_sig.fill(u64::MAX);
        }

        let mut any_dirty = false;
        for b in 0..EQ_BANDS {
            let enabled = self.plain_param(params, band_param(b, BandField::Enabled)) >= 0.5;
            let shape_idx = (self.plain_param(params, band_param(b, BandField::Shape)).round()
                as usize)
                .min(FilterShape::ALL.len() - 1);
            let freq = self.plain_param(params, band_param(b, BandField::Frequency));
            let gain = self.plain_param(params, band_param(b, BandField::Gain));
            let q = self.plain_param(params, band_param(b, BandField::Q));
            let slope = self.plain_param(params, band_param(b, BandField::Slope));
            let brk = self.plain_param(params, band_param(b, BandField::Brickwall)) >= 0.5;
            let plc = (self.plain_param(params, band_param(b, BandField::Placement)).round()
                as usize)
                .min(5);
            let dyn_on = self.plain_param(params, band_param(b, BandField::DynEnabled)) >= 0.5;
            let dyn_mode = self.plain_param(params, band_param(b, BandField::DynMode)).round() as usize;
            let dyn_rng = self.plain_param(params, band_param(b, BandField::DynRangeDb));

            let sig = ((enabled as u64) << 63)
                ^ ((shape_idx as u64) << 56)
                ^ ((plc as u64) << 50)
                ^ ((brk as u64) << 49)
                ^ ((dyn_on as u64) << 48)
                ^ ((dyn_mode as u64) << 46)
                ^ ((freq.to_bits() as u64) << 16)
                ^ (gain.to_bits() as u64).rotate_left(7)
                ^ (q.to_bits() as u64).rotate_left(19)
                ^ (slope.to_bits() as u64).rotate_left(31)
                ^ (dyn_rng.to_bits() as u64).rotate_left(41);

            if sig != self.last_band_sig[b] {
                self.last_band_sig[b] = sig;
                any_dirty = true;
                if let Some(band) = self.ui_chain.band_mut(b) {
                    band.set_enabled(enabled);
                    band.set_shape(FilterShape::ALL[shape_idx]);
                    band.set_frequency_hz(freq);
                    band.set_gain_db(gain);
                    band.set_q(q);
                    let _ = band.set_slope_db_per_oct(slope);
                    let _ = band.set_brickwall(brk);
                    band.set_placement(match plc {
                        1 => ChannelPlacement::Left,
                        2 => ChannelPlacement::Right,
                        3 => ChannelPlacement::Mid,
                        4 => ChannelPlacement::Side,
                        5 => ChannelPlacement::MidSideSplit,
                        _ => ChannelPlacement::Stereo,
                    });
                    band.snap_ramp();
                }
                if enabled {
                    if let Some(band) = self.ui_chain.band(b) {
                        band.evaluate_magnitude_db(&self.disp_freqs, &mut self.scratch_f64);
                        for i in 0..DISP_BINS {
                            self.band_curve_db[b][i] = self.scratch_f64[i] as f32;
                        }
                    }
                    if dyn_on {
                        let target_gain = if dyn_mode == 1 {
                            (gain + dyn_rng).clamp(-30.0, 30.0)
                        } else {
                            (gain - dyn_rng).clamp(-30.0, 30.0)
                        };
                        if let Some(band) = self.ui_chain.band_mut(b) {
                            band.set_gain_db(target_gain);
                            band.snap_ramp();
                            band.evaluate_magnitude_db(&self.disp_freqs, &mut self.scratch_f64);
                            for i in 0..DISP_BINS {
                                self.band_dyn_curve_db[b][i] = self.scratch_f64[i] as f32;
                            }
                            band.set_gain_db(gain);
                            band.snap_ramp();
                        }
                    } else {
                        self.band_dyn_curve_db[b].fill(0.0);
                    }
                } else {
                    self.band_curve_db[b].fill(0.0);
                    self.band_dyn_curve_db[b].fill(0.0);
                }
            }
        }

        if any_dirty {
            self.channel_active = [false; 5];
            for ch in &mut self.channel_curves_db {
                ch.fill(0.0);
            }
            for b in 0..EQ_BANDS {
                if self.plain_param(params, band_param(b, BandField::Enabled)) < 0.5 {
                    continue;
                }
                let plc = (self.plain_param(params, band_param(b, BandField::Placement)).round()
                    as usize)
                    .min(5);
                let ch_idx = match plc {
                    1 => 3, // Left
                    2 => 4, // Right
                    3 => 1, // Mid
                    4 => 2, // Side
                    _ => 0, // Stereo / Composite
                };
                if ch_idx != 0 {
                    self.channel_active[ch_idx] = true;
                }
                self.channel_active[0] = true;
                for i in 0..DISP_BINS {
                    let v = self.band_curve_db[b][i];
                    self.channel_curves_db[0][i] += v;
                    if ch_idx != 0 {
                        self.channel_curves_db[ch_idx][i] += v;
                    }
                }
            }
        }
    }
}

pub(crate) fn format_freq_hz(hz: f32) -> String {
    if hz >= 10_000.0 {
        format!("{:.1} kHz", hz / 1_000.0)
    } else if hz >= 1_000.0 {
        format!("{:.2} kHz", hz / 1_000.0)
    } else if hz >= 100.0 {
        format!("{:.0} Hz", hz)
    } else {
        format!("{:.1} Hz", hz)
    }
}

impl PluginEditor for EqEditor {
    fn draw_imgui(&mut self, ui: &mut ImContext, params: &dyn ParamHost) {
        ui.theme = PROQ_THEME;
        let fonts = ensure_fonts(ui, &mut self.fonts);
        if self.latency_snapshot.take_dirty() {
            let _ = params.set_latency_samples(self.latency_snapshot.samples());
        }

        let vp = ui.layout.current_clip();
        let w = vp.w.max(640.0);
        let h = vp.h.max(380.0);

        // Sync active band list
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

        // Evaluate UI per-band and per-channel curves when params change
        self.sync_ui_curves(params);

        // Spectrum feeds (Pre + Post)
        let _ = self.feed_pre.read_into(&mut self.spectrum_raw_pre);
        let _ = self.feed.read_into(&mut self.spectrum_raw);
        PeerExtrasRegistry::publish_spectrum(self.instance_shared.id(), &self.spectrum_raw);
        if self.match_recording_input {
            self.match_input_acc.push_db(&self.spectrum_raw);
        }
        if self.match_recording_ref {
            if let Some(pid) = self.match_ref_peer {
                if let Some(live) = PeerExtrasRegistry::read_spectrum(pid) {
                    self.match_ref_acc.push_db(&live);
                }
            } else {
                self.match_ref_acc.push_db(&self.spectrum_raw);
            }
        }
        let dt = ui.input().delta_time.max(1.0 / 60.0);
        self.spectrum_cfg.min_db = -ANALYZER_RANGE_DB[self.analyzer_range_idx];
        self.spectrum_cfg.release_db_per_sec = ANALYZER_SPEED_DB_S[self.analyzer_speed_idx];
        self.spectrum_cfg.tilt_db_per_oct = ANALYZER_TILT_OPTS[self.analyzer_tilt_idx];
        self.spectrum_trace_pre
            .update(&self.spectrum_raw_pre, dt, &self.spectrum_cfg);
        self.spectrum_trace
            .update(&self.spectrum_raw, dt, &self.spectrum_cfg);
        self.spectrum_trace_pre.tilted_points(
            &self.curve_freqs,
            &self.spectrum_cfg,
            &mut self.spectrum_pts_pre,
        );
        self.spectrum_trace
            .tilted_points(&self.curve_freqs, &self.spectrum_cfg, &mut self.spectrum_pts);

        // DSP curve snapshot feeds collisions; the drawn composite uses the dense UI grid.
        let _ = self.curve_snapshot.read_into(&mut self.curve_raw);
        self.curve_pts.clear();
        for i in 0..DISP_BINS {
            self.curve_pts.push((self.disp_freqs[i], self.channel_curves_db[0][i]));
        }

        // Peer discovery & collisions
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
        let summary: CollisionSummary = compute_collisions(
            &self.curve_freqs,
            &self.curve_raw,
            &self.peer_raw_bufs,
            &mut self.collision_sums,
        );

        // 1. Main Canvas or Instance List View
        if self.instance_view_open {
            self.audition.set_band(None);
            self.draw_instance_list(ui, params, fonts, w, h, &summary);
        } else {
            self.emphasize.set_active(false);
            self.draw_analyzer_view(ui, params, fonts, w, h, &summary);
            if self.show_param_display {
                self.draw_band_hud(ui, params, fonts, w, h);
            }
        }

        // 2. Right-edge razor-thin stereo meter (always visible in EQ view)
        if !self.instance_view_open {
            self.draw_right_meter(ui, fonts, w, h);
        }

        // 3. Top Bar + Preset Browser Popup
        self.draw_top_bar(ui, params, fonts, w, h, &summary);

        // 4. Bottom Status Bar + Analyzer & Sculpted Output Dome Popover (hidden in Instance Mode)
        if !self.instance_view_open {
            self.draw_bottom_bar(ui, params, fonts, w, h, &summary);
            self.draw_output_dome(ui, params, fonts, w, h);
        }

        // 5. Resize grip at bottom-right
        if let Some((nw, nh)) =
            ui.resize_grip("eq_resize", vp, w as u32, h as u32, &mut self.grip_state)
        {
            params.request_resize(nw, nh);
        }
    }
}
