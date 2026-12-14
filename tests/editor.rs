use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f64::consts::TAU;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

static REG_LOCK: Mutex<()> = Mutex::new(());

use o3crust::gui::{ParamGestureBridge, ParamHost, ParamMeta};
use o3crust::imgui::ImmediateGuiEngine;
use o3crust::imgui::graph_widgets::PlotTransform;
use o3crust::imgui::layout::Rect;
use o3crust::imgui::widgets::{EditorKey, InputState};
use o3crust::prelude::*;
use o3eq::EqPlugin;
use o3eq::editor::EqEditor;
use o3eq::params::{BandField, band_param, eq_param_infos};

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

#[derive(Debug, Clone, PartialEq)]
enum GestureEvent {
    Begin(usize),
    Perform(usize, f32),
    End(usize),
}

struct RecordingHost {
    inner: Arc<ParamGestureBridge>,
    log: Mutex<Vec<GestureEvent>>,
}

impl RecordingHost {
    fn new(inner: Arc<ParamGestureBridge>) -> Self {
        Self {
            inner,
            log: Mutex::new(Vec::new()),
        }
    }

    fn events(&self) -> Vec<GestureEvent> {
        self.log.lock().unwrap().clone()
    }
}

impl ParamHost for RecordingHost {
    fn get_normalized(&self, index: usize) -> f32 {
        self.inner.get_normalized(index)
    }

    fn begin_edit(&self, index: usize) {
        self.log.lock().unwrap().push(GestureEvent::Begin(index));
        self.inner.begin_edit(index);
    }

    fn perform_edit(&self, index: usize, normalized: f32) {
        self.log
            .lock()
            .unwrap()
            .push(GestureEvent::Perform(index, normalized));
        self.inner.perform_edit(index, normalized);
    }

    fn end_edit(&self, index: usize) {
        self.log.lock().unwrap().push(GestureEvent::End(index));
        self.inner.end_edit(index);
    }

    fn flush_gesture(&self) {
        self.inner.flush_gesture();
    }

    fn latency_samples(&self) -> u32 {
        self.inner.latency_samples()
    }

    fn set_latency_samples(&self, samples: u32) -> bool {
        self.inner.set_latency_samples(samples)
    }

    fn request_resize(&self, width: u32, height: u32) -> bool {
        self.inner.request_resize(width, height)
    }

    fn param_count(&self) -> usize {
        self.inner.param_count()
    }

    fn param_meta(&self, index: usize) -> Option<ParamMeta> {
        self.inner.param_meta(index)
    }

    fn normalized_to_plain(&self, index: usize, normalized: f32) -> f32 {
        self.inner.normalized_to_plain(index, normalized)
    }

    fn plain_to_normalized(&self, index: usize, plain: f32) -> f32 {
        self.inner.plain_to_normalized(index, plain)
    }

    fn get_plain(&self, index: usize) -> f32 {
        self.inner.get_plain(index)
    }

    fn format_normalized(&self, index: usize, normalized: f32) -> String {
        self.inner.format_normalized(index, normalized)
    }

    fn parse_to_normalized(&self, index: usize, text: &str) -> Option<f32> {
        self.inner.parse_to_normalized(index, text)
    }
}

#[test]
fn editor_draws_plot_meter_and_handles_and_exports_preview() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    const SR: f64 = 48_000.0;
    const BLOCK: usize = 512;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(SR, BLOCK);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        // Band 0: LowCut 60 Hz
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Shape), 3.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 60.0)
            .unwrap();
        p.set_plain(band_param(0, BandField::Slope), 24.0).unwrap();
        // Band 1: Bell 250 Hz -4.5 dB
        p.set_plain(band_param(1, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(1, BandField::Frequency), 250.0)
            .unwrap();
        p.set_plain(band_param(1, BandField::Gain), -4.5).unwrap();
        p.set_plain(band_param(1, BandField::Q), 1.4).unwrap();
        // Band 2: Bell 1 kHz +6 dB
        p.set_plain(band_param(2, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(2, BandField::Frequency), 1_000.0)
            .unwrap();
        p.set_plain(band_param(2, BandField::Gain), 6.0).unwrap();
        p.set_plain(band_param(2, BandField::Q), 1.2).unwrap();
        // Band 3: HighShelf 6 kHz +3.5 dB
        p.set_plain(band_param(3, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(3, BandField::Shape), 2.0).unwrap();
        p.set_plain(band_param(3, BandField::Frequency), 6_000.0)
            .unwrap();
        p.set_plain(band_param(3, BandField::Gain), 3.5).unwrap();
    }

    // Run 8 blocks of multi-tone audio so spectrum, curve, and meter snapshots are populated
    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];
    let transport = TransportInfo::default();
    for b in 0..8 {
        for i in 0..BLOCK {
            let n = (b * BLOCK + i) as f64;
            let s = 0.25 * (TAU * 250.0 * n / SR).sin()
                + 0.35 * (TAU * 1_000.0 * n / SR).sin()
                + 0.20 * (TAU * 5_500.0 * n / SR).sin();
            in_l[i] = s as f32;
            in_r[i] = (s * 0.8) as f32;
        }
        adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
    }

    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut engine = ImmediateGuiEngine::new(900, 520);

    // Click Band 2 handle (1 kHz, +6 dB) to also show its readout cleanly in the preview
    let xf = plot_transform_900x520();
    let hx = xf.freq_to_x(1_000.0);
    let hy = xf.db_to_y(6.0);
    engine.render_frame(
        InputState {
            mouse_x: hx,
            mouse_y: hy,
            mouse_down: true,
            mouse_just_pressed: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    engine.render_frame(
        InputState {
            mouse_x: hx,
            mouse_y: hy,
            mouse_just_released: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );

    let bg = engine.ctx.theme.background.to_argb_u32();
    let fb = engine.framebuffer();

    // 1. Plot interior has non-background pixels (curve + spectrum + grid)
    let plot_non_bg = (xf.inner_rect.y as usize..xf.inner_rect.bottom() as usize)
        .flat_map(|y| {
            (xf.inner_rect.x as usize..xf.inner_rect.right() as usize).map(move |x| fb[y * 900 + x])
        })
        .filter(|&px| px != bg)
        .count();
    assert!(plot_non_bg > 1_000, "plot interior should render pixels");

    // 2. Meter strip has non-background pixels
    let meter_rect = EqEditor::meter_rect_for(900.0, 520.0);
    let meter_non_bg = (meter_rect.y as usize..meter_rect.bottom() as usize)
        .flat_map(|y| (meter_rect.x as usize..meter_rect.right() as usize).map(move |x| fb[y * 900 + x]))
        .filter(|&px| px != bg)
        .count();
    assert!(meter_non_bg > 200, "meter strip should render pixels");

    // 3. Handle region at (1 kHz, +6 dB) has non-background pixels
    let hx_u = hx.round() as usize;
    let hy_u = hy.round() as usize;
    let handle_non_bg = (hy_u.saturating_sub(6)..=hy_u + 6)
        .flat_map(|y| (hx_u.saturating_sub(6)..=hx_u + 6).map(move |x| fb[y * 900 + x]))
        .filter(|&px| px != bg)
        .count();
    assert!(handle_non_bg > 16, "handle region should render pixels");

    let path = preview_path("phase6_editor_preview.png");
    write_argb_png(&path, 900, 520, fb);
    let size = std::fs::metadata(&path).expect("preview metadata").len();
    println!("PHASE6_PREVIEW path={} bytes={size}", path.display());
    assert!(size > 0);
}

#[test]
fn handle_drag_brackets_gestures_in_order() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 1_000.0)
            .unwrap();
        p.set_plain(band_param(0, BandField::Gain), 3.0).unwrap();
        p.set_plain(band_param(1, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(1, BandField::Frequency), 200.0)
            .unwrap();
        p.set_plain(band_param(1, BandField::Gain), -2.0).unwrap();
    }

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let host = RecordingHost::new(bridge);
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(900, 520);

    let xf = plot_transform_900x520();
    let start_x = xf.freq_to_x(1_000.0);
    let start_y = xf.db_to_y(3.0);
    let end_x = xf.freq_to_x(2_000.0);

    // Prime frame
    engine.render_frame(InputState::default(), |ui| editor.draw_imgui(ui, &host));
    // Press
    engine.render_frame(
        InputState {
            mouse_x: start_x,
            mouse_y: start_y,
            mouse_down: true,
            mouse_just_pressed: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, &host),
    );
    // Drag to 2 kHz
    engine.render_frame(
        InputState {
            mouse_x: end_x,
            mouse_y: start_y,
            mouse_down: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, &host),
    );
    // Release
    engine.render_frame(
        InputState {
            mouse_x: end_x,
            mouse_y: start_y,
            mouse_just_released: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, &host),
    );

    let freq0 = band_param(0, BandField::Frequency);
    let events = host.events();
    let freq_events: Vec<&GestureEvent> = events
        .iter()
        .filter(|e| matches!(e, GestureEvent::Begin(i) | GestureEvent::Perform(i, _) | GestureEvent::End(i) if *i == freq0))
        .collect();

    let begin_count = freq_events
        .iter()
        .filter(|e| matches!(e, GestureEvent::Begin(_)))
        .count();
    let perform_count = freq_events
        .iter()
        .filter(|e| matches!(e, GestureEvent::Perform(_, _)))
        .count();
    let end_count = freq_events
        .iter()
        .filter(|e| matches!(e, GestureEvent::End(_)))
        .count();

    assert_eq!(begin_count, 1, "expected 1 Begin(freq0), events={events:?}");
    assert!(perform_count >= 1, "expected >= 1 Perform(freq0), events={events:?}");
    assert_eq!(end_count, 1, "expected 1 End(freq0), events={events:?}");
    assert!(matches!(freq_events.first(), Some(GestureEvent::Begin(_))));
    assert!(matches!(freq_events.last(), Some(GestureEvent::End(_))));

    let moved_freq = adapter.plugin().params().get_plain(freq0).unwrap();
    assert!(
        (moved_freq - 2_000.0).abs() < 120.0,
        "expected band 0 frequency near 2000 Hz after drag, got {moved_freq}"
    );
}

#[test]
fn spectrum_feed_changes_plot_pixels() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let feed = Arc::clone(adapter.plugin().spectrum_feed());
    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(900, 520);

    // Frame 1: empty/silent feed
    engine.render_frame(InputState::default(), |ui| {
        editor.draw_imgui(ui, bridge.as_ref())
    });
    let empty_fb = engine.framebuffer().to_vec();

    // Publish a -10 dB peak at 1 kHz bin
    let freqs = adapter.plugin().curve_freqs();
    let peak_bin = freqs
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - 1_000.0).abs().total_cmp(&(b.1 - 1_000.0).abs()))
        .unwrap()
        .0;
    let mut bins = [-144.0_f32; 128];
    for (i, slot) in bins.iter_mut().enumerate() {
        let d = (i as isize - peak_bin as isize).abs() as f32;
        *slot = (-10.0 - d * 10.0).max(-144.0);
    }
    feed.publish(&bins);

    engine.render_frame(InputState::default(), |ui| {
        editor.draw_imgui(ui, bridge.as_ref())
    });
    let active_fb = engine.framebuffer();

    let xf = plot_transform_900x520();
    let col_x = xf.freq_to_x(freqs[peak_bin]).round() as usize;
    let changed_in_col = (xf.inner_rect.y as usize..xf.inner_rect.bottom() as usize)
        .filter(|&y| empty_fb[y * 900 + col_x] != active_fb[y * 900 + col_x])
        .count();
    assert!(
        changed_in_col > 10,
        "expected spectrum peak at 1 kHz column {col_x} to change pixels, changed={changed_in_col}"
    );
}

