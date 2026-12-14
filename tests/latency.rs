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

#[test]
fn vst3_runtime_linear_phase_flip_notifies_host() {
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::atomic::{AtomicU32, Ordering};
    use o3crust::abi::vst3::*;
    use o3crust::imgui::ImmediateGuiEngine;
    use o3crust::imgui::widgets::InputState;
    use o3eq::params::{BandField, band_param, eq_param_infos};

    #[repr(C)]
    struct Vst3Handler {
        vtbl: *const IComponentHandlerVtbl,
        restart_count: AtomicU32,
        last_flags: AtomicU32,
    }
    unsafe extern "system" fn qi(_: *mut c_void, _: *const TUID, obj: *mut *mut c_void) -> tresult {
        if !obj.is_null() {
            unsafe { *obj = ptr::null_mut() };
        }
        kNoInterface
    }
    unsafe extern "system" fn addref(_: *mut c_void) -> u32 { 1 }
    unsafe extern "system" fn release(_: *mut c_void) -> u32 { 1 }
    unsafe extern "system" fn begin(_: *mut c_void, _: ParamID) -> tresult { kResultOk }
    unsafe extern "system" fn perform(_: *mut c_void, _: ParamID, _: ParamValue) -> tresult { kResultOk }
    unsafe extern "system" fn end(_: *mut c_void, _: ParamID) -> tresult { kResultOk }
    unsafe extern "system" fn restart(this: *mut c_void, flags: i32) -> tresult {
        let me = unsafe { &*(this as *const Vst3Handler) };
        me.restart_count.fetch_add(1, Ordering::AcqRel);
        me.last_flags.store(flags as u32, Ordering::Release);
        kResultOk
    }
    static VST3_VTBL: IComponentHandlerVtbl = IComponentHandlerVtbl {
        base: FUnknownVtbl {
            queryInterface: qi,
            addRef: addref,
            release,
        },
        beginEdit: begin,
        performEdit: perform,
        endEdit: end,
        restartComponent: restart,
    };

    let mut handler = Vst3Handler {
        vtbl: &VST3_VTBL,
        restart_count: AtomicU32::new(0),
        last_flags: AtomicU32::new(0),
    };

    let inst = Vst3Instance::<EqPlugin>::new_boxed();
    unsafe {
        let comp = inst as *mut IComponent;
        assert_eq!(((*(*comp).vtbl).base.initialize)(comp as *mut c_void, ptr::null_mut()), kResultOk);
        let mut proc_ptr: *mut c_void = ptr::null_mut();
        let mut ctrl_ptr: *mut c_void = ptr::null_mut();
        assert_eq!(
            ((*(*comp).vtbl).base.base.queryInterface)(comp as *mut c_void, &IID_IAudioProcessor, &mut proc_ptr),
            kResultOk
        );
        assert_eq!(
            ((*(*comp).vtbl).base.base.queryInterface)(comp as *mut c_void, &IID_IEditController, &mut ctrl_ptr),
            kResultOk
        );
        let proc_if = proc_ptr as *mut IAudioProcessor;
        let ctrl_if = ctrl_ptr as *mut IEditController;
        assert_eq!(
            ((*(*ctrl_if).vtbl).setComponentHandler)(
                ctrl_ptr,
                &mut handler as *mut Vst3Handler as *mut IComponentHandler
            ),
            kResultOk
        );

        let mut setup = ProcessSetup {
            process_mode: kRealtime,
            symbolic_sample_size: kSample32,
            max_samples_per_block: 512,
            sample_rate: 48_000.0,
        };
        assert_eq!(((*(*proc_if).vtbl).setupProcessing)(proc_ptr, &mut setup), kResultOk);
        assert_eq!(((*(*comp).vtbl).setActive)(comp as *mut c_void, 1), kResultOk);
        assert_eq!(((*(*proc_if).vtbl).setProcessing)(proc_ptr, 1), kResultOk);

        assert_eq!(((*(*proc_if).vtbl).getLatencySamples)(proc_ptr), 0);
        assert_eq!(handler.restart_count.load(Ordering::Acquire), 0);

        let mut editor = (*inst).create_editor().expect("EqPlugin editor");
        let mut engine = ImmediateGuiEngine::new(900, 520);
        let bridge = (*inst).bridge();

        let infos = eq_param_infos();
        let en_idx = band_param(0, BandField::Enabled);
        let ph_idx = band_param(0, BandField::Phase);
        let en_id = infos[en_idx].stable_id;
        let ph_id = infos[ph_idx].stable_id;

        let mut in_l = [0.0_f32; 512];
        let mut in_r = [0.0_f32; 512];
        let mut out_l = [0.0_f32; 512];
        let mut out_r = [0.0_f32; 512];
        let mut in_ptrs = [in_l.as_mut_ptr(), in_r.as_mut_ptr()];
        let mut out_ptrs = [out_l.as_mut_ptr(), out_r.as_mut_ptr()];
        let mut in_bus = AudioBusBuffers {
            num_channels: 2,
            silence_flags: 0,
            channel_buffers_32: in_ptrs.as_mut_ptr(),
        };
        let mut out_bus = AudioBusBuffers {
            num_channels: 2,
            silence_flags: 0,
            channel_buffers_32: out_ptrs.as_mut_ptr(),
        };
        let mut pd = ProcessData {
            process_mode: kRealtime,
            symbolic_sample_size: kSample32,
            num_samples: 512,
            num_inputs: 1,
            num_outputs: 1,
            inputs: &mut in_bus,
            outputs: &mut out_bus,
            input_parameter_changes: ptr::null_mut(),
            output_parameter_changes: ptr::null_mut(),
            input_events: ptr::null_mut(),
            output_events: ptr::null_mut(),
            process_context: ptr::null_mut(),
        };

        // Enable band 0 and flip to Linear phase mid-session
        assert_eq!(((*(*ctrl_if).vtbl).setParamNormalized)(ctrl_ptr, en_id, 1.0), kResultOk);
        assert_eq!(((*(*ctrl_if).vtbl).setParamNormalized)(ctrl_ptr, ph_id, 1.0), kResultOk);
        assert_eq!(((*(*proc_if).vtbl).process)(proc_ptr, &mut pd), kResultOk);

        // Headless: the audio thread delivers kLatencyChanged directly (VST3 has no
        // request_callback), so the host is told before any editor frame renders.
        assert_eq!(handler.restart_count.load(Ordering::Acquire), 1);
        assert_ne!(
            handler.last_flags.load(Ordering::Acquire) & (kLatencyChanged as u32),
            0
        );
        assert_eq!(((*(*proc_if).vtbl).getLatencySamples)(proc_ptr), 768);

        // Window thread renders editor frame -> deduplicates (already reported above)
        engine.render_frame(InputState::default(), |ui| editor.draw_imgui(ui, bridge.as_ref()));
        assert_eq!(handler.restart_count.load(Ordering::Acquire), 1);
        assert_ne!(
            handler.last_flags.load(Ordering::Acquire) & (kLatencyChanged as u32),
            0
        );
        assert_eq!(((*(*proc_if).vtbl).getLatencySamples)(proc_ptr), 768);

        // Steady-state second frame -> no duplicate notification
        engine.render_frame(InputState::default(), |ui| editor.draw_imgui(ui, bridge.as_ref()));
        assert_eq!(handler.restart_count.load(Ordering::Acquire), 1);

        // Flip back to ZeroLatency mid-session
        assert_eq!(((*(*ctrl_if).vtbl).setParamNormalized)(ctrl_ptr, ph_id, 0.0), kResultOk);
        assert_eq!(((*(*proc_if).vtbl).process)(proc_ptr, &mut pd), kResultOk);
        engine.render_frame(InputState::default(), |ui| editor.draw_imgui(ui, bridge.as_ref()));
        assert_eq!(handler.restart_count.load(Ordering::Acquire), 2);
        assert_ne!(handler.last_flags.load(Ordering::Acquire) & (kLatencyChanged as u32), 0);
        assert_eq!(((*(*proc_if).vtbl).getLatencySamples)(proc_ptr), 0);

        ((*(*proc_if).vtbl).setProcessing)(proc_ptr, 0);
        ((*(*comp).vtbl).setActive)(comp as *mut c_void, 0);
        ((*(*proc_if).vtbl).base.release)(proc_ptr);
        ((*(*ctrl_if).vtbl).base.base.release)(ctrl_ptr);
        ((*(*comp).vtbl).base.terminate)(comp as *mut c_void);
        ((*(*comp).vtbl).base.base.release)(comp as *mut c_void);
    }
}

