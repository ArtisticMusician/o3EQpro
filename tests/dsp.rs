use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f64::consts::TAU;

use o3crust::prelude::*;
use o3eq::EqPlugin;
use o3eq::params::{BYPASS_PARAM, BandField, EQ_BANDS, OUTPUT_GAIN_PARAM, band_param};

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

fn configure_three_test_bands(adapter: &PluginAdapter<EqPlugin>) {
    let params = adapter.plugin().params();
    for band in 3..EQ_BANDS {
        params
            .set_plain(band_param(band, BandField::Enabled), 0.0)
            .unwrap();
    }

    // Band 0: Bell 1 kHz +9 dB Q 1.4
    params
        .set_plain(band_param(0, BandField::Enabled), 1.0)
        .unwrap();
    params
        .set_plain(band_param(0, BandField::Shape), 0.0)
        .unwrap();
    params
        .set_plain(band_param(0, BandField::Frequency), 1_000.0)
        .unwrap();
    params
        .set_plain(band_param(0, BandField::Gain), 9.0)
        .unwrap();
    params
        .set_plain(band_param(0, BandField::Q), 1.4)
        .unwrap();

    // Band 1: HighShelf 6 kHz -6 dB
    params
        .set_plain(band_param(1, BandField::Enabled), 1.0)
        .unwrap();
    params
        .set_plain(band_param(1, BandField::Shape), 2.0)
        .unwrap();
    params
        .set_plain(band_param(1, BandField::Frequency), 6_000.0)
        .unwrap();
    params
        .set_plain(band_param(1, BandField::Gain), -6.0)
        .unwrap();

    // Band 2: LowCut 80 Hz 24 dB/oct
    params
        .set_plain(band_param(2, BandField::Enabled), 1.0)
        .unwrap();
    params
        .set_plain(band_param(2, BandField::Shape), 3.0)
        .unwrap();
    params
        .set_plain(band_param(2, BandField::Frequency), 80.0)
        .unwrap();
    params
        .set_plain(band_param(2, BandField::Slope), 24.0)
        .unwrap();
}

fn measure_sine_db(adapter: &mut PluginAdapter<EqPlugin>, freq_hz: f64, sr: f64) -> f64 {
    const BLOCK: usize = 512;
    const SETTLE: usize = 12_288;
    const WINDOW: usize = 16_384;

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
fn measured_response_matches_analytic_curve() {
    const SR: f64 = 48_000.0;
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, 512);
    adapter.set_active(true);

    configure_three_test_bands(&adapter);

    let freqs = [80.0_f64, 200.0, 1_000.0, 6_000.0];
    let mut measured = [0.0_f64; 4];
    for (idx, &f) in freqs.iter().enumerate() {
        measured[idx] = measure_sine_db(&mut adapter, f, SR);
    }

    let mut analytic_db = [0.0_f64; 4];
    adapter
        .plugin()
        .dsp()
        .chain()
        .evaluate_magnitude_db(&freqs, &mut analytic_db);

    for i in 0..freqs.len() {
        let diff = (measured[i] - analytic_db[i]).abs();
        assert!(
            diff <= 0.5,
            "at {} Hz: measured={:.4} dB, analytic={:.4} dB, diff={:.4} dB (> 0.5 dB)",
            freqs[i],
            measured[i],
            analytic_db[i],
            diff
        );
    }

    assert!(measured[0] < -1.0, "expected LowCut attenuation at 80 Hz, got {}", measured[0]);
    assert!(measured[2] > 5.0, "expected Bell boost at 1 kHz, got {}", measured[2]);
    assert!(measured[3] < -1.0, "expected HighShelf cut at 6 kHz, got {}", measured[3]);
}

#[test]
fn zero_allocations_across_100_blocks() {
    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    configure_three_test_bands(&adapter);

    let mut in_l = vec![0.0_f32; BLOCK];
    let mut in_r = vec![0.0_f32; BLOCK];
    for i in 0..BLOCK {
        let phase = (i as f64) * 1_000.0 * TAU / SR;
        in_l[i] = (0.3 * phase.sin()) as f32;
        in_r[i] = (0.3 * phase.cos()) as f32;
    }
    let mut out_l = vec![0.0_f32; BLOCK];
    let mut out_r = vec![0.0_f32; BLOCK];
    let transport = TransportInfo::default();

    let ((), allocs) = allocations_during(|| {
        for _ in 0..100 {
            let status = adapter.process_slices(
                &[&in_l[..], &in_r[..]],
                &mut [&mut out_l[..], &mut out_r[..]],
                BLOCK,
                &transport,
            );
            assert_eq!(status, StatesList::Normal);
        }
    });

    assert_eq!(allocs, 0, "expected 0 allocations across 100 blocks, got {allocs}");
}