#[test]
fn steady_state_frames_do_not_grow_allocations() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(900, 520);

    // Warm up 2 frames so ImContext internal buffers reach steady state
    for _ in 0..2 {
        engine.render_frame(InputState::default(), |ui| {
            editor.draw_imgui(ui, bridge.as_ref())
        });
    }

    // Frame 3: steady-state baseline
    let ((), allocs_frame2) = allocations_during(|| {
        engine.render_frame(InputState::default(), |ui| {
            editor.draw_imgui(ui, bridge.as_ref())
        });
    });

    // Frame 4: must equal frame 3 and not exceed it
    let ((), allocs_frame3) = allocations_during(|| {
        engine.render_frame(InputState::default(), |ui| {
            editor.draw_imgui(ui, bridge.as_ref())
        });
    });

    println!("PHASE6_STEADY_STATE allocs_frame2={allocs_frame2} allocs_frame3={allocs_frame3}");
    assert_eq!(allocs_frame3, allocs_frame2);
    assert!(allocs_frame3 <= allocs_frame2);
}

#[test]
fn phase5_steady_state_frames_with_selected_band_do_not_grow_allocations() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 1_000.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), 6.0).unwrap();
    }

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(900, 520);

    let xf = plot_transform_900x520();
    let hx = xf.freq_to_x(1_000.0);
    let hy = xf.db_to_y(6.0);
    // Select band 0
    engine.render_frame(
        InputState {
            mouse_x: hx,
            mouse_y: hy,
            mouse_down: true,
            mouse_just_pressed: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    engine.render_frame(
        InputState {
            mouse_x: hx,
            mouse_y: hy,
            mouse_just_released: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );

    // Warm up
    for _ in 0..2 {
        engine.render_frame(InputState::default(), |ui| {
            editor.draw_imgui(ui, bridge.as_ref())
        });
    }

    let ((), allocs_f3) = allocations_during(|| {
        engine.render_frame(InputState::default(), |ui| {
            editor.draw_imgui(ui, bridge.as_ref())
        });
    });
    let ((), allocs_f4) = allocations_during(|| {
        engine.render_frame(InputState::default(), |ui| {
            editor.draw_imgui(ui, bridge.as_ref())
        });
    });
    println!("PHASE5_SELECTED_STEADY_STATE f3={allocs_f3} f4={allocs_f4}");
    assert_eq!(allocs_f4, allocs_f3);
}

#[test]
fn phase5_add_and_remove_band_toggles_slots_with_fixed_param_count() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let initial_param_count = eq_param_infos().len();
    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(900, 520);

    // Prime frame
    engine.render_frame(InputState::default(), |ui| {
        editor.draw_imgui(ui, bridge.as_ref())
    });

    // Click "+ N/24" button in bottom bar
    let add_r = EqEditor::add_band_rect_for(900.0, 520.0);
    let add_x = add_r.x + add_r.w * 0.5;
    let add_y = add_r.y + add_r.h * 0.5;
    engine.render_frame(
        InputState {
            mouse_x: add_x,
            mouse_y: add_y,
            mouse_down: true,
            mouse_just_pressed: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    engine.render_frame(
        InputState {
            mouse_x: add_x,
            mouse_y: add_y,
            mouse_just_released: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );

    assert_eq!(
        adapter.plugin().params().get_plain(band_param(0, BandField::Enabled)),
        Some(1.0)
    );
    assert_eq!(eq_param_infos().len(), initial_param_count);

    // Click "X" close button on floating Band HUD
    let rm_r = EqEditor::band_hud_close_rect_for(900.0, 520.0, false, false);
    let rm_x = rm_r.x + rm_r.w * 0.5;
    let rm_y = rm_r.y + rm_r.h * 0.5;
    engine.render_frame(
        InputState {
            mouse_x: rm_x,
            mouse_y: rm_y,
            mouse_down: true,
            mouse_just_pressed: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    engine.render_frame(
        InputState {
            mouse_x: rm_x,
            mouse_y: rm_y,
            mouse_just_released: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );

    assert_eq!(
        adapter.plugin().params().get_plain(band_param(0, BandField::Enabled)),
        Some(0.0)
    );
    assert_eq!(eq_param_infos().len(), initial_param_count);
}

#[test]
fn phase5_spectrum_grab_places_band_at_clicked_frequency() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(900, 520);

    engine.render_frame(InputState::default(), |ui| {
        editor.draw_imgui(ui, bridge.as_ref())
    });

    let xf = plot_transform_900x520();
    let click_x = xf.freq_to_x(2_000.0);
    let click_y = xf.db_to_y(6.0);

    engine.render_frame(
        InputState {
            mouse_x: click_x,
            mouse_y: click_y,
            mouse_down: true,
            mouse_just_pressed: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    engine.render_frame(
        InputState {
            mouse_x: click_x,
            mouse_y: click_y,
            mouse_just_released: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );

    assert_eq!(
        adapter.plugin().params().get_plain(band_param(0, BandField::Enabled)),
        Some(1.0)
    );
    let placed_freq = adapter
        .plugin()
        .params()
        .get_plain(band_param(0, BandField::Frequency))
        .unwrap();
    let placed_gain = adapter
        .plugin()
        .params()
        .get_plain(band_param(0, BandField::Gain))
        .unwrap();
    println!("PHASE5_SPECTRUM_GRAB placed_freq={placed_freq:.1}Hz placed_gain={placed_gain:+.2}dB");
    assert!((placed_freq - 2_000.0).abs() < 100.0);
    assert!((placed_gain - 6.0).abs() < 1.0);
}

fn click_at(
    engine: &mut ImmediateGuiEngine,
    editor: &mut dyn o3crust::gui::PluginEditor,
    host: &dyn ParamHost,
    x: f32,
    y: f32,
) {
    engine.render_frame(
        InputState {
            mouse_x: x,
            mouse_y: y,
            mouse_down: true,
            mouse_just_pressed: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, host),
    );
    engine.render_frame(
        InputState {
            mouse_x: x,
            mouse_y: y,
            mouse_just_released: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, host),
    );
}

#[test]
fn phase6_editor_undo_redo_and_ab_round_trip() {
    use o3crust::history::AbSlot;

    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(900, 520);

    // Export empty initial state PNG
    engine.render_frame(InputState::default(), |ui| {
        editor.draw_imgui(ui, bridge.as_ref())
    });
    write_argb_png(&preview_path("phase6_final_empty.png"), 900, 520, engine.framebuffer());

    // Add band 0 via "+ 0/24" button -> recorded in undo history
    let add_r = EqEditor::add_band_rect_for(900.0, 520.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), add_r.x + add_r.w * 0.5, add_r.y + add_r.h * 0.5);
    assert_eq!(
        adapter.plugin().params().get_plain(band_param(0, BandField::Enabled)),
        Some(1.0)
    );

    // Click Undo button -> band 0 reverts to disabled
    let undo_r = EqEditor::undo_rect_for(900.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), undo_r.x + undo_r.w * 0.5, undo_r.y + undo_r.h * 0.5);
    assert_eq!(
        adapter.plugin().params().get_plain(band_param(0, BandField::Enabled)),
        Some(0.0)
    );

    // Click Redo button -> band 0 restored to enabled
    let redo_r = EqEditor::redo_rect_for(900.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), redo_r.x + redo_r.w * 0.5, redo_r.y + redo_r.h * 0.5);
    assert_eq!(
        adapter.plugin().params().get_plain(band_param(0, BandField::Enabled)),
        Some(1.0)
    );

    // Keyboard Undo/Redo shortcut check
    engine.render_frame(
        InputState {
            keys_pressed: vec![EditorKey::Undo],
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    assert_eq!(
        adapter.plugin().params().get_plain(band_param(0, BandField::Enabled)),
        Some(0.0)
    );
    engine.render_frame(
        InputState {
            keys_pressed: vec![EditorKey::Redo],
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    assert_eq!(
        adapter.plugin().params().get_plain(band_param(0, BandField::Enabled)),
        Some(1.0)
    );

    // A/B toggle: set Slot A frequency = 500 Hz, toggle to B, set 4000 Hz, toggle back to A
    let ab_r = EqEditor::ab_rect_for(900.0);
    adapter
        .plugin()
        .params()
        .set_plain(band_param(0, BandField::Frequency), 500.0)
        .unwrap();
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), ab_r.x + ab_r.w * 0.5, ab_r.y + ab_r.h * 0.5);
    assert_eq!(
        adapter.plugin().shared_state().lock().unwrap().history().active_slot(),
        AbSlot::B
    );
    adapter
        .plugin()
        .params()
        .set_plain(band_param(0, BandField::Frequency), 4_000.0)
        .unwrap();
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), ab_r.x + ab_r.w * 0.5, ab_r.y + ab_r.h * 0.5);
    assert_eq!(
        adapter.plugin().shared_state().lock().unwrap().history().active_slot(),
        AbSlot::A
    );
    assert_eq!(
        adapter.plugin().params().get_plain(band_param(0, BandField::Frequency)),
        Some(500.0)
    );
}

#[test]
fn phase6_editor_preset_capture_and_apply_round_trip_and_export_previews() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        // Band 0: LowCut 60 Hz
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Shape), 3.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 60.0).unwrap();
        p.set_plain(band_param(0, BandField::Slope), 24.0).unwrap();
        // Band 1: Bell 250 Hz -5 dB
        p.set_plain(band_param(1, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(1, BandField::Frequency), 250.0).unwrap();
        p.set_plain(band_param(1, BandField::Gain), -5.0).unwrap();
        p.set_plain(band_param(1, BandField::Q), 1.4).unwrap();
        // Band 2: Dynamic Linear Bell 1 kHz +7 dB
        p.set_plain(band_param(2, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(2, BandField::Frequency), 1_000.0).unwrap();
        p.set_plain(band_param(2, BandField::Gain), 7.0).unwrap();
        p.set_plain(band_param(2, BandField::Q), 1.2).unwrap();
        p.set_plain(band_param(2, BandField::DynEnabled), 1.0).unwrap();
        p.set_plain(band_param(2, BandField::DynThresholdDb), -24.0).unwrap();
        p.set_plain(band_param(2, BandField::Phase), 1.0).unwrap();
        // Band 3: HighShelf 6 kHz +4 dB
        p.set_plain(band_param(3, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(3, BandField::Shape), 2.0).unwrap();
        p.set_plain(band_param(3, BandField::Frequency), 6_000.0).unwrap();
        p.set_plain(band_param(3, BandField::Gain), 4.0).unwrap();
    }

    // Run audio blocks so spectrum, curve, and meter snapshots are populated
    const BLOCK: usize = 512;
    const SR: f64 = 48_000.0;
    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];
    let transport = TransportInfo::default();
    for b in 0..10 {
        for i in 0..BLOCK {
            let n = (b * BLOCK + i) as f64;
            let s = 0.25 * (TAU * 250.0 * n / SR).sin()
                + 0.35 * (TAU * 1_000.0 * n / SR).sin()
                + 0.20 * (TAU * 5_500.0 * n / SR).sin();
            in_l[i] = s as f32;
            in_r[i] = (s * 0.8) as f32;
        }
        adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
    }

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(900, 520);

    // Select Band 2 (1 kHz, +7 dB) and export active Pro-Q 4 layout PNG
    let xf = plot_transform_900x520();
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), xf.freq_to_x(1_000.0), xf.db_to_y(7.0));
    write_argb_png(&preview_path("phase6_final_active.png"), 900, 520, engine.framebuffer());

    // Open Preset Browser
    let p_btn = EqEditor::preset_btn_rect_for(900.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), p_btn.x + p_btn.w * 0.5, p_btn.y + p_btn.h * 0.5);
    // Capture preset via "Save" button in popup
    let p_save = EqEditor::preset_save_rect_for(900.0, 520.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), p_save.x + p_save.w * 0.5, p_save.y + p_save.h * 0.5);
    write_argb_png(&preview_path("phase6_final_presets.png"), 900, 520, engine.framebuffer());

    assert_eq!(adapter.plugin().shared_state().lock().unwrap().bank().len(), 1);

    // Change Band 2 gain away from +7.0 dB
    adapter
        .plugin()
        .params()
        .set_plain(band_param(2, BandField::Gain), -12.0)
        .unwrap();
    assert_eq!(
        adapter.plugin().params().get_plain(band_param(2, BandField::Gain)),
        Some(-12.0)
    );

    // Click "Load" button in popup to apply selected preset 0
    let p_load = EqEditor::preset_load_rect_for(900.0, 520.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), p_load.x + p_load.w * 0.5, p_load.y + p_load.h * 0.5);
    assert_eq!(
        adapter.plugin().params().get_plain(band_param(2, BandField::Gain)),
        Some(7.0)
    );
}

