use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f64::consts::TAU;

use o3crust::params::{LimitsFlags, ParamRange, SmoothingStyle};
use o3crust::prelude::*;
use o3dsp::synthesis::filters::{FilterBand, FilterShape};
use o3dsp::synthesis::utils::Processor;
use o3eq::EqPlugin;
use o3eq::params::{BandField, EQ_BANDS, band_param, eq_param_infos};

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|c| c.set(c.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|c| c.set(c.get() + 1));
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn allocations_during<T>(body: impl FnOnce() -> T) -> (T, usize) {
    ALLOCATIONS.with(|c| c.set(0));
    let value = body();
    (value, ALLOCATIONS.with(|c| c.get()))
}

fn measure_sine_db(adapter: &mut PluginAdapter<EqPlugin>, freq_hz: f64, sr: f64) -> f64 {
    const BLOCK: usize = 512;
    const SETTLE: usize = 12_288;
    const WINDOW: usize = 15_360;

    adapter.plugin_mut().reset();
    let transport = TransportInfo::default();
    let w = TAU * freq_hz / sr;

    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];

    let mut sample_idx = 0usize;
    while sample_idx < SETTLE {
        for i in 0..BLOCK {
            let x = (w * (sample_idx + i) as f64).sin() as f32;
            in_l[i] = x;
            in_r[i] = x;
        }
        let status = adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
        assert_eq!(status, StatesList::Normal);
        sample_idx += BLOCK;
    }

    let mut sum_sin = 0.0_f64;
    let mut sum_cos = 0.0_f64;
    let mut collected = 0usize;
    while collected < WINDOW {
        for i in 0..BLOCK {
            let n = sample_idx + i;
            let x = (w * n as f64).sin() as f32;
            in_l[i] = x;
            in_r[i] = x;
        }
        let status = adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
        assert_eq!(status, StatesList::Normal);
        for i in 0..BLOCK {
            let angle = w * (sample_idx + i) as f64;
            let y = out_l[i] as f64;
            sum_sin += y * angle.sin();
            sum_cos += y * angle.cos();
        }
        sample_idx += BLOCK;
        collected += BLOCK;
    }

    let re = 2.0 * sum_sin / (WINDOW as f64);
    let im = 2.0 * sum_cos / (WINDOW as f64);
    let mag = (re * re + im * im).sqrt();
    20.0 * mag.max(1e-12).log10()
}

#[test]
fn default_active_band_count_is_eight() {
    let plugin = EqPlugin::new();
    let params = plugin.params();

    for b in 0..EQ_BANDS {
        assert_eq!(params.get_plain(band_param(b, BandField::Enabled)), Some(0.0));
        let info = &params.infos()[band_param(b, BandField::Enabled)];
        assert_eq!(info.range, ParamRange::Bool);
        assert_eq!(info.default_plain, 0.0);
        assert_eq!(info.smoothing, SmoothingStyle::None);
        assert_eq!(info.flags, LimitsFlags::AUTOMATABLE);
    }
}

#[test]
fn count_two_applies_bands_zero_and_one_and_skips_two_and_three() {
    const SR: f64 = 48_000.0;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, 512);
    adapter.set_active(true);

    let freqs = [125.0_f64, 500.0, 2_000.0, 8_000.0];
    {
        let params = adapter.plugin().params();
        for (band, &freq) in freqs.iter().enumerate() {
            params
                .set_plain(band_param(band, BandField::Enabled), if band < 2 { 1.0 } else { 0.0 })
                .unwrap();
            params
                .set_plain(band_param(band, BandField::Shape), 0.0)
                .unwrap();
            params
                .set_plain(band_param(band, BandField::Frequency), freq as f32)
                .unwrap();
            params
                .set_plain(band_param(band, BandField::Gain), 12.0)
                .unwrap();
            params
                .set_plain(band_param(band, BandField::Q), 6.0)
                .unwrap();
        }
    }

    let db_125 = measure_sine_db(&mut adapter, 125.0, SR);
    let db_500 = measure_sine_db(&mut adapter, 500.0, SR);
    let db_2k = measure_sine_db(&mut adapter, 2_000.0, SR);
    let db_8k = measure_sine_db(&mut adapter, 8_000.0, SR);

    assert!((db_125 - 12.0).abs() <= 0.1, "band 0 at 125 Hz: {db_125:.4} dB");
    assert!((db_500 - 12.0).abs() <= 0.1, "band 1 at 500 Hz: {db_500:.4} dB");
    assert!(db_2k.abs() <= 0.1, "band 2 at 2 kHz should be inactive: {db_2k:.4} dB");
    assert!(db_8k.abs() <= 0.1, "band 3 at 8 kHz should be inactive: {db_8k:.4} dB");

    {
        let chain = adapter.plugin().dsp().chain();
        for b in [2, 3] {
            let band = chain.band(b).unwrap();
            assert!(!band.is_enabled(), "band {b} should be disabled");
            assert_eq!(band.fade(), 0.0, "band {b} fade should be 0.0");
        }
    }

    for band in [2, 3] {
        adapter
            .plugin()
            .params()
            .set_plain(band_param(band, BandField::Enabled), 1.0)
            .unwrap();
    }

    let db_2k_after = measure_sine_db(&mut adapter, 2_000.0, SR);
    let db_8k_after = measure_sine_db(&mut adapter, 8_000.0, SR);
    assert!(
        (db_2k_after - 12.0).abs() <= 0.1,
        "band 2 at 2 kHz after count=4: {db_2k_after:.4} dB"
    );
    assert!(
        (db_8k_after - 12.0).abs() <= 0.1,
        "band 3 at 8 kHz after count=4: {db_8k_after:.4} dB"
    );
}

