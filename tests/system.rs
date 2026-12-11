use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f64::consts::TAU;

use o3crust::prelude::*;
use o3eq::EqPlugin;
use o3eq::params::{BYPASS_PARAM, BandField, OUTPUT_GAIN_PARAM, band_param};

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

fn configure_eight_bands(adapter: &PluginAdapter<EqPlugin>) {
    let p = adapter.plugin().params();

    // Band 0: LowCut 30 Hz 24 dB/oct
    p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
    p.set_plain(band_param(0, BandField::Shape), 3.0).unwrap();
    p.set_plain(band_param(0, BandField::Frequency), 30.0).unwrap();
    p.set_plain(band_param(0, BandField::Slope), 24.0).unwrap();

    // Band 1: LowShelf 120 Hz -3 dB
    p.set_plain(band_param(1, BandField::Enabled), 1.0).unwrap();
    p.set_plain(band_param(1, BandField::Shape), 1.0).unwrap();
    p.set_plain(band_param(1, BandField::Frequency), 120.0).unwrap();
    p.set_plain(band_param(1, BandField::Gain), -3.0).unwrap();

    // Band 2: Bell 250 Hz +4 dB Q 1.2
    p.set_plain(band_param(2, BandField::Enabled), 1.0).unwrap();
    p.set_plain(band_param(2, BandField::Shape), 0.0).unwrap();
    p.set_plain(band_param(2, BandField::Frequency), 250.0).unwrap();
    p.set_plain(band_param(2, BandField::Gain), 4.0).unwrap();
    p.set_plain(band_param(2, BandField::Q), 1.2).unwrap();

    // Band 3: Bell 800 Hz -5 dB Q 2.0
    p.set_plain(band_param(3, BandField::Enabled), 1.0).unwrap();
    p.set_plain(band_param(3, BandField::Shape), 0.0).unwrap();
    p.set_plain(band_param(3, BandField::Frequency), 800.0).unwrap();
    p.set_plain(band_param(3, BandField::Gain), -5.0).unwrap();
    p.set_plain(band_param(3, BandField::Q), 2.0).unwrap();

    // Band 4: Bell 2 kHz +6 dB Q 1.0
    p.set_plain(band_param(4, BandField::Enabled), 1.0).unwrap();
    p.set_plain(band_param(4, BandField::Shape), 0.0).unwrap();
    p.set_plain(band_param(4, BandField::Frequency), 2_000.0).unwrap();
    p.set_plain(band_param(4, BandField::Gain), 6.0).unwrap();
    p.set_plain(band_param(4, BandField::Q), 1.0).unwrap();

    // Band 5: Bell 5 kHz -4 dB Q 2.5
    p.set_plain(band_param(5, BandField::Enabled), 1.0).unwrap();
    p.set_plain(band_param(5, BandField::Shape), 0.0).unwrap();
    p.set_plain(band_param(5, BandField::Frequency), 5_000.0).unwrap();
    p.set_plain(band_param(5, BandField::Gain), -4.0).unwrap();
    p.set_plain(band_param(5, BandField::Q), 2.5).unwrap();

    // Band 6: HighShelf 8 kHz +3 dB
    p.set_plain(band_param(6, BandField::Enabled), 1.0).unwrap();
    p.set_plain(band_param(6, BandField::Shape), 2.0).unwrap();
    p.set_plain(band_param(6, BandField::Frequency), 8_000.0).unwrap();
    p.set_plain(band_param(6, BandField::Gain), 3.0).unwrap();

    // Band 7: Bell 12 kHz -2 dB Q 3.0
    p.set_plain(band_param(7, BandField::Enabled), 1.0).unwrap();
    p.set_plain(band_param(7, BandField::Shape), 0.0).unwrap();
    p.set_plain(band_param(7, BandField::Frequency), 12_000.0).unwrap();
    p.set_plain(band_param(7, BandField::Gain), -2.0).unwrap();
    p.set_plain(band_param(7, BandField::Q), 3.0).unwrap();
}