#[test]
fn proq4_ui_all_views_and_min_size_preview() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);
    adapter.plugin_mut().set_instance_name("Vocals");

    {
        let p = adapter.plugin().params();
        // Band 0: LowCut 35 Hz
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Shape), 3.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 35.0).unwrap();
        p.set_plain(band_param(0, BandField::Slope), 24.0).unwrap();
        // Band 1: Mid boost 100 Hz +4.5 dB
        p.set_plain(band_param(1, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(1, BandField::Frequency), 100.0).unwrap();
        p.set_plain(band_param(1, BandField::Gain), 4.5).unwrap();
        p.set_plain(band_param(1, BandField::Placement), 3.0).unwrap();
        // Band 2: Side cut 100 Hz -5.5 dB
        p.set_plain(band_param(2, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(2, BandField::Frequency), 100.0).unwrap();
        p.set_plain(band_param(2, BandField::Gain), -5.5).unwrap();
        p.set_plain(band_param(2, BandField::Placement), 4.0).unwrap();
        // Band 3: Crimson Bell boost 380 Hz +4.5 dB
        p.set_plain(band_param(3, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(3, BandField::Frequency), 380.0).unwrap();
        p.set_plain(band_param(3, BandField::Gain), 4.5).unwrap();
        p.set_plain(band_param(3, BandField::Q), 1.3).unwrap();
        // Band 4: Emerald Dynamic dip 1.2 kHz -1.0 dB with 12 dB dynamic range
        p.set_plain(band_param(4, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(4, BandField::Frequency), 1_200.0).unwrap();
        p.set_plain(band_param(4, BandField::Gain), -1.0).unwrap();
        p.set_plain(band_param(4, BandField::Q), 2.2).unwrap();
        p.set_plain(band_param(4, BandField::DynEnabled), 1.0).unwrap();
        p.set_plain(band_param(4, BandField::DynThresholdDb), -26.0).unwrap();
        p.set_plain(band_param(4, BandField::DynRangeDb), 12.0).unwrap();
        // Band 5: Royal-Violet Bell -10.0 dB @ 5.0 kHz
        p.set_plain(band_param(5, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(5, BandField::Frequency), 5_000.0).unwrap();
        p.set_plain(band_param(5, BandField::Gain), -10.0).unwrap();
        p.set_plain(band_param(5, BandField::Q), 1.1).unwrap();
        // Band 6: Sky-Blue HighCut 22 kHz
        p.set_plain(band_param(6, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(6, BandField::Shape), 4.0).unwrap();
        p.set_plain(band_param(6, BandField::Frequency), 22_000.0).unwrap();
        p.set_plain(band_param(6, BandField::Slope), 12.0).unwrap();
    }

    const BLOCK: usize = 512;
    const SR: f64 = 48_000.0;
    let mut in_l = [0.0_f32; BLOCK];
    let mut in_r = [0.0_f32; BLOCK];
    let mut out_l = [0.0_f32; BLOCK];
    let mut out_r = [0.0_f32; BLOCK];
    let transport = TransportInfo::default();
    let mut rng_state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut b0 = 0.0_f32;
    let mut b1 = 0.0_f32;
    let mut b2 = 0.0_f32;
    let mut hp_x = 0.0_f32;
    let mut hp_y = 0.0_f32;
    for b in 0..16 {
        for i in 0..BLOCK {
            rng_state = rng_state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let white = ((rng_state >> 33) as f32 / (u32::MAX as f32 * 0.5)) - 1.0;
            b0 = 0.997 * b0 + white * 0.03;
            b1 = 0.985 * b1 + white * 0.04;
            b2 = 0.950 * b2 + white * 0.06;
            let pink = (b0 + b1 + b2 + white * 0.05) * 0.34;
            let raw = pink + white * 0.015;
            hp_y = 0.994 * (hp_y + raw - hp_x);
            hp_x = raw;
            let _ = b;
            let _ = i;
            let s = hp_y.clamp(-0.6, 0.6);
            in_l[i] = s;
            in_r[i] = s * 0.88;
        }
        adapter.process_slices(
            &[&in_l[..], &in_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            BLOCK,
            &transport,
        );
    }

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);

    let cfg = EqEditor::plot_config();
    let plot_rect = EqEditor::plot_rect_for(1060.0, 580.0);
    let xf = PlotTransform {
        inner_rect: Rect::new(
            plot_rect.x + cfg.padding_left,
            plot_rect.y + cfg.padding_top,
            plot_rect.w - cfg.padding_left - cfg.padding_right,
            plot_rect.h - cfg.padding_top - cfg.padding_bottom,
        ),
        min_freq: cfg.min_freq_hz,
        max_freq: cfg.max_freq_hz,
        min_db: cfg.min_db,
        max_db: cfg.max_db,
    };

    // 1. Main active view (Band 3: 380 Hz +4.5 dB compact HUD)
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), xf.freq_to_x(380.0), xf.db_to_y(4.5));
    write_argb_png(&preview_path("proq4_01_main_active.png"), 1060, 580, engine.framebuffer());
    let main_svg = engine.export_svg();
    assert!(main_svg.starts_with("<svg "));
    assert!(main_svg.ends_with("</svg>\n"));
    assert!(main_svg.contains("<polyline "));
    assert!(main_svg.contains("<path "));
    assert!(main_svg.contains("<rect "));
    assert!(main_svg.contains("<text "));
    assert!(main_svg.contains("<symbol "));
    std::fs::write(preview_path("proq4_01_main_active.svg"), main_svg.as_bytes()).expect("write svg");

    // 2. Dynamic HUD view (Band 4: 1.2 kHz -1.0 dB)
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), xf.freq_to_x(1_200.0), xf.db_to_y(-1.0));
    write_argb_png(&preview_path("proq4_02_dynamic_hud.png"), 1060, 580, engine.framebuffer());
    engine.write_svg(&preview_path("proq4_02_dynamic_hud.svg")).expect("write svg");

    // 3. Analyzer popover (deselect Band 4 first for clean Pro-Q 4 Reference 4 view)
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), 100.0, 100.0);
    let ana_r = EqEditor::analyzer_btn_rect_for(1060.0, 580.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), ana_r.x + ana_r.w * 0.5, ana_r.y + ana_r.h * 0.5);
    write_argb_png(&preview_path("proq4_03_analyzer_popover.png"), 1060, 580, engine.framebuffer());
    engine.write_svg(&preview_path("proq4_03_analyzer_popover.svg")).expect("write svg");
    // Close analyzer popover before opening output popover
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), 100.0, 15.0);

    // 4. Output popover
    let out_r = EqEditor::output_btn_rect_for(1060.0, 580.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), out_r.x + out_r.w * 0.5, out_r.y + out_r.h * 0.5);
    write_argb_png(&preview_path("proq4_04_output_popover.png"), 1060, 580, engine.framebuffer());
    engine.write_svg(&preview_path("proq4_04_output_popover.svg")).expect("write svg");
    // Close output popover by clicking empty top bar
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), 100.0, 15.0);

    // 5. Piano keyboard open + hover at F4 (~349.23 Hz)
    let kb_btn = EqEditor::keyboard_toggle_rect_for(1060.0, 580.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), kb_btn.x + kb_btn.w * 0.5, kb_btn.y + kb_btn.h * 0.5);
    let kb_r = EqEditor::keyboard_rect_for(1060.0, 580.0);
    engine.render_frame(
        InputState {
            mouse_x: xf.freq_to_x(349.23),
            mouse_y: kb_r.y + 18.0,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    write_argb_png(&preview_path("proq4_05_piano_keyboard.png"), 1060, 580, engine.framebuffer());
    engine.write_svg(&preview_path("proq4_05_piano_keyboard.svg")).expect("write svg");

    // Add 2 peer instances right before Instance List preview so proq4_01..05 are solo-instance
    let mut peer_out_r = [0.0_f32; BLOCK];
    let mut peer1 = PluginAdapter::<EqPlugin>::new();
    peer1.initialize();
    peer1.setup_processing(SR, BLOCK);
    peer1.set_active(true);
    peer1.plugin_mut().set_instance_name("Bass");
    peer1.plugin().params().set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
    peer1.plugin().params().set_plain(band_param(0, BandField::Frequency), 75.0).unwrap();
    peer1.plugin().params().set_plain(band_param(0, BandField::Gain), 4.5).unwrap();
    peer1.plugin().params().set_plain(band_param(1, BandField::Enabled), 1.0).unwrap();
    peer1.plugin().params().set_plain(band_param(1, BandField::Frequency), 260.0).unwrap();
    peer1.plugin().params().set_plain(band_param(1, BandField::Gain), -4.0).unwrap();
    peer1.process_slices(&[&in_l[..], &in_r[..]], &mut [&mut out_l[..], &mut peer_out_r[..]], BLOCK, &transport);

    let mut peer2 = PluginAdapter::<EqPlugin>::new();
    peer2.initialize();
    peer2.setup_processing(SR, BLOCK);
    peer2.set_active(true);
    peer2.plugin_mut().set_instance_name("Lead Guitar");
    peer2.plugin().params().set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
    peer2.plugin().params().set_plain(band_param(0, BandField::Frequency), 420.0).unwrap();
    peer2.plugin().params().set_plain(band_param(0, BandField::Gain), 6.0).unwrap();
    peer2.plugin().params().set_plain(band_param(1, BandField::Enabled), 1.0).unwrap();
    peer2.plugin().params().set_plain(band_param(1, BandField::Frequency), 2_800.0).unwrap();
    peer2.plugin().params().set_plain(band_param(1, BandField::Gain), -3.5).unwrap();
    peer2.process_slices(&[&in_l[..], &in_r[..]], &mut [&mut out_l[..], &mut peer_out_r[..]], BLOCK, &transport);

    // 6. Instance list window (render 1 frame after bottom-bar toggle so instance view paints)
    let inst_r = EqEditor::instance_btn_rect_for(1060.0, 580.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), inst_r.x + inst_r.w * 0.5, inst_r.y + inst_r.h * 0.5);
    engine.render_frame(InputState::default(), |ui| {
        editor.draw_imgui(ui, bridge.as_ref())
    });
    write_argb_png(&preview_path("proq4_06_instance_list.png"), 1060, 580, engine.framebuffer());
    engine.write_svg(&preview_path("proq4_06_instance_list.svg")).expect("write svg");
    // Exit Instance Mode via top-right close button, then re-select Band 4 for min-size Dynamic HUD
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), 1060.0 - 19.0, 17.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), xf.freq_to_x(1_200.0), xf.db_to_y(-1.0));

    // 7. Minimum size 760x460 with expanded Dynamic HUD
    engine.resize(760, 460);
    engine.render_frame(InputState::default(), |ui| {
        editor.draw_imgui(ui, bridge.as_ref())
    });
    write_argb_png(&preview_path("proq4_07_min_size.png"), 760, 460, engine.framebuffer());
    engine.write_svg(&preview_path("proq4_07_min_size.svg")).expect("write svg");
}

