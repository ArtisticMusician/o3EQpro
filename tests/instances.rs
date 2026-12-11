use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use o3crust::gui::ParamGestureBridge;
use o3crust::imgui::ImmediateGuiEngine;
use o3crust::imgui::graph_widgets::PlotTransform;
use o3crust::imgui::layout::Rect;
use o3crust::imgui::widgets::InputState;
use o3crust::instance_registry::InstanceRegistry;
use o3crust::prelude::*;
use o3eq::EqPlugin;
use o3eq::editor::EqEditor;
use o3eq::params::{BandField, band_param};
use o3eq::shared::{COLLISION_THRESHOLD_DB, PEER_BINS, compute_collisions};

static REG_LOCK: Mutex<()> = Mutex::new(());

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

fn preview_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("phase-previews")
        .join(name)
}

fn write_argb_png(path: &Path, width: u32, height: u32, fb: &[u32]) {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFF_u32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }
    fn adler32(data: &[u8]) -> u32 {
        let mut a = 1u32;
        let mut b = 0u32;
        for &byte in data {
            a = (a + byte as u32) % 65521;
            b = (b + a) % 65521;
        }
        (b << 16) | a
    }
    fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(tag);
        out.extend_from_slice(payload);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    let mut raw = Vec::with_capacity((height as usize) * (1 + width as usize * 4));
    for y in 0..height as usize {
        raw.push(0);
        for x in 0..width as usize {
            let p = fb[y * width as usize + x];
            raw.push(((p >> 16) & 0xFF) as u8);
            raw.push(((p >> 8) & 0xFF) as u8);
            raw.push((p & 0xFF) as u8);
            raw.push(((p >> 24) & 0xFF) as u8);
        }
    }

    let mut zlib = Vec::with_capacity(raw.len() + 64);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut pos = 0;
    while pos < raw.len() {
        let chunk_len = (raw.len() - pos).min(65_535);
        let is_final = pos + chunk_len == raw.len();
        zlib.push(if is_final { 1 } else { 0 });
        zlib.extend_from_slice(&(chunk_len as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(chunk_len as u16)).to_le_bytes());
        zlib.extend_from_slice(&raw[pos..pos + chunk_len]);
        pos += chunk_len;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8);
    ihdr.push(6);
    ihdr.push(0);
    ihdr.push(0);
    ihdr.push(0);

    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    push_chunk(&mut png, b"IHDR", &ihdr);
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(path, png).expect("write preview png");
}

fn plot_transform_900x520() -> PlotTransform {
    let cfg = EqEditor::plot_config();
    let plot_rect = EqEditor::plot_rect_for(900.0, 520.0);
    let inner_rect = Rect::new(
        plot_rect.x + cfg.padding_left,
        plot_rect.y + cfg.padding_top,
        plot_rect.w - cfg.padding_left - cfg.padding_right,
        plot_rect.h - cfg.padding_top - cfg.padding_bottom,
    );
    PlotTransform {
        inner_rect,
        min_freq: cfg.min_freq_hz,
        max_freq: cfg.max_freq_hz,
        min_db: cfg.min_db,
        max_db: cfg.max_db,
    }
}

#[test]
fn two_instances_discover_each_other_and_cleanup_on_drop() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let mut a = PluginAdapter::<EqPlugin>::new();
    a.plugin_mut().set_instance_name("Vocals");
    let a_id = a.plugin().instance_id();
    assert_eq!(InstanceRegistry::list_peers(a_id).len(), 0);

    {
        let mut b = PluginAdapter::<EqPlugin>::new();
        b.plugin_mut().set_instance_name("Guitars");
        let b_id = b.plugin().instance_id();

        let peers_of_a = InstanceRegistry::list_peers(a_id);
        assert_eq!(peers_of_a.len(), 1);
        assert_eq!(peers_of_a[0].id, b_id);
        assert_eq!(peers_of_a[0].name, "Guitars");

        let peers_of_b = InstanceRegistry::list_peers(b_id);
        assert_eq!(peers_of_b.len(), 1);
        assert_eq!(peers_of_b[0].id, a_id);
        assert_eq!(peers_of_b[0].name, "Vocals");
    }

    assert_eq!(InstanceRegistry::list_peers(a_id).len(), 0);
}

