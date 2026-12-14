use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

use o3crust::instance_registry::INSTANCE_STREAM_BINS;
use o3crust::svg::raster::Color;
use o3crust::sync::Atom32;

pub const SPECTRUM_BINS: usize = 128;
pub const PEER_BINS: usize = INSTANCE_STREAM_BINS;
const _: () = assert!(PEER_BINS == SPECTRUM_BINS);

pub const COLLISION_THRESHOLD_DB: f32 = 3.0;

pub const PEER_PALETTE: [Color; 8] = [
    Color::rgba(255, 168, 76, 220),
    Color::rgba(235, 112, 192, 220),
    Color::rgba(166, 138, 255, 220),
    Color::rgba(255, 108, 108, 220),
    Color::rgba(110, 212, 255, 220),
    Color::rgba(236, 214, 88, 220),
    Color::rgba(148, 232, 118, 220),
    Color::rgba(255, 140, 148, 220),
];

#[inline]
pub fn peer_color(id: u64) -> Color {
    PEER_PALETTE[(id as usize) % PEER_PALETTE.len()]
}

const SILENCE_DB: f32 = -144.0;

#[inline]
fn sanitize_db(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

/// Lock-free audio-to-UI stereo meter snapshot.
pub struct MeterSnapshot {
    l_peak: Atom32,
    l_rms: Atom32,
    l_hold: Atom32,
    r_peak: Atom32,
    r_rms: Atom32,
    r_hold: Atom32,
    gr_l: Atom32,
    gr_r: Atom32,
    det_level_db: Atom32,
}

impl MeterSnapshot {
    pub fn new() -> Self {
        Self {
            l_peak: Atom32::new(SILENCE_DB),
            l_rms: Atom32::new(SILENCE_DB),
            l_hold: Atom32::new(SILENCE_DB),
            r_peak: Atom32::new(SILENCE_DB),
            r_rms: Atom32::new(SILENCE_DB),
            r_hold: Atom32::new(SILENCE_DB),
            gr_l: Atom32::new(0.0),
            gr_r: Atom32::new(0.0),
            det_level_db: Atom32::new(SILENCE_DB),
        }
    }

    #[inline]
    pub fn publish(&self, l_peak: f32, l_rms: f32, r_peak: f32, r_rms: f32) {
        self.publish_with_hold(l_peak, l_rms, l_peak, r_peak, r_rms, r_peak);
    }

    #[inline]
    pub fn publish_with_hold(
        &self,
        l_peak: f32,
        l_rms: f32,
        l_hold: f32,
        r_peak: f32,
        r_rms: f32,
        r_hold: f32,
    ) {
        self.l_peak
            .store(sanitize_db(l_peak, SILENCE_DB), Ordering::Relaxed);
        self.l_rms
            .store(sanitize_db(l_rms, SILENCE_DB), Ordering::Relaxed);
        self.l_hold
            .store(sanitize_db(l_hold, SILENCE_DB), Ordering::Relaxed);
        self.r_peak
            .store(sanitize_db(r_peak, SILENCE_DB), Ordering::Relaxed);
        self.r_rms
            .store(sanitize_db(r_rms, SILENCE_DB), Ordering::Relaxed);
        self.r_hold
            .store(sanitize_db(r_hold, SILENCE_DB), Ordering::Relaxed);
    }

    #[inline]
    pub fn left_peak_db(&self) -> f32 {
        self.l_peak.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn left_rms_db(&self) -> f32 {
        self.l_rms.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn left_hold_db(&self) -> f32 {
        self.l_hold.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn right_peak_db(&self) -> f32 {
        self.r_peak.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn right_rms_db(&self) -> f32 {
        self.r_rms.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn right_hold_db(&self) -> f32 {
        self.r_hold.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn publish_dynamics(&self, gr_l: f32, gr_r: f32, det_level_db: f32) {
        self.gr_l.store(sanitize_db(gr_l, 0.0), Ordering::Relaxed);
        self.gr_r.store(sanitize_db(gr_r, 0.0), Ordering::Relaxed);
        self.det_level_db
            .store(sanitize_db(det_level_db, SILENCE_DB), Ordering::Relaxed);
    }

    #[inline]
    pub fn gain_reduction_left_db(&self) -> f32 {
        self.gr_l.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn gain_reduction_right_db(&self) -> f32 {
        self.gr_r.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn detector_level_db(&self) -> f32 {
        self.det_level_db.load(Ordering::Relaxed)
    }
}

impl Default for MeterSnapshot {
    fn default() -> Self {
        Self::new()
    }
}

/// Lock-free audio-to-UI latency snapshot with dirty flag.
pub struct LatencySnapshot {
    samples: AtomicU32,
    dirty: AtomicBool,
}

impl LatencySnapshot {
    pub fn new(initial_samples: u32) -> Self {
        Self {
            samples: AtomicU32::new(initial_samples),
            dirty: AtomicBool::new(false),
        }
    }

    #[inline]
    pub fn update(&self, samples: u32) -> bool {
        let prev = self.samples.swap(samples, Ordering::AcqRel);
        if prev != samples {
            self.dirty.store(true, Ordering::Release);
            true
        } else {
            false
        }
    }

    #[inline]
    pub fn samples(&self) -> u32 {
        self.samples.load(Ordering::Acquire)
    }

    #[inline]
    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }
}

/// Lock-free audio-to-UI EQ magnitude curve snapshot with sequence counter.
pub struct CurveSnapshot {
    bins: [Atom32; SPECTRUM_BINS],
    sequence: AtomicU64,
}

impl CurveSnapshot {
    pub fn new() -> Self {
        Self {
            bins: std::array::from_fn(|_| Atom32::new(0.0)),
            sequence: AtomicU64::new(0),
        }
    }

    #[inline]
    pub fn publish(&self, values: &[f32]) {
        let n = values.len().min(SPECTRUM_BINS);
        for i in 0..n {
            self.bins[i].store(sanitize_db(values[i], 0.0), Ordering::Relaxed);
        }
        self.sequence.fetch_add(1, Ordering::Release);
    }

    #[inline]
    pub fn read_into(&self, out: &mut [f32]) -> u64 {
        let seq = self.sequence.load(Ordering::Acquire);
        let n = out.len().min(SPECTRUM_BINS);
        for i in 0..n {
            out[i] = self.bins[i].load(Ordering::Relaxed);
        }
        seq
    }

    #[inline]
    pub fn sequence(&self) -> u64 {
        self.sequence.load(Ordering::Acquire)
    }
}

impl Default for CurveSnapshot {
    fn default() -> Self {
        Self::new()
    }
}

/// Shared instance identity between `EqPlugin` and `EqEditor`.
pub struct InstanceSharedState {
    id: AtomicU64,
    name: Mutex<String>,
}

impl InstanceSharedState {
    pub fn new(id: u64, name: impl Into<String>) -> Self {
        Self {
            id: AtomicU64::new(id),
            name: Mutex::new(name.into()),
        }
    }

    #[inline]
    pub fn id(&self) -> u64 {
        self.id.load(Ordering::Acquire)
    }

    #[inline]
    pub fn set_id(&self, id: u64) {
        self.id.store(id, Ordering::Release);
    }

    pub fn name(&self) -> String {
        self.name
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_name(&self, name: impl Into<String>) {
        let mut guard = self.name.lock().unwrap_or_else(|e| e.into_inner());
        *guard = name.into();
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CollisionSummary {
    pub count: usize,
    pub worst: [(f64, f32); 3],
    pub worst_len: usize,
}

/// Computes per-bin boost collisions between `own_curve` and `peer_curves`.
///
/// Only bins where both `own_curve` and at least one peer are boosting (`> 0 dB`)
/// are summed into `out_sum` and counted when `sum >= COLLISION_THRESHOLD_DB`.
pub fn compute_collisions(
    freqs: &[f64; PEER_BINS],
    own_curve: &[f32; PEER_BINS],
    peer_curves: &[[f32; PEER_BINS]],
    out_sum: &mut [f32; PEER_BINS],
) -> CollisionSummary {
    let mut summary = CollisionSummary::default();
    for i in 0..PEER_BINS {
        let own_pos = if own_curve[i].is_finite() {
            own_curve[i].max(0.0)
        } else {
            0.0
        };
        let mut peer_pos = 0.0_f32;
        for peer in peer_curves {
            if peer[i].is_finite() && peer[i] > 0.0 {
                peer_pos += peer[i];
            }
        }
        let sum = if own_pos > 0.0 && peer_pos > 0.0 {
            own_pos + peer_pos
        } else {
            0.0
        };
        out_sum[i] = sum;
        if sum >= COLLISION_THRESHOLD_DB {
            summary.count += 1;
            let cand = (freqs[i], sum);
            if summary.worst_len < 3 {
                summary.worst[summary.worst_len] = cand;
                summary.worst_len += 1;
                // Keep descending order
                for j in (1..summary.worst_len).rev() {
                    if summary.worst[j].1 > summary.worst[j - 1].1 {
                        summary.worst.swap(j, j - 1);
                    }
                }
            } else if sum > summary.worst[2].1 {
                summary.worst[2] = cand;
                for j in (1..3).rev() {
                    if summary.worst[j].1 > summary.worst[j - 1].1 {
                        summary.worst.swap(j, j - 1);
                    }
                }
            }
        }
    }
    summary
}

/// Lock-free momentary sidechain audition state shared between editor and audio thread.
pub struct AuditionState {
    band: AtomicU8,
}

impl AuditionState {
    const NONE: u8 = u8::MAX;

    pub fn new() -> Self {
        Self {
            band: AtomicU8::new(Self::NONE),
        }
    }

    #[inline]
    pub fn set_band(&self, band: Option<usize>) {
        let v = match band {
            Some(b) if b < 32 => b as u8,
            _ => Self::NONE,
        };
        self.band.store(v, Ordering::Release);
    }

    #[inline]
    pub fn band(&self) -> Option<usize> {
        let v = self.band.load(Ordering::Acquire);
        if v == Self::NONE { None } else { Some(v as usize) }
    }
}

impl Default for AuditionState {
    fn default() -> Self {
        Self::new()
    }
}

/// Process-wide live spectrum store per instance ID for cross-instance EQ Match.
pub struct PeerExtrasRegistry;

impl PeerExtrasRegistry {
    fn map() -> &'static Mutex<std::collections::HashMap<u64, [f32; SPECTRUM_BINS]>> {
        static MAP: std::sync::OnceLock<Mutex<std::collections::HashMap<u64, [f32; SPECTRUM_BINS]>>> =
            std::sync::OnceLock::new();
        MAP.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
    }

    pub fn publish_spectrum(id: u64, bins: &[f32; SPECTRUM_BINS]) {
        if let Ok(mut guard) = Self::map().lock() {
            guard.insert(id, *bins);
        }
    }

    pub fn read_spectrum(id: u64) -> Option<[f32; SPECTRUM_BINS]> {
        Self::map().lock().ok().and_then(|g| g.get(&id).copied())
    }
}

/// Lock-free momentary Emphasize (+6 dB track audition boost) state.
pub struct EmphasizeState {
    active: AtomicBool,
}

impl EmphasizeState {
    pub fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
        }
    }

    #[inline]
    pub fn set_active(&self, on: bool) {
        self.active.store(on, Ordering::Release);
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }
}

impl Default for EmphasizeState {
    fn default() -> Self {
        Self::new()
    }
}

/// Process-wide EQ copy/paste clipboard supporting single bands and full EQ state.
#[derive(Debug, Clone)]
pub enum EqClipboardPayload {
    SingleBand(Vec<f32>),
    FullEq(Vec<f32>),
}

pub struct EqClipboard;

impl EqClipboard {
    fn slot() -> &'static Mutex<Option<EqClipboardPayload>> {
        static SLOT: std::sync::OnceLock<Mutex<Option<EqClipboardPayload>>> =
            std::sync::OnceLock::new();
        SLOT.get_or_init(|| Mutex::new(None))
    }

    pub fn set(payload: EqClipboardPayload) {
        if let Ok(mut g) = Self::slot().lock() {
            *g = Some(payload);
        }
    }

    pub fn get() -> Option<EqClipboardPayload> {
        Self::slot().lock().ok().and_then(|g| g.clone())
    }
}

/// Process-wide remembered UI & workflow preferences across plugin instances.
#[derive(Debug, Clone, Copy)]
pub struct UiPreferences {
    pub gain_q_default: bool,
    pub preferred_size: (u32, u32),
    pub fullscreen: bool,
    pub auto_adjust_range: bool,
    pub show_param_display: bool,
    pub show_curve_preview: bool,
}

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            gain_q_default: false,
            preferred_size: (1060, 580),
            fullscreen: false,
            auto_adjust_range: false,
            show_param_display: true,
            show_curve_preview: true,
        }
    }
}

impl UiPreferences {
    fn store() -> &'static Mutex<UiPreferences> {
        static PREFS: std::sync::OnceLock<Mutex<UiPreferences>> = std::sync::OnceLock::new();
        PREFS.get_or_init(|| Mutex::new(UiPreferences::default()))
    }

    pub fn get() -> UiPreferences {
        Self::store().lock().map(|g| *g).unwrap_or_default()
    }

    pub fn update(f: impl FnOnce(&mut UiPreferences)) {
        if let Ok(mut g) = Self::store().lock() {
            f(&mut g);
        }
    }
}