#[test]
fn processing_mode_popup_switches_to_natural_phase_and_exports_previews() {
    use o3eq::params::PROCESSING_MODE_PARAM;

    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(44_100.0, 512);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Shape), 0.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 15_000.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), 24.0).unwrap();
        p.set_plain(band_param(0, BandField::Q), 1.0).unwrap();
    }

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);

    // 1. Click Processing Mode button to open popup
    let mode_r = EqEditor::proc_mode_btn_rect_for(1060.0, 580.0);
    click_at(
        &mut engine,
        editor.as_mut(),
        bridge.as_ref(),
        mode_r.x + mode_r.w * 0.5,
        mode_r.y + mode_r.h * 0.5,
    );
    write_argb_png(
        &preview_path("natural_phase_popup.png"),
        1060,
        580,
        engine.framebuffer(),
    );

    // 2. Click "Natural Phase" (second item in 124x84 popup anchored above mode_r)
    // Popup y = mode_r.y - 84.0; item 1 is at pop_r.y + 6.0 + 24.0 + 11.0
    let item_x = mode_r.x + 40.0;
    let item_y = mode_r.y - 84.0 + 6.0 + 24.0 + 11.0;
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), item_x, item_y);

    assert_eq!(
        adapter.plugin().params().get_plain(PROCESSING_MODE_PARAM),
        Some(1.0)
    );
    engine.render_frame(InputState::default(), |ui| {
        editor.draw_imgui(ui, bridge.as_ref())
    });
    write_argb_png(
        &preview_path("natural_phase_active.png"),
        1060,
        580,
        engine.framebuffer(),
    );
}