#[test]
fn bypass_passes_audio_bit_identical() {
    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    let params = adapter.plugin().params();
    params
        .set_plain(band_param(0, BandField::Enabled), 1.0)
        .unwrap();
    params
        .set_plain(band_param(0, BandField::Shape), 0.0)
        .unwrap();
    params
        .set_plain(band_param(0, BandField::Frequency), 1_000.0)
        .unwrap();
    params
        .set_plain(band_param(0, BandField::Gain), 12.0)
        .unwrap();
    params.set_plain(OUTPUT_GAIN_PARAM, 6.0).unwrap();
    params.set_plain(BYPASS_PARAM, 1.0).unwrap();
    params.snap_smoothers();

    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    for i in 0..BLOCK {
        let phase = (i as f64) * 440.0 * TAU / SR;
        in_l[i] = phase.sin() as f32;
        in_r[i] = phase.cos() as f32;
    }
    let mut out_l = [999.0_f32; BLOCK];
    let mut out_r = [999.0_f32; BLOCK];
    let transport = TransportInfo::default();

    let status = adapter.process_slices(
        &[&in_l[..], &in_r[..]],
        &mut [&mut out_l[..], &mut out_r[..]],
        BLOCK,
        &transport,
    );
    assert_eq!(status, StatesList::Normal);

    for i in 0..BLOCK {
        assert_eq!(out_l[i].to_bits(), in_l[i].to_bits());
        assert_eq!(out_r[i].to_bits(), in_r[i].to_bits());
    }
}

#[test]
fn phase1_sync_maps_dynamics_placement_solo_and_brickwall_to_band_3() {
    use o3crust::params::ParamStore;
    use o3dsp::synthesis::filters::dynamic_eq::DynamicEqMode;
    use o3dsp::synthesis::filters::{ChannelPlacement, TriggerSource};
    use o3eq::dsp::EqDsp;
    use o3eq::params::eq_param_infos;

    let store = ParamStore::new(eq_param_infos());
    store
        .set_plain(band_param(3, BandField::Enabled), 1.0)
        .unwrap();
    store
        .set_plain(band_param(3, BandField::Shape), 3.0) // LowCut (supports brickwall)
        .unwrap();
    store
        .set_plain(band_param(3, BandField::Brickwall), 1.0)
        .unwrap();
    store
        .set_plain(band_param(3, BandField::DynEnabled), 1.0)
        .unwrap();
    store
        .set_plain(band_param(3, BandField::DynMode), 1.0) // Expand
        .unwrap();
    store
        .set_plain(band_param(3, BandField::DynThresholdDb), -24.5)
        .unwrap();
    store
        .set_plain(band_param(3, BandField::DynRatio), 4.5)
        .unwrap();
    store
        .set_plain(band_param(3, BandField::DynRangeDb), 15.0)
        .unwrap();
    store
        .set_plain(band_param(3, BandField::DynKneeDb), 9.0)
        .unwrap();
    store
        .set_plain(band_param(3, BandField::DynAttackMs), 5.0)
        .unwrap();
    store
        .set_plain(band_param(3, BandField::DynReleaseMs), 250.0)
        .unwrap();
    store
        .set_plain(band_param(3, BandField::TriggerSource), 1.0) // Sidechain
        .unwrap();
    store
        .set_plain(band_param(3, BandField::Placement), 3.0) // Mid
        .unwrap();
    store
        .set_plain(band_param(3, BandField::Solo), 1.0)
        .unwrap();

    let mut dsp = EqDsp::new(48_000.0);
    assert!(dsp.sync(&store));
    assert!(!dsp.sync(&store), "second sync with no changes must return false");

    let band = dsp.chain().band(3).unwrap();
    assert!(band.is_enabled());
    assert!(band.brickwall());
    assert_eq!(band.placement(), ChannelPlacement::Mid);
    assert!(band.is_solo());
    let d = band.dynamics();
    assert!(d.enabled);
    assert_eq!(d.mode, DynamicEqMode::Expand);
    assert_eq!(d.threshold_db, -24.5);
    assert_eq!(d.ratio, 4.5);
    assert_eq!(d.range_db, 15.0);
    assert_eq!(d.knee_db, 9.0);
    assert!((d.attack_ms - 5.0).abs() < 1e-4);
    assert!((d.release_ms - 250.0).abs() < 1e-4);
    assert_eq!(d.trigger_source, TriggerSource::Sidechain);
}

