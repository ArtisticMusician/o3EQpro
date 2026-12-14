use std::sync::{Arc, OnceLock};

use o3crust::imgui::draw_list::ImageData;
use o3crust::svg::raster::Color;

use super::theme::{BAND_COLORS, channel_color};

pub struct ProQSprites {
    pub canvas_bg: Arc<ImageData>,
    pub top_bar_fade: Arc<ImageData>,
    pub brand_wing: Arc<ImageData>,
    pub bottom_console: Arc<ImageData>,
    pub hud_compact: Arc<ImageData>,
    pub hud_dynamic: Arc<ImageData>,
    pub output_dome: Arc<ImageData>,
    pub knob_hero: Arc<ImageData>,
    pub knob_med: Arc<ImageData>,
    pub knob_small: Arc<ImageData>,
    pub node_spheres: [Arc<ImageData>; 8],
    pub channel_spheres: [Arc<ImageData>; 6],
    pub node_selected_ring: Arc<ImageData>,
    pub piano_black_key: Arc<ImageData>,
    pub piano_white_key: Arc<ImageData>,
    pub note_badge: Arc<ImageData>,
    pub sc_mist: Arc<ImageData>,
}

static SPRITES: OnceLock<ProQSprites> = OnceLock::new();

pub fn sprites() -> &'static ProQSprites {
    SPRITES.get_or_init(ProQSprites::bake)
}

