use tauri::image::Image;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MicTrayVisualState {
    LiveIdle,
    Speaking,
    Muted,
    Recovering,
    Stopped,
}

impl MicTrayVisualState {
    pub fn tooltip(self) -> &'static str {
        match self {
            Self::Speaking => "Streamer Kit — Mic Live (Speaking)",
            Self::LiveIdle => "Streamer Kit — Mic Live (Ready)",
            Self::Muted => "Streamer Kit — Mic MUTED (Alt+M)",
            Self::Recovering => "Streamer Kit — Mic Reconnecting...",
            Self::Stopped => "Streamer Kit — AI Mic Stopped",
        }
    }
}

/// Pre-rendered RGBA icon buffers for every live mic state so switching the
/// tray / taskbar icon on speech transitions does zero rasterization work.
pub struct MicTrayIconSet {
    size: u32,
    live_idle: Vec<u8>,
    speaking: Vec<u8>,
    muted: Vec<u8>,
    recovering: Vec<u8>,
    stopped: Vec<u8>,
}

impl MicTrayIconSet {
    pub fn new(size: u32) -> Self {
        let size = size.max(16);
        Self {
            size,
            live_idle: render_mic_icon_rgba(MicTrayVisualState::LiveIdle, size),
            speaking: render_mic_icon_rgba(MicTrayVisualState::Speaking, size),
            muted: render_mic_icon_rgba(MicTrayVisualState::Muted, size),
            recovering: render_mic_icon_rgba(MicTrayVisualState::Recovering, size),
            stopped: render_mic_icon_rgba(MicTrayVisualState::Stopped, size),
        }
    }

    pub fn rgba_for(&self, state: MicTrayVisualState) -> &[u8] {
        match state {
            MicTrayVisualState::LiveIdle => &self.live_idle,
            MicTrayVisualState::Speaking => &self.speaking,
            MicTrayVisualState::Muted => &self.muted,
            MicTrayVisualState::Recovering => &self.recovering,
            MicTrayVisualState::Stopped => &self.stopped,
        }
    }

    pub fn icon_owned(&self, state: MicTrayVisualState) -> Image<'static> {
        Image::new_owned(self.rgba_for(state).to_vec(), self.size, self.size)
    }
}

#[inline]
fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let denom = (e1 - e0).max(1e-6);
    let t = clamp01((x - e0) / denom);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = (bax * bax + bay * bay).max(1e-9);
    let h = clamp01((pax * bax + pay * bay) / denom);
    (pax - bax * h).hypot(pay - bay * h)
}

#[inline]
fn sd_arc_bottom(px: f32, py: f32, cx: f32, cy: f32, r: f32, thickness: f32) -> f32 {
    let dx = (px - cx).abs();
    let dy = py - cy;
    if dy >= 0.0 {
        (dx.hypot(dy) - r).abs() - thickness * 0.5
    } else {
        sd_segment(dx, dy, r, 0.0, r, -0.05) - thickness * 0.5
    }
}

