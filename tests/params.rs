use std::collections::HashSet;

use o3crust::Plugin;
use o3crust::params::{ParamRange, ParamStore, SmoothingStyle};
use o3eq::EqPlugin;
use o3eq::params::{
    BAND_SHAPE_VARIANTS, BYPASS_PARAM, BandField, EQ_BANDS, GLOBAL_PARAM_COUNT, OUTPUT_GAIN_PARAM,
    PARAMS_PER_BAND, band_param, eq_param_infos,
};

#[test]
fn param_surface_has_194_unique_entries() {
    let infos = eq_param_infos();
    let expected_len = EQ_BANDS * PARAMS_PER_BAND + GLOBAL_PARAM_COUNT;
    assert_eq!(infos.len(), expected_len);

    let mut ids = HashSet::with_capacity(infos.len());
    let mut stable_ids = HashSet::with_capacity(infos.len());
    for info in infos {
        assert!(ids.insert(info.id), "duplicate id: {}", info.id);
        assert!(
            stable_ids.insert(info.stable_id),
            "duplicate stable_id {} for {}",
            info.stable_id,
            info.id
        );
    }
    assert_eq!(ids.len(), expected_len);
    assert_eq!(stable_ids.len(), expected_len);
}

#[test]
fn band_param_layout_and_ids_match_specification() {
    let infos = eq_param_infos();

    assert_eq!(band_param(0, BandField::Enabled), 0);
    assert_eq!(band_param(31, BandField::SpeakerMask), 32 * PARAMS_PER_BAND - 1);
    assert_eq!(band_param(3, BandField::Frequency), 3 * PARAMS_PER_BAND + 2);
    assert_eq!(BYPASS_PARAM, 32 * PARAMS_PER_BAND);
    assert_eq!(OUTPUT_GAIN_PARAM, BYPASS_PARAM + 1);

    assert_eq!(infos[band_param(0, BandField::Frequency)].id, "band_0_frequency");
    assert_eq!(infos[band_param(3, BandField::Frequency)].id, "band_3_frequency");
    assert_eq!(infos[BYPASS_PARAM].id, "bypass");
    assert_eq!(infos[OUTPUT_GAIN_PARAM].id, "output_gain");
    assert_eq!(infos[OUTPUT_GAIN_PARAM].smoothing, SmoothingStyle::Linear(20.0));

    let fields = [
        (BandField::Enabled, "enabled"),
        (BandField::Shape, "shape"),
        (BandField::Frequency, "frequency"),
        (BandField::Gain, "gain"),
        (BandField::Q, "q"),
        (BandField::Slope, "slope"),
        (BandField::DynEnabled, "dyn_enabled"),
        (BandField::DynMode, "dyn_mode"),
        (BandField::DynThresholdDb, "dyn_threshold_db"),
        (BandField::DynRatio, "dyn_ratio"),
        (BandField::DynRangeDb, "dyn_range_db"),
        (BandField::DynKneeDb, "dyn_knee_db"),
        (BandField::DynAttackMs, "dyn_attack_ms"),
        (BandField::DynReleaseMs, "dyn_release_ms"),
        (BandField::TriggerSource, "trigger_source"),
        (BandField::Placement, "placement"),
        (BandField::Solo, "solo"),
        (BandField::Brickwall, "brickwall"),
        (BandField::Phase, "phase"),
        (BandField::SpectralEnabled, "spectral_enabled"),
        (BandField::SpectralDensity, "spectral_density"),
        (BandField::SpectralTilt, "spectral_tilt"),
        (BandField::TriggerFree, "trigger_free"),
        (BandField::TriggerLowHz, "trigger_low_hz"),
        (BandField::TriggerHighHz, "trigger_high_hz"),
        (BandField::DynAutoThreshold, "dyn_auto_threshold"),
        (BandField::SpeakerMask, "speaker_mask"),
    ];
    for band in 0..EQ_BANDS {
        for (field, suffix) in fields {
            let idx = band_param(band, field);
            assert!(
                idx < EQ_BANDS * PARAMS_PER_BAND,
                "band parameter index {idx} out of band range"
            );
            let expected_id = format!("band_{band}_{suffix}");
            assert_eq!(infos[idx].id, expected_id);
            assert_eq!(infos[idx].smoothing, SmoothingStyle::None);
        }
    }
}