#[test]
fn published_curve_travels_between_instances_within_0_5_db() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let mut a = PluginAdapter::<EqPlugin>::new();
    a.initialize();
    a.setup_processing(48_000.0, 128);
    a.set_active(true);

    let mut b = PluginAdapter::<EqPlugin>::new();
    b.initialize();
    b.setup_processing(48_000.0, 128);
    b.set_active(true);
    b.plugin_mut().set_instance_name("Lead Guitar");
    {
        let p = b.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Shape), 0.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 1_000.0)
            .unwrap();
        p.set_plain(band_param(0, BandField::Gain), 9.0).unwrap();
        p.set_plain(band_param(0, BandField::Q), 1.4).unwrap();
    }

    // Run one block on b so sync + publish_curve execute
    let silence = [0.0_f32; 128];
    let mut out_l = [0.0_f32; 128];
    let mut out_r = [0.0_f32; 128];
    b.process_slices(
        &[&silence[..], &silence[..]],
        &mut [&mut out_l[..], &mut out_r[..]],
        128,
        &TransportInfo::default(),
    );

    let peers = InstanceRegistry::list_peers(a.plugin().instance_id());
    assert_eq!(peers.len(), 1);
    let mut rx = [0.0_f32; PEER_BINS];
    let (count, _seq) = InstanceRegistry::read_stream(peers[0].id, &mut rx).unwrap();
    assert_eq!(count, PEER_BINS);

    let freqs = b.plugin().curve_freqs();
    let bin_1k = freqs
        .iter()
        .enumerate()
        .min_by(|x, y| (x.1 - 1_000.0).abs().total_cmp(&(y.1 - 1_000.0).abs()))
        .unwrap()
        .0;
    let analytic_1k = b.plugin().dsp().chain().magnitude_db_at(freqs[bin_1k]);
    let err = (rx[bin_1k] as f64 - analytic_1k).abs();
    println!(
        "PHASE9_CURVE_TRAVEL bin_1k={bin_1k} freq={:.2}Hz rx={:.3}dB analytic={:.3}dB err={:.4}dB",
        freqs[bin_1k], rx[bin_1k], analytic_1k, err
    );
    assert!(err <= 0.5, "curve travel error {err:.4} dB > 0.5 dB");
}

#[test]
fn collisions_sum_boosts_and_ignore_cuts() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let a = PluginAdapter::<EqPlugin>::new();
    let freqs = *a.plugin().curve_freqs();
    let bin_1k = freqs
        .iter()
        .enumerate()
        .min_by(|x, y| (x.1 - 1_000.0).abs().total_cmp(&(y.1 - 1_000.0).abs()))
        .unwrap()
        .0;
    let bin_200 = freqs
        .iter()
        .enumerate()
        .min_by(|x, y| (x.1 - 200.0).abs().total_cmp(&(y.1 - 200.0).abs()))
        .unwrap()
        .0;

    let mut own = [0.0_f32; PEER_BINS];
    let mut peer = [0.0_f32; PEER_BINS];
    // At 1 kHz: own +6 dB, peer +9 dB -> collision 15 dB (marked)
    own[bin_1k] = 6.0;
    peer[bin_1k] = 9.0;
    // At 200 Hz: own +6 dB, peer -6 dB (cut) -> NOT a collision (0.0)
    own[bin_200] = 6.0;
    peer[bin_200] = -6.0;

    let mut sums = [0.0_f32; PEER_BINS];
    let summary = compute_collisions(&freqs, &own, &[peer], &mut sums);

    println!(
        "PHASE9_COLLISIONS count={} sum_1k={:.2}dB sum_200={:.2}dB worst_hz={:.2}",
        summary.count, sums[bin_1k], sums[bin_200], summary.worst[0].0
    );
    assert_eq!(summary.count, 1);
    assert!((sums[bin_1k] - 15.0).abs() < 1e-4);
    assert!(sums[bin_1k] >= COLLISION_THRESHOLD_DB);
    assert_eq!(sums[bin_200], 0.0);
}