#[inline]
fn argb(r: f32, g: f32, b: f32, a: f32) -> u32 {
    let aa = (a.clamp(0.0, 1.0) * 255.0).round() as u32;
    let rr = (r.clamp(0.0, 1.0) * 255.0).round() as u32;
    let gg = (g.clamp(0.0, 1.0) * 255.0).round() as u32;
    let bb = (b.clamp(0.0, 1.0) * 255.0).round() as u32;
    (aa << 24) | (rr << 16) | (gg << 8) | bb
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn make_image(w: u32, h: u32, pixels: Vec<u32>) -> Arc<ImageData> {
    Arc::new(ImageData::new(w, h, pixels).expect("sprite dimensions match pixels"))
}

fn bake_canvas_bg() -> Arc<ImageData> {
    let (w, h) = (32u32, 256u32);
    let mut px = vec![0u32; (w * h) as usize];
    for y in 0..h {
        let v = y as f32 / (h - 1) as f32;
        let mid = (-((v - 0.42) * 2.1).powi(2)).exp();
        let r = lerp(20.0 / 255.0, 26.0 / 255.0, mid);
        let g = lerp(19.0 / 255.0, 25.0 / 255.0, mid);
        let b = lerp(24.0 / 255.0, 33.0 / 255.0, mid);
        let c = argb(r, g, b, 1.0);
        for x in 0..w {
            px[(y * w + x) as usize] = c;
        }
    }
    make_image(w, h, px)
}

fn bake_top_bar_fade() -> Arc<ImageData> {
    let (w, h) = (16u32, 48u32);
    let mut px = vec![0u32; (w * h) as usize];
    for y in 0..h {
        let v = y as f32 / (h - 1) as f32;
        let a = 0.44 * (1.0 - smoothstep(0.0, 1.0, v));
        let c = argb(10.0 / 255.0, 9.0 / 255.0, 15.0 / 255.0, a);
        for x in 0..w {
            px[(y * w + x) as usize] = c;
        }
    }
    make_image(w, h, px)
}

fn bake_brand_wing() -> Arc<ImageData> {
    let (w, h) = (260u32, 42u32);
    let mut px = vec![0u32; (w * h) as usize];
    for y in 0..h {
        let fy = y as f32;
        for x in 0..w {
            let fx = x as f32;
            let dist_center = ((fx - w as f32 * 0.5).abs() / (w as f32 * 0.5)).clamp(0.0, 1.0);
            let wing_drop = if dist_center < 0.64 {
                34.0
            } else {
                let t = (dist_center - 0.64) / 0.36;
                34.0 * (1.0 - smoothstep(0.0, 1.0, t))
            };
            let sd = fy - wing_drop;
            let fill_a = 1.0 - smoothstep(-1.0, 0.8, sd);
            let shadow_a = (1.0 - smoothstep(0.0, 6.0, sd)).max(0.0) * 0.46;

            if fill_a > 0.002 {
                let v = (fy / wing_drop.max(1.0)).clamp(0.0, 1.0);
                let r = lerp(52.0 / 255.0, 24.0 / 255.0, v);
                let g = lerp(51.0 / 255.0, 23.0 / 255.0, v);
                let b = lerp(66.0 / 255.0, 31.0 / 255.0, v);
                let rim = smoothstep(-1.8, -0.3, sd) * (1.0 - smoothstep(-0.3, 0.7, sd));
                px[(y * w + x) as usize] =
                    argb(r + rim * 0.20, g + rim * 0.20, b + rim * 0.24, fill_a);
            } else if shadow_a > 0.002 {
                px[(y * w + x) as usize] = argb(0.0, 0.0, 0.0, shadow_a);
            }
        }
    }
    make_image(w, h, px)
}

fn bake_bottom_console() -> Arc<ImageData> {
    let (w, h) = (800u32, 32u32);
    let mut px = vec![0u32; (w * h) as usize];
    let cx = w as f32 * 0.5;
    for y in 0..h {
        let fy = y as f32;
        for x in 0..w {
            let fx = x as f32;
            let edge_dist = fx.min(w as f32 - 1.0 - fx);
            let shoulder_y = if edge_dist < 24.0 {
                let t = 1.0 - edge_dist / 24.0;
                6.0 + smoothstep(0.0, 1.0, t) * 24.0
            } else {
                6.0
            };
            // Bold raised central trapezoid island with crisp diagonal bevel rim
            let dc = (fx - cx).abs();
            let cradle_lift = if dc < 54.0 {
                4.0
            } else if dc < 76.0 {
                4.0 * (1.0 - ((dc - 54.0) / 22.0))
            } else {
                0.0
            };
            let top_y = shoulder_y - cradle_lift;
            let sd = top_y - fy;
            let fill_a = 1.0 - smoothstep(-0.8, 0.8, sd);
            let shadow_a = (1.0 - smoothstep(0.0, 4.5, sd)).max(0.0) * 0.40;

            if fill_a > 0.002 {
                let v = ((fy - top_y) / (h as f32 - top_y).max(1.0)).clamp(0.0, 1.0);
                let r = lerp(44.0 / 255.0, 21.0 / 255.0, v);
                let g = lerp(43.0 / 255.0, 20.0 / 255.0, v);
                let b = lerp(56.0 / 255.0, 28.0 / 255.0, v);
                let rim = smoothstep(-1.4, -0.2, sd) * (1.0 - smoothstep(-0.2, 0.6, sd));
                let tab_hi = if dc < 76.0 { 1.38 } else { 1.0 };
                px[(y * w + x) as usize] =
                    argb(r + rim * 0.16 * tab_hi, g + rim * 0.16 * tab_hi, b + rim * 0.21 * tab_hi, fill_a);
            } else if shadow_a > 0.002 {
                px[(y * w + x) as usize] = argb(0.0, 0.0, 0.0, shadow_a);
            }
        }
    }
    make_image(w, h, px)
}

#[inline]
fn hud_sdf(fx: f32, fy: f32, w: f32, h: f32, dome_cx: f32, dome_sigma: f32) -> (f32, f32) {
    let pad = 12.0_f32;
    let body_w = w - pad * 2.0;
    let body_bottom = h - 15.0;
    let corner_r = 12.0_f32;

    let dx_dome = (fx - dome_cx) / dome_sigma;
    let gauss = (-dx_dome * dx_dome).exp();
    let dome_lift = 18.0 * gauss;
    let belly_drop = 4.5 * gauss;
    let top_y = 28.0 - dome_lift;
    let bot_y = body_bottom + belly_drop;

    let lx = pad - fx;
    let rx = fx - (pad + body_w);
    let hx = lx.max(rx).max(0.0);
    let vy_top = (top_y - fy).max(0.0);
    let vy_bot = (fy - bot_y).max(0.0);

    let sd = if fx < pad + corner_r && fy < top_y + corner_r {
        ((fx - (pad + corner_r)).powi(2) + (fy - (top_y + corner_r)).powi(2)).sqrt() - corner_r
    } else if fx > pad + body_w - corner_r && fy < top_y + corner_r {
        ((fx - (pad + body_w - corner_r)).powi(2) + (fy - (top_y + corner_r)).powi(2)).sqrt()
            - corner_r
    } else if fx < pad + corner_r && fy > bot_y - corner_r {
        ((fx - (pad + corner_r)).powi(2) + (fy - (bot_y - corner_r)).powi(2)).sqrt()
            - corner_r
    } else if fx > pad + body_w - corner_r && fy > bot_y - corner_r {
        ((fx - (pad + body_w - corner_r)).powi(2) + (fy - (bot_y - corner_r)).powi(2))
            .sqrt()
            - corner_r
    } else if hx > 0.0 || vy_top > 0.0 || vy_bot > 0.0 {
        (hx * hx + vy_top * vy_top + vy_bot * vy_bot).sqrt()
    } else {
        // Strictly negative inside
        let d_left = pad - fx;
        let d_right = fx - (pad + body_w);
        let d_top = top_y - fy;
        let d_bot = fy - bot_y;
        d_left.max(d_right).max(d_top).max(d_bot)
    };
    (sd, top_y)
}

fn bake_curved_hud(w: u32, h: u32, dome_center_x: f32, dome_sigma: f32) -> Arc<ImageData> {
    let mut px = vec![0u32; (w * h) as usize];
    let wf = w as f32;
    let hf = h as f32;
    let body_bottom = hf - 15.0;

    for y in 0..h {
        let fy = y as f32;
        for x in 0..w {
            let fx = x as f32;
            let (sd, top_y) = hud_sdf(fx, fy, wf, hf, dome_center_x, dome_sigma);
            let fill_a = 1.0 - smoothstep(-0.9, 0.9, sd);

            if fill_a > 0.002 {
                let v = ((fy - top_y) / (body_bottom - top_y).max(1.0)).clamp(0.0, 1.0);
                let dx_apex = (fx - dome_center_x) / (dome_sigma * 0.8);
                let apex_glow = (-dx_apex * dx_apex - ((fy - top_y) / 36.0).powi(2)).exp() * 0.045;
                let r = lerp(54.0 / 255.0, 24.0 / 255.0, v) + apex_glow;
                let g = lerp(53.0 / 255.0, 23.0 / 255.0, v) + apex_glow;
                let b = lerp(70.0 / 255.0, 32.0 / 255.0, v) + apex_glow * 1.3;
                let rim = smoothstep(-2.0, -0.2, sd) * (1.0 - smoothstep(-0.2, 0.8, sd));
                let top_boost = if fy < top_y + 3.0 { 1.45 } else { 0.7 };
                let spec = rim * 0.15 * top_boost;
                px[(y * w + x) as usize] =
                    argb(r + spec, g + spec, b + spec * 1.15, fill_a * 0.96);
            } else {
                let (sh_sd, _) = hud_sdf(fx, fy - 3.5, wf, hf, dome_center_x, dome_sigma);
                if sh_sd > 0.0 {
                    let sh_a = (1.0 - smoothstep(0.0, 9.5, sh_sd)) * 0.46;
                    if sh_a > 0.002 {
                        px[(y * w + x) as usize] = argb(0.0, 0.0, 0.0, sh_a);
                    }
                }
            }
        }
    }
    make_image(w, h, px)
}

fn bake_output_dome() -> Arc<ImageData> {
    let (w, h) = (84u32, 118u32);
    let mut px = vec![0u32; (w * h) as usize];
    let cx = w as f32 * 0.5;
    let dome_cy = 38.0_f32;
    let dome_r = 35.0_f32;
    let box_half_w = 36.0_f32;
    let box_bottom = h as f32 - 2.0; // Flush into bottom bar

    for y in 0..h {
        let fy = y as f32;
        for x in 0..w {
            let fx = x as f32;
            let dx = (fx - cx).abs();
            let d_circle = ((fx - cx).powi(2) + (fy - dome_cy).powi(2)).sqrt() - dome_r;
            let d_box = if fy < dome_cy + 10.0 {
                100.0
            } else {
                let hx = (dx - box_half_w).max(0.0);
                let vy = (fy - box_bottom).max(0.0);
                if hx > 0.0 || vy > 0.0 {
                    (hx * hx + vy * vy).sqrt()
                } else {
                    (dx - box_half_w).max(fy - box_bottom)
                }
            };
            let k = 8.0_f32;
            let h_s = (0.5 + 0.5 * (d_box - d_circle) / k).clamp(0.0, 1.0);
            let sd = lerp(d_box, d_circle, h_s) - k * h_s * (1.0 - h_s);

            let fill_a = 1.0 - smoothstep(-0.9, 0.9, sd);
            let shadow_a = if sd > 0.0 && fy < box_bottom {
                (1.0 - smoothstep(0.0, 7.0, sd)).max(0.0) * 0.42
            } else {
                0.0
            };

            if fill_a > 0.002 {
                let v = ((fy - 6.0) / (box_bottom - 6.0)).clamp(0.0, 1.0);
                let r = lerp(45.0 / 255.0, 22.0 / 255.0, v);
                let g = lerp(44.0 / 255.0, 21.0 / 255.0, v);
                let b = lerp(58.0 / 255.0, 29.0 / 255.0, v);
                let rim = smoothstep(-2.0, -0.3, sd) * (1.0 - smoothstep(-0.3, 0.8, sd));
                px[(y * w + x) as usize] =
                    argb(r + rim * 0.14, g + rim * 0.14, b + rim * 0.17, fill_a * 0.96);
            } else if shadow_a > 0.002 {
                px[(y * w + x) as usize] = argb(0.0, 0.0, 0.0, shadow_a);
            }
        }
    }
    make_image(w, h, px)
}

fn bake_knob_dial(size: u32) -> Arc<ImageData> {
    let mut px = vec![0u32; (size * size) as usize];
    let c = (size as f32 - 1.0) * 0.5;
    let outer_r = size as f32 * 0.47;
    let cap_r = outer_r * 0.93;

    for y in 0..size {
        let fy = y as f32 - c;
        for x in 0..size {
            let fx = x as f32 - c;
            let dist = (fx * fx + fy * fy).sqrt();
            let ny = (fy / outer_r).clamp(-1.0, 1.0);
            if dist > outer_r + 2.0 {
                continue;
            }
            let socket_a = 1.0 - smoothstep(outer_r - 0.8, outer_r + 1.4, dist);
            let cap_a = 1.0 - smoothstep(cap_r - 0.9, cap_r + 0.7, dist);

            if cap_a > 0.01 {
                let bevel = smoothstep(cap_r - 1.6, cap_r, dist);
                let dish = 1.0 - bevel;
                let top_lit = (1.0 - ny) * 0.5;
                // Smooth satin graphite dish + crisp narrow machined metallic rim bevel
                let base_v = lerp(0.135, 0.215, top_lit) * dish + lerp(0.17, 0.40, top_lit) * bevel;
                let bounce = (-((fx / cap_r).powi(2) + ((fy + cap_r * 0.25) / cap_r).powi(2)) * 2.4)
                    .exp()
                    * 0.035;
                let r = base_v + bounce;
                let g = base_v + bounce;
                let b = (base_v + bounce) * 1.13;
                px[(y * size + x) as usize] = argb(r, g, b, socket_a);
            } else if socket_a > 0.002 {
                px[(y * size + x) as usize] = argb(0.03, 0.03, 0.045, socket_a * 0.88);
            }
        }
    }
    make_image(size, size, px)
}

fn bake_node_sphere(col: Color) -> Arc<ImageData> {
    let size = 36u32;
    let mut px = vec![0u32; (size * size) as usize];
    let c = (size as f32 - 1.0) * 0.5;
    let r_sphere = 9.4_f32;
    let cr = col.r as f32 / 255.0;
    let cg = col.g as f32 / 255.0;
    let cb = col.b as f32 / 255.0;

    for y in 0..size {
        let fy = y as f32 - c;
        for x in 0..size {
            let fx = x as f32 - c;
            let dist = (fx * fx + fy * fy).sqrt();
            let sphere_a = 1.0 - smoothstep(r_sphere - 0.65, r_sphere + 0.55, dist);
            let halo_a = (1.0 - smoothstep(r_sphere - 0.8, r_sphere + 4.2, dist)) * 0.28;

            if sphere_a > 0.002 {
                let nx = fx / r_sphere;
                let ny = fy / r_sphere;
                let light = (0.70 - 0.26 * ny - 0.14 * nx).clamp(0.40, 1.18);
                let spec_dx = fx + r_sphere * 0.28;
                let spec_dy = fy + r_sphere * 0.32;
                let spec = (-(spec_dx * spec_dx + spec_dy * spec_dy) / (r_sphere * 0.22).powi(2))
                    .exp()
                    * 0.68;
                let rim = smoothstep(r_sphere - 1.6, r_sphere, dist) * 0.26;
                px[(y * size + x) as usize] =
                    argb(cr * light + spec + rim, cg * light + spec + rim, cb * light + spec + rim, sphere_a);
            } else if halo_a > 0.002 {
                px[(y * size + x) as usize] = argb(cr, cg, cb, halo_a);
            }
        }
    }
    make_image(size, size, px)
}

fn bake_node_selected_ring() -> Arc<ImageData> {
    let size = 44u32;
    let mut px = vec![0u32; (size * size) as usize];
    let c = (size as f32 - 1.0) * 0.5;
    let r_ring = 14.2_f32;
    for y in 0..size {
        let fy = y as f32 - c;
        for x in 0..size {
            let fx = x as f32 - c;
            let dist = (fx * fx + fy * fy).sqrt();
            let d = (dist - r_ring).abs();
            let a = (1.0 - smoothstep(0.6, 1.9, d)) * 0.92;
            if a > 0.002 {
                px[(y * size + x) as usize] = argb(0.95, 0.96, 1.0, a);
            }
        }
    }
    make_image(size, size, px)
}

fn bake_piano_black_key() -> Arc<ImageData> {
    let (w, h) = (16u32, 64u32);
    let mut px = vec![0u32; (w * h) as usize];
    for y in 0..h {
        let v = y as f32 / (h - 1) as f32;
        let top_fade = smoothstep(0.0, 0.26, v);
        for x in 0..w {
            let edge_x = (x as f32).min((w - 1 - x) as f32);
            let corner_cut = if y > h - 3 && edge_x < 1.5 { 0.0 } else { 1.0 };
            let r = lerp(96.0 / 255.0, 52.0 / 255.0, v);
            let g = lerp(98.0 / 255.0, 52.0 / 255.0, v);
            let b = lerp(114.0 / 255.0, 62.0 / 255.0, v);
            let border = if edge_x < 0.6 { -0.05 } else { 0.0 };
            px[(y * w + x) as usize] =
                argb(r + border, g + border, b + border, 0.84 * top_fade * corner_cut);
        }
    }
    make_image(w, h, px)
}

fn bake_piano_white_key() -> Arc<ImageData> {
    let (w, h) = (16u32, 76u32);
    let mut px = vec![0u32; (w * h) as usize];
    for y in 0..h {
        let v = y as f32 / (h - 1) as f32;
        let top_fade = smoothstep(0.0, 0.28, v);
        let r = lerp(24.0 / 255.0, 14.0 / 255.0, v);
        let g = lerp(23.0 / 255.0, 14.0 / 255.0, v);
        let b = lerp(32.0 / 255.0, 20.0 / 255.0, v);
        let c = argb(r, g, b, 0.65 * top_fade);
        for x in 0..w {
            px[(y * w + x) as usize] = c;
        }
    }
    make_image(w, h, px)
}

fn bake_note_badge() -> Arc<ImageData> {
    let (w, h) = (34u32, 18u32);
    let mut px = vec![0u32; (w * h) as usize];
    let r = 4.0_f32;
    for y in 0..h {
        let fy = y as f32;
        for x in 0..w {
            let fx = x as f32;
            let dx = (fx - r).min(w as f32 - 1.0 - r - fx).min(0.0).abs();
            let dy = (fy - r).min(h as f32 - 2.0 - r - fy).min(0.0).abs();
            let dist = if fx < r && fy < r {
                ((r - fx).powi(2) + (r - fy).powi(2)).sqrt() - r
            } else if fx > w as f32 - 1.0 - r && fy < r {
                ((fx - (w as f32 - 1.0 - r)).powi(2) + (r - fy).powi(2)).sqrt() - r
            } else if fx < r && fy > h as f32 - 2.0 - r {
                ((r - fx).powi(2) + (fy - (h as f32 - 2.0 - r)).powi(2)).sqrt() - r
            } else if fx > w as f32 - 1.0 - r && fy > h as f32 - 2.0 - r {
                ((fx - (w as f32 - 1.0 - r)).powi(2) + (fy - (h as f32 - 2.0 - r)).powi(2)).sqrt() - r
            } else {
                let _ = (dx, dy);
                (1.0 - fx).max(fx - (w as f32 - 2.0)).max(1.0 - fy).max(fy - (h as f32 - 3.0))
            };
            let a = 1.0 - smoothstep(-0.8, 0.8, dist);
            if a > 0.002 {
                let v = (fy / (h as f32 - 2.0)).clamp(0.0, 1.0);
                let top_hi = if fy <= 2.2 { 0.10 } else { 0.0 };
                let lum = lerp(0.84, 0.64, v) + top_hi;
                px[(y * w + x) as usize] = argb(lum, lum, lum + 0.03, a);
            }
        }
    }
    make_image(w, h, px)
}

fn bake_sc_mist() -> Arc<ImageData> {
    let (w, h) = (64u32, 104u32);
    let mut px = vec![0u32; (w * h) as usize];
    for y in 0..h {
        let v = y as f32 / (h - 1) as f32;
        let vert_a = v.powf(1.8) * 0.16;
        for x in 0..w {
            let u = (x as f32 / (w - 1) as f32 - 0.5).abs() * 2.0;
            let horiz_a = 1.0 - smoothstep(0.88, 1.0, u);
            let a = vert_a * horiz_a;
            if a > 0.002 {
                px[(y * w + x) as usize] = argb(0.45, 0.86, 0.98, a);
            }
        }
    }
    make_image(w, h, px)
}

impl ProQSprites {
    fn bake() -> Self {
        Self {
            canvas_bg: bake_canvas_bg(),
            top_bar_fade: bake_top_bar_fade(),
            brand_wing: bake_brand_wing(),
            bottom_console: bake_bottom_console(),
            hud_compact: bake_curved_hud(420, 146, 210.0, 92.0),
            hud_dynamic: bake_curved_hud(540, 152, 200.0, 104.0),
            output_dome: bake_output_dome(),
            knob_hero: bake_knob_dial(120),
            knob_med: bake_knob_dial(88),
            knob_small: bake_knob_dial(56),
            node_spheres: std::array::from_fn(|i| bake_node_sphere(BAND_COLORS[i])),
            channel_spheres: std::array::from_fn(|i| bake_node_sphere(channel_color(i))),
            node_selected_ring: bake_node_selected_ring(),
            piano_black_key: bake_piano_black_key(),
            piano_white_key: bake_piano_white_key(),
            note_badge: bake_note_badge(),
            sc_mist: bake_sc_mist(),
        }
    }
}