#[test]
fn phase1_store_length_and_new_band_fields() {
    let store = ParamStore::new(eq_param_infos());
    assert_eq!(store.len(), EQ_BANDS * PARAMS_PER_BAND + GLOBAL_PARAM_COUNT);

    let new_fields = [
        (BandField::DynEnabled, "dyn_enabled"),
        (BandField::DynMode, "dyn_mode"),
        (BandField::DynThresholdDb, "dyn_threshold_db"),
        (BandField::DynRatio, "dyn_ratio"),
        (BandField::DynRangeDb, "dyn_range_db"),
        (BandField::DynKneeDb, "dyn_knee_db"),
        (BandField::DynAttackMs, "dyn_attack_ms"),
        (BandField::DynReleaseMs, "dyn_release_ms"),
        (BandField::TriggerSource, "trigger_source"),
        (BandField::Placement, "placement"),
        (BandField::Solo, "solo"),
        (BandField::Brickwall, "brickwall"),
        (BandField::Phase, "phase"),
        (BandField::SpectralEnabled, "spectral_enabled"),
        (BandField::SpectralDensity, "spectral_density"),
        (BandField::SpectralTilt, "spectral_tilt"),
        (BandField::TriggerFree, "trigger_free"),
        (BandField::TriggerLowHz, "trigger_low_hz"),
        (BandField::TriggerHighHz, "trigger_high_hz"),
        (BandField::DynAutoThreshold, "dyn_auto_threshold"),
        (BandField::SpeakerMask, "speaker_mask"),
    ];
    let infos = eq_param_infos();
    let thr_idx = band_param(3, BandField::DynThresholdDb);
    assert_eq!(infos[thr_idx].id, "band_3_dyn_threshold_db");
    for (field, suffix) in new_fields {
        let idx = band_param(3, field);
        assert!(idx < store.len());
        assert_eq!(infos[idx].id, format!("band_3_{suffix}"));
    }

    let mut stable_ids = HashSet::with_capacity(infos.len());
    for info in infos {
        assert!(stable_ids.insert(info.stable_id));
    }
    assert_eq!(stable_ids.len(), store.len());
}

#[test]
fn shape_enum_range_accepts_zero_through_nine_only() {
    let infos = eq_param_infos();
    let shape_info = &infos[band_param(0, BandField::Shape)];

    match shape_info.range {
        ParamRange::Enum { variants } => {
            assert_eq!(variants, BAND_SHAPE_VARIANTS);
            assert_eq!(variants.len(), 10);
        }
        other => panic!("expected Enum range for shape, got {other:?}"),
    }

    assert_eq!(shape_info.range.min_plain(), 0.0);
    assert_eq!(shape_info.range.max_plain(), 9.0);
    assert_eq!(shape_info.range.step_count(), 9);

    for idx in 0..10 {
        assert_eq!(shape_info.range.clamp_plain(idx as f32), idx as f32);
    }
    assert_eq!(shape_info.range.clamp_plain(-1.0), 0.0);
    assert_eq!(shape_info.range.clamp_plain(10.0), 9.0);
}

#[test]
fn param_store_sets_gets_and_clamps_without_panicking() {
    let store = ParamStore::new(eq_param_infos());
    let gain5 = band_param(5, BandField::Gain);
    let freq0 = band_param(0, BandField::Frequency);
    let shape0 = band_param(0, BandField::Shape);

    store.set_plain(gain5, 4.5).unwrap();
    assert_eq!(store.get_plain(gain5), Some(4.5));

    store.set_plain(gain5, 100.0).unwrap();
    assert_eq!(store.get_plain(gain5), Some(30.0));
    store.set_plain(gain5, -100.0).unwrap();
    assert_eq!(store.get_plain(gain5), Some(-30.0));

    store.set_plain(freq0, 1.0).unwrap();
    assert_eq!(store.get_plain(freq0), Some(10.0));
    store.set_plain(freq0, 100_000.0).unwrap();
    assert_eq!(store.get_plain(freq0), Some(30_000.0));

    store.set_plain(shape0, -1.0).unwrap();
    assert_eq!(store.get_plain(shape0), Some(0.0));
    store.set_plain(shape0, 10.0).unwrap();
    assert_eq!(store.get_plain(shape0), Some(9.0));

    store.set_plain(OUTPUT_GAIN_PARAM, 50.0).unwrap();
    assert_eq!(store.get_plain(OUTPUT_GAIN_PARAM), Some(24.0));
    store.set_plain(OUTPUT_GAIN_PARAM, -50.0).unwrap();
    assert_eq!(store.get_plain(OUTPUT_GAIN_PARAM), Some(-24.0));
}