#[test]
fn phase2_dynamic_bell_reduces_gain_near_range_db() {
    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Shape), 0.0).unwrap(); // Bell
        p.set_plain(band_param(0, BandField::Frequency), 1_000.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), 0.0).unwrap();
        p.set_plain(band_param(0, BandField::Q), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::DynEnabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::DynMode), 0.0).unwrap(); // Compress
        p.set_plain(band_param(0, BandField::DynThresholdDb), -30.0).unwrap();
        p.set_plain(band_param(0, BandField::DynRatio), 10.0).unwrap();
        p.set_plain(band_param(0, BandField::DynRangeDb), 12.0).unwrap();
        p.set_plain(band_param(0, BandField::DynKneeDb), 0.0).unwrap();
        p.set_plain(band_param(0, BandField::DynAttackMs), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::DynReleaseMs), 50.0).unwrap();
    }

    // Feed -6 dBFS (amp ~0.5) 1 kHz sine (24 dB over -30 dB threshold)
    let amp = 0.5_f32;
    let in_db = 20.0 * (amp as f64).log10();
    let w = TAU * 1_000.0 / SR;
    let transport = TransportInfo::default();
    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];

    // Settle for 24 blocks (~256 ms)
    let mut idx = 0usize;
    for _ in 0..24 {
        for i in 0..BLOCK {
            let s = amp * (w * (idx + i) as f64).sin() as f32;
            in_l[i] = s;
            in_r[i] = s;
        }
        adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
        idx += BLOCK;
    }

    // Measure steady-state output RMS
    let mut sum_sq = 0.0_f64;
    let mut count = 0usize;
    for _ in 0..8 {
        for i in 0..BLOCK {
            let s = amp * (w * (idx + i) as f64).sin() as f32;
            in_l[i] = s;
            in_r[i] = s;
        }
        adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
        for &y in &out_l {
            sum_sq += (y as f64) * (y as f64);
            count += 1;
        }
        idx += BLOCK;
    }
    let out_rms = (sum_sq / count as f64).sqrt();
    let out_peak_equiv_db = 20.0 * (out_rms * std::f64::consts::SQRT_2).max(1e-12).log10();
    let measured_reduction_db = in_db - out_peak_equiv_db;
    let snap_gr_l = adapter.plugin().meter_snapshot().gain_reduction_left_db();
    println!(
        "PHASE2_DYN_BELL measured_reduction_db={measured_reduction_db:.3} snap_gr_l={snap_gr_l:.3}"
    );
    assert!(
        (measured_reduction_db - 12.0).abs() <= 1.0,
        "expected reduction within 1 dB of 12 dB, got {measured_reduction_db:.3} dB"
    );
    assert!(
        (snap_gr_l + 12.0).abs() <= 1.0,
        "expected snapshot GR near -12 dB, got {snap_gr_l:.3} dB"
    );
}

#[test]
fn phase2_soloed_band_matches_process_solo_stereo() {
    use o3dsp::synthesis::filters::{FilterBand, FilterShape};

    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 200.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), 9.0).unwrap();

        p.set_plain(band_param(1, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(1, BandField::Shape), 0.0).unwrap(); // Bell
        p.set_plain(band_param(1, BandField::Frequency), 2_000.0).unwrap();
        p.set_plain(band_param(1, BandField::Gain), -6.0).unwrap();
        p.set_plain(band_param(1, BandField::Q), 2.0).unwrap();
        p.set_plain(band_param(1, BandField::Solo), 1.0).unwrap();
    }

    let mut ref_band = FilterBand::new(SR as f32);
    ref_band.configure(FilterShape::Bell, 2_000.0, -6.0, 2.0);
    ref_band.set_solo(true);

    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    for i in 0..BLOCK {
        let t = i as f64 / SR;
        in_l[i] = (0.3 * (TAU * 200.0 * t).sin() + 0.3 * (TAU * 2_000.0 * t).sin()) as f32;
        in_r[i] = (0.3 * (TAU * 200.0 * t).cos() + 0.3 * (TAU * 2_000.0 * t).cos()) as f32;
    }
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];

    adapter.process_slices(
        &[&in_l[..], &in_r[..]],
        &mut [&mut out_l[..], &mut out_r[..]],
        BLOCK,
        &TransportInfo::default(),
    );

    let mut max_err = 0.0_f32;
    for i in 0..BLOCK {
        let (rl, rr) = ref_band.process_solo_stereo(in_l[i], in_r[i]);
        max_err = max_err.max((out_l[i] - rl).abs()).max((out_r[i] - rr).abs());
    }
    assert!(max_err < 1e-5, "solo output differed from process_solo_stereo by {max_err}");
}

#[test]
fn phase2_mid_side_neutral_bands_round_trip() {
    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Placement), 3.0).unwrap(); // Mid
        p.set_plain(band_param(0, BandField::Gain), 0.0).unwrap();

        p.set_plain(band_param(1, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(1, BandField::Placement), 4.0).unwrap(); // Side
        p.set_plain(band_param(1, BandField::Gain), 0.0).unwrap();
    }

    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    for i in 0..BLOCK {
        let t = i as f64 / SR;
        in_l[i] = (0.4 * (TAU * 330.0 * t).sin()) as f32;
        in_r[i] = (0.25 * (TAU * 770.0 * t).cos()) as f32;
    }
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];
    let transport = TransportInfo::default();

    // Run 4 blocks so band fade reaches 1.0
    for _ in 0..4 {
        adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
    }

    let mut max_err = 0.0_f32;
    for i in 0..BLOCK {
        max_err = max_err
            .max((out_l[i] - in_l[i]).abs())
            .max((out_r[i] - in_r[i]).abs());
    }
    assert!(max_err < 1e-4, "M/S neutral round-trip error {max_err} >= 1e-4");
}

