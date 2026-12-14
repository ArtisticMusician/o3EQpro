pub mod dsp;
#[path = "editor/mod.rs"]
pub mod editor;
pub mod params;
pub mod shared;
pub mod state;

use std::sync::{Arc, Mutex};

use o3crust::abi::vst3::vst3_uid;
use o3crust::buffer::{AudioBuffer, AudioBusLayout, TransportInfo};
use o3crust::gui::{EditorFactory, EditorMode};
use o3crust::instance_registry::{InstanceHandle, InstanceRegistry};
use o3crust::params::ParamStore;
use o3crust::util::decibels_to_gain;
use o3crust::{Plugin, StatesList};
use o3dsp::dynamics::auto_gain_stager::{AutoGainStager, GainStageMode};
use o3dsp::synthesis::metering::MultiChannelMeter;
use o3dsp::synthesis::spectral::log_spectrum::{LogSpectrumAnalyzer, SpectrumFeed};

use crate::shared::{
    AuditionState, CurveSnapshot, EmphasizeState, InstanceSharedState, LatencySnapshot,
    MeterSnapshot, PEER_BINS, SPECTRUM_BINS,
};

const FFT_SIZE: usize = 2048;
const MIN_FREQ_HZ: f64 = 20.0;
const MAX_FREQ_HZ: f64 = 20_000.0;
const INITIAL_SCRATCH: usize = 512;

pub struct EqPlugin {
    params: ParamStore,
    dsp: dsp::EqDsp,
    state: state::EqState,
    shared_state: Arc<Mutex<state::EqState>>,
    analyzer: LogSpectrumAnalyzer,
    feed: Arc<SpectrumFeed>,
    analyzer_pre: LogSpectrumAnalyzer,
    feed_pre: Arc<SpectrumFeed>,
    auto_gain: AutoGainStager,
    auto_gain_was_on: bool,
    last_auto_gain_target: f32,
    meter: MultiChannelMeter,
    meter_snapshot: Arc<MeterSnapshot>,
    curve_snapshot: Arc<CurveSnapshot>,
    latency_snapshot: Arc<LatencySnapshot>,
    audition: Arc<AuditionState>,
    emphasize: Arc<EmphasizeState>,
    instance_handle: InstanceHandle,
    name: String,
    instance_shared: Arc<InstanceSharedState>,
    curve_freqs: [f64; SPECTRUM_BINS],
    curve_db_f64: [f64; SPECTRUM_BINS],
    curve_db_f32: [f32; SPECTRUM_BINS],
    curve_dirty: bool,
    scratch_l: Vec<f32>,
    scratch_r: Vec<f32>,
    scratch_sc_l: Vec<f32>,
    scratch_sc_r: Vec<f32>,
    scratch_pre_l: Vec<f32>,
    scratch_pre_r: Vec<f32>,
}

impl EqPlugin {
    #[inline]
    pub fn dsp(&self) -> &dsp::EqDsp {
        &self.dsp
    }

    #[inline]
    pub fn dsp_mut(&mut self) -> &mut dsp::EqDsp {
        &mut self.dsp
    }

    #[inline]
    pub fn state(&self) -> &state::EqState {
        &self.state
    }

    #[inline]
    pub fn state_mut(&mut self) -> &mut state::EqState {
        &mut self.state
    }

    #[inline]
    pub fn shared_state(&self) -> &Arc<Mutex<state::EqState>> {
        &self.shared_state
    }

    #[inline]
    pub fn spectrum_feed(&self) -> &Arc<SpectrumFeed> {
        &self.feed
    }

    #[inline]
    pub fn pre_spectrum_feed(&self) -> &Arc<SpectrumFeed> {
        &self.feed_pre
    }

    #[inline]
    pub fn meter_snapshot(&self) -> &Arc<MeterSnapshot> {
        &self.meter_snapshot
    }

    #[inline]
    pub fn curve_snapshot(&self) -> &Arc<CurveSnapshot> {
        &self.curve_snapshot
    }

    #[inline]
    pub fn latency_snapshot(&self) -> &Arc<LatencySnapshot> {
        &self.latency_snapshot
    }

    #[inline]
    pub fn audition_state(&self) -> &Arc<AuditionState> {
        &self.audition
    }

    #[inline]
    pub fn emphasize_state(&self) -> &Arc<EmphasizeState> {
        &self.emphasize
    }