#[test]
fn clap_runtime_linear_phase_flip_notifies_host_editor_and_headless() {
    use std::ffi::{CStr, c_char, c_void};
    use std::ptr;
    use std::sync::atomic::{AtomicU32, Ordering};
    use o3crust::abi::clap::*;
    use o3crust::imgui::ImmediateGuiEngine;
    use o3crust::imgui::widgets::InputState;
    use o3eq::params::{BandField, band_param, eq_param_infos};

    struct HostState {
        changed_count: AtomicU32,
        callback_count: AtomicU32,
    }
    unsafe extern "C" fn clap_lat_changed(host: *const clap_host) {
        let st = unsafe { &*((*host).host_data as *const HostState) };
        st.changed_count.fetch_add(1, Ordering::AcqRel);
    }
    static CLAP_HOST_LAT: clap_host_latency = clap_host_latency {
        changed: clap_lat_changed,
    };
    unsafe extern "C" fn clap_get_ext(_host: *const clap_host, ext_id: *const c_char) -> *const c_void {
        if ext_id.is_null() {
            return ptr::null();
        }
        let s = unsafe { CStr::from_ptr(ext_id) }.to_bytes_with_nul();
        if s == CLAP_EXT_LATENCY {
            &CLAP_HOST_LAT as *const clap_host_latency as *const c_void
        } else {
            ptr::null()
        }
    }
    unsafe extern "C" fn clap_req_cb(host: *const clap_host) {
        let st = unsafe { &*((*host).host_data as *const HostState) };
        st.callback_count.fetch_add(1, Ordering::AcqRel);
    }
    unsafe extern "C" fn noop(_: *const clap_host) {}

    let mut host_state = HostState {
        changed_count: AtomicU32::new(0),
        callback_count: AtomicU32::new(0),
    };
    let host = clap_host {
        clap_version: CLAP_VERSION,
        host_data: &mut host_state as *mut HostState as *mut c_void,
        name: c"TestHost".as_ptr(),
        vendor: c"O3Test".as_ptr(),
        url: c"https://example.invalid".as_ptr(),
        version: c"1.0".as_ptr(),
        get_extension: clap_get_ext,
        request_restart: noop,
        request_process: noop,
        request_callback: clap_req_cb,
    };

    struct EvList<'a>(&'a [clap_event_param_value]);
    unsafe extern "C" fn ev_size(list: *const clap_input_events) -> u32 {
        let me = unsafe { &*((*list).ctx as *const EvList<'_>) };
        me.0.len() as u32
    }
    unsafe extern "C" fn ev_get(list: *const clap_input_events, idx: u32) -> *const clap_event_header {
        let me = unsafe { &*((*list).ctx as *const EvList<'_>) };
        &me.0[idx as usize].header as *const clap_event_header
    }
    unsafe extern "C" fn out_push(_: *const clap_output_events, _: *const clap_event_header) -> bool {
        true
    }

    let infos = eq_param_infos();
    let en_id = infos[band_param(0, BandField::Enabled)].stable_id;
    let ph_id = infos[band_param(0, BandField::Phase)].stable_id;
    let make_ev = |param_id: u32, value: f64| clap_event_param_value {
        header: clap_event_header {
            size: std::mem::size_of::<clap_event_param_value>() as u32,
            time: 0,
            space_id: CLAP_CORE_EVENT_SPACE_ID,
            event_type: CLAP_EVENT_PARAM_VALUE,
            flags: 0,
        },
        param_id,
        cookie: ptr::null_mut(),
        note_id: -1,
        port_index: 0,
        channel: -1,
        key: -1,
        value,
    };

    let clap_ptr = ClapInstance::<EqPlugin>::create(ptr::null(), &host);
    unsafe {
        assert!(((*clap_ptr).init)(clap_ptr));
        let lat_ext = ((*clap_ptr).get_extension)(clap_ptr, CLAP_EXT_LATENCY.as_ptr() as *const c_char)
            as *const clap_plugin_latency;
        assert!(!lat_ext.is_null());
        assert!(((*clap_ptr).activate)(clap_ptr, 48_000.0, 64, 512));
        assert!(((*clap_ptr).start_processing)(clap_ptr));
        assert_eq!(((*lat_ext).get)(clap_ptr), 0);
        assert_eq!(host_state.changed_count.load(Ordering::Acquire), 0);

        let mut in_l = [0.0_f32; 512];
        let mut in_r = [0.0_f32; 512];
        let mut out_l = [0.0_f32; 512];
        let mut out_r = [0.0_f32; 512];
        let mut in_ptrs = [in_l.as_mut_ptr(), in_r.as_mut_ptr()];
        let mut out_ptrs = [out_l.as_mut_ptr(), out_r.as_mut_ptr()];
        let in_buf = clap_audio_buffer {
            data32: in_ptrs.as_mut_ptr(),
            data64: ptr::null_mut(),
            channel_count: 2,
            latency: 0,
            constant_mask: 0,
        };
        let mut out_buf = clap_audio_buffer {
            data32: out_ptrs.as_mut_ptr(),
            data64: ptr::null_mut(),
            channel_count: 2,
            latency: 0,
            constant_mask: 0,
        };
        let out_ev = clap_output_events {
            ctx: ptr::null_mut(),
            try_push: out_push,
        };

        // Path A (headless): enable band 0 + flip to Linear in process()
        let events_a = [make_ev(en_id, 1.0), make_ev(ph_id, 1.0)];
        let mut list_a = EvList(&events_a);
        let in_ev_a = clap_input_events {
            ctx: &mut list_a as *mut EvList<'_> as *mut c_void,
            size: ev_size,
            get: ev_get,
        };
        let proc_a = clap_process {
            steady_time: 0,
            frames_count: 512,
            transport: ptr::null(),
            audio_inputs: &in_buf,
            audio_outputs: &mut out_buf,
            audio_inputs_count: 1,
            audio_outputs_count: 1,
            in_events: &in_ev_a,
            out_events: &out_ev,
        };
        assert_eq!(((*clap_ptr).process)(clap_ptr, &proc_a), CLAP_PROCESS_CONTINUE);
        assert!(host_state.callback_count.load(Ordering::Acquire) >= 1);
        // Must NOT notify host from audio thread before on_main_thread
        assert_eq!(host_state.changed_count.load(Ordering::Acquire), 0);

        ((*clap_ptr).on_main_thread)(clap_ptr);
        assert_eq!(host_state.changed_count.load(Ordering::Acquire), 1);
        assert_eq!(((*lat_ext).get)(clap_ptr), 768);

        // Path B (editor open): flip back to ZeroLatency, render editor, then run on_main_thread
        let mut editor = ClapInstance::<EqPlugin>::create_editor(clap_ptr).expect("EqPlugin editor");
        let bridge = ClapInstance::<EqPlugin>::bridge(clap_ptr).expect("CLAP bridge");
        let mut engine = ImmediateGuiEngine::new(900, 520);

        let events_b = [make_ev(ph_id, 0.0)];
        let mut list_b = EvList(&events_b);
        let in_ev_b = clap_input_events {
            ctx: &mut list_b as *mut EvList<'_> as *mut c_void,
            size: ev_size,
            get: ev_get,
        };
        let proc_b = clap_process {
            steady_time: 512,
            frames_count: 512,
            transport: ptr::null(),
            audio_inputs: &in_buf,
            audio_outputs: &mut out_buf,
            audio_inputs_count: 1,
            audio_outputs_count: 1,
            in_events: &in_ev_b,
            out_events: &out_ev,
        };
        assert_eq!(((*clap_ptr).process)(clap_ptr, &proc_b), CLAP_PROCESS_CONTINUE);

        // Editor notifies host from window thread
        engine.render_frame(InputState::default(), |ui| editor.draw_imgui(ui, bridge.as_ref()));
        assert_eq!(host_state.changed_count.load(Ordering::Acquire), 2);
        assert_eq!(((*lat_ext).get)(clap_ptr), 0);

        // Subsequent on_main_thread must deduplicate (still 2, not 3)
        ((*clap_ptr).on_main_thread)(clap_ptr);
        assert_eq!(host_state.changed_count.load(Ordering::Acquire), 2);

        ((*clap_ptr).stop_processing)(clap_ptr);
        ((*clap_ptr).deactivate)(clap_ptr);
        ((*clap_ptr).destroy)(clap_ptr);
    }
}

#[test]
fn natural_phase_reports_exact_impulse_latency_at_48k_and_96k() {
    use o3eq::params::PROCESSING_MODE_PARAM;

    for &(sr, expected_lat) in &[(48_000.0_f64, 79_u32), (96_000.0_f64, 71_u32)] {
        let mut adapter = PluginAdapter::<EqPlugin>::new();
        adapter.initialize();
        adapter.setup_processing(sr, 512);
        adapter.set_active(true);

        adapter
            .plugin()
            .params()
            .set_plain(PROCESSING_MODE_PARAM, 1.0)
            .unwrap();

        let mut imp_l = [0.0_f32; 512];
        let mut imp_r = [0.0_f32; 512];
        imp_l[0] = 1.0;
        imp_r[0] = 1.0;
        let mut out_l = [0.0_f32; 512];
        let mut out_r = [0.0_f32; 512];
        let transport = TransportInfo::default();

        adapter.process_slices(
            &[&imp_l[..], &imp_r[..]],
            &mut [&mut out_l[..], &mut out_r[..]],
            512,
            &transport,
        );

        let reported = adapter.plugin().latency_samples();
        assert_eq!(reported, expected_lat, "sr={sr}: reported {reported} != {expected_lat}");
        let (peak_idx, _) = out_l
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap();
        assert_eq!(
            peak_idx, expected_lat as usize,
            "sr={sr}: impulse peak {peak_idx} != {expected_lat}"
        );
    }
}

#[test]
fn global_processing_mode_transitions_update_reported_latency_and_dirty_flag() {
    use o3eq::params::PROCESSING_MODE_PARAM;

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let zero = [0.0_f32; 512];
    let mut out_l = [0.0_f32; 512];
    let mut out_r = [0.0_f32; 512];
    let transport = TransportInfo::default();

    // 1. Zero Latency -> 0 smp
    adapter.process_slices(&[&zero[..], &zero[..]], &mut [&mut out_l[..], &mut out_r[..]], 512, &transport);
    assert_eq!(adapter.plugin().latency_samples(), 0);
    let _ = adapter.plugin().latency_snapshot().take_dirty();

    // 2. Natural Phase -> 79 smp
    adapter.plugin().params().set_plain(PROCESSING_MODE_PARAM, 1.0).unwrap();
    adapter.process_slices(&[&zero[..], &zero[..]], &mut [&mut out_l[..], &mut out_r[..]], 512, &transport);
    assert_eq!(adapter.plugin().latency_samples(), 79);
    assert!(adapter.plugin().latency_snapshot().take_dirty());

    // 3. Linear Phase (even with 0 enabled bands) -> 768 smp
    adapter.plugin().params().set_plain(PROCESSING_MODE_PARAM, 2.0).unwrap();
    adapter.process_slices(&[&zero[..], &zero[..]], &mut [&mut out_l[..], &mut out_r[..]], 512, &transport);
    assert_eq!(adapter.plugin().latency_samples(), 768);
    assert!(adapter.plugin().latency_snapshot().take_dirty());

    // 4. Back to Zero Latency -> 0 smp
    adapter.plugin().params().set_plain(PROCESSING_MODE_PARAM, 0.0).unwrap();
    adapter.process_slices(&[&zero[..], &zero[..]], &mut [&mut out_l[..], &mut out_r[..]], 512, &transport);
    assert_eq!(adapter.plugin().latency_samples(), 0);
    assert!(adapter.plugin().latency_snapshot().take_dirty());
}

#[test]
fn spectral_dynamics_reports_2048_sample_latency_and_dirty_flag() {
    use o3eq::params::{BandField, band_param};

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let zero = [0.0_f32; 512];
    let mut out_l = [0.0_f32; 512];
    let mut out_r = [0.0_f32; 512];
    let transport = TransportInfo::default();

    adapter.process_slices(&[&zero[..], &zero[..]], &mut [&mut out_l[..], &mut out_r[..]], 512, &transport);
    assert_eq!(adapter.plugin().latency_samples(), 0);
    let _ = adapter.plugin().latency_snapshot().take_dirty();

    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::DynEnabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::SpectralEnabled), 1.0).unwrap();
    }
    adapter.process_slices(&[&zero[..], &zero[..]], &mut [&mut out_l[..], &mut out_r[..]], 512, &transport);
    assert_eq!(adapter.plugin().latency_samples(), 2048 + 768);
    assert!(adapter.plugin().latency_snapshot().take_dirty());

    adapter.plugin().params().set_plain(band_param(0, BandField::SpectralEnabled), 0.0).unwrap();
    adapter.process_slices(&[&zero[..], &zero[..]], &mut [&mut out_l[..], &mut out_r[..]], 512, &transport);
    assert_eq!(adapter.plugin().latency_samples(), 0);
    assert!(adapter.plugin().latency_snapshot().take_dirty());
}

