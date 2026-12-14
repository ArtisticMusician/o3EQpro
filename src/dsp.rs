use o3crust::params::ParamStore;
use o3dsp::synthesis::filters::dynamic_eq::DynamicEqMode;
use o3dsp::synthesis::filters::{
    BandDynamics, ChannelPlacement, CharacterMode, CharacterProcessor, FilterBand, FilterChain,
    FilterShape, LinearPhaseFilterChain, LinearPhaseResolution, NaturalPhaseFilterChain,
    ProcessingMode, SpeakerMask, SpectralBandConfig, SpectralDynamicsBank, SurroundFilterProcessor,
    TriggerRange, TriggerSource,
};

use crate::params::{
    BandField, CHARACTER_MODE_PARAM, EQ_BANDS, GAIN_Q_INTERACTION_PARAM, LP_RESOLUTION_PARAM,
    PROCESSING_MODE_PARAM, band_param,
};

#[derive(Debug, Clone, Copy)]
struct BandApplied {
    initialized: bool,
    enabled: bool,
    shape: usize,
    frequency: f32,
    gain: f32,
    q: f32,
    slope: f32,
    dyn_enabled: bool,
    dyn_mode: usize,
    dyn_threshold_db: f32,
    dyn_ratio: f32,
    dyn_range_db: f32,
    dyn_knee_db: f32,
    dyn_attack_ms: f32,
    dyn_release_ms: f32,
    trigger_source: usize,
    placement: usize,
    solo: bool,
    brickwall: bool,
    phase: usize,
    spectral_enabled: bool,
    spectral_density: f32,
    spectral_tilt: bool,
    trigger_free: bool,
    trigger_low_hz: f32,
    trigger_high_hz: f32,
    dyn_auto_threshold: bool,
    speaker_mask: u16,
}

impl BandApplied {
    const UNINITIALIZED: Self = Self {
        initialized: false,
        enabled: false,
        shape: 0,
        frequency: 0.0,
        gain: 0.0,
        q: 0.0,
        slope: 0.0,
        dyn_enabled: false,
        dyn_mode: 0,
        dyn_threshold_db: 0.0,
        dyn_ratio: 0.0,
        dyn_range_db: 0.0,
        dyn_knee_db: 0.0,
        dyn_attack_ms: 0.0,
        dyn_release_ms: 0.0,
        trigger_source: 0,
        placement: 0,
        solo: false,
        brickwall: false,
        phase: 0,
        spectral_enabled: false,
        spectral_density: 75.0,
        spectral_tilt: true,
        trigger_free: false,
        trigger_low_hz: 20.0,
        trigger_high_hz: 20_000.0,
        dyn_auto_threshold: false,
        speaker_mask: u16::MAX,
    };
}

#[inline]
fn map_dyn_mode(idx: usize) -> DynamicEqMode {
    match idx {
        1 => DynamicEqMode::Expand,
        _ => DynamicEqMode::Compress,
    }
}

#[inline]
fn map_trigger_source(idx: usize) -> TriggerSource {
    match idx {
        1 => TriggerSource::Sidechain,
        _ => TriggerSource::Main,
    }
}

#[inline]
fn map_placement(idx: usize) -> ChannelPlacement {
    match idx {
        1 => ChannelPlacement::Left,
        2 => ChannelPlacement::Right,
        3 => ChannelPlacement::Mid,
        4 => ChannelPlacement::Side,
        5 => ChannelPlacement::MidSideSplit,
        _ => ChannelPlacement::Stereo,
    }
}

#[inline]
fn map_processing_mode(idx: usize) -> ProcessingMode {
    match idx {
        1 => ProcessingMode::NaturalPhase,
        2 => ProcessingMode::LinearPhase,
        _ => ProcessingMode::ZeroLatency,
    }
}

#[inline]
fn map_character_mode(idx: usize) -> CharacterMode {
    match idx {
        1 => CharacterMode::Subtle,
        2 => CharacterMode::Warm,
        _ => CharacterMode::Clean,
    }
}

const LP_RESOLUTIONS: [LinearPhaseResolution; 5] = [
    LinearPhaseResolution::Low,
    LinearPhaseResolution::Medium,
    LinearPhaseResolution::High,
    LinearPhaseResolution::VeryHigh,
    LinearPhaseResolution::Maximum,
];

#[inline]
fn clamp_enum_idx(raw: f32, len: usize) -> usize {
    if raw.is_finite() && len > 0 {
        (raw.round() as isize).clamp(0, (len - 1) as isize) as usize
    } else {
        0
    }
}