#[test]
fn phase2_sidechain_dynamic_band_follows_sidechain_not_main() {
    use o3crust::Plugin;
    use o3crust::buffer::{AudioBusLayout, PreAllocatedBufferTable};

    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;

    let mut plugin = EqPlugin::new();
    plugin.initialize();
    plugin.setup_processing(SR, BLOCK);

    {
        let p = plugin.params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Shape), 0.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 1_000.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), 0.0).unwrap();
        p.set_plain(band_param(0, BandField::DynEnabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::DynMode), 0.0).unwrap();
        p.set_plain(band_param(0, BandField::DynThresholdDb), -24.0).unwrap();
        p.set_plain(band_param(0, BandField::DynRatio), 6.0).unwrap();
        p.set_plain(band_param(0, BandField::DynRangeDb), 12.0).unwrap();
        p.set_plain(band_param(0, BandField::DynAttackMs), 2.0).unwrap();
        p.set_plain(band_param(0, BandField::TriggerSource), 1.0).unwrap(); // Sidechain
    }

    let mut table = PreAllocatedBufferTable::new();
    table.setup(SR, BLOCK, AudioBusLayout::STEREO_WITH_SIDECHAIN);
    let transport = TransportInfo::default();

    let mut main_l = [0.0_f32; BLOCK];
    let mut main_r = [0.0_f32; BLOCK];
    let mut sc_loud_l = [0.0_f32; BLOCK];
    let mut sc_loud_r = [0.0_f32; BLOCK];
    let sc_quiet = [0.0_f32; BLOCK];
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];

    // 1. Quiet main (-45 dBFS) + silent sidechain -> 0 dB GR
    for i in 0..BLOCK {
        let s = 0.005 * (TAU * 1_000.0 * i as f64 / SR).sin() as f32;
        main_l[i] = s;
        main_r[i] = s;
        let sc = 0.5 * (TAU * 1_000.0 * i as f64 / SR).sin() as f32;
        sc_loud_l[i] = sc;
        sc_loud_r[i] = sc;
    }
    for _ in 0..8 {
        let mut buf = table.prepare_slices(
            &[&main_l[..], &main_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            &[&sc_quiet[..], &sc_quiet[..]],
            BLOCK,
        );
        plugin.process(&mut buf, &transport);
    }
    let gr_silent_sc = plugin.meter_snapshot().gain_reduction_left_db();
    assert!(
        gr_silent_sc.abs() < 0.1,
        "expected ~0 dB GR with silent sidechain, got {gr_silent_sc}"
    );

    // 2. Same quiet main + loud sidechain (-6 dBFS) -> strong compression
    for _ in 0..16 {
        let mut buf = table.prepare_slices(
            &[&main_l[..], &main_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            &[&sc_loud_l[..], &sc_loud_r[..]],
            BLOCK,
        );
        plugin.process(&mut buf, &transport);
    }
    let gr_loud_sc = plugin.meter_snapshot().gain_reduction_left_db();
    println!("PHASE2_SIDECHAIN gr_silent_sc={gr_silent_sc:.3}dB gr_loud_sc={gr_loud_sc:.3}dB");
    assert!(
        gr_loud_sc < -4.0,
        "expected strong compression with loud sidechain, got {gr_loud_sc}"
    );
}

#[test]
fn phase4_auto_gain_drives_lufs_to_target() {
    use o3dsp::synthesis::metering::LufsMeter;
    use o3eq::params::{AUTO_GAIN_PARAM, AUTO_GAIN_TARGET_PARAM};

    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    // Build a steady multi-sine signal around -20 LUFS (6 dB below -14 LUFS target)
    let freqs = [120.0_f64, 330.0, 880.0, 2_200.0, 5_500.0];
    let amp = 0.042_f64;
    let total_samples = 48_000 * 6; // 6 seconds (4.5s settle + 1.5s measure)
    let settle_samples = 48_000 * 4 + 24_000;

    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];
    let transport = TransportInfo::default();

    // Measure input LUFS directly
    let mut in_meter = LufsMeter::new(SR as f32);
    for n in 0..(48_000 * 2) {
        let t = n as f64 / SR;
        let mut s = 0.0_f64;
        for &f in &freqs {
            s += (TAU * f * t).sin();
        }
        let x = (amp * s) as f32;
        in_meter.process_stereo(x, x);
    }
    let in_lufs = in_meter.integrated();

    {
        let p = adapter.plugin().params();
        p.set_plain(AUTO_GAIN_PARAM, 1.0).unwrap();
        p.set_plain(AUTO_GAIN_TARGET_PARAM, -14.0).unwrap();
    }

    let mut out_meter = LufsMeter::new(SR as f32);
    let mut idx = 0usize;
    while idx < total_samples {
        for i in 0..BLOCK {
            let t = (idx + i) as f64 / SR;
            let mut s = 0.0_f64;
            for &f in &freqs {
                s += (TAU * f * t).sin();
            }
            let x = (amp * s) as f32;
            in_l[i] = x;
            in_r[i] = x;
        }
        adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
        if idx >= settle_samples {
            for i in 0..BLOCK {
                out_meter.process_stereo(out_l[i], out_r[i]);
            }
        }
        idx += BLOCK;
    }

    let out_lufs = out_meter.integrated();
    println!(
        "PHASE4_AUTOGAIN in_lufs={in_lufs:.2} LUFS out_lufs={out_lufs:.2} LUFS target=-14.00 LUFS"
    );
    assert!(
        (out_lufs - (-14.0)).abs() <= 0.5,
        "expected auto-gain output LUFS within 0.5 dB of -14.0, got {out_lufs:.2}"
    );
}

