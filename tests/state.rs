use o3crust::Plugin;
use o3crust::control_map::{ControlMapper, ControlMessage};
use o3crust::history::AbSlot;
use o3crust::params::ParamStore;
use o3crust::presets::PresetBank;
use o3eq::EqPlugin;
use o3eq::params::{
    BYPASS_PARAM, BandField, OUTPUT_GAIN_PARAM, band_param, eq_param_infos,
};

#[test]
fn preset_capture_and_apply_round_trip() {
    let mut plugin = EqPlugin::new();
    let params = plugin.params().clone();
    let gain0 = band_param(0, BandField::Gain);
    let q0 = band_param(0, BandField::Q);

    params.set_plain(gain0, 7.5).unwrap();
    params.set_plain(q0, 2.25).unwrap();
    params.set_plain(OUTPUT_GAIN_PARAM, 3.5).unwrap();

    let expected_gain = params.get_plain(gain0).unwrap().to_bits();
    let expected_q = params.get_plain(q0).unwrap().to_bits();
    let expected_out = params.get_plain(OUTPUT_GAIN_PARAM).unwrap().to_bits();
    let crst_len = params.serialize_state().len();

    let idx = plugin.state_mut().capture_preset("Bright", "User", &params);
    assert_eq!(idx, 0);
    assert_eq!(
        plugin.state().bank().preset(0).unwrap().state_blob.len(),
        crst_len
    );

    // Overwrite all three values
    params.set_plain(gain0, -9.0).unwrap();
    params.set_plain(q0, 0.5).unwrap();
    params.set_plain(OUTPUT_GAIN_PARAM, -6.0).unwrap();

    assert!(plugin.state_mut().apply_preset(idx, &params));
    assert_eq!(params.get_plain(gain0).unwrap().to_bits(), expected_gain);
    assert_eq!(params.get_plain(q0).unwrap().to_bits(), expected_q);
    assert_eq!(
        params.get_plain(OUTPUT_GAIN_PARAM).unwrap().to_bits(),
        expected_out
    );
}

#[test]
fn bank_serialize_deserialize_round_trip() {
    let mut plugin = EqPlugin::new();
    let params = plugin.params().clone();
    let freq0 = band_param(0, BandField::Frequency);
    let gain0 = band_param(0, BandField::Gain);

    params.set_plain(freq0, 220.0).unwrap();
    params.set_plain(gain0, 4.0).unwrap();
    let exp0_f = params.get_plain(freq0).unwrap().to_bits();
    let exp0_g = params.get_plain(gain0).unwrap().to_bits();
    plugin.state_mut().capture_preset("Warm", "Bass", &params);

    params.set_plain(freq0, 8_000.0).unwrap();
    params.set_plain(gain0, -5.0).unwrap();
    let exp1_f = params.get_plain(freq0).unwrap().to_bits();
    let exp1_g = params.get_plain(gain0).unwrap().to_bits();
    plugin.state_mut().capture_preset("Air", "Treble", &params);

    let bytes = plugin.state().bank().serialize();
    let mut reloaded = PresetBank::deserialize(&bytes).unwrap();
    assert_eq!(reloaded.len(), 2);

    let fresh_store = ParamStore::new(eq_param_infos());
    reloaded.select_program(0, &fresh_store).unwrap();
    assert_eq!(fresh_store.get_plain(freq0).unwrap().to_bits(), exp0_f);
    assert_eq!(fresh_store.get_plain(gain0).unwrap().to_bits(), exp0_g);

    reloaded.select_program(1, &fresh_store).unwrap();
    assert_eq!(fresh_store.get_plain(freq0).unwrap().to_bits(), exp1_f);
    assert_eq!(fresh_store.get_plain(gain0).unwrap().to_bits(), exp1_g);
}