fn sample_mic_icon(
    nx: f32,
    ny: f32,
    px_edge: f32,
    state: MicTrayVisualState,
) -> (f32, f32, f32, f32) {
    let r = nx.hypot(ny);
    let outer_r = 0.95_f32;
    let outer_a = 1.0 - smoothstep(outer_r - px_edge, outer_r + px_edge * 0.5, r);
    if outer_a <= 0.001 {
        return (0.0, 0.0, 0.0, 0.0);
    }

    let grad_t = clamp01((nx * 0.65 + ny * 0.65 + 1.0) * 0.5);
    let bg_t = clamp01((ny + 0.85) / 1.7);

    let (ring_inner, ring_c0, ring_c1, bg_c0, bg_c1, mic_col) = match state {
        MicTrayVisualState::LiveIdle => (
            0.76_f32,
            (99.0_f32, 102.0_f32, 241.0_f32),
            (34.0_f32, 211.0_f32, 238.0_f32),
            (24.0_f32, 32.0_f32, 52.0_f32),
            (11.0_f32, 16.0_f32, 29.0_f32),
            (248.0_f32, 250.0_f32, 252.0_f32),
        ),
        MicTrayVisualState::Speaking => (
            0.69_f32,
            (34.0_f32, 197.0_f32, 94.0_f32),
            (74.0_f32, 222.0_f32, 128.0_f32),
            (14.0_f32, 48.0_f32, 30.0_f32),
            (7.0_f32, 27.0_f32, 18.0_f32),
            (255.0_f32, 255.0_f32, 255.0_f32),
        ),
        MicTrayVisualState::Muted => (
            0.73_f32,
            (220.0_f32, 38.0_f32, 38.0_f32),
            (248.0_f32, 113.0_f32, 113.0_f32),
            (46.0_f32, 15.0_f32, 22.0_f32),
            (26.0_f32, 9.0_f32, 14.0_f32),
            (212.0_f32, 212.0_f32, 220.0_f32),
        ),
        MicTrayVisualState::Recovering => (
            0.75_f32,
            (217.0_f32, 119.0_f32, 6.0_f32),
            (251.0_f32, 191.0_f32, 36.0_f32),
            (38.0_f32, 28.0_f32, 14.0_f32),
            (20.0_f32, 16.0_f32, 10.0_f32),
            (250.0_f32, 250.0_f32, 252.0_f32),
        ),
        MicTrayVisualState::Stopped => (
            0.77_f32,
            (71.0_f32, 85.0_f32, 105.0_f32),
            (100.0_f32, 116.0_f32, 139.0_f32),
            (22.0_f32, 27.0_f32, 38.0_f32),
            (13.0_f32, 17.0_f32, 26.0_f32),
            (148.0_f32, 163.0_f32, 184.0_f32),
        ),
    };

    let ring_r = lerp(ring_c0.0, ring_c1.0, grad_t) / 255.0;
    let ring_g = lerp(ring_c0.1, ring_c1.1, grad_t) / 255.0;
    let ring_b = lerp(ring_c0.2, ring_c1.2, grad_t) / 255.0;

    let bg_r = lerp(bg_c0.0, bg_c1.0, bg_t) / 255.0;
    let bg_g = lerp(bg_c0.1, bg_c1.1, bg_t) / 255.0;
    let bg_b = lerp(bg_c0.2, bg_c1.2, bg_t) / 255.0;

    let ring_mask = smoothstep(ring_inner - px_edge, ring_inner + px_edge, r);
    let mut cr = lerp(bg_r, ring_r, ring_mask);
    let mut cg = lerp(bg_g, ring_g, ring_mask);
    let mut cb = lerp(bg_b, ring_b, ring_mask);

    // Studio microphone silhouette
    let d_capsule = sd_segment(nx, ny, 0.0, -0.34, 0.0, 0.03) - 0.21;
    let d_cradle = sd_arc_bottom(nx, ny, 0.0, 0.02, 0.36, 0.095);
    let d_stem = sd_segment(nx, ny, 0.0, 0.37, 0.0, 0.57) - 0.048;
    let d_base = sd_segment(nx, ny, -0.22, 0.57, 0.22, 0.57) - 0.048;
    let d_mic = d_capsule.min(d_cradle).min(d_stem).min(d_base);
    let mic_mask = 1.0 - smoothstep(-px_edge, px_edge, d_mic);

    cr = lerp(cr, mic_col.0 / 255.0, mic_mask);
    cg = lerp(cg, mic_col.1 / 255.0, mic_mask);
    cb = lerp(cb, mic_col.2 / 255.0, mic_mask);

    // Muted state: crisp diagonal red slash with dark contrast halo
    if state == MicTrayVisualState::Muted {
        let d_slash_halo = sd_segment(nx, ny, -0.56, -0.56, 0.56, 0.56) - 0.145;
        let halo_mask = 1.0 - smoothstep(-px_edge, px_edge, d_slash_halo);
        cr = lerp(cr, 26.0 / 255.0, halo_mask * 0.92);
        cg = lerp(cg, 9.0 / 255.0, halo_mask * 0.92);
        cb = lerp(cb, 14.0 / 255.0, halo_mask * 0.92);

        let d_slash = sd_segment(nx, ny, -0.56, -0.56, 0.56, 0.56) - 0.085;
        let slash_mask = 1.0 - smoothstep(-px_edge, px_edge, d_slash);
        cr = lerp(cr, 248.0 / 255.0, slash_mask);
        cg = lerp(cg, 82.0 / 255.0, slash_mask);
        cb = lerp(cb, 82.0 / 255.0, slash_mask);
    }

    // Speaking state: bright Discord-style green active badge dot in bottom-right
    if state == MicTrayVisualState::Speaking {
        let dot_d = (nx - 0.58).hypot(ny - 0.58);
        let dot_halo = 1.0 - smoothstep(0.28 - px_edge, 0.28 + px_edge, dot_d);
        cr = lerp(cr, 7.0 / 255.0, dot_halo * 0.9);
        cg = lerp(cg, 27.0 / 255.0, dot_halo * 0.9);
        cb = lerp(cb, 18.0 / 255.0, dot_halo * 0.9);

        let dot_fill = 1.0 - smoothstep(0.20 - px_edge, 0.20 + px_edge, dot_d);
        cr = lerp(cr, 74.0 / 255.0, dot_fill);
        cg = lerp(cg, 242.0 / 255.0, dot_fill);
        cb = lerp(cb, 134.0 / 255.0, dot_fill);
    }

    (cr, cg, cb, outer_a)
}