    #[inline]
    pub fn take_latency_changed(&mut self) -> bool {
        self.dsp.take_latency_changed()
    }

    /// Processes an incoming 3-byte MIDI Control Change message (status `0xB0..=0xBF`),
    /// learning or modulating the mapped parameter via `ControlMapper`.
    pub fn process_midi_cc(&mut self, status: u8, data1: u8, data2: u8) -> bool {
        let Some(ctrl) = o3crust::control_map::ControlMessage::from_midi_cc(status, data1) else {
            return false;
        };
        let norm = (data2.min(127) as f32) / 127.0;
        let updated = if let Ok(mut st) = self.shared_state.lock() {
            st.control_mut().handle_control(ctrl, norm, &self.params)
        } else {
            self.state.control_mut().handle_control(ctrl, norm, &self.params)
        };
        updated.is_some()
    }

    #[inline]
    pub fn curve_freqs(&self) -> &[f64; SPECTRUM_BINS] {
        &self.curve_freqs
    }

    #[inline]
    pub fn instance_id(&self) -> u64 {
        self.instance_handle.id()
    }

    #[inline]
    pub fn instance_name(&self) -> &str {
        &self.name
    }

    /// Updates the instance's display name and re-registers in the process-wide registry.
    pub fn set_instance_name(&mut self, name: impl Into<String>) {
        let next_name = name.into();
        self.name = next_name.clone();
        self.instance_handle = InstanceRegistry::register(&self.name);
        self.instance_shared.set_id(self.instance_handle.id());
        self.instance_shared.set_name(next_name);
        self.instance_handle.publish(&self.curve_db_f32);
    }

    /// Evaluates the current filter chain curve and publishes it lock-free (zero-alloc).
    pub fn publish_curve(&mut self) {
        self.dsp
            .evaluate_magnitude_db(&self.curve_freqs, &mut self.curve_db_f64);
        for i in 0..PEER_BINS {
            self.curve_db_f32[i] = self.curve_db_f64[i] as f32;
        }
        self.curve_snapshot.publish(&self.curve_db_f32);
        self.instance_handle.publish(&self.curve_db_f32);
    }
}

impl Plugin for EqPlugin {
    const NAME: &'static str = "o3EQpro";
    const VENDOR: &'static str = "one solo studios";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = "0.1.0";
    const VST3_CLASS_ID: [u8; 16] = vst3_uid(0x4F33_4551, 0x0000_0001, 0x4551_504C, 0x5547_494E);
    const CLAP_ID: &'static str = "com.onesolo.o3eq";
    const CLAP_DESCRIPTION: &'static str = "Zero-dependency real-time safe equalizer";
    const SUBCATEGORIES: &'static str = "Fx|EQ";