#[test]
fn spectral_dynamics_hud_renders_density_and_tilt_controls() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Shape), 0.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 1_200.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), -3.5).unwrap();
        p.set_plain(band_param(0, BandField::Q), 1.1).unwrap();
        p.set_plain(band_param(0, BandField::DynEnabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::DynRangeDb), 10.0).unwrap();
        p.set_plain(band_param(0, BandField::SpectralEnabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::SpectralDensity), 80.0).unwrap();
        p.set_plain(band_param(0, BandField::SpectralTilt), 1.0).unwrap();
    }

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);
    engine.render_frame(InputState::default(), |ui| {
        editor.draw_imgui(ui, bridge.as_ref())
    });

    // Click Band 0 handle (1200 Hz, -3.5 dB) to select it and open the Spectral HUD
    let cfg = EqEditor::plot_config();
    let plot_rect = EqEditor::plot_rect_for(1060.0, 580.0);
    let inner_rect = Rect::new(
        plot_rect.x + cfg.padding_left,
        plot_rect.y + cfg.padding_top,
        plot_rect.w - cfg.padding_left - cfg.padding_right,
        plot_rect.h - cfg.padding_top - cfg.padding_bottom,
    );
    let xf = PlotTransform {
        inner_rect,
        min_freq: cfg.min_freq_hz,
        max_freq: cfg.max_freq_hz,
        min_db: -30.0,
        max_db: 30.0,
    };
    click_at(
        &mut engine,
        editor.as_mut(),
        bridge.as_ref(),
        xf.freq_to_x(1_200.0),
        xf.db_to_y(-3.5),
    );
    write_argb_png(
        &preview_path("spectral_hud.png"),
        1060,
        580,
        engine.framebuffer(),
    );
}

#[test]
fn character_mode_popup_switches_to_warm_and_exports_previews() {
    use o3eq::params::CHARACTER_MODE_PARAM;

    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);

    let char_r = EqEditor::char_mode_btn_rect_for(1060.0, 580.0);
    click_at(
        &mut engine,
        editor.as_mut(),
        bridge.as_ref(),
        char_r.x + char_r.w * 0.5,
        char_r.y + char_r.h * 0.5,
    );
    write_argb_png(
        &preview_path("character_popup.png"),
        1060,
        580,
        engine.framebuffer(),
    );

    // Click "Warm" (3rd item in 98x84 popup anchored above char_r)
    let item_x = char_r.x + 20.0;
    let item_y = char_r.y - 84.0 + 6.0 + 2.0 * 24.0 + 11.0;
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), item_x, item_y);

    assert_eq!(
        adapter.plugin().params().get_plain(CHARACTER_MODE_PARAM),
        Some(2.0)
    );
    engine.render_frame(InputState::default(), |ui| {
        editor.draw_imgui(ui, bridge.as_ref())
    });
    write_argb_png(
        &preview_path("character_warm.png"),
        1060,
        580,
        engine.framebuffer(),
    );
}