#[test]
fn linear_phase_resolutions_report_exact_latencies_and_clamp_dynamic_above_high() {
    use o3eq::params::{BandField, LP_RESOLUTION_PARAM, PROCESSING_MODE_PARAM, band_param};

    let mut adapter = PluginAdapter::<EqPlugin>::new();
    adapter.initialize();
    adapter.setup_processing(48_000.0, 512);
    adapter.set_active(true);

    let zero = [0.0_f32; 512];
    let mut out_l = [0.0_f32; 512];
    let mut out_r = [0.0_f32; 512];
    let transport = TransportInfo::default();

    adapter.plugin().params().set_plain(PROCESSING_MODE_PARAM, 2.0).unwrap();
    // Low=384, Med=768, High=1280, VeryHigh=2560, Max=4608
    let expected = [384_u32, 768, 1280, 2560, 4608];
    for (idx, &exp_lat) in expected.iter().enumerate() {
        adapter.plugin().params().set_plain(LP_RESOLUTION_PARAM, idx as f32).unwrap();
        adapter.process_slices(&[&zero[..], &zero[..]], &mut [&mut out_l[..], &mut out_r[..]], 512, &transport);
        assert_eq!(adapter.plugin().latency_samples(), exp_lat, "res idx={idx}");
    }

    // Enable Dynamic EQ on band 0 -> VeryHigh/Maximum clamp to High (1280 + lookahead if any)
    {
        let p = adapter.plugin().params();
        p.set_plain(band_param(0, BandField::Enabled), 1.0).unwrap();
        p.set_plain(band_param(0, BandField::DynEnabled), 1.0).unwrap();
    }
    adapter.process_slices(&[&zero[..], &zero[..]], &mut [&mut out_l[..], &mut out_r[..]], 512, &transport);
    assert_eq!(
        adapter.plugin().dsp().effective_lp_resolution(),
        o3dsp::synthesis::filters::LinearPhaseResolution::High
    );
}