/// Real-time safe wrapper around `o3dsp::FilterChain`, `NaturalPhaseFilterChain`,
/// and `LinearPhaseFilterChain` with per-band parameter change tracking.
pub struct EqDsp {
    chain: FilterChain,
    natural_chain: NaturalPhaseFilterChain,
    linear_source_chain: FilterChain,
    linear_chains: [LinearPhaseFilterChain; 5],
    lp_resolution_idx: usize,
    effective_lp_resolution_idx: usize,
    spectral_bank: SpectralDynamicsBank,
    surround: SurroundFilterProcessor,
    character: CharacterProcessor,
    processing_mode: ProcessingMode,
    character_mode: CharacterMode,
    gain_q_interaction: bool,
    mode_initialized: bool,
    has_linear_bands: bool,
    has_spectral_bands: bool,
    linear_dirty: bool,
    last_latency_samples: usize,
    latency_changed: bool,
    audition_band: Option<usize>,
    last_audition_band: Option<usize>,
    applied: [BandApplied; EQ_BANDS],
}

impl EqDsp {
    /// Allocates the 32-band filter chains at `sample_rate` Hz (non-real-time).
    pub fn new(sample_rate: f32) -> Self {
        let chain = FilterChain::new(sample_rate, EQ_BANDS);
        let natural_chain = NaturalPhaseFilterChain::new(sample_rate, EQ_BANDS);
        let mut linear_source_chain = FilterChain::new(sample_rate, EQ_BANDS);
        for b in linear_source_chain.bands_mut() {
            b.set_enabled(false);
            b.snap_ramp();
        }
        let linear_chains = [
            LinearPhaseFilterChain::new(sample_rate, LinearPhaseResolution::Low),
            LinearPhaseFilterChain::new(sample_rate, LinearPhaseResolution::Medium),
            LinearPhaseFilterChain::new(sample_rate, LinearPhaseResolution::High),
            LinearPhaseFilterChain::new(sample_rate, LinearPhaseResolution::VeryHigh),
            LinearPhaseFilterChain::new(sample_rate, LinearPhaseResolution::Maximum),
        ];
        let spectral_bank = SpectralDynamicsBank::new(sample_rate, EQ_BANDS);
        let surround = SurroundFilterProcessor::new(sample_rate, EQ_BANDS);
        let character = CharacterProcessor::new(sample_rate);
        let initial_lat = chain.latency_samples();
        Self {
            chain,
            natural_chain,
            linear_source_chain,
            linear_chains,
            lp_resolution_idx: 1,
            effective_lp_resolution_idx: 1,
            spectral_bank,
            surround,
            character,
            processing_mode: ProcessingMode::ZeroLatency,
            character_mode: CharacterMode::Clean,
            gain_q_interaction: false,
            mode_initialized: false,
            has_linear_bands: false,
            has_spectral_bands: false,
            linear_dirty: false,
            last_latency_samples: initial_lat,
            latency_changed: false,
            audition_band: None,
            last_audition_band: None,
            applied: [BandApplied::UNINITIALIZED; EQ_BANDS],
        }
    }

    #[inline]
    pub fn set_audition_band(&mut self, band: Option<usize>) {
        self.audition_band = band.filter(|&b| b < EQ_BANDS);
    }