    fn new() -> Self {
        let analyzer = LogSpectrumAnalyzer::new(
            48_000.0,
            FFT_SIZE,
            SPECTRUM_BINS,
            MIN_FREQ_HZ,
            MAX_FREQ_HZ,
        );
        let analyzer_pre = LogSpectrumAnalyzer::new(
            48_000.0,
            FFT_SIZE,
            SPECTRUM_BINS,
            MIN_FREQ_HZ,
            MAX_FREQ_HZ,
        );
        let mut curve_freqs = [0.0_f64; SPECTRUM_BINS];
        curve_freqs.copy_from_slice(analyzer.bin_freqs_hz());
        let feed = Arc::new(SpectrumFeed::new(
            SPECTRUM_BINS,
            MIN_FREQ_HZ as f32,
            MAX_FREQ_HZ as f32,
        ));
        let feed_pre = Arc::new(SpectrumFeed::new(
            SPECTRUM_BINS,
            MIN_FREQ_HZ as f32,
            MAX_FREQ_HZ as f32,
        ));
        let mut auto_gain = AutoGainStager::new(48_000.0);
        auto_gain.set_mode(GainStageMode::TargetLufs);
        auto_gain.set_target_lufs(-14.0);
        let params = ParamStore::new(params::eq_param_infos());
        let state = state::EqState::new(&params);
        let shared_state = Arc::new(Mutex::new(state::EqState::new(&params)));
        let default_name = "o3EQpro".to_string();
        let instance_handle = InstanceRegistry::register(&default_name);
        let instance_shared = Arc::new(InstanceSharedState::new(
            instance_handle.id(),
            default_name.clone(),
        ));
        let dsp = dsp::EqDsp::new(48_000.0);
        let latency_snapshot = Arc::new(LatencySnapshot::new(dsp.latency_samples() as u32));
        let audition = Arc::new(AuditionState::new());
        let emphasize = Arc::new(EmphasizeState::new());
        Self {
            params,
            dsp,
            state,
            shared_state,
            analyzer,
            feed,
            analyzer_pre,
            feed_pre,
            auto_gain,
            auto_gain_was_on: false,
            last_auto_gain_target: -14.0,
            meter: MultiChannelMeter::stereo(48_000.0),
            meter_snapshot: Arc::new(MeterSnapshot::new()),
            curve_snapshot: Arc::new(CurveSnapshot::new()),
            latency_snapshot,
            audition,
            emphasize,
            instance_handle,
            name: default_name,
            instance_shared,
            curve_freqs,
            curve_db_f64: [0.0; SPECTRUM_BINS],
            curve_db_f32: [0.0; SPECTRUM_BINS],
            curve_dirty: true,
            scratch_l: vec![0.0; INITIAL_SCRATCH],
            scratch_r: vec![0.0; INITIAL_SCRATCH],
            scratch_sc_l: vec![0.0; INITIAL_SCRATCH],
            scratch_sc_r: vec![0.0; INITIAL_SCRATCH],
            scratch_pre_l: vec![0.0; INITIAL_SCRATCH],
            scratch_pre_r: vec![0.0; INITIAL_SCRATCH],
        }
    }

    fn audio_layout(&self) -> AudioBusLayout {
        AudioBusLayout::STEREO_WITH_SIDECHAIN
    }

    fn params(&self) -> &ParamStore {
        &self.params
    }

    fn editor_mode(&self) -> EditorMode {
        EditorMode::ImmediateGui
    }

    fn editor_size(&self) -> (u32, u32) {
        (1060, 580)
    }

    fn editor_factory(&self) -> Option<EditorFactory> {
        let feed = Arc::clone(&self.feed);
        let feed_pre = Arc::clone(&self.feed_pre);
        let meter_snapshot = Arc::clone(&self.meter_snapshot);
        let curve_snapshot = Arc::clone(&self.curve_snapshot);
        let latency_snapshot = Arc::clone(&self.latency_snapshot);
        let audition = Arc::clone(&self.audition);
        let emphasize = Arc::clone(&self.emphasize);
        let instance_shared = Arc::clone(&self.instance_shared);
        let shared_state = Arc::clone(&self.shared_state);
        let store = self.params.clone();
        let curve_freqs = self.curve_freqs;
        let infos = params::eq_param_infos();
        Some(Arc::new(move || {
            Box::new(editor::EqEditor::new(
                Arc::clone(&feed),
                Arc::clone(&feed_pre),
                Arc::clone(&meter_snapshot),
                Arc::clone(&curve_snapshot),
                Arc::clone(&latency_snapshot),
                Arc::clone(&audition),
                Arc::clone(&emphasize),
                Arc::clone(&instance_shared),
                Arc::clone(&shared_state),
                store.clone(),
                curve_freqs,
                infos,
            ))
        }))
    }

    fn latency_samples(&self) -> u32 {
        self.dsp.latency_samples() as u32
    }

    fn tail_samples(&self) -> u32 {
        // An equaliser has no reverberant tail; revisit if a host cuts the decay audibly.
        0
    }

    fn setup_processing(&mut self, sample_rate: f64, max_block_size: usize) {
        let sr = sample_rate as f32;
        self.params.set_sample_rate(sr);
        self.dsp.rebuild_for_sample_rate(sr);
        if self.dsp.take_latency_changed() {
            self.latency_snapshot
                .update(self.dsp.latency_samples() as u32);
        }
        self.analyzer.set_sample_rate(sr);
        self.analyzer_pre.set_sample_rate(sr);
        let mut ag = AutoGainStager::new(sr);
        ag.set_mode(GainStageMode::TargetLufs);
        ag.set_target_lufs(self.last_auto_gain_target);
        self.auto_gain = ag;
        self.meter.set_sample_rate(sr);
        let scratch_len = max_block_size.max(INITIAL_SCRATCH);
        if self.scratch_l.len() < scratch_len {
            self.scratch_l.resize(scratch_len, 0.0);
            self.scratch_r.resize(scratch_len, 0.0);
        }
        if self.scratch_sc_l.len() < scratch_len {
            self.scratch_sc_l.resize(scratch_len, 0.0);
            self.scratch_sc_r.resize(scratch_len, 0.0);
        }
        if self.scratch_pre_l.len() < scratch_len {
            self.scratch_pre_l.resize(scratch_len, 0.0);
            self.scratch_pre_r.resize(scratch_len, 0.0);
        }
        self.curve_dirty = true;
        self.publish_curve();
    }

