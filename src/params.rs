use std::sync::OnceLock;

use o3crust::params::{
    LimitsFlags, LimitsInfo, ParamRange, ParamTemplate, RepeatedParamTable, SmoothingStyle,
};

pub const EQ_BANDS: usize = 32;
pub const MAX_ACTIVE_BANDS: usize = 24;
pub const PARAMS_PER_BAND: usize = 27;
pub const GLOBAL_PARAM_COUNT: usize = 10;

pub const BAND_SHAPE_VARIANTS: &[&str] = &[
    "Bell",
    "LowShelf",
    "HighShelf",
    "LowCut",
    "HighCut",
    "Notch",
    "BandPass",
    "TiltShelf",
    "FlatTilt",
    "AllPass",
];

pub const DYN_MODE_VARIANTS: &[&str] = &["Compress", "Expand"];
pub const TRIGGER_SOURCE_VARIANTS: &[&str] = &["Main", "Sidechain"];
pub const PLACEMENT_VARIANTS: &[&str] = &[
    "Stereo",
    "Left",
    "Right",
    "Mid",
    "Side",
    "MidSideSplit",
];
pub const PHASE_MODE_VARIANTS: &[&str] = &["ZeroLatency", "Linear"];
pub const PROCESSING_MODE_VARIANTS: &[&str] = &["Zero Latency", "Natural Phase", "Linear Phase"];
pub const CHARACTER_MODE_VARIANTS: &[&str] = &["Clean", "Subtle", "Warm"];
pub const LINEAR_PHASE_RES_VARIANTS: &[&str] = &["Low", "Medium", "High", "Very High", "Maximum"];