fn measure_sine_db(adapter: &mut PluginAdapter<EqPlugin>, freq_hz: f64, sr: f64) -> f64 {
    const BLOCK: usize = 512;
    const SETTLE: usize = 24_576;
    const WINDOW: usize = 32_768;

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
fn end_to_end_system_verification() {
    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);
    configure_eight_bands(&adapter);

    // 1. Curve: 8 band frequencies + 60 Hz + 1 kHz within 0.5 dB of analytic
    let test_freqs = [
        30.0_f64, 60.0, 120.0, 250.0, 800.0, 1_000.0, 2_000.0, 5_000.0, 8_000.0, 12_000.0,
    ];
    let mut measured = [0.0_f64; 10];
    for (i, &f) in test_freqs.iter().enumerate() {
        measured[i] = measure_sine_db(&mut adapter, f, SR);
    }

    let mut analytic = [0.0_f64; 10];
    adapter
        .plugin()
        .dsp()
        .chain()
        .evaluate_magnitude_db(&test_freqs, &mut analytic);

    let mut worst_err = 0.0_f64;
    let mut worst_freq = 0.0_f64;
    for i in 0..test_freqs.len() {
        let err = (measured[i] - analytic[i]).abs();
        if err > worst_err {
            worst_err = err;
            worst_freq = test_freqs[i];
        }
        assert!(
            err <= 0.5,
            "at {} Hz: measured={:.4} dB, analytic={:.4} dB, err={:.4} dB (> 0.5 dB)",
            test_freqs[i],
            measured[i],
            analytic[i],
            err
        );
    }
    println!("PHASE8_CURVE worst_err_db={worst_err:.5} worst_freq_hz={worst_freq:.1}");

    // 2. Zero allocation across 300 blocks (> 3 seconds at 48 kHz)
    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    for i in 0..BLOCK {
        let s = (0.3 * (TAU * 440.0 * i as f64 / SR).sin()) as f32;
        in_l[i] = s;
        in_r[i] = s;
    }
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];
    let transport = TransportInfo::default();

    let ((), allocs) = allocations_during(|| {
        for _ in 0..300 {
            let status = adapter.process_slices(
                &[&in_l[..], &in_r[..]],
                &mut [&mut out_l[..], &mut out_r[..]],
                BLOCK,
                &transport,
            );
            assert_eq!(status, StatesList::Normal);
        }
    });
    assert_eq!(allocs, 0, "expected 0 allocations across 300 blocks, got {allocs}");

    // 3. Bypass: bit-exact passthrough
    adapter.plugin().params().set_plain(BYPASS_PARAM, 1.0).unwrap();
    out_l.fill(999.0);
    out_r.fill(999.0);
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
    adapter.plugin().params().set_plain(BYPASS_PARAM, 0.0).unwrap();

    // 4. Band toggling: disabling band 4 removes its +6 dB at 2 kHz; disabling band 2 removes +4 dB at 250 Hz
    adapter
        .plugin()
        .params()
        .set_plain(band_param(4, BandField::Enabled), 0.0)
        .unwrap();
    let db_2k_count2 = measure_sine_db(&mut adapter, 2_000.0, SR);
    assert!(
        db_2k_count2 < 1.0,
        "with band 4 disabled, 2 kHz should not show band 4's +6 dB boost, got {db_2k_count2:.3} dB"
    );

    let db_250_count3 = measure_sine_db(&mut adapter, 250.0, SR);
    assert!(
        db_250_count3 > 1.5,
        "with band 2 enabled, 250 Hz should show band 2's +4 dB boost, got {db_250_count3:.3} dB"
    );

    // 5. Latency: reported matches measured impulse delay
    let mut lat_adapter = PluginAdapter::<EqPlugin>::new();
    lat_adapter.initialize();
    assert!(lat_adapter.plugin_mut().dsp_mut().chain_mut().set_delay_ms(2.0));
    lat_adapter.setup_processing(SR, BLOCK);
    lat_adapter.set_active(true);
    lat_adapter.plugin_mut().reset();
    let reported_lat = lat_adapter.plugin().latency_samples();
    let mut imp_l = [0.0_f32; BLOCK];
    let mut imp_r = [0.0_f32; BLOCK];
    imp_l[0] = 1.0;
    imp_r[0] = 1.0;
    lat_adapter.process_slices(
        &[&imp_l[..], &imp_r[..]],
        &mut [&mut out_l[..], &mut out_r[..]],
        BLOCK,
        &transport,
    );
    let measured_lat = out_l.iter().position(|&s| s.abs() > 0.5);
    assert_eq!(measured_lat, Some(reported_lat as usize));

    // 6. State: change three values, serialize, load into fresh plugin, match bit-for-bit
    let p_src = adapter.plugin().params();
    p_src.set_plain(band_param(1, BandField::Gain), -7.25).unwrap();
    p_src.set_plain(band_param(4, BandField::Frequency), 3_456.0).unwrap();
    p_src.set_plain(OUTPUT_GAIN_PARAM, 2.5).unwrap();

    let g_bits = p_src.get_plain(band_param(1, BandField::Gain)).unwrap().to_bits();
    let f_bits = p_src.get_plain(band_param(4, BandField::Frequency)).unwrap().to_bits();
    let o_bits = p_src.get_plain(OUTPUT_GAIN_PARAM).unwrap().to_bits();
    let blob = p_src.serialize_state();

    let fresh = EqPlugin::new();
    fresh.params().deserialize_state(&blob).unwrap();
    assert_eq!(
        fresh.params().get_plain(band_param(1, BandField::Gain)).unwrap().to_bits(),
        g_bits
    );
    assert_eq!(
        fresh.params().get_plain(band_param(4, BandField::Frequency)).unwrap().to_bits(),
        f_bits
    );
    assert_eq!(
        fresh.params().get_plain(OUTPUT_GAIN_PARAM).unwrap().to_bits(),
        o_bits
    );
}