    /// Synchronizes all 32 bands from `params`, calling setters only when plain values change.
    /// Returns `true` if any band configuration changed.
    pub fn sync(&mut self, params: &ParamStore) -> bool {
        let mode_idx = clamp_enum_idx(
            params.get_plain(PROCESSING_MODE_PARAM).unwrap_or(0.0),
            3,
        );
        let mode = map_processing_mode(mode_idx);
        let mode_changed = !self.mode_initialized || mode != self.processing_mode;

        let char_idx = clamp_enum_idx(
            params.get_plain(CHARACTER_MODE_PARAM).unwrap_or(0.0),
            3,
        );
        let char_mode = map_character_mode(char_idx);
        let char_changed = !self.mode_initialized || char_mode != self.character_mode;
        if char_changed {
            self.character_mode = char_mode;
            self.character.set_mode(char_mode);
        }
        let lp_res_idx = clamp_enum_idx(
            params.get_plain(LP_RESOLUTION_PARAM).unwrap_or(1.0),
            5,
        );
        let lp_res_changed = !self.mode_initialized || lp_res_idx != self.lp_resolution_idx;
        self.lp_resolution_idx = lp_res_idx;

        let mut linear_needs_rebuild = false;
        let mut any_linear_enabled = false;
        let mut any_dyn_or_spectral = false;

        let gain_q = params.get_plain(GAIN_Q_INTERACTION_PARAM).unwrap_or(0.0) >= 0.5;
        let gain_q_changed = !self.mode_initialized || gain_q != self.gain_q_interaction;
        if gain_q_changed {
            self.gain_q_interaction = gain_q;
            self.chain.set_gain_q_interaction(gain_q);
            self.natural_chain.set_gain_q_interaction(gain_q);
            self.linear_source_chain.set_gain_q_interaction(gain_q);
            linear_needs_rebuild = true;
        }

        let audition_changed = self.audition_band != self.last_audition_band;
        let mut any_changed =
            mode_changed || char_changed || lp_res_changed || gain_q_changed || audition_changed;
        let prev_has_linear = self.has_linear_bands;
        let prev_eff_res = self.effective_lp_resolution_idx;
        let prev_has_spectral = self.has_spectral_bands;

        for i in 0..EQ_BANDS {
            let applied = &mut self.applied[i];

            let enabled = params
                .get_plain(band_param(i, BandField::Enabled))
                .unwrap_or(0.0)
                >= 0.5;
            let shape_idx = clamp_enum_idx(
                params
                    .get_plain(band_param(i, BandField::Shape))
                    .unwrap_or(0.0),
                FilterShape::ALL.len(),
            );
            let frequency = params
                .get_plain(band_param(i, BandField::Frequency))
                .unwrap_or(1_000.0);
            let gain = params
                .get_plain(band_param(i, BandField::Gain))
                .unwrap_or(0.0);
            let q = params
                .get_plain(band_param(i, BandField::Q))
                .unwrap_or(0.707);
            let slope = params
                .get_plain(band_param(i, BandField::Slope))
                .unwrap_or(12.0);
            let dyn_enabled = params
                .get_plain(band_param(i, BandField::DynEnabled))
                .unwrap_or(0.0)
                >= 0.5;
            let dyn_mode = clamp_enum_idx(
                params
                    .get_plain(band_param(i, BandField::DynMode))
                    .unwrap_or(0.0),
                2,
            );
            let dyn_threshold_db = params
                .get_plain(band_param(i, BandField::DynThresholdDb))
                .unwrap_or(-18.0);
            let dyn_ratio = params
                .get_plain(band_param(i, BandField::DynRatio))
                .unwrap_or(3.0);
            let dyn_range_db = params
                .get_plain(band_param(i, BandField::DynRangeDb))
                .unwrap_or(12.0);
            let dyn_knee_db = params
                .get_plain(band_param(i, BandField::DynKneeDb))
                .unwrap_or(6.0);
            let dyn_attack_ms = params
                .get_plain(band_param(i, BandField::DynAttackMs))
                .unwrap_or(10.0);
            let dyn_release_ms = params
                .get_plain(band_param(i, BandField::DynReleaseMs))
                .unwrap_or(100.0);
            let trigger_source = clamp_enum_idx(
                params
                    .get_plain(band_param(i, BandField::TriggerSource))
                    .unwrap_or(0.0),
                2,
            );
            let placement = clamp_enum_idx(
                params
                    .get_plain(band_param(i, BandField::Placement))
                    .unwrap_or(0.0),
                6,
            );
            let solo = params
                .get_plain(band_param(i, BandField::Solo))
                .unwrap_or(0.0)
                >= 0.5;
            let brickwall = params
                .get_plain(band_param(i, BandField::Brickwall))
                .unwrap_or(0.0)
                >= 0.5;
            let phase = clamp_enum_idx(
                params
                    .get_plain(band_param(i, BandField::Phase))
                    .unwrap_or(0.0),
                2,
            );
            let spectral_enabled = params
                .get_plain(band_param(i, BandField::SpectralEnabled))
                .unwrap_or(0.0)
                >= 0.5;
            let spectral_density = params
                .get_plain(band_param(i, BandField::SpectralDensity))
                .unwrap_or(75.0);
            let spectral_tilt = params
                .get_plain(band_param(i, BandField::SpectralTilt))
                .unwrap_or(1.0)
                >= 0.5;
            let trigger_free = params
                .get_plain(band_param(i, BandField::TriggerFree))
                .unwrap_or(0.0)
                >= 0.5;
            let trigger_low_hz = params
                .get_plain(band_param(i, BandField::TriggerLowHz))
                .unwrap_or(20.0);
            let trigger_high_hz = params
                .get_plain(band_param(i, BandField::TriggerHighHz))
                .unwrap_or(20_000.0);
            let dyn_auto_threshold = params
                .get_plain(band_param(i, BandField::DynAutoThreshold))
                .unwrap_or(0.0)
                >= 0.5;
            let speaker_mask = params
                .get_plain(band_param(i, BandField::SpeakerMask))
                .unwrap_or(65535.0)
                .round()
                .clamp(0.0, 65535.0) as u16;

            let is_aud = self.audition_band == Some(i) && enabled && dyn_enabled;
            let was_aud = self.last_audition_band == Some(i);

            let shape = FilterShape::ALL[shape_idx];
            let spectral_shape_ok = matches!(
                shape,
                FilterShape::Bell
                    | FilterShape::LowShelf
                    | FilterShape::HighShelf
                    | FilterShape::TiltShelf
                    | FilterShape::FlatTilt
            );
            let spectral_active = enabled && dyn_enabled && spectral_enabled && spectral_shape_ok;
            // Pro-Q 4 p. 14: Spectral mode forces linear-phase processing on that band only.
            let is_linear = mode == ProcessingMode::LinearPhase || phase == 1 || spectral_active;
            if enabled && is_linear {
                any_linear_enabled = true;
            }
            if enabled && dyn_enabled {
                any_dyn_or_spectral = true;
            }

            let first = !applied.initialized;
            let enabled_changed = first || enabled != applied.enabled;
            let shape_changed = first || shape_idx != applied.shape;
            let freq_changed = first || frequency.to_bits() != applied.frequency.to_bits();
            let gain_changed = first || gain.to_bits() != applied.gain.to_bits();
            let q_changed = first || q.to_bits() != applied.q.to_bits();
            let slope_changed = shape_changed || slope.to_bits() != applied.slope.to_bits();
            let brickwall_changed = shape_changed || brickwall != applied.brickwall;
            let placement_changed = first || placement != applied.placement;
            let solo_changed = first || solo != applied.solo;
            let trigger_source_changed = first || trigger_source != applied.trigger_source;
            let phase_changed = first || phase != applied.phase;
            let spectral_changed = first
                || spectral_enabled != applied.spectral_enabled
                || spectral_density.to_bits() != applied.spectral_density.to_bits()
                || spectral_tilt != applied.spectral_tilt;
            let trigger_range_changed = first
                || trigger_free != applied.trigger_free
                || trigger_low_hz.to_bits() != applied.trigger_low_hz.to_bits()
                || trigger_high_hz.to_bits() != applied.trigger_high_hz.to_bits();
            let dyn_changed = first
                || dyn_enabled != applied.dyn_enabled
                || dyn_mode != applied.dyn_mode
                || dyn_threshold_db.to_bits() != applied.dyn_threshold_db.to_bits()
                || dyn_ratio.to_bits() != applied.dyn_ratio.to_bits()
                || dyn_range_db.to_bits() != applied.dyn_range_db.to_bits()
                || dyn_knee_db.to_bits() != applied.dyn_knee_db.to_bits()
                || dyn_attack_ms.to_bits() != applied.dyn_attack_ms.to_bits()
                || dyn_release_ms.to_bits() != applied.dyn_release_ms.to_bits()
                || dyn_auto_threshold != applied.dyn_auto_threshold
                || trigger_source_changed
                || trigger_range_changed;

            let speaker_changed = first || speaker_mask != applied.speaker_mask;
            let static_changed = enabled_changed
                || shape_changed
                || freq_changed
                || gain_changed
                || q_changed
                || slope_changed
                || brickwall_changed
                || placement_changed
                || solo_changed;

            if static_changed
                || dyn_changed
                || phase_changed
                || mode_changed
                || spectral_changed
                || speaker_changed
                || (is_aud != was_aud)
            {
                any_changed = true;

                let iir_dyn_enabled = dyn_enabled && (!spectral_active || is_aud);
                let iir_enabled = if is_linear {
                    (enabled && iir_dyn_enabled) || is_aud
                } else {
                    enabled
                };
                let iir_gain = if is_linear
                    && matches!(
                        shape,
                        FilterShape::Bell | FilterShape::LowShelf | FilterShape::HighShelf
                    ) {
                    0.0
                } else {
                    gain
                };
                // For a linear-phase band the linear-phase FIR carries the static
                // shape, and the IIR stage is re-enabled only to run the dynamics. So
                // the IIR stage must not also apply the static cut slope (or a
                // brickwall), or the slope lands in both stages and doubles. Zero it
                // here, mirroring the gain zeroing above.
                let iir_slope = if is_linear
                    && matches!(
                        shape,
                        FilterShape::LowCut | FilterShape::HighCut | FilterShape::BandPass
                    ) {
                    0.0
                } else {
                    slope
                };
                let iir_brickwall = if is_linear { false } else { brickwall };
                let trig = map_trigger_source(trigger_source);
                let trig_range = if trigger_free {
                    TriggerRange::Custom {
                        low_hz: trigger_low_hz.min(trigger_high_hz),
                        high_hz: trigger_low_hz.max(trigger_high_hz),
                    }
                } else {
                    TriggerRange::Band
                };
                let plc = map_placement(placement);
                let dmode = map_dyn_mode(dyn_mode);

                let sync_iir_band = |band: &mut FilterBand, force_all: bool| {
                    if band.is_enabled() != iir_enabled {
                        band.set_enabled(iir_enabled);
                    }
                    band.set_audition_trigger(is_aud);
                    if shape_changed || phase_changed || force_all {
                        band.set_shape(shape);
                    }
                    if freq_changed || phase_changed || force_all {
                        band.set_frequency_hz(frequency);
                    }
                    if gain_changed || phase_changed || shape_changed || force_all {
                        band.set_gain_db(iir_gain);
                    }
                    if q_changed || phase_changed || force_all {
                        band.set_q(q);
                    }
                    if slope_changed || phase_changed || force_all {
                        let _ = band.set_slope_db_per_oct(iir_slope);
                    }
                    if brickwall_changed || phase_changed || force_all {
                        let _ = band.set_brickwall(iir_brickwall);
                    }
                    if placement_changed || phase_changed || force_all {
                        band.set_placement(plc);
                    }
                    if solo_changed || phase_changed || force_all {
                        band.set_solo(solo);
                    }
                    if dyn_changed || phase_changed || spectral_changed || (is_aud != was_aud) || force_all {
                        let dyn_cfg = BandDynamics {
                            enabled: iir_dyn_enabled,
                            mode: dmode,
                            threshold_db: dyn_threshold_db,
                            ratio: dyn_ratio,
                            range_db: dyn_range_db,
                            knee_db: dyn_knee_db,
                            attack_ms: dyn_attack_ms,
                            release_ms: dyn_release_ms,
                            trigger_source: trig,
                            trigger_range: trig_range,
                            auto_threshold: dyn_auto_threshold,
                            ..BandDynamics::default()
                        };
                        let _ = band.set_dynamics(dyn_cfg);
                        band.set_trigger_source(trig);
                        band.set_trigger_range(trig_range);
                    }
                };

                // 1. Update 1x IIR FilterChain band
                if let Some(band) = self.chain.band_mut(i) {
                    sync_iir_band(band, false);
                }

                // 2. Update NaturalPhase oversampled FilterChain band
                if let Some(np_band) = self.natural_chain.band_mut(i) {
                    sync_iir_band(np_band, mode_changed);
                    if mode == ProcessingMode::NaturalPhase && mode_changed {
                        np_band.snap_ramp();
                    }
                }

                // 3. Update LinearPhase static source chain band
                if let Some(lp_band) = self.linear_source_chain.band_mut(i) {
                    let lp_enabled = enabled && is_linear;
                    if lp_band.is_enabled() != lp_enabled {
                        lp_band.set_enabled(lp_enabled);
                    }
                    if lp_enabled {
                        lp_band.snap_ramp();
                        if shape_changed || phase_changed || mode_changed {
                            lp_band.set_shape(shape);
                        }
                        if freq_changed || phase_changed || mode_changed {
                            lp_band.set_frequency_hz(frequency);
                        }
                        if gain_changed || phase_changed || mode_changed {
                            lp_band.set_gain_db(gain);
                        }
                        if q_changed || phase_changed || mode_changed {
                            lp_band.set_q(q);
                        }
                        if slope_changed || phase_changed || mode_changed {
                            let _ = lp_band.set_slope_db_per_oct(slope);
                        }
                        if brickwall_changed || phase_changed || mode_changed {
                            let _ = lp_band.set_brickwall(brickwall);
                        }
                        if placement_changed || phase_changed || mode_changed {
                            lp_band.set_placement(plc);
                        }
                        if solo_changed || phase_changed || mode_changed {
                            lp_band.set_solo(solo);
                        }
                    }
                }

                // 4. Update SpectralDynamicsBank band
                self.spectral_bank.set_band(
                    i,
                    SpectralBandConfig {
                        enabled: spectral_active,
                        shape,
                        frequency_hz: frequency,
                        q,
                        placement: plc,
                        mode: dmode,
                        threshold_db: dyn_threshold_db,
                        ratio: dyn_ratio,
                        range_db: dyn_range_db,
                        knee_db: dyn_knee_db,
                        attack_ms: dyn_attack_ms,
                        release_ms: dyn_release_ms,
                        density: (spectral_density * 0.01).clamp(0.0, 1.0),
                        tilt_db_per_oct: if spectral_tilt { 3.0 } else { 0.0 },
                        trigger_source: trig,
                        trigger_range: trig_range,
                        auto_threshold: dyn_auto_threshold,
                    },
                );

                // 5. Update SurroundFilterProcessor band
                self.surround.set_band(
                    i,
                    enabled,
                    shape,
                    frequency,
                    gain,
                    q,
                    slope,
                    brickwall,
                    SpeakerMask(speaker_mask),
                );

                if (is_linear && (enabled || enabled_changed || mode_changed || spectral_changed))
                    || ((phase_changed || mode_changed || spectral_changed) && !is_linear)
                {
                    linear_needs_rebuild = true;
                }
            }

            *applied = BandApplied {
                initialized: true,
                enabled,
                shape: shape_idx,
                frequency,
                gain,
                q,
                slope,
                dyn_enabled,
                dyn_mode,
                dyn_threshold_db,
                dyn_ratio,
                dyn_range_db,
                dyn_knee_db,
                dyn_attack_ms,
                dyn_release_ms,
                trigger_source,
                placement,
                solo,
                brickwall,
                phase,
                spectral_enabled,
                spectral_density,
                spectral_tilt,
                trigger_free,
                trigger_low_hz,
                trigger_high_hz,
                dyn_auto_threshold,
                speaker_mask,
            };
        }

        self.last_audition_band = self.audition_band;

        self.processing_mode = mode;
        self.mode_initialized = true;
        if mode_changed && mode == ProcessingMode::NaturalPhase {
            self.natural_chain.reset();
        }
        self.has_spectral_bands = self.spectral_bank.has_active_bands();
        if !prev_has_spectral && self.has_spectral_bands {
            self.spectral_bank.reset();
        }
        self.has_linear_bands = mode == ProcessingMode::LinearPhase || any_linear_enabled;
        // Pro-Q 4 rule: Very High and Maximum are unavailable when Dynamic EQ or Spectral is active.
        self.effective_lp_resolution_idx = if any_dyn_or_spectral {
            self.lp_resolution_idx.min(2)
        } else {
            self.lp_resolution_idx
        };
        let eff_res_changed = self.effective_lp_resolution_idx != prev_eff_res;
        if self.has_linear_bands
            && (linear_needs_rebuild
                || self.linear_dirty
                || eff_res_changed
                || (mode_changed && mode == ProcessingMode::LinearPhase))
        {
            let lc = &mut self.linear_chains[self.effective_lp_resolution_idx];
            let _ = lc.sync_from_chain(&self.linear_source_chain);
            self.linear_dirty = false;
            if !prev_has_linear || eff_res_changed {
                lc.reset();
            }
        }

        let total_lat = self.latency_samples();
        if total_lat != self.last_latency_samples {
            self.last_latency_samples = total_lat;
            self.latency_changed = true;
        }

        any_changed
    }