#[test]
fn program_change_wraps_around() {
    let mut plugin = EqPlugin::new();
    let params = plugin.params().clone();
    let gain0 = band_param(0, BandField::Gain);

    // Empty bank returns false without panicking
    assert!(!plugin.state_mut().load_select(0, &params));

    params.set_plain(gain0, 2.0).unwrap();
    plugin.state_mut().capture_preset("P0", "User", &params);

    params.set_plain(gain0, 9.0).unwrap();
    let p1_bits = params.get_plain(gain0).unwrap().to_bits();
    plugin.state_mut().capture_preset("P1", "User", &params);

    // Reset elsewhere, then select program 3 of 2 -> wraps to 1
    params.set_plain(gain0, 0.0).unwrap();
    assert!(plugin.state_mut().load_select(3, &params));
    assert_eq!(plugin.state().bank().current_program(), 1);
    assert_eq!(params.get_plain(gain0).unwrap().to_bits(), p1_bits);
}

#[test]
fn undo_and_redo_with_depth_counts() {
    let mut plugin = EqPlugin::new();
    let params = plugin.params().clone();
    let gain0 = band_param(0, BandField::Gain);
    let init_bits = params.get_plain(gain0).unwrap().to_bits();

    params.set_plain(gain0, 3.0).unwrap();
    assert!(plugin.state_mut().snapshot(&params));
    assert_eq!(plugin.state().history().undo_depth(), 1);
    assert_eq!(plugin.state().history().redo_depth(), 0);

    params.set_plain(gain0, -6.0).unwrap();
    assert!(plugin.state_mut().snapshot(&params));
    assert_eq!(plugin.state().history().undo_depth(), 2);
    assert_eq!(plugin.state().history().redo_depth(), 0);

    assert!(plugin.state_mut().undo(&params));
    assert_eq!(params.get_plain(gain0), Some(3.0));
    assert_eq!(plugin.state().history().undo_depth(), 1);
    assert_eq!(plugin.state().history().redo_depth(), 1);

    assert!(plugin.state_mut().undo(&params));
    assert_eq!(params.get_plain(gain0).unwrap().to_bits(), init_bits);
    assert_eq!(plugin.state().history().undo_depth(), 0);
    assert_eq!(plugin.state().history().redo_depth(), 2);

    assert!(plugin.state_mut().redo(&params));
    assert_eq!(params.get_plain(gain0), Some(3.0));
    assert_eq!(plugin.state().history().undo_depth(), 1);
    assert_eq!(plugin.state().history().redo_depth(), 1);

    assert!(plugin.state_mut().redo(&params));
    assert_eq!(params.get_plain(gain0), Some(-6.0));
    assert_eq!(plugin.state().history().undo_depth(), 2);
    assert_eq!(plugin.state().history().redo_depth(), 0);
}

#[test]
fn ab_slot_toggle_preserves_both_slots() {
    let mut plugin = EqPlugin::new();
    let params = plugin.params().clone();
    let freq0 = band_param(0, BandField::Frequency);

    params.set_plain(freq0, 440.0).unwrap();
    let a_bits = params.get_plain(freq0).unwrap().to_bits();

    assert_eq!(plugin.state_mut().toggle_ab(&params), Some(AbSlot::B));
    params.set_plain(freq0, 3_300.0).unwrap();
    let b_bits = params.get_plain(freq0).unwrap().to_bits();

    assert_eq!(plugin.state_mut().toggle_ab(&params), Some(AbSlot::A));
    assert_eq!(params.get_plain(freq0).unwrap().to_bits(), a_bits);

    assert_eq!(plugin.state_mut().toggle_ab(&params), Some(AbSlot::B));
    assert_eq!(params.get_plain(freq0).unwrap().to_bits(), b_bits);
}