#[test]
fn peer_overlay_changes_rendered_pixels_and_exports_preview() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let mut a = PluginAdapter::<EqPlugin>::new();
    a.initialize();
    a.setup_processing(48_000.0, 128);
    a.set_active(true);
    a.plugin_mut().set_instance_name("Vocals");
    {
        let p = a.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 1_000.0)
            .unwrap();
        p.set_plain(band_param(0, BandField::Gain), 6.0).unwrap();
        p.set_plain(band_param(0, BandField::Q), 1.2).unwrap();
        p.set_plain(band_param(1, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(1, BandField::Frequency), 250.0)
            .unwrap();
        p.set_plain(band_param(1, BandField::Gain), -4.0).unwrap();
    }
    let silence = [0.0_f32; 128];
    let mut out_l = [0.0_f32; 128];
    let mut out_r = [0.0_f32; 128];
    a.process_slices(
        &[&silence[..], &silence[..]],
        &mut [&mut out_l[..], &mut out_r[..]],
        128,
        &TransportInfo::default(),
    );

    let bridge = ParamGestureBridge::from_store(a.plugin().params());
    let mut editor = a.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(900, 520);

    // Frame with no peers
    engine.render_frame(InputState::default(), |ui| {
        editor.draw_imgui(ui, bridge.as_ref())
    });
    let solo_fb = engine.framebuffer().to_vec();

    // Register peer B with +9 dB at 1 kHz
    let mut b = PluginAdapter::<EqPlugin>::new();
    b.initialize();
    b.setup_processing(48_000.0, 128);
    b.set_active(true);
    b.plugin_mut().set_instance_name("Lead Guitar");
    {
        let p = b.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 1_000.0)
            .unwrap();
        p.set_plain(band_param(0, BandField::Gain), 9.0).unwrap();
        p.set_plain(band_param(0, BandField::Q), 1.4).unwrap();
    }
    b.process_slices(
        &[&silence[..], &silence[..]],
        &mut [&mut out_l[..], &mut out_r[..]],
        128,
        &TransportInfo::default(),
    );

    // Frame with peer B present
    engine.render_frame(InputState::default(), |ui| {
        editor.draw_imgui(ui, bridge.as_ref())
    });
    let peer_fb = engine.framebuffer();

    let xf = plot_transform_900x520();
    let col_1k = xf.freq_to_x(1_000.0).round() as usize;
    let changed_in_1k = (xf.inner_rect.y as usize..xf.inner_rect.bottom() as usize)
        .filter(|&y| solo_fb[y * 900 + col_1k] != peer_fb[y * 900 + col_1k])
        .count();
    assert!(
        changed_in_1k > 5,
        "expected peer overlay & collision marker at 1 kHz column {col_1k} to change pixels, changed={changed_in_1k}"
    );

    let path = preview_path("phase9_instances_preview.png");
    write_argb_png(&path, 900, 520, peer_fb);
    let size = std::fs::metadata(&path).expect("preview metadata").len();
    println!("PHASE9_PREVIEW path={} bytes={size}", path.display());
    assert!(size > 0);
}

#[test]
fn publishing_curve_to_registry_allocates_nothing() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let mut a = PluginAdapter::<EqPlugin>::new();
    a.initialize();
    a.setup_processing(48_000.0, 128);
    a.set_active(true);

    let ((), allocs) = allocations_during(|| {
        a.plugin_mut().publish_curve();
    });
    assert_eq!(allocs, 0, "publish_curve allocated {allocs} times");
}