#[test]
fn param_list_is_untouched_when_active_bands_changes() {
    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    let initial_infos = eq_param_infos();
    let initial_ptr = initial_infos.as_ptr();
    let initial_len = initial_infos.len();
    assert_eq!(initial_len, eq_param_infos().len());

    let initial_ids: Vec<&'static str> = adapter
        .plugin()
        .params()
        .infos()
        .iter()
        .map(|i| i.id)
        .collect();

    let in_l = [0.0_f32; BLOCK];
    let in_r = [0.0_f32; BLOCK];
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];
    let transport = TransportInfo::default();

    for count in [2usize, 4, 8, 16, 32, 1] {
        for b in 0..EQ_BANDS {
            adapter
                .plugin()
                .params()
                .set_plain(band_param(b, BandField::Enabled), if b < count { 1.0 } else { 0.0 })
                .unwrap();
        }
        let status = adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
        assert_eq!(status, StatesList::Normal);

        let after_infos = eq_param_infos();
        assert_eq!(after_infos.as_ptr(), initial_ptr);
        assert_eq!(after_infos.len(), initial_len);

        let after_ids: Vec<&'static str> = adapter
            .plugin()
            .params()
            .infos()
            .iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(after_ids, initial_ids);
    }
}

#[test]
fn mid_stream_change_2_to_32_is_zero_alloc_and_click_free() {
    const SR: f64 = 48_000.0;
    const BLOCK: usize = 128;
    const PRE_BLOCKS: usize = 4;
    const POST_BLOCKS: usize = 12;
    const N_SWITCH: usize = PRE_BLOCKS * BLOCK;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    {
        let params = adapter.plugin().params();
        params
            .set_plain(band_param(0, BandField::Enabled), 1.0)
            .unwrap();
        params
            .set_plain(band_param(1, BandField::Enabled), 1.0)
            .unwrap();
        params
            .set_plain(band_param(2, BandField::Enabled), 0.0)
            .unwrap();
        params
            .set_plain(band_param(2, BandField::Shape), 0.0)
            .unwrap();
        params
            .set_plain(band_param(2, BandField::Frequency), 1_000.0)
            .unwrap();
        params
            .set_plain(band_param(2, BandField::Gain), 18.0)
            .unwrap();
        params
            .set_plain(band_param(2, BandField::Q), 1.0)
            .unwrap();
    }

    let total_samples = (PRE_BLOCKS + POST_BLOCKS) * BLOCK;
    let mut in_l = vec![0.0_f32; total_samples];
    let mut in_r = vec![0.0_f32; total_samples];
    for n in 0..total_samples {
        let x = (TAU * 1_000.0 * (n as f64 - N_SWITCH as f64 + 0.5) / SR).cos() as f32;
        in_l[n] = x;
        in_r[n] = x;
    }

    let mut out_l = vec![0.0_f32; BLOCK];
    let mut out_r = vec![0.0_f32; BLOCK];
    let transport = TransportInfo::default();

    let mut prev_y = 0.0_f32;
    for b in 0..PRE_BLOCKS {
        let start = b * BLOCK;
        let end = start + BLOCK;
        let status = adapter.process_slices(
            &[&in_l[start..end], &in_r[start..end]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
        assert_eq!(status, StatesList::Normal);
        prev_y = out_l[BLOCK - 1];
    }

    let mut ramped_step = 0.0_f32;
    let mut settled_peak = 0.0_f32;
    let ((), allocs_up) = allocations_during(|| {
        for b in 2..EQ_BANDS {
            adapter
                .plugin()
                .params()
                .set_plain(band_param(b, BandField::Enabled), 1.0)
                .unwrap();
        }

        for b in 0..POST_BLOCKS {
            let start = (PRE_BLOCKS + b) * BLOCK;
            let end = start + BLOCK;
            let status = adapter.process_slices(
                &[&in_l[start..end], &in_r[start..end]],
                &mut [&mut out_l[..], &mut out_r[..]],
                BLOCK,
                &transport,
            );
            assert_eq!(status, StatesList::Normal);
            for (k, (&yl, &yr)) in out_l.iter().zip(out_r.iter()).enumerate() {
                assert!(yl.is_finite() && yr.is_finite(), "non-finite output at block {b} sample {k}");
            }
            if b == 0 {
                ramped_step = (out_l[0] - prev_y).abs();
            }
            if b == POST_BLOCKS - 1 {
                settled_peak = out_l.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()));
            }
        }
    });
    assert_eq!(allocs_up, 0, "2->32 transition allocated {allocs_up} times");

    // Compare against today's snapped hard switch on an equivalent FilterBand
    let mut snapped_band = FilterBand::new(SR as f32);
    snapped_band.configure(FilterShape::Bell, 1_000.0, 18.0, 1.0);
    snapped_band.set_enabled(false);
    let mut snap_prev = 0.0_f32;
    for n in 0..N_SWITCH {
        snap_prev = snapped_band.process_sample(in_l[n]);
    }
    snapped_band.set_enabled(true);
    snapped_band.snap_ramp();
    let snap_first = snapped_band.process_sample(in_l[N_SWITCH]);
    let snapped_step = (snap_first - snap_prev).abs();

    assert!(
        ramped_step * 20.0 <= snapped_step,
        "expected ramped step ({ramped_step:.6}) at least 20x smaller than snapped ({snapped_step:.6})"
    );
    assert!(
        ramped_step <= 0.1,
        "expected ramped step <= 0.1, got {ramped_step:.6}"
    );
    assert!(
        settled_peak > 7.0,
        "expected +18 dB settled peak > 7.0, got {settled_peak:.4}"
    );

    {
        let chain = adapter.plugin().dsp().chain();
        assert_eq!(chain.band(2).unwrap().fade(), 1.0);
        assert!(chain.band(31).unwrap().is_enabled());
    }

    // Reverse mid-stream transition: 32 -> 2
    let mut rev_in = vec![0.0_f32; BLOCK * 2];
    for n in 0..rev_in.len() {
        rev_in[n] = (TAU * 1_000.0 * (n as f64 - BLOCK as f64 + 0.5) / SR).cos() as f32;
    }
    let _ = adapter.process_slices(
        &[&rev_in[..BLOCK], &rev_in[..BLOCK]],
        &mut [&mut out_l[..], &mut out_r[..]],
        BLOCK,
        &transport,
    );
    let before_disable = out_l[BLOCK - 1];

    let mut disable_step = 0.0_f32;
    let ((), allocs_down) = allocations_during(|| {
        for b in 2..EQ_BANDS {
            adapter
                .plugin()
                .params()
                .set_plain(band_param(b, BandField::Enabled), 0.0)
                .unwrap();
        }
        let status = adapter.process_slices(
            &[&rev_in[BLOCK..], &rev_in[BLOCK..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
        assert_eq!(status, StatesList::Normal);
        disable_step = (out_l[0] - before_disable).abs();
    });
    assert_eq!(allocs_down, 0, "32->2 transition allocated {allocs_down} times");
    assert!(
        disable_step <= 0.1,
        "expected 32->2 disable step <= 0.1, got {disable_step:.6}"
    );
}

#[test]
fn out_of_range_and_nan_values_clamp_without_panicking() {
    const SR: f64 = 48_000.0;
    const BLOCK: usize = 128;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    let in_l = [0.0_f32; BLOCK];
    let in_r = [0.0_f32; BLOCK];
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];
    let transport = TransportInfo::default();

    let range = eq_param_infos()[band_param(0, BandField::Gain)].range;
    assert_eq!(range.clamp_plain(-100.0), -30.0);
    assert_eq!(range.clamp_plain(100.0), 30.0);
    assert_eq!(range.clamp_plain(f32::NAN), -30.0);

    let gain0 = band_param(0, BandField::Gain);
    adapter.plugin().params().set_plain(gain0, -100.0).unwrap();
    assert_eq!(adapter.plugin().params().get_plain(gain0), Some(-30.0));
    assert_eq!(
        adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        ),
        StatesList::Normal
    );

    adapter.plugin().params().set_plain(gain0, 100.0).unwrap();
    assert_eq!(adapter.plugin().params().get_plain(gain0), Some(30.0));
    assert_eq!(
        adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        ),
        StatesList::Normal
    );

    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(adapter.plugin().params().set_plain(gain0, bad).is_err());
        assert_eq!(
            adapter.process_slices(
                &[&in_l[..], &in_r[..]],
                &mut [&mut out_l[..], &mut out_r[..]],
                BLOCK,
                &transport,
            ),
            StatesList::Normal
        );
    }
}