    /// Total processing latency in samples (active minimum/natural-phase chain + active linear-phase FIR chain + spectral STFT).
    #[inline]
    pub fn latency_samples(&self) -> usize {
        let lp_lat = if self.has_linear_bands {
            self.linear_chains[self.effective_lp_resolution_idx].latency_samples()
        } else {
            0
        };
        let base_lat = if self.processing_mode == ProcessingMode::NaturalPhase {
            self.natural_chain.latency_samples()
        } else {
            self.chain.latency_samples()
        };
        base_lat + lp_lat + self.spectral_bank.latency_samples()
    }

    /// Returns and clears whether total latency changed since the previous check.
    #[inline]
    pub fn take_latency_changed(&mut self) -> bool {
        let ch = self.latency_changed
            | self.chain.take_latency_changed()
            | self.natural_chain.chain_mut().take_latency_changed();
        self.latency_changed = false;
        ch
    }

    /// Updates sample rate across IIR, Natural Phase, and linear-phase chains.
    pub fn rebuild_for_sample_rate(&mut self, sample_rate: f32) {
        let _ = self.chain.rebuild_for_sample_rate(sample_rate);
        self.natural_chain.rebuild_for_sample_rate(sample_rate);
        let _ = self.linear_source_chain.rebuild_for_sample_rate(sample_rate);
        for lc in &mut self.linear_chains {
            let _ = lc.set_sample_rate(sample_rate);
        }
        self.spectral_bank.set_sample_rate(sample_rate);
        self.surround.set_sample_rate(sample_rate);
        self.character.set_sample_rate(sample_rate);
        if self.has_linear_bands {
            self.linear_dirty = true;
            let _ = self.linear_chains[self.effective_lp_resolution_idx]
                .sync_from_chain(&self.linear_source_chain);
            self.linear_dirty = false;
        }
        let total_lat = self.latency_samples();
        if total_lat != self.last_latency_samples {
            self.last_latency_samples = total_lat;
            self.latency_changed = true;
        }
    }