#[test]
fn eq_sketch_draws_multiple_shapes_and_undoes_in_one_step() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);

    // 1. Toggle EQ Sketch pencil button
    let sk_r = EqEditor::sketch_btn_rect_for(1060.0, 580.0);
    click_at(
        &mut engine,
        editor.as_mut(),
        bridge.as_ref(),
        sk_r.x + sk_r.w * 0.5,
        sk_r.y + sk_r.h * 0.5,
    );

    let cfg = EqEditor::plot_config();
    let plot_rect = EqEditor::plot_rect_for(1060.0, 580.0);
    let inner_rect = Rect::new(
        plot_rect.x + cfg.padding_left,
        plot_rect.y + cfg.padding_top,
        plot_rect.w - cfg.padding_left - cfg.padding_right,
        plot_rect.h - cfg.padding_top - cfg.padding_bottom,
    );
    let xf = PlotTransform {
        inner_rect,
        min_freq: cfg.min_freq_hz,
        max_freq: cfg.max_freq_hz,
        min_db: -30.0,
        max_db: 30.0,
    };

    // 2. Drag left-to-right: LowCut rolloff (<100 Hz) + Bell dip (1 kHz -6 dB) + HighShelf (+5 dB >5 kHz)
    let mut stroke = Vec::new();
    for i in 0..40 {
        let t = i as f64 / 39.0;
        let f = 25.0 * (16_000.0_f64 / 25.0).powf(t);
        let mut db = 0.0_f32;
        if f < 90.0 {
            db -= 24.0 * (90.0 / f).log2() as f32;
        }
        db += (-6.0 * (-0.5 * ((f / 1_000.0).log2() / 0.35).powi(2)).exp()) as f32;
        if f > 5_000.0 {
            db += 5.0;
        }
        stroke.push((xf.freq_to_x(f), xf.db_to_y(db.clamp(-28.0, 28.0))));
    }

    engine.render_frame(
        InputState {
            mouse_x: stroke[0].0,
            mouse_y: stroke[0].1,
            mouse_down: true,
            mouse_just_pressed: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    for &(sx, sy) in &stroke[1..] {
        engine.render_frame(
            InputState {
                mouse_x: sx,
                mouse_y: sy,
                mouse_down: true,
                ..Default::default()
            },
            |ui| editor.draw_imgui(ui, bridge.as_ref()),
        );
    }
    write_argb_png(&preview_path("eq_sketch_live.png"), 1060, 580, engine.framebuffer());

    // 3. Release to commit all bands in one undo step
    let last = *stroke.last().unwrap();
    engine.render_frame(
        InputState {
            mouse_x: last.0,
            mouse_y: last.1,
            mouse_down: false,
            mouse_just_released: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    engine.render_frame(InputState::default(), |ui| editor.draw_imgui(ui, bridge.as_ref()));
    write_argb_png(&preview_path("eq_sketch_committed.png"), 1060, 580, engine.framebuffer());

    let enabled_count = (0..32)
        .filter(|&b| {
            adapter
                .plugin()
                .params()
                .get_plain(band_param(b, BandField::Enabled))
                .unwrap_or(0.0)
                >= 0.5
        })
        .count();
    assert!(enabled_count >= 2, "expected >=2 sketched bands, got {enabled_count}");

    // 4. Undo once -> reverts the entire sketch in one step
    let undo_r = EqEditor::undo_rect_for(1060.0);
    click_at(
        &mut engine,
        editor.as_mut(),
        bridge.as_ref(),
        undo_r.x + undo_r.w * 0.5,
        undo_r.y + undo_r.h * 0.5,
    );
    let enabled_after_undo = (0..32)
        .filter(|&b| {
            adapter
                .plugin()
                .params()
                .get_plain(band_param(b, BandField::Enabled))
                .unwrap_or(0.0)
                >= 0.5
        })
        .count();
    assert_eq!(enabled_after_undo, 0, "single Undo must revert entire EQ Sketch");
}

#[test]
fn eq_sketch_backtrack_and_escape_cancel() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);

    let sk_r = EqEditor::sketch_btn_rect_for(1060.0, 580.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), sk_r.x + sk_r.w * 0.5, sk_r.y + sk_r.h * 0.5);

    // Drag right then backtrack left, then press Escape
    engine.render_frame(
        InputState {
            mouse_x: 300.0,
            mouse_y: 260.0,
            mouse_down: true,
            mouse_just_pressed: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    engine.render_frame(
        InputState {
            mouse_x: 520.0,
            mouse_y: 210.0,
            mouse_down: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    engine.render_frame(
        InputState {
            mouse_x: 360.0,
            mouse_y: 250.0,
            mouse_down: true,
            keys_pressed: vec![EditorKey::Escape],
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    engine.render_frame(InputState::default(), |ui| editor.draw_imgui(ui, bridge.as_ref()));

    let enabled_count = (0..32)
        .filter(|&b| {
            adapter
                .plugin()
                .params()
                .get_plain(band_param(b, BandField::Enabled))
                .unwrap_or(0.0)
                >= 0.5
        })
        .count();
    assert_eq!(enabled_count, 0, "Escape must cancel EQ Sketch without creating bands");
}

#[test]
fn eq_sketch_works_in_instance_list_self_card() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);

    // Open Instance List (default instance_zoom = 0.65)
    let inst_r = EqEditor::instance_btn_rect_for(1060.0, 580.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), inst_r.x + inst_r.w * 0.5, inst_r.y + inst_r.h * 0.5);

    // Self card graph_r starts around x = 20 + 112 + 16 + 0.35*(1020-734) ~= 248, y = 52..194
    let start_x = 320.0;
    let end_x = 760.0;
    let base_y = 123.0;
    engine.render_frame(
        InputState {
            mouse_x: start_x,
            mouse_y: base_y,
            mouse_down: true,
            mouse_just_pressed: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    for step in 1..=20 {
        let t = step as f32 / 20.0;
        let sx = start_x + t * (end_x - start_x);
        let sy = base_y - (t * std::f32::consts::PI).sin() * 28.0;
        engine.render_frame(
            InputState {
                mouse_x: sx,
                mouse_y: sy,
                mouse_down: true,
                ..Default::default()
            },
            |ui| editor.draw_imgui(ui, bridge.as_ref()),
        );
    }
    engine.render_frame(
        InputState {
            mouse_x: end_x,
            mouse_y: base_y,
            mouse_down: false,
            mouse_just_released: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    engine.render_frame(InputState::default(), |ui| editor.draw_imgui(ui, bridge.as_ref()));
    write_argb_png(&preview_path("eq_sketch_instance.png"), 1060, 580, engine.framebuffer());

    let enabled_count = (0..32)
        .filter(|&b| {
            adapter
                .plugin()
                .params()
                .get_plain(band_param(b, BandField::Enabled))
                .unwrap_or(0.0)
                >= 0.5
        })
        .count();
    assert!(enabled_count >= 1, "expected Instance List EQ Sketch to create >=1 band");
}

#[test]
fn free_sidechain_hud_and_momentary_audition_export_previews() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Shape), 0.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 800.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), -2.5).unwrap();
        p.set_plain(band_param(0, BandField::Q), 1.2).unwrap();
        p.set_plain(band_param(0, BandField::DynEnabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::DynRangeDb), 10.0).unwrap();
        p.set_plain(band_param(0, BandField::TriggerFree), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::TriggerLowHz), 400.0).unwrap();
        p.set_plain(band_param(0, BandField::TriggerHighHz), 4_000.0).unwrap();
    }

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);
    engine.render_frame(InputState::default(), |ui| {
        editor.draw_imgui(ui, bridge.as_ref())
    });

    // Click Band 0 handle (800 Hz, -2.5 dB) to select it and open Free SC HUD
    let cfg = EqEditor::plot_config();
    let plot_rect = EqEditor::plot_rect_for(1060.0, 580.0);
    let inner_rect = Rect::new(
        plot_rect.x + cfg.padding_left,
        plot_rect.y + cfg.padding_top,
        plot_rect.w - cfg.padding_left - cfg.padding_right,
        plot_rect.h - cfg.padding_top - cfg.padding_bottom,
    );
    let xf = PlotTransform {
        inner_rect,
        min_freq: cfg.min_freq_hz,
        max_freq: cfg.max_freq_hz,
        min_db: -30.0,
        max_db: 30.0,
    };
    click_at(
        &mut engine,
        editor.as_mut(),
        bridge.as_ref(),
        xf.freq_to_x(800.0),
        xf.db_to_y(-2.5),
    );

    // Hold momentary Audition button in the SC FILTER strip
    let hud = EqEditor::band_hud_rect_for_freq_rows(1060.0, 580.0, true, false, Some(800.0), 1);
    let aud_x = hud.right() - 14.0 - 30.0;
    let aud_y = hud.bottom() - 14.0;
    engine.render_frame(
        InputState {
            mouse_x: aud_x,
            mouse_y: aud_y,
            mouse_down: true,
            mouse_just_pressed: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    assert_eq!(adapter.plugin().audition_state().band(), Some(0));
    write_argb_png(&preview_path("free_sc_hud.png"), 1060, 580, engine.framebuffer());

    // Release Audition -> clears back to None
    engine.render_frame(
        InputState {
            mouse_x: aud_x,
            mouse_y: aud_y,
            mouse_down: false,
            mouse_just_released: true,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );
    assert_eq!(adapter.plugin().audition_state().band(), None);

    // Enable Spectral as well -> verify both strips stack cleanly with zero overlap
    adapter
        .plugin()
        .params()
        .set_plain(band_param(0, BandField::SpectralEnabled), 1.0)
        .unwrap();
    engine.render_frame(InputState::default(), |ui| {
        editor.draw_imgui(ui, bridge.as_ref())
    });
    write_argb_png(
        &preview_path("free_sc_spectral_both.png"),
        1060,
        580,
        engine.framebuffer(),
    );
}

#[test]
fn eq_match_from_wav_and_analyzer_panel_creates_editable_bands() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    // Feed 500 Hz input so post-spectrum is populated
    let mut in_l = [0.0_f32; 512];
    let mut in_r = [0.0_f32; 512];
    let mut out_l = [0.0_f32; 512];
    let mut out_r = [0.0_f32; 512];
    let transport = TransportInfo::default();
    for b in 0..8 {
        for i in 0..512 {
            let s = (0.3 * (TAU * 500.0 * (b * 512 + i) as f64 / 48_000.0).sin()) as f32;
            in_l[i] = s;
            in_r[i] = s;
        }
        adapter.process_slices(&[&in_l[..], &in_r[..]], &mut [&mut out_l[..], &mut out_r[..]], 512, &transport);
    }

    // Build an in-memory 2.5 kHz WAV reference
    let sr = 48_000u32;
    let frames = 4096usize;
    let mut pcm = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let s = (0.5 * (TAU * 2_500.0 * i as f64 / sr as f64).sin()) as f32;
        pcm.extend_from_slice(&((s * 32767.0) as i16).to_le_bytes());
    }
    let data_len = pcm.len() as u32;
    let mut wav_bytes = Vec::new();
    wav_bytes.extend_from_slice(b"RIFF");
    wav_bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav_bytes.extend_from_slice(b"WAVEfmt ");
    wav_bytes.extend_from_slice(&16u32.to_le_bytes());
    wav_bytes.extend_from_slice(&1u16.to_le_bytes());
    wav_bytes.extend_from_slice(&1u16.to_le_bytes());
    wav_bytes.extend_from_slice(&sr.to_le_bytes());
    wav_bytes.extend_from_slice(&(sr * 2).to_le_bytes());
    wav_bytes.extend_from_slice(&2u16.to_le_bytes());
    wav_bytes.extend_from_slice(&16u16.to_le_bytes());
    wav_bytes.extend_from_slice(b"data");
    wav_bytes.extend_from_slice(&data_len.to_le_bytes());
    wav_bytes.extend_from_slice(&pcm);

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut eq_ed = EqEditor::new(
        Arc::clone(adapter.plugin().spectrum_feed()),
        Arc::clone(adapter.plugin().pre_spectrum_feed()),
        Arc::clone(adapter.plugin().meter_snapshot()),
        Arc::clone(adapter.plugin().curve_snapshot()),
        Arc::clone(adapter.plugin().latency_snapshot()),
        Arc::clone(adapter.plugin().audition_state()),
        Arc::clone(adapter.plugin().emphasize_state()),
        o3eq::shared::InstanceSharedState::new(adapter.plugin().instance_id(), "Test").into(),
        Arc::clone(adapter.plugin().shared_state()),
        adapter.plugin().params().clone(),
        *adapter.plugin().curve_freqs(),
        eq_param_infos(),
    );
    assert!(eq_ed.load_match_reference_wav_bytes("VocalRef.wav", &wav_bytes));

    let mut engine = ImmediateGuiEngine::new(1060, 580);
    // Open Analyzer popover, click "EQ Match..."
    let ana_r = EqEditor::analyzer_btn_rect_for(1060.0, 580.0);
    click_at(&mut engine, &mut eq_ed, bridge.as_ref(), ana_r.x + ana_r.w * 0.5, ana_r.y + ana_r.h * 0.5);
    let match_btn_x = (ana_r.x + 196.0 * 0.5).min(1060.0 - 40.0);
    let match_btn_y = ana_r.y - 20.0;
    click_at(&mut engine, &mut eq_ed, bridge.as_ref(), match_btn_x, match_btn_y);
    write_argb_png(&preview_path("eq_match_panel.png"), 1060, 580, engine.framebuffer());

    let created = eq_ed.apply_eq_match(bridge.as_ref());
    assert!(created >= 1, "expected >=1 EQ Match band, got {created}");
}

#[test]
fn linear_phase_resolution_popup_exports_preview() {
    use o3eq::params::{LP_RESOLUTION_PARAM, PROCESSING_MODE_PARAM};

    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(PROCESSING_MODE_PARAM, 2.0).unwrap();
        p.set_plain(LP_RESOLUTION_PARAM, 2.0).unwrap();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::DynEnabled), 1.0).unwrap();
    }

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);
    let mode_r = EqEditor::proc_mode_btn_rect_for(1060.0, 580.0);
    click_at(
        &mut engine,
        editor.as_mut(),
        bridge.as_ref(),
        mode_r.x + mode_r.w * 0.5,
        mode_r.y + mode_r.h * 0.5,
    );
    write_argb_png(
        &preview_path("lp_resolution_popup.png"),
        1060,
        580,
        engine.framebuffer(),
    );
}

