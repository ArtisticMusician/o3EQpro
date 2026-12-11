use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use o3crust::prelude::*;
use o3eq::EqPlugin;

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

#[test]
fn reported_latency_equals_chain() {
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let reported = adapter.plugin().latency_samples();
    let chain_lat = adapter.plugin().dsp().chain().latency_samples() as u32;
    assert_eq!(reported, chain_lat);
    assert_eq!(reported, 0);
}

#[test]
fn real_delay_is_reported_at_48k_and_96k() {
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    assert!(adapter.plugin_mut().dsp_mut().chain_mut().set_delay_ms(2.0));

    adapter.setup_processing(48_000.0, 512);
    assert_eq!(adapter.plugin().latency_samples(), 96);

    adapter.setup_processing(96_000.0, 512);
    assert_eq!(adapter.plugin().latency_samples(), 192);
}

#[test]
fn reported_latency_matches_measured_impulse_delay_zero_alloc() {
    for &(sr, expected) in &[(48_000.0_f64, 96_u32), (96_000.0_f64, 192_u32)] {
        let mut adapter = PluginAdapter::<EqPlugin>::new();
        adapter.initialize();
        assert!(adapter.plugin_mut().dsp_mut().chain_mut().set_delay_ms(2.0));
        adapter.setup_processing(sr, 512);
        adapter.set_active(true);
        adapter.plugin_mut().reset();

        let reported = adapter.plugin().latency_samples();
        assert_eq!(reported, expected, "sr={sr}: reported {reported} != {expected}");

        let mut in_l = [0.0_f32; 512];
        let mut in_r = [0.0_f32; 512];
        in_l[0] = 1.0;
        in_r[0] = 1.0;
        let mut out_l = [0.0_f32; 512];
        let mut out_r = [0.0_f32; 512];
        let transport = TransportInfo::default();

        let (status, allocs) = allocations_during(|| {
            adapter.process_slices(
                &[&in_l[..], &in_r[..]],
                &mut [&mut out_l[..], &mut out_r[..]],
                512,
                &transport,
            )
        });
        assert_eq!(status, StatesList::Normal);
        assert_eq!(allocs, 0, "sr={sr}: impulse block allocated {allocs} times");

        let measured_idx = out_l.iter().position(|&s| s.abs() > 0.5);
        println!(
            "PHASE5_IMPULSE sr={sr:.0} reported={reported} measured={measured_idx:?} allocs={allocs}"
        );
        assert_eq!(
            measured_idx,
            Some(reported as usize),
            "sr={sr}: measured impulse index {measured_idx:?} != reported {reported}"
        );
    }
}

#[test]
fn tail_samples_is_zero() {
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    assert_eq!(adapter.plugin().tail_samples(), 0);
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    assert_eq!(adapter.plugin().tail_samples(), 0);
}

#[test]
fn rate_change_updates_reported_latency_proportionally() {
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    assert!(adapter.plugin_mut().dsp_mut().chain_mut().set_delay_ms(2.0));

    adapter.setup_processing(48_000.0, 512);
    let lat_48 = adapter.plugin().latency_samples();
    assert_eq!(lat_48, adapter.plugin().dsp().chain().latency_samples() as u32);

    adapter.setup_processing(96_000.0, 512);
    let lat_96 = adapter.plugin().latency_samples();
    assert_eq!(lat_96, adapter.plugin().dsp().chain().latency_samples() as u32);
    assert_eq!(lat_96, lat_48 * 2);
}