    fn reset(&mut self) {
        self.dsp.reset();
        self.analyzer.reset();
        self.analyzer_pre.reset();
        self.auto_gain.reset();
        self.meter.reset();
        self.params.snap_smoothers();
    }

    fn process(
        &mut self,
        buffer: &mut AudioBuffer<'_>,
        _transport: &TransportInfo,
    ) -> StatesList {
        let num_samples = buffer.num_samples();
        if num_samples == 0 {
            return StatesList::Normal;
        }

        let bypass = self.params.get_plain(params::BYPASS_PARAM).unwrap_or(0.0) >= 0.5;
        if bypass {
            buffer.copy_inputs_to_outputs();
            return StatesList::Normal;
        }

        let output_gain_db = self
            .params
            .get_plain(params::OUTPUT_GAIN_PARAM)
            .unwrap_or(0.0);
        let output_gain = decibels_to_gain(output_gain_db);
        let auto_gain_on = self
            .params
            .get_plain(params::AUTO_GAIN_PARAM)
            .unwrap_or(0.0)
            >= 0.5;
        let auto_gain_target = self
            .params
            .get_plain(params::AUTO_GAIN_TARGET_PARAM)
            .unwrap_or(-14.0);
        let phase_invert = self
            .params
            .get_plain(params::PHASE_INVERT_PARAM)
            .unwrap_or(0.0)
            >= 0.5;
        let mono = self.params.get_plain(params::MONO_PARAM).unwrap_or(0.0) >= 0.5;

        if auto_gain_on && !self.auto_gain_was_on {
            self.auto_gain.reset();
        }
        self.auto_gain_was_on = auto_gain_on;
        if auto_gain_target.to_bits() != self.last_auto_gain_target.to_bits() {
            self.last_auto_gain_target = auto_gain_target;
            self.auto_gain.set_target_lufs(auto_gain_target);
        }

        self.dsp.set_audition_band(self.audition.band());
        let changed = self.dsp.sync(&self.params);
        if self.dsp.take_latency_changed() {
            self.latency_snapshot
                .update(self.dsp.latency_samples() as u32);
        }
        if changed || self.curve_dirty {
            self.publish_curve();
            self.curve_dirty = false;
        }

        let num_in = buffer.num_inputs();
        let num_sc = buffer.num_sidechain();
        let num_out = buffer.num_outputs();
        let has_sc = num_sc > 0 || num_in > 2;
        let use_sidechain = self.dsp.has_sidechain_band() && has_sc;
        let chunk_cap = self
            .scratch_l
            .len()
            .min(self.scratch_r.len())
            .min(self.scratch_sc_l.len())
            .min(self.scratch_sc_r.len())
            .min(self.scratch_pre_l.len())
            .min(self.scratch_pre_r.len())
            .max(1);

        let mut offset = 0usize;
        while offset < num_samples {
            let chunk = (num_samples - offset).min(chunk_cap);
            for i in 0..chunk {
                let s_idx = offset + i;
                let in_l = if num_in > 0 {
                    buffer
                        .input(0)
                        .and_then(|s| s.get(s_idx).copied())
                        .unwrap_or(0.0)
                } else {
                    0.0
                };
                let in_r = if num_in > 1 {
                    buffer
                        .input(1)
                        .and_then(|s| s.get(s_idx).copied())
                        .unwrap_or(in_l)
                } else {
                    in_l
                };
                self.scratch_l[i] = in_l;
                self.scratch_r[i] = in_r;
                self.scratch_pre_l[i] = in_l;
                self.scratch_pre_r[i] = in_r;
            }

            if self
                .analyzer_pre
                .push_stereo_block(&self.scratch_pre_l[..chunk], &self.scratch_pre_r[..chunk])
            {
                self.feed_pre.publish(self.analyzer_pre.magnitudes_db());
            }

            if use_sidechain {
                for i in 0..chunk {
                    let s_idx = offset + i;
                    let sc_l = if num_sc > 0 {
                        buffer
                            .sidechain(0)
                            .and_then(|s| s.get(s_idx).copied())
                            .unwrap_or(0.0)
                    } else {
                        buffer
                            .input(2)
                            .and_then(|s| s.get(s_idx).copied())
                            .unwrap_or(0.0)
                    };
                    let sc_r = if num_sc > 1 {
                        buffer
                            .sidechain(1)
                            .and_then(|s| s.get(s_idx).copied())
                            .unwrap_or(sc_l)
                    } else if num_sc == 1 {
                        sc_l
                    } else if num_in > 3 {
                        buffer
                            .input(3)
                            .and_then(|s| s.get(s_idx).copied())
                            .unwrap_or(sc_l)
                    } else {
                        sc_l
                    };
                    self.scratch_sc_l[i] = sc_l;
                    self.scratch_sc_r[i] = sc_r;
                }
                self.dsp.process_block_with_sidechain(
                    &mut self.scratch_l[..chunk],
                    &mut self.scratch_r[..chunk],
                    &self.scratch_sc_l[..chunk],
                    &self.scratch_sc_r[..chunk],
                );
            } else {
                self.dsp
                    .process_block(&mut self.scratch_l[..chunk], &mut self.scratch_r[..chunk]);
            }

            if (output_gain - 1.0).abs() > 1e-7 {
                for i in 0..chunk {
                    self.scratch_l[i] *= output_gain;
                    self.scratch_r[i] *= output_gain;
                }
            }

            if self.emphasize.is_active() {
                for i in 0..chunk {
                    self.scratch_l[i] *= 2.0;
                    self.scratch_r[i] *= 2.0;
                }
            }

            if auto_gain_on {
                self.auto_gain.process_matched_stereo_block(
                    &mut self.scratch_l[..chunk],
                    &mut self.scratch_r[..chunk],
                    &self.scratch_pre_l[..chunk],
                    &self.scratch_pre_r[..chunk],
                );
            }

            if phase_invert {
                for i in 0..chunk {
                    self.scratch_l[i] = -self.scratch_l[i];
                    self.scratch_r[i] = -self.scratch_r[i];
                }
            }

            if mono {
                for i in 0..chunk {
                    let m = 0.5 * (self.scratch_l[i] + self.scratch_r[i]);
                    self.scratch_l[i] = m;
                    self.scratch_r[i] = m;
                }
            }

            for i in 0..chunk {
                let s_idx = offset + i;
                if num_out > 0 {
                    if let Some(out0) = buffer.output(0).and_then(|s| s.get_mut(s_idx)) {
                        *out0 = self.scratch_l[i];
                    }
                }
                if num_out > 1 {
                    if let Some(out1) = buffer.output(1).and_then(|s| s.get_mut(s_idx)) {
                        *out1 = self.scratch_r[i];
                    }
                }
            }

            if self
                .analyzer
                .push_stereo_block(&self.scratch_l[..chunk], &self.scratch_r[..chunk])
            {
                self.feed.publish(self.analyzer.magnitudes_db());
            }
            self.meter
                .process_stereo_block(&self.scratch_l[..chunk], &self.scratch_r[..chunk]);

            offset += chunk;
        }

        self.meter_snapshot.publish_with_hold(
            self.meter.peak_db(0),
            self.meter.rms_db(0),
            self.meter.peak_hold_db(0),
            self.meter.peak_db(1),
            self.meter.rms_db(1),
            self.meter.peak_hold_db(1),
        );

        let (gr_l, gr_r, det_db) = self.dsp.dynamics_readout();
        self.meter_snapshot.publish_dynamics(gr_l, gr_r, det_db);

        StatesList::Normal
    }
}

#[cfg(feature = "plugin-exports")]
o3crust::export_vst3!(EqPlugin);

#[cfg(feature = "plugin-exports")]
o3crust::export_clap!(
    EqPlugin,
    id: c"com.onesolo.o3eq",
    name: c"o3EQpro",
    vendor: c"one solo studios",
    url: c"",
    version: c"0.1.0",
    description: c"Zero-dependency real-time safe equalizer"
);