#[test]
fn control_map_persists_with_crst_trailer() {
    let mut plugin = EqPlugin::new();
    let cc7 = ControlMessage::new(0, 7);
    plugin.state_mut().control_mut().map(cc7, "band_0_gain");
    plugin
        .params()
        .set_plain(band_param(0, BandField::Gain), 6.0)
        .unwrap();

    let blob = plugin
        .state()
        .control()
        .serialize_with_state(plugin.params());

    let fresh_store = ParamStore::new(eq_param_infos());
    let mut fresh_mapper = ControlMapper::new();
    fresh_mapper.deserialize_with_state(&fresh_store, &blob).unwrap();

    assert_eq!(fresh_mapper.bindings().len(), 1);
    assert_eq!(fresh_mapper.bindings()[0].param_id, "band_0_gain");
    assert_eq!(fresh_mapper.bindings()[0].control, cc7);

    // Legacy CRST-only reader still succeeds cleanly
    let legacy_store = ParamStore::new(eq_param_infos());
    legacy_store.deserialize_state(&blob).unwrap();
    assert_eq!(
        legacy_store.get_plain(band_param(0, BandField::Gain)),
        Some(6.0)
    );
}

#[test]
fn host_state_round_trip_all_195_params() {
    let store_a = ParamStore::new(eq_param_infos());
    assert_eq!(store_a.len(), eq_param_infos().len());

    store_a.set_plain(band_param(15, BandField::Enabled), 1.0).unwrap();
    store_a.set_plain(BYPASS_PARAM, 1.0).unwrap();
    store_a.set_plain(OUTPUT_GAIN_PARAM, -3.5).unwrap();
    store_a
        .set_plain(band_param(0, BandField::Frequency), 125.0)
        .unwrap();
    store_a
        .set_plain(band_param(4, BandField::Gain), 8.25)
        .unwrap();
    store_a
        .set_plain(band_param(11, BandField::Q), 3.5)
        .unwrap();

    let blob = store_a.serialize_state();
    let store_b = ParamStore::new(eq_param_infos());
    store_b.deserialize_state(&blob).unwrap();

    for i in 0..store_a.len() {
        assert_eq!(
            store_b.get_plain(i).unwrap().to_bits(),
            store_a.get_plain(i).unwrap().to_bits(),
            "param {i} mismatch after round trip"
        );
    }
}

#[test]
fn phase6_shared_state_round_trips_new_proq4_fields() {
    use o3eq::params::AUTO_GAIN_TARGET_PARAM;

    let plugin = EqPlugin::new();
    let params = plugin.params().clone();
    let thr2 = band_param(2, BandField::DynThresholdDb);
    let plc2 = band_param(2, BandField::Placement);
    let phs2 = band_param(2, BandField::Phase);

    params.set_plain(thr2, -26.5).unwrap();
    params.set_plain(plc2, 3.0).unwrap(); // Mid
    params.set_plain(phs2, 1.0).unwrap(); // Linear
    params.set_plain(AUTO_GAIN_TARGET_PARAM, -16.0).unwrap();

    let idx = {
        let mut st = plugin.shared_state().lock().unwrap();
        assert!(st.snapshot(&params));
        st.capture_preset("LinearMidDyn", "Mastering", &params)
    };

    // Change values and verify undo + preset apply + A/B
    params.set_plain(thr2, -10.0).unwrap();
    params.set_plain(phs2, 0.0).unwrap();
    {
        let mut st = plugin.shared_state().lock().unwrap();
        assert!(st.snapshot(&params));
        assert!(st.undo(&params));
        assert_eq!(params.get_plain(thr2), Some(-26.5));
        assert_eq!(params.get_plain(phs2), Some(1.0));
        assert!(st.redo(&params));
        assert_eq!(params.get_plain(thr2), Some(-10.0));
        assert_eq!(st.toggle_ab(&params), Some(AbSlot::B));
        assert!(st.apply_preset(idx, &params));
    }
    assert_eq!(params.get_plain(thr2), Some(-26.5));
    assert_eq!(params.get_plain(plc2), Some(3.0));
    assert_eq!(params.get_plain(phs2), Some(1.0));
    assert_eq!(params.get_plain(AUTO_GAIN_TARGET_PARAM), Some(-16.0));
}