#[test]
fn phase4_phase_invert_and_mono_output_tail() {
    use o3eq::params::{MONO_PARAM, PHASE_INVERT_PARAM};

    const SR: f64 = 48_000.0;
    const BLOCK: usize = 256;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    for i in 0..BLOCK {
        in_l[i] = (0.5 * (TAU * 440.0 * i as f64 / SR).sin()) as f32;
        in_r[i] = 0.0;
    }
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];
    let transport = TransportInfo::default();

    // 1. Phase invert
    adapter.plugin().params().set_plain(PHASE_INVERT_PARAM, 1.0).unwrap();
    adapter.process_slices(
        &[&in_l[..], &in_r[..]],
        &mut [&mut out_l[..], &mut out_r[..]],
        BLOCK,
        &transport,
    );
    for i in 0..BLOCK {
        assert_eq!(out_l[i].to_bits(), (-in_l[i]).to_bits());
        assert_eq!(out_r[i].to_bits(), (-in_r[i]).to_bits());
    }

    // 2. Mono on hard-panned signal (L, 0.0) -> both channels = L / 2
    adapter.plugin().params().set_plain(PHASE_INVERT_PARAM, 0.0).unwrap();
    adapter.plugin().params().set_plain(MONO_PARAM, 1.0).unwrap();
    adapter.process_slices(
        &[&in_l[..], &in_r[..]],
        &mut [&mut out_l[..], &mut out_r[..]],
        BLOCK,
        &transport,
    );
    for i in 0..BLOCK {
        let expected = 0.5 * in_l[i];
        assert_eq!(out_l[i].to_bits(), out_r[i].to_bits());
        assert!((out_l[i] - expected).abs() < 1e-6);
    }
}

#[test]
fn phase4_pre_and_post_spectrum_taps_differ_on_non_flat_eq() {
    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Shape), 0.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 1_000.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), 12.0).unwrap();
        p.set_plain(band_param(0, BandField::Q), 1.4).unwrap();
    }

    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];
    let transport = TransportInfo::default();

    for b in 0..12 {
        for i in 0..BLOCK {
            let n = (b * BLOCK + i) as f64;
            let s = (0.2 * (TAU * 250.0 * n / SR).sin()
                + 0.2 * (TAU * 1_000.0 * n / SR).sin()
                + 0.2 * (TAU * 4_000.0 * n / SR).sin()) as f32;
            in_l[i] = s;
            in_r[i] = s;
        }
        adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
    }

    let mut pre_bins = [-144.0_f32; 128];
    let mut post_bins = [-144.0_f32; 128];
    adapter.plugin().pre_spectrum_feed().read_into(&mut pre_bins);
    adapter.plugin().spectrum_feed().read_into(&mut post_bins);

    let max_diff = pre_bins
        .iter()
        .zip(post_bins.iter())
        .map(|(a, b)| (b - a).abs())
        .fold(0.0_f32, f32::max);
    println!("PHASE4_PRE_POST max_bin_diff_db={max_diff:.2}");
    assert!(max_diff > 1.0, "expected pre and post spectrum bins to differ > 1 dB, got {max_diff}");
}

/// Configures a single linear-phase LowCut (12 dB/oct) at 1 kHz and returns the measured
/// stopband slope in dB/octave (250 Hz vs 500 Hz), from the combined IIR + linear-phase curve.
fn linear_cut_slope_db_per_oct(dynamic: bool) -> f64 {
    use o3crust::params::ParamStore;
    use o3eq::dsp::EqDsp;
    use o3eq::params::eq_param_infos;

    let store = ParamStore::new(eq_param_infos());
    store
        .set_plain(band_param(0, BandField::Enabled), 1.0)
        .unwrap();
    store
        .set_plain(band_param(0, BandField::Shape), 3.0) // LowCut
        .unwrap();
    store
        .set_plain(band_param(0, BandField::Frequency), 1_000.0)
        .unwrap();
    store
        .set_plain(band_param(0, BandField::Slope), 12.0)
        .unwrap();
    store
        .set_plain(band_param(0, BandField::Phase), 1.0) // Linear
        .unwrap();
    store
        .set_plain(
            band_param(0, BandField::DynEnabled),
            if dynamic { 1.0 } else { 0.0 },
        )
        .unwrap();

    let mut dsp = EqDsp::new(48_000.0);
    dsp.sync(&store);

    let freqs = [250.0_f64, 500.0_f64];
    let mut db = [0.0_f64; 2];
    dsp.evaluate_magnitude_db(&freqs, &mut db);
    db[1] - db[0] // positive dB/octave: 500 Hz is one octave above 250 Hz
}

#[test]
fn linear_phase_cut_band_applies_slope_once_when_not_dynamic() {
    let slope = linear_cut_slope_db_per_oct(false);
    println!("LINEAR_CUT_NONDYN slope_db_per_oct={slope:.3}");
    assert!(
        (slope - 12.0).abs() <= 3.0,
        "non-dynamic linear cut should be ~12 dB/oct, got {slope:.3}"
    );
}

#[test]
fn linear_phase_dynamic_cut_band_does_not_double_apply() {
    let slope = linear_cut_slope_db_per_oct(true);
    println!("LINEAR_CUT_DYN slope_db_per_oct={slope:.3}");
    assert!(
        (slope - 12.0).abs() <= 3.0,
        "dynamic linear cut double-applies: expected ~12 dB/oct, got {slope:.3}"
    );
}