#[test]
fn processing_mode_param_enum_and_clamping() {
    use o3eq::params::{PROCESSING_MODE_PARAM, PROCESSING_MODE_VARIANTS};

    let infos = eq_param_infos();
    let info = &infos[PROCESSING_MODE_PARAM];
    assert_eq!(info.id, "processing_mode");
    assert_eq!(info.default_plain, 0.0);
    match info.range {
        ParamRange::Enum { variants } => assert_eq!(variants, PROCESSING_MODE_VARIANTS),
        other => panic!("expected Enum range, got {other:?}"),
    }

    let store = ParamStore::new(infos);
    assert_eq!(store.get_plain(PROCESSING_MODE_PARAM), Some(0.0));
    store.set_plain(PROCESSING_MODE_PARAM, 1.0).unwrap();
    assert_eq!(store.get_plain(PROCESSING_MODE_PARAM), Some(1.0));
    store.set_plain(PROCESSING_MODE_PARAM, 5.0).unwrap();
    assert_eq!(store.get_plain(PROCESSING_MODE_PARAM), Some(2.0));
    store.set_plain(PROCESSING_MODE_PARAM, -1.0).unwrap();
    assert_eq!(store.get_plain(PROCESSING_MODE_PARAM), Some(0.0));
}

#[test]
fn character_mode_param_enum_and_clamping() {
    use o3eq::params::{CHARACTER_MODE_PARAM, CHARACTER_MODE_VARIANTS};

    let infos = eq_param_infos();
    let info = &infos[CHARACTER_MODE_PARAM];
    assert_eq!(info.id, "character_mode");
    assert_eq!(info.default_plain, 0.0);
    match info.range {
        ParamRange::Enum { variants } => assert_eq!(variants, CHARACTER_MODE_VARIANTS),
        other => panic!("expected Enum range, got {other:?}"),
    }

    let store = ParamStore::new(infos);
    assert_eq!(store.get_plain(CHARACTER_MODE_PARAM), Some(0.0));
    store.set_plain(CHARACTER_MODE_PARAM, 2.0).unwrap();
    assert_eq!(store.get_plain(CHARACTER_MODE_PARAM), Some(2.0));
    store.set_plain(CHARACTER_MODE_PARAM, 9.0).unwrap();
    assert_eq!(store.get_plain(CHARACTER_MODE_PARAM), Some(2.0));
}

#[test]
fn lp_resolution_param_enum_and_clamping() {
    use o3eq::params::{LINEAR_PHASE_RES_VARIANTS, LP_RESOLUTION_PARAM};

    let infos = eq_param_infos();
    let info = &infos[LP_RESOLUTION_PARAM];
    assert_eq!(info.id, "lp_resolution");
    assert_eq!(info.default_plain, 1.0);
    match info.range {
        ParamRange::Enum { variants } => assert_eq!(variants, LINEAR_PHASE_RES_VARIANTS),
        other => panic!("expected Enum range, got {other:?}"),
    }

    let store = ParamStore::new(infos);
    assert_eq!(store.get_plain(LP_RESOLUTION_PARAM), Some(1.0));
    store.set_plain(LP_RESOLUTION_PARAM, 4.0).unwrap();
    assert_eq!(store.get_plain(LP_RESOLUTION_PARAM), Some(4.0));
    store.set_plain(LP_RESOLUTION_PARAM, 9.0).unwrap();
    assert_eq!(store.get_plain(LP_RESOLUTION_PARAM), Some(4.0));
}

#[test]
fn eq_param_infos_returns_same_static_pointer() {
    let first = eq_param_infos();
    let second = eq_param_infos();
    assert!(std::ptr::eq(first, second));

    let p1 = EqPlugin::new();
    let p2 = EqPlugin::new();
    assert!(std::ptr::eq(p1.params().infos(), p2.params().infos()));
    assert!(std::ptr::eq(p1.params().infos(), first));
}