#[test]
fn instance_list_improved_copy_paste_and_emphasize_preview() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter1 = PluginAdapter::<EqPlugin>::new();
    adapter1.initialize();
    adapter1.setup_processing(48_000.0, 512);
    adapter1.set_active(true);
    adapter1.plugin().params().set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
    adapter1.plugin().params().set_plain(band_param(0, BandField::Frequency), 1_500.0).unwrap();
    adapter1.plugin().params().set_plain(band_param(0, BandField::Gain), 6.0).unwrap();

    let mut adapter2 = PluginAdapter::<EqPlugin>::new();
    adapter2.initialize();
    adapter2.setup_processing(48_000.0, 512);
    adapter2.set_active(true);

    let bridge1 = ParamGestureBridge::from_store(adapter1.plugin().params());
    let ed1 = EqEditor::new(
        Arc::clone(adapter1.plugin().spectrum_feed()),
        Arc::clone(adapter1.plugin().pre_spectrum_feed()),
        Arc::clone(adapter1.plugin().meter_snapshot()),
        Arc::clone(adapter1.plugin().curve_snapshot()),
        Arc::clone(adapter1.plugin().latency_snapshot()),
        Arc::clone(adapter1.plugin().audition_state()),
        Arc::clone(adapter1.plugin().emphasize_state()),
        o3eq::shared::InstanceSharedState::new(adapter1.plugin().instance_id(), "Track A").into(),
        Arc::clone(adapter1.plugin().shared_state()),
        adapter1.plugin().params().clone(),
        *adapter1.plugin().curve_freqs(),
        eq_param_infos(),
    );
    ed1.copy_full_eq_to_clipboard(bridge1.as_ref());

    let bridge2 = ParamGestureBridge::from_store(adapter2.plugin().params());
    let mut ed2 = EqEditor::new(
        Arc::clone(adapter2.plugin().spectrum_feed()),
        Arc::clone(adapter2.plugin().pre_spectrum_feed()),
        Arc::clone(adapter2.plugin().meter_snapshot()),
        Arc::clone(adapter2.plugin().curve_snapshot()),
        Arc::clone(adapter2.plugin().latency_snapshot()),
        Arc::clone(adapter2.plugin().audition_state()),
        Arc::clone(adapter2.plugin().emphasize_state()),
        o3eq::shared::InstanceSharedState::new(adapter2.plugin().instance_id(), "Track B").into(),
        Arc::clone(adapter2.plugin().shared_state()),
        adapter2.plugin().params().clone(),
        *adapter2.plugin().curve_freqs(),
        eq_param_infos(),
    );
    assert!(ed2.paste_eq_from_clipboard(bridge2.as_ref()));
    assert_eq!(adapter2.plugin().params().get_plain(band_param(0, BandField::Enabled)), Some(1.0));
    assert!((adapter2.plugin().params().get_plain(band_param(0, BandField::Gain)).unwrap() - 6.0).abs() < 0.01);

    let mut engine = ImmediateGuiEngine::new(1060, 580);
    let inst_r = EqEditor::instance_btn_rect_for(1060.0, 580.0);
    click_at(&mut engine, &mut ed2, bridge2.as_ref(), inst_r.x + inst_r.w * 0.5, inst_r.y + inst_r.h * 0.5);
    engine.render_frame(InputState::default(), |ui| ed2.draw_imgui(ui, bridge2.as_ref()));
    write_argb_png(&preview_path("instance_list_improved.png"), 1060, 580, engine.framebuffer());
}

#[test]
fn auto_threshold_hud_exports_preview() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 1_000.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), 4.0).unwrap();
        p.set_plain(band_param(0, BandField::DynEnabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::DynAutoThreshold), 1.0).unwrap();
    }

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);
    engine.render_frame(InputState::default(), |ui| editor.draw_imgui(ui, bridge.as_ref()));
    let cfg = EqEditor::plot_config();
    let plot_rect = EqEditor::plot_rect_for(1060.0, 580.0);
    let xf = PlotTransform {
        inner_rect: Rect::new(
            plot_rect.x + cfg.padding_left,
            plot_rect.y + cfg.padding_top,
            plot_rect.w - cfg.padding_left - cfg.padding_right,
            plot_rect.h - cfg.padding_top - cfg.padding_bottom,
        ),
        min_freq: cfg.min_freq_hz,
        max_freq: cfg.max_freq_hz,
        min_db: -30.0,
        max_db: 30.0,
    };
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), xf.freq_to_x(1_000.0), xf.db_to_y(4.0));
    write_argb_png(&preview_path("auto_threshold_hud.png"), 1060, 580, engine.framebuffer());
}