#[test]
fn natural_phase_matches_analog_response_and_allocates_zero_in_process() {
    use o3eq::params::PROCESSING_MODE_PARAM;

    const SR: f64 = 44_100.0;
    const BLOCK: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(PROCESSING_MODE_PARAM, 1.0).unwrap(); // Natural Phase
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Shape), 0.0).unwrap(); // Bell
        p.set_plain(band_param(0, BandField::Frequency), 15_000.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), 24.0).unwrap();
        p.set_plain(band_param(0, BandField::Q), 1.0).unwrap();
    }

    // Theoretical analog peaking response at 18 kHz for f0=15kHz, +24 dB, Q=1.0
    let f = 18_000.0_f64;
    let a = 10.0_f64.powf(24.0 / 40.0);
    let w = TAU * f;
    let w0 = TAU * 15_000.0;
    let d = w0 * w0 - w * w;
    let num_re = d;
    let num_im = w * (w0 * a / 1.0);
    let den_re = d;
    let den_im = w * (w0 / a);
    let mag_sq = (num_re * num_re + num_im * num_im) / (den_re * den_re + den_im * den_im);
    let analog_db_18k = 10.0 * mag_sq.log10();

    let measured_18k = measure_sine_db(&mut adapter, f, SR);
    assert!(
        (measured_18k - analog_db_18k).abs() < 0.6,
        "Natural Phase 18 kHz measured={measured_18k:.3} dB vs analog={analog_db_18k:.3} dB"
    );

    // Zero allocations during Natural Phase processing and mode switching
    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    for i in 0..BLOCK {
        let s = (0.2 * (TAU * 1_000.0 * i as f64 / SR).sin()) as f32;
        in_l[i] = s;
        in_r[i] = s;
    }
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];
    let transport = TransportInfo::default();

    let ((), allocs) = allocations_during(|| {
        for _ in 0..16 {
            adapter.process_slices(
                &[&in_l[..], &in_r[..]],
                &mut [&mut out_l[..], &mut out_r[..]],
                BLOCK,
                &transport,
            );
        }
        adapter.plugin().params().set_plain(PROCESSING_MODE_PARAM, 0.0).unwrap();
        adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
        adapter.plugin().params().set_plain(PROCESSING_MODE_PARAM, 1.0).unwrap();
        adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
    });
    assert_eq!(allocs, 0, "Natural Phase process/mode switch allocated {allocs} times");
}

#[test]
fn spectral_dynamics_selectivity_and_zero_allocs() {
    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Shape), 0.0).unwrap(); // Bell
        p.set_plain(band_param(0, BandField::Frequency), 1_500.0).unwrap();
        p.set_plain(band_param(0, BandField::Q), 0.7).unwrap();
        p.set_plain(band_param(0, BandField::DynEnabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::DynThresholdDb), -24.0).unwrap();
        p.set_plain(band_param(0, BandField::DynRatio), 8.0).unwrap();
        p.set_plain(band_param(0, BandField::DynRangeDb), 18.0).unwrap();
        p.set_plain(band_param(0, BandField::DynAttackMs), 2.0).unwrap();
        p.set_plain(band_param(0, BandField::DynReleaseMs), 40.0).unwrap();
        p.set_plain(band_param(0, BandField::SpectralEnabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::SpectralDensity), 95.0).unwrap();
        p.set_plain(band_param(0, BandField::SpectralTilt), 0.0).unwrap();
    }

    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];
    let transport = TransportInfo::default();

    let mut idx = 0usize;
    for _ in 0..48 {
        for i in 0..BLOCK {
            let t = (idx + i) as f64 / SR;
            let s = (0.5 * (TAU * 1_000.0 * t).sin() + 0.02 * (TAU * 2_200.0 * t).sin()) as f32;
            in_l[i] = s;
            in_r[i] = s;
        }
        adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
        idx += BLOCK;
    }

    let mut re1 = 0.0_f64;
    let mut im1 = 0.0_f64;
    let mut re2 = 0.0_f64;
    let mut im2 = 0.0_f64;
    let mut total_n = 0usize;
    for _ in 0..16 {
        for i in 0..BLOCK {
            let t = (idx + i) as f64 / SR;
            let s = (0.5 * (TAU * 1_000.0 * t).sin() + 0.02 * (TAU * 2_200.0 * t).sin()) as f32;
            in_l[i] = s;
            in_r[i] = s;
        }
        adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
        for &y in &out_l {
            let t = (idx + total_n % BLOCK) as f64 / SR;
            let a1 = TAU * 1_000.0 * t;
            let a2 = TAU * 2_200.0 * t;
            re1 += y as f64 * a1.cos();
            im1 -= y as f64 * a1.sin();
            re2 += y as f64 * a2.cos();
            im2 -= y as f64 * a2.sin();
            total_n += 1;
        }
        idx += BLOCK;
    }
    let amp1 = (re1 * re1 + im1 * im1).sqrt() * 2.0 / total_n as f64;
    let amp2 = (re2 * re2 + im2 * im2).sqrt() * 2.0 / total_n as f64;
    let db1 = 20.0 * (amp1 / 0.5).log10();
    let db2 = 20.0 * (amp2 / 0.02).log10();
    assert!(db1 < -4.0, "expected 1 kHz compressed >4 dB, got {db1} dB");
    assert!(db2.abs() < 1.5, "expected quiet 2.2 kHz spared, got {db2} dB");

    let ((), allocs) = allocations_during(|| {
        for _ in 0..8 {
            adapter.process_slices(
                &[&in_l[..], &in_r[..]],
                &mut [&mut out_l[..], &mut out_r[..]],
                BLOCK,
                &transport,
            );
        }
    });
    assert_eq!(allocs, 0, "Spectral Dynamics process allocated {allocs} times");
}