#[test]
fn phase3_linear_phase_impulse_delay_matches_reported_latency_at_48k_and_96k() {
    use o3eq::params::{BandField, band_param};

    for sr in [48_000.0_f64, 96_000.0_f64] {
        let mut adapter = PluginAdapter::<EqPlugin>::new();
        adapter.initialize();
        adapter.setup_processing(sr, 512);
        adapter.set_active(true);

        {
            let p = adapter.plugin().params();
            p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
            p.set_plain(band_param(0, BandField::Shape), 0.0).unwrap();
            p.set_plain(band_param(0, BandField::Frequency), 1_000.0).unwrap();
            p.set_plain(band_param(0, BandField::Gain), 0.0).unwrap();
            p.set_plain(band_param(0, BandField::Phase), 1.0).unwrap(); // Linear
        }

        // Prime one silent/zero-sync block or trigger sync via process
        let transport = TransportInfo::default();
        let mut out_l = [0.0_f32; 512];
        let mut out_r = [0.0_f32; 512];
        let mut imp_l = [0.0_f32; 512];
        let mut imp_r = [0.0_f32; 512];
        imp_l[0] = 1.0;
        imp_r[0] = 1.0;

        // First call syncs band 0 to Linear and processes the impulse at sample 0
        let mut all_out_l = Vec::new();
        adapter.process_slices(
            &[&imp_l[..], &imp_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            512,
            &transport,
        );
        all_out_l.extend_from_slice(&out_l);

        let reported = adapter.plugin().latency_samples();
        assert!(reported > 0, "sr={sr}: expected non-zero linear-phase latency");

        let zero = [0.0_f32; 512];
        while all_out_l.len() < (reported as usize + 1024) {
            adapter.process_slices(
                &[&zero[..], &zero[..]],
                &mut [&mut out_l[..], &mut out_r[..]],
                512,
                &transport,
            );
            all_out_l.extend_from_slice(&out_l);
        }

        let (peak_idx, &peak_val) = all_out_l
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap();
        println!(
            "PHASE3_LINEAR_LATENCY sr={sr:.0} reported={reported} measured_peak={peak_idx} peak_val={peak_val:.6}"
        );
        assert_eq!(
            peak_idx, reported as usize,
            "sr={sr}: impulse peak {peak_idx} != reported latency {reported}"
        );
        assert!((peak_val - 1.0).abs() < 1e-4, "expected unity peak, got {peak_val}");
    }
}

#[test]
fn phase3_all_zero_latency_matches_iir_chain_bit_for_bit() {
    use o3eq::params::{BandField, band_param};

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), 6.0).unwrap();
        p.set_plain(band_param(0, BandField::Phase), 0.0).unwrap();
    }
    let zero = [0.0_f32; 512];
    let mut out_l = [0.0_f32; 512];
    let mut out_r = [0.0_f32; 512];
    adapter.process_slices(
        &[&zero[..], &zero[..]],
        &mut [&mut out_l[..], &mut out_r[..]],
        512,
        &TransportInfo::default(),
    );

    assert_eq!(
        adapter.plugin().latency_samples(),
        adapter.plugin().dsp().chain().latency_samples() as u32
    );
    assert_eq!(adapter.plugin().latency_samples(), 0);
}

#[test]
fn phase3_latency_changes_only_when_phase_mode_flips() {
    use o3eq::params::{BandField, band_param};

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let zero = [0.0_f32; 512];
    let mut out_l = [0.0_f32; 512];
    let mut out_r = [0.0_f32; 512];
    let transport = TransportInfo::default();

    adapter.plugin().params().set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
    adapter.process_slices(&[&zero[..], &zero[..]], &mut [&mut out_l[..], &mut out_r[..]], 512, &transport);
    let base_lat = adapter.plugin().latency_samples();
    assert_eq!(base_lat, 0);

    // Flip band 0 to Linear -> latency jumps
    adapter.plugin().params().set_plain(band_param(0, BandField::Phase), 1.0).unwrap();
    adapter.process_slices(&[&zero[..], &zero[..]], &mut [&mut out_l[..], &mut out_r[..]], 512, &transport);
    let linear_lat = adapter.plugin().latency_samples();
    assert!(linear_lat > base_lat);
    assert!(adapter.plugin().latency_snapshot().take_dirty());

    // Change frequency, gain, Q, dynamics -> latency stays identical
    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Frequency), 2_400.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), 6.0).unwrap();
        p.set_plain(band_param(0, BandField::Q), 2.5).unwrap();
        p.set_plain(band_param(0, BandField::DynEnabled), 1.0).unwrap();
    }
    adapter.process_slices(&[&zero[..], &zero[..]], &mut [&mut out_l[..], &mut out_r[..]], 512, &transport);
    assert_eq!(adapter.plugin().latency_samples(), linear_lat);
    assert!(!adapter.plugin().latency_snapshot().take_dirty());

    // Flip back to ZeroLatency -> latency restored
    adapter.plugin().params().set_plain(band_param(0, BandField::Phase), 0.0).unwrap();
    adapter.process_slices(&[&zero[..], &zero[..]], &mut [&mut out_l[..], &mut out_r[..]], 512, &transport);
    assert_eq!(adapter.plugin().latency_samples(), base_lat);
    assert!(adapter.plugin().latency_snapshot().take_dirty());
}