const BAND_TEMPLATE: &[ParamTemplate] = &[
    ParamTemplate::new(
        "enabled",
        "Enabled",
        "En",
        "",
        ParamRange::Bool,
        0.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "shape",
        "Shape",
        "Shp",
        "",
        ParamRange::Enum {
            variants: BAND_SHAPE_VARIANTS,
        },
        0.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE.union(LimitsFlags::STEPPED),
    ),
    ParamTemplate::new(
        "frequency",
        "Frequency",
        "Freq",
        "Hz",
        ParamRange::Logarithmic {
            min: 10.0,
            max: 30_000.0,
        },
        1_000.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "gain",
        "Gain",
        "Gain",
        "dB",
        ParamRange::Linear {
            min: -30.0,
            max: 30.0,
        },
        0.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "q",
        "Q",
        "Q",
        "",
        ParamRange::Logarithmic {
            min: 0.025,
            max: 40.0,
        },
        0.707,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "slope",
        "Slope",
        "Slp",
        "dB/oct",
        ParamRange::Linear {
            min: 0.0,
            max: 96.0,
        },
        12.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "dyn_enabled",
        "Dyn Enabled",
        "DynEn",
        "",
        ParamRange::Bool,
        0.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "dyn_mode",
        "Dyn Mode",
        "DynMd",
        "",
        ParamRange::Enum {
            variants: DYN_MODE_VARIANTS,
        },
        0.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE.union(LimitsFlags::STEPPED),
    ),
    ParamTemplate::new(
        "dyn_threshold_db",
        "Dyn Threshold",
        "Thr",
        "dB",
        ParamRange::Linear {
            min: -90.0,
            max: 24.0,
        },
        -18.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "dyn_ratio",
        "Dyn Ratio",
        "Rat",
        ":1",
        ParamRange::Linear {
            min: 1.0,
            max: 20.0,
        },
        3.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "dyn_range_db",
        "Dyn Range",
        "Rng",
        "dB",
        ParamRange::Linear {
            min: 0.0,
            max: 30.0,
        },
        12.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "dyn_knee_db",
        "Dyn Knee",
        "Knee",
        "dB",
        ParamRange::Linear {
            min: 0.0,
            max: 24.0,
        },
        6.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "dyn_attack_ms",
        "Dyn Attack",
        "Atk",
        "ms",
        ParamRange::Logarithmic {
            min: 0.05,
            max: 1000.0,
        },
        10.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "dyn_release_ms",
        "Dyn Release",
        "Rel",
        "ms",
        ParamRange::Logarithmic {
            min: 0.5,
            max: 5000.0,
        },
        100.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "trigger_source",
        "Trigger Source",
        "Trig",
        "",
        ParamRange::Enum {
            variants: TRIGGER_SOURCE_VARIANTS,
        },
        0.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE.union(LimitsFlags::STEPPED),
    ),
    ParamTemplate::new(
        "placement",
        "Placement",
        "Plc",
        "",
        ParamRange::Enum {
            variants: PLACEMENT_VARIANTS,
        },
        0.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE.union(LimitsFlags::STEPPED),
    ),
    ParamTemplate::new(
        "solo",
        "Solo",
        "Solo",
        "",
        ParamRange::Bool,
        0.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "brickwall",
        "Brickwall",
        "Brk",
        "",
        ParamRange::Bool,
        0.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "phase",
        "Phase",
        "Phs",
        "",
        ParamRange::Enum {
            variants: PHASE_MODE_VARIANTS,
        },
        0.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE.union(LimitsFlags::STEPPED),
    ),
    ParamTemplate::new(
        "spectral_enabled",
        "Spectral",
        "Spc",
        "",
        ParamRange::Bool,
        0.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "spectral_density",
        "Spectral Density",
        "Den",
        "%",
        ParamRange::Linear {
            min: 0.0,
            max: 100.0,
        },
        75.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "spectral_tilt",
        "Spectral Tilt",
        "STlt",
        "",
        ParamRange::Bool,
        1.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "trigger_free",
        "Free Trigger",
        "TrgF",
        "",
        ParamRange::Bool,
        0.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "trigger_low_hz",
        "Trigger Low Cut",
        "TrgL",
        "Hz",
        ParamRange::Logarithmic {
            min: 10.0,
            max: 30_000.0,
        },
        20.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "trigger_high_hz",
        "Trigger High Cut",
        "TrgH",
        "Hz",
        ParamRange::Logarithmic {
            min: 10.0,
            max: 30_000.0,
        },
        20_000.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "dyn_auto_threshold",
        "Dyn Auto Threshold",
        "AutoThr",
        "",
        ParamRange::Bool,
        0.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
    ParamTemplate::new(
        "speaker_mask",
        "Speaker Mask",
        "Spk",
        "",
        ParamRange::Linear {
            min: 0.0,
            max: 65535.0,
        },
        65535.0,
        SmoothingStyle::None,
        LimitsFlags::AUTOMATABLE,
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum BandField {
    Enabled = 0,
    Shape = 1,
    Frequency = 2,
    Gain = 3,
    Q = 4,
    Slope = 5,
    DynEnabled = 6,
    DynMode = 7,
    DynThresholdDb = 8,
    DynRatio = 9,
    DynRangeDb = 10,
    DynKneeDb = 11,
    DynAttackMs = 12,
    DynReleaseMs = 13,
    TriggerSource = 14,
    Placement = 15,
    Solo = 16,
    Brickwall = 17,
    Phase = 18,
    SpectralEnabled = 19,
    SpectralDensity = 20,
    SpectralTilt = 21,
    TriggerFree = 22,
    TriggerLowHz = 23,
    TriggerHighHz = 24,
    DynAutoThreshold = 25,
    SpeakerMask = 26,
}

#[inline]
pub const fn band_param(band: usize, field: BandField) -> usize {
    assert!(band < EQ_BANDS, "band index out of bounds");
    band * PARAMS_PER_BAND + (field as usize)
}

pub const BYPASS_PARAM: usize = EQ_BANDS * PARAMS_PER_BAND;
pub const OUTPUT_GAIN_PARAM: usize = BYPASS_PARAM + 1;
pub const AUTO_GAIN_PARAM: usize = OUTPUT_GAIN_PARAM + 1;
pub const AUTO_GAIN_TARGET_PARAM: usize = AUTO_GAIN_PARAM + 1;
pub const PHASE_INVERT_PARAM: usize = AUTO_GAIN_TARGET_PARAM + 1;
pub const MONO_PARAM: usize = PHASE_INVERT_PARAM + 1;
pub const PROCESSING_MODE_PARAM: usize = MONO_PARAM + 1;
pub const CHARACTER_MODE_PARAM: usize = PROCESSING_MODE_PARAM + 1;
pub const LP_RESOLUTION_PARAM: usize = CHARACTER_MODE_PARAM + 1;
pub const GAIN_Q_INTERACTION_PARAM: usize = LP_RESOLUTION_PARAM + 1;

static EQ_PARAM_INFOS: OnceLock<&'static [LimitsInfo]> = OnceLock::new();

pub fn eq_param_infos() -> &'static [LimitsInfo] {
    EQ_PARAM_INFOS.get_or_init(|| {
        let table = RepeatedParamTable::new("band", "Band", EQ_BANDS, BAND_TEMPLATE)
            .expect("32-band EQ parameter table must be valid");
        let mut infos = Vec::with_capacity(table.len() + GLOBAL_PARAM_COUNT);
        for desc in table.descriptors() {
            let id: &'static str = Box::leak(desc.id.clone().into_boxed_str());
            let name: &'static str = Box::leak(desc.name.clone().into_boxed_str());
            let short_name: &'static str = Box::leak(desc.short_name.clone().into_boxed_str());
            infos.push(LimitsInfo {
                id,
                stable_id: desc.stable_id,
                name,
                short_name,
                unit: desc.unit,
                range: desc.range,
                default_plain: desc.default_plain,
                smoothing: desc.smoothing,
                flags: desc.flags,
            });
        }

        infos.push(LimitsInfo::new(
            "bypass",
            "Bypass",
            "Byp",
            "",
            ParamRange::Bool,
            0.0,
            SmoothingStyle::None,
            LimitsFlags::AUTOMATABLE.union(LimitsFlags::BYPASS),
        ));
        infos.push(LimitsInfo::new(
            "output_gain",
            "Output Gain",
            "OutGain",
            "dB",
            ParamRange::Linear {
                min: -24.0,
                max: 24.0,
            },
            0.0,
            SmoothingStyle::Linear(20.0),
            LimitsFlags::AUTOMATABLE,
        ));
        infos.push(LimitsInfo::new(
            "auto_gain",
            "Auto Gain",
            "AutoG",
            "",
            ParamRange::Bool,
            0.0,
            SmoothingStyle::None,
            LimitsFlags::AUTOMATABLE,
        ));
        infos.push(LimitsInfo::new(
            "auto_gain_target",
            "Auto Gain Target",
            "AG Tgt",
            "LUFS",
            ParamRange::Linear {
                min: -60.0,
                max: 0.0,
            },
            -14.0,
            SmoothingStyle::None,
            LimitsFlags::AUTOMATABLE,
        ));
        infos.push(LimitsInfo::new(
            "phase_invert",
            "Phase Invert",
            "Inv",
            "",
            ParamRange::Bool,
            0.0,
            SmoothingStyle::None,
            LimitsFlags::AUTOMATABLE,
        ));
        infos.push(LimitsInfo::new(
            "mono",
            "Mono",
            "Mono",
            "",
            ParamRange::Bool,
            0.0,
            SmoothingStyle::None,
            LimitsFlags::AUTOMATABLE,
        ));
        infos.push(LimitsInfo::new(
            "processing_mode",
            "Processing Mode",
            "Mode",
            "",
            ParamRange::Enum {
                variants: PROCESSING_MODE_VARIANTS,
            },
            0.0,
            SmoothingStyle::None,
            LimitsFlags::AUTOMATABLE.union(LimitsFlags::STEPPED),
        ));
        infos.push(LimitsInfo::new(
            "character_mode",
            "Character",
            "Char",
            "",
            ParamRange::Enum {
                variants: CHARACTER_MODE_VARIANTS,
            },
            0.0,
            SmoothingStyle::None,
            LimitsFlags::AUTOMATABLE.union(LimitsFlags::STEPPED),
        ));
        infos.push(LimitsInfo::new(
            "lp_resolution",
            "Linear Phase Resolution",
            "LPRes",
            "",
            ParamRange::Enum {
                variants: LINEAR_PHASE_RES_VARIANTS,
            },
            1.0,
            SmoothingStyle::None,
            LimitsFlags::AUTOMATABLE.union(LimitsFlags::STEPPED),
        ));
        infos.push(LimitsInfo::new(
            "gain_q_interaction",
            "Gain-Q Interaction",
            "GainQ",
            "",
            ParamRange::Bool,
            0.0,
            SmoothingStyle::None,
            LimitsFlags::AUTOMATABLE,
        ));

        Box::leak(infos.into_boxed_slice())
    })
}