#[test]
fn spectrum_grab_highlights_peaks_and_exports_preview() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let mut in_l = [0.0_f32; 512];
    let mut in_r = [0.0_f32; 512];
    let mut out_l = [0.0_f32; 512];
    let mut out_r = [0.0_f32; 512];
    let transport = TransportInfo::default();
    for b in 0..8 {
        for i in 0..512 {
            let s = (0.4 * (TAU * 1_200.0 * (b * 512 + i) as f64 / 48_000.0).sin()) as f32;
            in_l[i] = s;
            in_r[i] = s;
        }
        adapter.process_slices(&[&in_l[..], &in_r[..]], &mut [&mut out_l[..], &mut out_r[..]], 512, &transport);
    }

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);

    // Open Analyzer popover and click Peak Grab button
    let ana_r = EqEditor::analyzer_btn_rect_for(1060.0, 580.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), ana_r.x + ana_r.w * 0.5, ana_r.y + ana_r.h * 0.5);
    // coll_r + 5 + 34/2 = pop_r.x + 10 + 34 + 5 + 17 = ana_r.x + 66, by = ana_r.y - 60 + 11 = ana_r.y - 49
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), ana_r.x + 66.0, ana_r.y - 49.0);
    engine.render_frame(InputState::default(), |ui| editor.draw_imgui(ui, bridge.as_ref()));
    write_argb_png(&preview_path("spectrum_grab_active.png"), 1060, 580, engine.framebuffer());
}

#[test]
fn speaker_matrix_popup_exports_preview() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 1_000.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), 4.0).unwrap();
        p.set_plain(band_param(0, BandField::SpeakerMask), 0b0000_0111 as f32).unwrap();
    }

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);
    engine.render_frame(InputState::default(), |ui| editor.draw_imgui(ui, bridge.as_ref()));

    let cfg = EqEditor::plot_config();
    let plot_rect = EqEditor::plot_rect_for(1060.0, 580.0);
    let xf = PlotTransform {
        inner_rect: Rect::new(
            plot_rect.x + cfg.padding_left,
            plot_rect.y + cfg.padding_top,
            plot_rect.w - cfg.padding_left - cfg.padding_right,
            plot_rect.h - cfg.padding_top - cfg.padding_bottom,
        ),
        min_freq: cfg.min_freq_hz,
        max_freq: cfg.max_freq_hz,
        min_db: -30.0,
        max_db: 30.0,
    };
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), xf.freq_to_x(1_000.0), xf.db_to_y(4.0));

    let hud = EqEditor::band_hud_rect_for_freq(1060.0, 580.0, false, false, Some(1_000.0));
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), hud.right() - 48.0, hud.y + 48.0);
    write_argb_png(&preview_path("speaker_matrix_popup.png"), 1060, 580, engine.framebuffer());
}

#[test]
fn midi_learn_binds_cc_and_modulates_param() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 1_000.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), 0.0).unwrap();
    }

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);
    engine.render_frame(InputState::default(), |ui| editor.draw_imgui(ui, bridge.as_ref()));

    // Select band 0 so HUD is visible
    let cfg = EqEditor::plot_config();
    let plot_rect = EqEditor::plot_rect_for(1060.0, 580.0);
    let xf = PlotTransform {
        inner_rect: Rect::new(
            plot_rect.x + cfg.padding_left,
            plot_rect.y + cfg.padding_top,
            plot_rect.w - cfg.padding_left - cfg.padding_right,
            plot_rect.h - cfg.padding_top - cfg.padding_bottom,
        ),
        min_freq: cfg.min_freq_hz,
        max_freq: cfg.max_freq_hz,
        min_db: -30.0,
        max_db: 30.0,
    };
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), xf.freq_to_x(1_000.0), xf.db_to_y(0.0));

    // Open MIDI Learn popup and enable MIDI Learn mode
    let midi_r = EqEditor::midi_btn_rect_for(1060.0, 580.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), midi_r.x + midi_r.w * 0.5, midi_r.y + midi_r.h * 0.5);
    // Toggle button inside popup (pop_r.y = midi_r.y - 98, learn_btn_r at +28..+50 -> midi_r.y - 59)
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), midi_r.x + 5.0, midi_r.y - 59.0);
    // Close popup before clicking HUD knob
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), midi_r.x + midi_r.w * 0.5, midi_r.y + midi_r.h * 0.5);

    // Click the Gain knob in the HUD (cx = hud.x + 154..226, y = hud.y + 18..88) to arm it
    let hud = EqEditor::band_hud_rect_for_freq(1060.0, 580.0, false, false, Some(1_000.0));
    let gain_knob_x = hud.x + 190.0;
    let gain_knob_y = hud.y + 52.0;
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), gain_knob_x, gain_knob_y);

    // Send MIDI CC 74 value 127 -> should bind & set Gain to +30 dB
    let handled = adapter.plugin_mut().process_midi_cc(0xB0, 74, 127);
    assert!(handled, "MIDI CC should bind and modulate armed parameter");
    let gain_hi = adapter.plugin().params().get_plain(band_param(0, BandField::Gain)).unwrap();
    assert!((gain_hi - 30.0).abs() < 0.5, "expected +30 dB at CC=127, got {gain_hi}");

    let handled_lo = adapter.plugin_mut().process_midi_cc(0xB0, 74, 0);
    assert!(handled_lo);
    let gain_lo = adapter.plugin().params().get_plain(band_param(0, BandField::Gain)).unwrap();
    assert!((gain_lo + 30.0).abs() < 0.5, "expected -30 dB at CC=0, got {gain_lo}");

    // Open MIDI popup again to render bindings list + cyan HUD rings
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), midi_r.x + midi_r.w * 0.5, midi_r.y + midi_r.h * 0.5);
    write_argb_png(&preview_path("midi_learn_hud.png"), 1060, 580, engine.framebuffer());
}

#[test]
fn resize_scale_popup_selects_size_and_exports_preview() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);
    engine.render_frame(InputState::default(), |ui| editor.draw_imgui(ui, bridge.as_ref()));

    let exp_r = EqEditor::resize_btn_rect_for(1060.0, 580.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), exp_r.x + exp_r.w * 0.5, exp_r.y + exp_r.h * 0.5);
    write_argb_png(&preview_path("resize_scale_popup.png"), 1060, 580, engine.framebuffer());

    // Click "Large (1280 x 720)" (idx = 3 -> pop_r.y + 26 + 72 + 11 = exp_r.bottom() + 109)
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), 970.0, exp_r.bottom() + 109.0);
    let prefs = o3eq::shared::UiPreferences::get();
    assert_eq!(prefs.preferred_size, (1280, 720));
    assert!(!prefs.fullscreen);
}

#[test]
fn display_range_popup_auto_range_and_preview() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    o3eq::shared::UiPreferences::update(|p| *p = Default::default());

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::Frequency), 1_000.0).unwrap();
        p.set_plain(band_param(0, BandField::Gain), 4.0).unwrap();
    }

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);
    engine.render_frame(
        InputState {
            mouse_x: 340.0,
            mouse_y: 220.0,
            ..Default::default()
        },
        |ui| editor.draw_imgui(ui, bridge.as_ref()),
    );

    let pill_r = EqEditor::range_pill_rect_for(1060.0, 580.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), pill_r.x + pill_r.w * 0.5, pill_r.y + pill_r.h * 0.5);
    write_argb_png(&preview_path("display_range_popup.png"), 1060, 580, engine.framebuffer());

    // Click "Auto Range" (pop_r.y + 6 + 11 = pill_r.bottom() + 17)
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), 950.0, pill_r.bottom() + 17.0);
    assert!(o3eq::shared::UiPreferences::get().auto_adjust_range);

    // Click "Show Parameter HUD" (pop_r.y + 138 + 12 = pill_r.bottom() + 150)
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), 950.0, pill_r.bottom() + 150.0);
    assert!(!o3eq::shared::UiPreferences::get().show_param_display);

    o3eq::shared::UiPreferences::update(|p| *p = Default::default());
}

#[test]
fn help_popup_and_quick_reference_exports_preview() {
    let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let bridge = ParamGestureBridge::from_store(adapter.plugin().params());
    let mut editor = adapter.plugin().editor_factory().expect("editor factory")();
    let mut engine = ImmediateGuiEngine::new(1060, 580);
    engine.render_frame(InputState::default(), |ui| editor.draw_imgui(ui, bridge.as_ref()));

    let help_r = EqEditor::help_btn_rect_for(1060.0, 580.0);
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), help_r.x + help_r.w * 0.5, help_r.y + help_r.h * 0.5);
    write_argb_png(&preview_path("help_menu.png"), 1060, 580, engine.framebuffer());

    // Click "Quick Reference & Shortcuts" (pop_r.y + 54 + 11 = help_r.bottom() + 65)
    click_at(&mut engine, editor.as_mut(), bridge.as_ref(), help_r.x + 60.0, help_r.bottom() + 65.0);
    write_argb_png(&preview_path("help_quick_ref.png"), 1060, 580, engine.framebuffer());
}
