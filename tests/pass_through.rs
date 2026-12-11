use std::f32::consts::TAU;

use o3crust::prelude::*;
use o3eq::EqPlugin;
use o3eq::params::{BYPASS_PARAM, eq_param_infos};

#[test]
fn pass_through_is_bit_identical_active_and_bypassed() {
    const SAMPLE_RATE: f64 = 48_000.0;
    const BLOCK_SIZE: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SAMPLE_RATE, BLOCK_SIZE);
    adapter.set_active(true);

    let params = adapter.plugin().params();
    assert_eq!(params.len(), eq_param_infos().len());
    assert_eq!(params.infos().len(), eq_param_infos().len());
    assert_eq!(params.infos()[BYPASS_PARAM].id, "bypass");

    let mut left = [0.0f32; BLOCK_SIZE];
    let mut right = [0.0f32; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        let phase = (i as f32) * 440.0 * TAU / (SAMPLE_RATE as f32);
        left[i] = phase.sin();
        right[i] = phase.cos();
    }

    let transport = TransportInfo::default();
    let mut out_l = [123.0f32; BLOCK_SIZE];
    let mut out_r = [123.0f32; BLOCK_SIZE];

    let status = adapter.process_slices(
        &[&left[..], &right[..]],
        &mut [&mut out_l[..], &mut out_r[..]],
        BLOCK_SIZE,
        &transport,
    );
    assert_eq!(status, StatesList::Normal);
    for i in 0..BLOCK_SIZE {
        assert_eq!(out_l[i].to_bits(), left[i].to_bits());
        assert_eq!(out_r[i].to_bits(), right[i].to_bits());
    }

    adapter.plugin().params().set_plain(BYPASS_PARAM, 1.0).unwrap();
    adapter.plugin().params().snap_smoothers();

    out_l.fill(-456.0);
    out_r.fill(-456.0);

    let status = adapter.process_slices(
        &[&left[..], &right[..]],
        &mut [&mut out_l[..], &mut out_r[..]],
        BLOCK_SIZE,
        &transport,
    );
    assert_eq!(status, StatesList::Normal);
    for i in 0..BLOCK_SIZE {
        assert_eq!(out_l[i].to_bits(), left[i].to_bits());
        assert_eq!(out_r[i].to_bits(), right[i].to_bits());
    }
}