#[test]
fn character_modes_clean_subtle_warm_and_zero_allocs() {
    use o3eq::params::CHARACTER_MODE_PARAM;

    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];
    let transport = TransportInfo::default();

    // 1. Clean is bit-identical and 0 latency
    for i in 0..BLOCK {
        let s = (0.5 * (TAU * 1_000.0 * i as f64 / SR).sin()) as f32;
        in_l[i] = s;
        in_r[i] = s;
    }
    adapter.process_slices(
        &[&in_l[..], &in_r[..]],
        &mut [&mut out_l[..], &mut out_r[..]],
        BLOCK,
        &transport,
    );
    assert_eq!(adapter.plugin().latency_samples(), 0);
    for i in 0..BLOCK {
        assert_eq!(out_l[i].to_bits(), in_l[i].to_bits());
    }

    let measure_thd = |adapter: &mut PluginAdapter<EqPlugin>, mode_val: f32| -> f64 {
        adapter.plugin().params().set_plain(CHARACTER_MODE_PARAM, mode_val).unwrap();
        let mut l = [0.0_f32; BLOCK];
        let mut r = [0.0_f32; BLOCK];
        let mut ol = [0.0_f32; BLOCK];
        let mut or = [0.0_f32; BLOCK];
        let mut idx = 0usize;
        for _ in 0..32 {
            for i in 0..BLOCK {
                let s = (0.5 * (TAU * 1_000.0 * (idx + i) as f64 / SR).sin()) as f32;
                l[i] = s;
                r[i] = s;
            }
            adapter.process_slices(&[&l[..], &r[..]], &mut [&mut ol[..], &mut or[..]], BLOCK, &transport);
            idx += BLOCK;
        }
        let mut re1 = 0.0_f64;
        let mut im1 = 0.0_f64;
        let mut re2 = 0.0_f64;
        let mut im2 = 0.0_f64;
        let mut re3 = 0.0_f64;
        let mut im3 = 0.0_f64;
        // 480 samples = exact 10 integer cycles of 1 kHz at 48 kHz (zero spectral leakage)
        for i in 0..480 {
            let t = (idx - BLOCK + i) as f64 / SR;
            let y = ol[i] as f64;
            re1 += y * (TAU * 1_000.0 * t).cos();
            im1 -= y * (TAU * 1_000.0 * t).sin();
            re2 += y * (TAU * 2_000.0 * t).cos();
            im2 -= y * (TAU * 2_000.0 * t).sin();
            re3 += y * (TAU * 3_000.0 * t).cos();
            im3 -= y * (TAU * 3_000.0 * t).sin();
        }
        let h1 = (re1 * re1 + im1 * im1).sqrt().max(1e-12);
        let h2 = (re2 * re2 + im2 * im2).sqrt();
        let h3 = (re3 * re3 + im3 * im3).sqrt();
        (h2 * h2 + h3 * h3).sqrt() / h1
    };

    let thd_subtle = measure_thd(&mut adapter, 1.0);
    let thd_warm = measure_thd(&mut adapter, 2.0);
    assert_eq!(adapter.plugin().latency_samples(), 0);
    assert!(thd_subtle > 0.0004, "expected Subtle harmonics, got {thd_subtle}");
    assert!(thd_warm > thd_subtle * 2.0, "expected Warm ({thd_warm}) > 2x Subtle ({thd_subtle})");

    let ((), allocs) = allocations_during(|| {
        for _ in 0..8 {
            adapter.process_slices(
                &[&in_l[..], &in_r[..]],
                &mut [&mut out_l[..], &mut out_r[..]],
                BLOCK,
                &transport,
            );
        }
    });
    assert_eq!(allocs, 0, "Character mode process allocated {allocs} times");
}