pub fn render_mic_icon_rgba(state: MicTrayVisualState, size: u32) -> Vec<u8> {
    let dim = size.max(16) as usize;
    let supersample = 4usize;
    let inv_ss = 1.0_f32 / ((supersample * supersample) as f32);
    let px_edge = 1.6_f32 / (dim as f32);
    let mut buf = vec![0u8; dim * dim * 4];

    for y in 0..dim {
        for x in 0..dim {
            let mut ar = 0.0_f32;
            let mut ag = 0.0_f32;
            let mut ab = 0.0_f32;
            let mut aa = 0.0_f32;

            for sy in 0..supersample {
                let ny = (((y as f32) + ((sy as f32) + 0.5) / (supersample as f32)) / (dim as f32))
                    * 2.0
                    - 1.0;
                for sx in 0..supersample {
                    let nx = (((x as f32) + ((sx as f32) + 0.5) / (supersample as f32))
                        / (dim as f32))
                        * 2.0
                        - 1.0;
                    let (r, g, b, a) = sample_mic_icon(nx, ny, px_edge, state);
                    ar += r * a;
                    ag += g * a;
                    ab += b * a;
                    aa += a;
                }
            }

            let alpha = clamp01(aa * inv_ss);
            let (r, g, b) = if alpha > 1e-5 {
                (
                    clamp01((ar * inv_ss) / alpha),
                    clamp01((ag * inv_ss) / alpha),
                    clamp01((ab * inv_ss) / alpha),
                )
            } else {
                (0.0, 0.0, 0.0)
            };

            let idx = (y * dim + x) * 4;
            buf[idx] = (r * 255.0).round() as u8;
            buf[idx + 1] = (g * 255.0).round() as u8;
            buf[idx + 2] = (b * 255.0).round() as u8;
            buf[idx + 3] = (alpha * 255.0).round() as u8;
        }
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_distinct_valid_rgba_icons_for_all_mic_states() {
        let set = MicTrayIconSet::new(32);
        let expected_len = 32 * 32 * 4;
        assert_eq!(set.rgba_for(MicTrayVisualState::LiveIdle).len(), expected_len);
        assert_eq!(set.rgba_for(MicTrayVisualState::Speaking).len(), expected_len);
        assert_eq!(set.rgba_for(MicTrayVisualState::Muted).len(), expected_len);
        assert_eq!(set.rgba_for(MicTrayVisualState::Recovering).len(), expected_len);
        assert_eq!(set.rgba_for(MicTrayVisualState::Stopped).len(), expected_len);

        assert_ne!(
            set.rgba_for(MicTrayVisualState::LiveIdle),
            set.rgba_for(MicTrayVisualState::Speaking)
        );
        assert_ne!(
            set.rgba_for(MicTrayVisualState::LiveIdle),
            set.rgba_for(MicTrayVisualState::Muted)
        );
        assert_ne!(
            set.rgba_for(MicTrayVisualState::Speaking),
            set.rgba_for(MicTrayVisualState::Stopped)
        );
    }
}