    /// Resets filter states across IIR, Natural Phase, linear-phase, and spectral chains.
    pub fn reset(&mut self) {
        self.chain.reset();
        self.natural_chain.reset();
        self.linear_source_chain.reset();
        for lc in &mut self.linear_chains {
            lc.reset();
        }
        self.spectral_bank.reset();
        self.surround.reset();
        self.character.reset();
    }

    /// Evaluates the combined static magnitude curve across the active chain and linear-phase bands (zero-alloc).
    pub fn evaluate_magnitude_db(&self, freqs_hz: &[f64], out_db: &mut [f64]) {
        if self.processing_mode == ProcessingMode::NaturalPhase {
            self.natural_chain.evaluate_magnitude_db(freqs_hz, out_db);
        } else {
            self.chain.evaluate_magnitude_db(freqs_hz, out_db);
        }
        if self.has_linear_bands {
            for (i, &f) in freqs_hz.iter().enumerate() {
                if i < out_db.len() {
                    out_db[i] += self.linear_source_chain.magnitude_db_at(f);
                }
            }
        }
    }

    /// Processes a stereo block through the active chain and (when active) linear-phase chain in series (zero-alloc).
    pub fn process_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.processing_mode == ProcessingMode::NaturalPhase {
            if self.natural_chain.has_audition() {
                self.natural_chain.process_block(left, right);
                return;
            }
            if self.natural_chain.has_solo() {
                self.natural_chain.process_block(left, right);
                return;
            }
            if self.linear_source_chain.has_solo() {
                self.linear_source_chain.process_block(left, right);
                return;
            }
            self.natural_chain.process_block(left, right);
        } else {
            if self.chain.has_audition() {
                self.chain.process_block(left, right);
                return;
            }
            if self.chain.has_solo() {
                self.chain.process_block(left, right);
                return;
            }
            if self.linear_source_chain.has_solo() {
                self.linear_source_chain.process_block(left, right);
                return;
            }
            self.chain.process_block(left, right);
        }
        if self.has_linear_bands {
            self.linear_chains[self.effective_lp_resolution_idx].process_block(left, right);
        }
        if self.has_spectral_bands {
            self.spectral_bank.process_block(left, right);
        }
        self.character.process_block(left, right);
    }

    /// Processes a stereo block with an external sidechain key (zero-alloc).
    pub fn process_block_with_sidechain(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        sc_left: &[f32],
        sc_right: &[f32],
    ) {
        if self.processing_mode == ProcessingMode::NaturalPhase {
            if self.natural_chain.has_audition() {
                self.natural_chain
                    .process_block_with_sidechain(left, right, sc_left, sc_right);
                return;
            }
            if self.natural_chain.has_solo() {
                self.natural_chain
                    .process_block_with_sidechain(left, right, sc_left, sc_right);
                return;
            }
            if self.linear_source_chain.has_solo() {
                self.linear_source_chain.process_block(left, right);
                return;
            }
            self.natural_chain
                .process_block_with_sidechain(left, right, sc_left, sc_right);
        } else {
            if self.chain.has_audition() {
                self.chain
                    .process_block_with_sidechain(left, right, sc_left, sc_right);
                return;
            }
            if self.chain.has_solo() {
                self.chain
                    .process_block_with_sidechain(left, right, sc_left, sc_right);
                return;
            }
            if self.linear_source_chain.has_solo() {
                self.linear_source_chain.process_block(left, right);
                return;
            }
            self.chain
                .process_block_with_sidechain(left, right, sc_left, sc_right);
        }
        if self.has_linear_bands {
            self.linear_chains[self.effective_lp_resolution_idx].process_block(left, right);
        }
        if self.has_spectral_bands {
            self.spectral_bank
                .process_block_with_sidechain(left, right, sc_left, sc_right);
        }
        self.character.process_block(left, right);
    }

    /// Processes a single stereo sample pair through the filter chain (zero-alloc).
    #[inline]
    pub fn process_sample(&mut self, left: f32, right: f32) -> (f32, f32) {
        let (l, r) = if self.processing_mode == ProcessingMode::NaturalPhase {
            self.natural_chain.process_stereo(left, right)
        } else {
            self.chain.process_stereo(left, right)
        };
        let (l, r) = if self.has_linear_bands {
            self.linear_chains[self.effective_lp_resolution_idx].process_stereo(l, r)
        } else {
            (l, r)
        };
        let (l, r) = if self.has_spectral_bands {
            self.spectral_bank.process_stereo(l, r)
        } else {
            (l, r)
        };
        self.character.process_stereo(l, r)
    }

    /// Processes an arbitrary multichannel surround/immersive buffer slice (up to 16 channels, zero-alloc).
    pub fn process_multichannel(&mut self, channels: &mut [&mut [f32]]) {
        self.surround.process_multichannel(channels);
    }

    #[inline]
    pub fn processing_mode(&self) -> ProcessingMode {
        self.processing_mode
    }

    #[inline]
    pub fn character_mode(&self) -> CharacterMode {
        self.character_mode
    }

    #[inline]
    pub fn natural_chain(&self) -> &NaturalPhaseFilterChain {
        &self.natural_chain
    }

    #[inline]
    pub fn chain(&self) -> &FilterChain {
        &self.chain
    }

    #[inline]
    pub fn chain_mut(&mut self) -> &mut FilterChain {
        &mut self.chain
    }

    #[inline]
    pub fn linear_chain(&self) -> &LinearPhaseFilterChain {
        &self.linear_chains[self.effective_lp_resolution_idx]
    }

    #[inline]
    pub fn lp_resolution(&self) -> LinearPhaseResolution {
        LP_RESOLUTIONS[self.lp_resolution_idx]
    }

    #[inline]
    pub fn effective_lp_resolution(&self) -> LinearPhaseResolution {
        LP_RESOLUTIONS[self.effective_lp_resolution_idx]
    }

    #[inline]
    pub fn linear_source_chain(&self) -> &FilterChain {
        &self.linear_source_chain
    }

    #[inline]
    pub fn has_linear_bands(&self) -> bool {
        self.has_linear_bands
    }

    #[inline]
    pub fn has_spectral_bands(&self) -> bool {
        self.has_spectral_bands
    }

    /// Returns `true` if any enabled band uses an external sidechain trigger.
    #[inline]
    pub fn has_sidechain_band(&self) -> bool {
        if self.spectral_bank.has_sidechain_band() {
            return true;
        }
        let bands = if self.processing_mode == ProcessingMode::NaturalPhase {
            self.natural_chain.bands()
        } else {
            self.chain.bands()
        };
        bands
            .iter()
            .any(|b| b.is_enabled() && b.dynamics().enabled && b.dynamics().trigger_source == TriggerSource::Sidechain)
    }

    /// Returns `(deepest_gr_left_db, deepest_gr_right_db, max_detector_db)` across enabled dynamic bands.
    #[inline]
    pub fn dynamics_readout(&self) -> (f32, f32, f32) {
        let mut gr_l = 0.0_f32;
        let mut gr_r = 0.0_f32;
        let mut det = -144.0_f32;
        let bands = if self.processing_mode == ProcessingMode::NaturalPhase {
            self.natural_chain.bands()
        } else {
            self.chain.bands()
        };
        for band in bands {
            if band.is_enabled() && band.dynamics().enabled {
                let gl = band.gain_reduction_db();
                let gr = band.gain_reduction_right_db();
                if gl.abs() > gr_l.abs() {
                    gr_l = gl;
                }
                if gr.abs() > gr_r.abs() {
                    gr_r = gr;
                }
                let d = band.detector_level_db();
                if d.is_finite() && d > det {
                    det = d;
                }
            }
        }
        if self.has_spectral_bands {
            for i in 0..EQ_BANDS {
                if self
                    .spectral_bank
                    .band_config(i)
                    .map_or(false, |c| c.enabled)
                {
                    let (gl, gr) = self.spectral_bank.band_gain_reduction_db(i);
                    if gl.abs() > gr_l.abs() {
                        gr_l = gl;
                    }
                    if gr.abs() > gr_r.abs() {
                        gr_r = gr;
                    }
                    let d = self.spectral_bank.band_detector_level_db(i);
                    if d.is_finite() && d > det {
                        det = d;
                    }
                }
            }
        }
        (gr_l, gr_r, det)
    }
}