#[test]
fn free_sidechain_filtering_and_audition_across_modes_zero_allocs() {
    use o3eq::params::PROCESSING_MODE_PARAM;

    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Shape), 0.0).unwrap(); // Bell at 250 Hz
        p.set_plain(band_param(0, BandField::Frequency), 250.0).unwrap();
        p.set_plain(band_param(0, BandField::Q), 1.2).unwrap();
        p.set_plain(band_param(0, BandField::DynEnabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::DynThresholdDb), -24.0).unwrap();
        p.set_plain(band_param(0, BandField::DynRatio), 8.0).unwrap();
        p.set_plain(band_param(0, BandField::DynRangeDb), 12.0).unwrap();
        p.set_plain(band_param(0, BandField::DynAttackMs), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::DynReleaseMs), 40.0).unwrap();
        p.set_plain(band_param(0, BandField::TriggerFree), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::TriggerLowHz), 2_000.0).unwrap();
        p.set_plain(band_param(0, BandField::TriggerHighHz), 6_000.0).unwrap();
    }

    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];
    let transport = TransportInfo::default();

    // 1. 250 Hz alone does NOT trigger 2-6 kHz SC filter
    for b in 0..8 {
        for i in 0..BLOCK {
            let s = (0.5 * (TAU * 250.0 * (b * BLOCK + i) as f64 / SR).sin()) as f32;
            in_l[i] = s;
            in_r[i] = s;
        }
        adapter.process_slices(&[&in_l[..], &in_r[..]], &mut [&mut out_l[..], &mut out_r[..]], BLOCK, &transport);
    }
    assert!(
        adapter.plugin().dsp().dynamics_readout().0.abs() < 0.5,
        "250 Hz should not trigger 2-6 kHz custom SC"
    );

    // 2. 3 kHz triggers compression on the 250 Hz band
    for b in 0..8 {
        for i in 0..BLOCK {
            let s = (0.5 * (TAU * 3_000.0 * (b * BLOCK + i) as f64 / SR).sin()) as f32;
            in_l[i] = s;
            in_r[i] = s;
        }
        adapter.process_slices(&[&in_l[..], &in_r[..]], &mut [&mut out_l[..], &mut out_r[..]], BLOCK, &transport);
    }
    assert!(
        adapter.plugin().dsp().dynamics_readout().0 < -4.0,
        "3 kHz should trigger 2-6 kHz custom SC"
    );

    // 3. Audition outputs filtered trigger signal (passes 3 kHz, attenuates 250 Hz >15 dB)
    // across Zero Latency (0), Natural Phase (1), and Linear Phase (2) with 0 allocs
    adapter.plugin().audition_state().set_band(Some(0));
    for mode in [0.0_f32, 1.0, 2.0] {
        adapter.plugin().params().set_plain(PROCESSING_MODE_PARAM, mode).unwrap();
        adapter.plugin_mut().dsp_mut().reset();
        let mut e250 = 0.0_f64;
        for b in 0..6 {
            for i in 0..BLOCK {
                let s = (0.5 * (TAU * 250.0 * (b * BLOCK + i) as f64 / SR).sin()) as f32;
                in_l[i] = s;
                in_r[i] = s;
            }
            adapter.process_slices(&[&in_l[..], &in_r[..]], &mut [&mut out_l[..], &mut out_r[..]], BLOCK, &transport);
            if b >= 4 {
                e250 += out_l.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>();
            }
        }
        adapter.plugin_mut().dsp_mut().reset();
        let mut e3k = 0.0_f64;
        for b in 0..6 {
            for i in 0..BLOCK {
                let s = (0.5 * (TAU * 3_000.0 * (b * BLOCK + i) as f64 / SR).sin()) as f32;
                in_l[i] = s;
                in_r[i] = s;
            }
            adapter.process_slices(&[&in_l[..], &in_r[..]], &mut [&mut out_l[..], &mut out_r[..]], BLOCK, &transport);
            if b >= 4 {
                e3k += out_l.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>();
            }
        }
        let diff = 10.0 * (e3k / e250.max(1e-18)).log10();
        assert!(diff > 15.0, "mode={mode}: Audition 3k vs 250Hz diff={diff} dB");
    }

    let ((), allocs) = allocations_during(|| {
        for _ in 0..8 {
            adapter.process_slices(&[&in_l[..], &in_r[..]], &mut [&mut out_l[..], &mut out_r[..]], BLOCK, &transport);
        }
    });
    assert_eq!(allocs, 0, "Free SC Audition allocated {allocs} times");
}

#[test]
fn gain_q_interaction_and_auto_threshold_in_plugin() {
    use o3eq::params::GAIN_Q_INTERACTION_PARAM;

    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Shape), 0.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 1_000.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), 12.0).unwrap();
        p.set_plain(band_param(0, BandField::Q), 1.0).unwrap();
    }
    let zero = [0.0_f32; BLOCK];
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];
    let transport = TransportInfo::default();
    adapter.process_slices(&[&zero[..], &zero[..]], &mut [&mut out_l[..], &mut out_r[..]], BLOCK, &transport);

    let mut db_off = [0.0_f64; 1];
    adapter.plugin().dsp().evaluate_magnitude_db(&[2_000.0], &mut db_off);

    adapter.plugin().params().set_plain(GAIN_Q_INTERACTION_PARAM, 1.0).unwrap();
    adapter.process_slices(&[&zero[..], &zero[..]], &mut [&mut out_l[..], &mut out_r[..]], BLOCK, &transport);
    let mut db_on = [0.0_f64; 1];
    adapter.plugin().dsp().evaluate_magnitude_db(&[2_000.0], &mut db_on);
    assert!(db_on[0] < db_off[0] - 0.5, "Gain-Q off={} on={}", db_off[0], db_on[0]);

    // Auto threshold adapts to -30 dBFS signal
    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Gain), 0.0).unwrap();
        p.set_plain(band_param(0, BandField::DynEnabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::DynThresholdDb), 0.0).unwrap();
        p.set_plain(band_param(0, BandField::DynRatio), 6.0).unwrap();
        p.set_plain(band_param(0, BandField::DynAutoThreshold), 1.0).unwrap();
    }
    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    for b in 0..120 {
        for i in 0..BLOCK {
            let s = (0.03 * (TAU * 1_000.0 * (b * BLOCK + i) as f64 / SR).sin()) as f32;
            in_l[i] = s;
            in_r[i] = s;
        }
        adapter.process_slices(&[&in_l[..], &in_r[..]], &mut [&mut out_l[..], &mut out_r[..]], BLOCK, &transport);
    }
    assert!(adapter.plugin().dsp().dynamics_readout().0 < -1.0);
}
