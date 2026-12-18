//! Clean-room encoder for the L2HC V2 high-rate subset (work in progress).
//!
//! Currently supports 48 kHz stereo with 10 ms frames; support for additional sample rates is planned.
//!
//! Pass normalized, interleaved stereo PCM ([`SAMPLES`] per channel) to
//! [`Encoder::encode`] at one of the four A2DP CIE standard profiles (320, 528,
//! 640 or 960 kbps), or to [`Encoder::encode_bytes`] for any frame size in
//! [`MIN_BYTES`]`..=`[`MAX_BYTES`], including standard sizes (for example, 880 B
//! corresponds to 704 kbps).
//! Both return the number of bytes written. Reuse the encoder across frames and
//! call [`Encoder::reset`] between streams.
//!
//! Active bands follow the frame size: 120..=400 B code six groups (about
//! 12.8 kHz), 401..=1199 B seven (about 17.6 kHz) and 1200 B all eight.
//!
//! Playback has been verified on a single tested L2HC V2 sink at 320, 528, 640,
//! 704 and 960 kbps, and at frame sizes down to 120 B; other devices remain
//! unverified.
//!
//! ```
//! use open_l2hc::{Encoder, MAX_BYTES, SAMPLES};
//!
//! let mut enc = Encoder::new();
//! let pcm = [0.0_f32; 2 * SAMPLES];
//! let mut out = [0_u8; MAX_BYTES];
//! let n = enc.encode(&pcm, 640, &mut out)?;
//! assert_eq!(n, 800);
//! let m = enc.encode_bytes(&pcm, 880, &mut out)?;
//! assert_eq!(m, 880);
//! # Ok::<(), open_l2hc::Error>(())
//! ```
#![forbid(unsafe_code)]

use std::f64::consts::PI;

/// Samples per channel in one 10 ms frame at 48 kHz.
pub const SAMPLES: usize = 480;
/// Smallest frame accepted by [`Encoder::encode_bytes`]. This is the lower bound
/// observed on one tested sink in the 48 kHz / 10 ms high-rate mode (120 B played,
/// 119 B was silent); other sinks may need larger frames.
pub const MIN_BYTES: usize = 120;
/// Largest frame accepted by [`Encoder::encode_bytes`] (1200 B, 960 kbps).
pub const MAX_BYTES: usize = 1200;
const N: usize = SAMPLES;
const HEADER: usize = 21 + 2 * (32 * 5 + 6);
// Index 4. Share one exponent per four adjacent bands. Only the aggregate
// bin boundaries matter in this subset (no fractional gain or tuple codes).
const EDGES: [usize; 9] = [0, 6, 26, 62, 112, 176, 256, 352, N];
const GROUP_WEIGHT: [f64; 8] = [0.75, 1.0, 1.4, 1.4, 0.8, 0.45, 0.2, 0.06];

/// Reasons an encode call can fail.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// `kbps` is not one of the four standard profiles.
    Bitrate,
    /// `bytes` is outside [`MIN_BYTES`]`..=`[`MAX_BYTES`].
    FrameSize,
    /// `input` is not `2 * SAMPLES` finite samples.
    Input,
    /// `out` is shorter than the requested frame size.
    Output,
    /// The frame does not fit the bit budget.
    Budget,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Bitrate => {
                f.write_str("unsupported bitrate; expected 320, 528, 640, or 960 kbps")
            }
            Error::FrameSize => write!(
                f,
                "frame size must be between {MIN_BYTES} and {MAX_BYTES} bytes"
            ),
            Error::Input => write!(f, "expected {} finite interleaved PCM samples", 2 * SAMPLES),
            Error::Output => f.write_str("output buffer is too small for the requested frame"),
            Error::Budget => f.write_str("frame exceeds the available bit budget"),
        }
    }
}

impl std::error::Error for Error {}

const M: usize = N / 2;
type Complex = (f32, f32);

fn cmul((a, b): Complex, (c, d): Complex) -> Complex {
    (a * c - b * d, a * d + b * c)
}

fn add(a: Complex, b: Complex) -> Complex {
    (a.0 + b.0, a.1 + b.1)
}

fn sub(a: Complex, b: Complex) -> Complex {
    (a.0 - b.0, a.1 - b.1)
}

fn scale(a: Complex, s: f32) -> Complex {
    (a.0 * s, a.1 * s)
}

fn fft5([x, a, b, c, d]: [Complex; 5]) -> [Complex; 5] {
    // Cosines and sines of 2π/5 and 4π/5.
    const C1: f32 = 0.309_017;
    const C2: f32 = -0.809_017;
    const S1: f32 = 0.951_056_54;
    const S2: f32 = 0.587_785_24;
    let (p, q) = (add(a, d), add(b, c));
    let (u, v) = (sub(a, d), sub(b, c));
    let e1 = add(x, add(scale(p, C1), scale(q, C2)));
    let e2 = add(x, add(scale(p, C2), scale(q, C1)));
    let (r, i) = add(scale(u, S1), scale(v, S2));
    let o1 = (i, -r);
    let (r, i) = sub(scale(u, S2), scale(v, S1));
    let o2 = (i, -r);
    [
        add(x, add(p, q)),
        add(e1, o1),
        add(e2, o2),
        sub(e2, o2),
        sub(e1, o1),
    ]
}

struct Dct4 {
    pre: [Complex; M],
    post: [Complex; M],
    tw240: [[Complex; 15]; 16],
    tw15: [[Complex; 5]; 2],
    tw16: [Complex; 8],
}

impl Dct4 {
    fn new() -> Self {
        use std::array::from_fn;
        let phase = |angle: f64, gain: f64| {
            let (s, c) = angle.sin_cos();
            ((c * gain) as f32, (s * gain) as f32)
        };
        let root = |j: usize, len: usize| phase(-2. * PI * j as f64 / len as f64, 1.);
        Self {
            pre: from_fn(|n| phase(-PI * n as f64 / N as f64, 1.)),
            post: from_fn(|k| phase(-PI * (k as f64 + 0.25) / N as f64, 1. / N as f64)),
            tw240: from_fn(|k| from_fn(|n| root(k * n, M))),
            tw15: from_fn(|c| from_fn(|b| root((c + 1) * b, 15))),
            tw16: from_fn(|j| root(j, 16)),
        }
    }

    fn transform(&self, x: &[f32; N], out: &mut [f32; N]) {
        let mut rows = [[(0., 0.); 15]; 16];
        for n2 in 0..15 {
            // Fuse pre-rotation with the bit-reversed gather for each radix-2 FFT.
            let mut col = [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15].map(|n1| {
                let n = 15 * n1 + n2;
                cmul((x[2 * n], x[N - 1 - 2 * n]), self.pre[n])
            });
            for half in [1, 2, 4, 8] {
                for chunk in col.chunks_exact_mut(2 * half) {
                    for j in 0..half {
                        let a = chunk[j];
                        let b = cmul(chunk[j + half], self.tw16[j * (8 / half)]);
                        chunk[j] = add(a, b);
                        chunk[j + half] = sub(a, b);
                    }
                }
            }
            for k in 0..16 {
                rows[k][n2] = cmul(col[k], self.tw240[k][n2]);
            }
        }

        for (k1, row) in rows.iter().enumerate() {
            let mut y = [[(0., 0.); 5]; 3];
            for b in 0..5 {
                let (x0, x1, x2) = (row[b], row[b + 5], row[b + 10]);
                let sum = add(x1, x2);
                let even = sub(x0, scale(sum, 0.5));
                let (r, i) = scale(sub(x1, x2), 0.866_025_4); // sqrt(3)/2
                y[0][b] = add(x0, sum);
                y[1][b] = cmul(add(even, (i, -r)), self.tw15[0][b]);
                y[2][b] = cmul(sub(even, (i, -r)), self.tw15[1][b]);
            }
            for (c, bins) in y.into_iter().enumerate() {
                for (d, z) in fft5(bins).into_iter().enumerate() {
                    let k = k1 + 16 * (c + 3 * d);
                    let v = cmul(z, self.post[k]);
                    out[2 * k] = v.0;
                    out[N - 1 - 2 * k] = -v.1;
                }
            }
        }
    }
}

/// Stereo coding strategy for the lifetime of an encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum StereoPolicy {
    /// Compare both plans with 5% switching hysteresis.
    #[default]
    Auto,
    /// Always code left and right channels independently.
    LeftRight,
    /// Always code mid and side channels.
    MidSide,
}

/// Stateful frame encoder.
///
/// It keeps the previous PCM block and stereo decision, so reuse one instance
/// across consecutive frames of a stream and call [`Encoder::reset`] at each
/// stream boundary.
pub struct Encoder {
    stereo: StereoPolicy,
    previous: [[f32; N]; 2],
    window: [f32; 2 * N],
    dct: Dct4,
    last_ms: Option<bool>,
}

impl std::fmt::Debug for Encoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Encoder")
            .field("stereo", &self.stereo)
            .field("last_ms", &self.last_ms)
            .finish_non_exhaustive()
    }
}

impl Default for Encoder {
    fn default() -> Self {
        Self::new()
    }
}

// Exact asymmetric Princen-Bradley window; match to commercial decoder windows is unverified.
fn hra_window() -> [f32; 2 * N] {
    let mut w: [f64; 2 * N] = std::array::from_fn(|i| {
        let x = i as f64 + 0.5;
        let h = |a: f64, len: f64| (PI * 0.5 * ((x - a) / len).clamp(0., 1.)).sin().powi(2);
        let rise = 0.5 * h(144., 58.) + 0.5 * h(202., 72.);
        let fall = 1. - 0.5 * h(682., 84.) - 0.5 * h(702., 50.);
        rise * fall
    });
    let s: [f64; N] = std::array::from_fn(|i| w[i] * w[2 * N - 1 - i] + w[N + i] * w[N - 1 - i]);
    for i in 0..N {
        let inv = s[i].sqrt().recip();
        w[i] *= inv;
        w[N + i] *= inv;
    }
    w.map(|v| v as f32)
}

impl Encoder {
    /// Create an encoder with the default [`StereoPolicy::Auto`] policy.
    pub fn new() -> Self {
        Self::with_stereo(StereoPolicy::Auto)
    }

    /// Create an encoder with a policy that persists across resets.
    pub fn with_stereo(policy: StereoPolicy) -> Self {
        Self {
            stereo: policy,
            previous: [[0.; N]; 2],
            window: hra_window(),
            dct: Dct4::new(),
            last_ms: None,
        }
    }

    /// Clear the previous PCM block and stereo decision; the stereo policy is kept.
    pub fn reset(&mut self) {
        self.previous.fill([0.; N]);
        self.last_ms = None;
    }

    /// Encode at a standard profile: 320, 528, 640 or 960 kbps (400, 660, 800 or
    /// 1200 B). Anything else is [`Error::Bitrate`]; see [`Encoder::encode_bytes`].
    pub fn encode(&mut self, input: &[f32], kbps: u32, out: &mut [u8]) -> Result<usize, Error> {
        let bytes = match kbps {
            320 => 400,
            528 => 660,
            640 => 800,
            960 => 1200,
            _ => return Err(Error::Bitrate),
        };
        self.encode_bytes(input, bytes, out)
    }

    /// Normalized interleaved stereo into exactly `bytes` bytes of `out`.
    ///
    /// Accepts `MIN_BYTES..=MAX_BYTES`, including standard profile sizes. Returns
    /// `Error::FrameSize` outside this range. Encoder state advances only on success.
    pub fn encode_bytes(
        &mut self,
        input: &[f32],
        bytes: usize,
        out: &mut [u8],
    ) -> Result<usize, Error> {
        if !(MIN_BYTES..=MAX_BYTES).contains(&bytes) {
            return Err(Error::FrameSize);
        }
        let groups = groups_for_bytes(bytes);
        if out.len() < bytes {
            return Err(Error::Output);
        }
        if input.len() != 2 * N || input.iter().any(|s| !s.is_finite()) {
            return Err(Error::Input);
        }
        let mut time = [[0f32; 2 * N]; 2];
        let spec = self.spectra(input, &mut time);
        self.last_ms = Some(pack(
            self.stereo,
            self.last_ms,
            &spec,
            groups,
            &mut out[..bytes],
        )?);
        for (prev, buf) in self.previous.iter_mut().zip(time.iter()) {
            prev.copy_from_slice(&buf[N..]);
        }
        Ok(bytes)
    }

    fn spectra(&self, input: &[f32], time: &mut [[f32; 2 * N]; 2]) -> Spectrum {
        let mut spec = [[0f32; N]; 2];
        for ch in 0..2 {
            time[ch][..N].copy_from_slice(&self.previous[ch]);
            for (dst, frame) in time[ch][N..].iter_mut().zip(input.as_chunks::<2>().0) {
                *dst = frame[ch].clamp(-1., 1.) * 8388608.;
            }
            // Fold the 2N input by cosine symmetry before the DCT-IV.
            let sample = |i: usize| time[ch][i] * self.window[i];
            let mut folded = [0.; N];
            for i in 0..N / 2 {
                folded[i] = -sample(3 * N / 2 - 1 - i) - sample(3 * N / 2 + i);
                folded[N / 2 + i] = sample(i) - sample(N - 1 - i);
            }
            self.dct.transform(&folded, &mut spec[ch]);
        }
        spec
    }
}

struct Writer<'a> {
    buf: &'a mut [u8],
    byte: usize,
    acc: u64,
    bits: u8,
}
impl Writer<'_> {
    fn put(&mut self, value: u32, n: u8) -> Result<(), Error> {
        if n == 0 {
            return Ok(());
        }
        if self.byte * 8 + usize::from(self.bits) + usize::from(n) > self.buf.len() * 8 {
            return Err(Error::Budget);
        }
        let mask = (1u64 << n) - 1;
        self.acc = (self.acc << n) | (u64::from(value) & mask);
        self.bits += n;
        while self.bits >= 8 {
            self.bits -= 8;
            self.buf[self.byte] = (self.acc >> self.bits) as u8;
            self.byte += 1;
        }
        self.acc &= (1u64 << self.bits) - 1;
        Ok(())
    }

    fn finish(self) {
        if self.bits > 0 {
            self.buf[self.byte] = (self.acc << (8 - self.bits)) as u8;
        }
    }
}

type Spectrum = [[f32; N]; 2];

struct Plan<'a> {
    spec: &'a Spectrum,
    ms: bool,
    gain: i32,
    depth: [[u8; 8]; 2],
    mag: [[u32; N]; 2],
}

fn groups_for_bytes(bytes: usize) -> usize {
    match bytes {
        ..=400 => 6,
        401..=1199 => 7,
        _ => 8,
    }
}

fn count_bits(spec: &Spectrum, exponents: &[[i32; 8]; 2], groups: usize, gain: i32) -> usize {
    let mut used = HEADER;
    let half = 2f32.powi(gain - 1);
    for ch in 0..2 {
        for (group, &peak) in exponents[ch][..groups].iter().enumerate() {
            let d = peak - gain;
            if d < 3 {
                continue;
            }
            let bins = EDGES[group]..EDGES[group + 1];
            used += d as usize * bins.len();
            for &x in &spec[ch][bins] {
                used += usize::from(x.abs() >= half);
            }
        }
    }
    used
}

fn quantize<'a>(
    spec: &'a Spectrum,
    ms: bool,
    exponents: &[[i32; 8]; 2],
    groups: usize,
    gain: i32,
) -> (Plan<'a>, usize) {
    let mut p = Plan {
        spec,
        ms,
        gain,
        depth: [[0; 8]; 2],
        mag: [[0; N]; 2],
    };
    let mut used = HEADER;
    let step = 2f32.powi(-gain);
    for ch in 0..2 {
        for (group, &peak) in exponents[ch][..groups].iter().enumerate() {
            let d = peak - gain;
            if d < 3 {
                continue;
            }
            p.depth[ch][group] = d as u8;
            let bins = EDGES[group]..EDGES[group + 1];
            used += d as usize * bins.len();
            for k in bins {
                let q = ((spec[ch][k].abs() * step).round() as u32).min((1u32 << d) - 1);
                p.mag[ch][k] = q;
                used += usize::from(q != 0);
            }
        }
    }
    (p, used)
}

fn plan(
    spec: &Spectrum,
    ms: bool,
    bytes: usize,
    groups: usize,
    promote: bool,
    trim: bool,
) -> Result<Plan<'_>, Error> {
    let mut exponents = [[-8i32; 8]; 2];
    for (peaks, bins) in exponents.iter_mut().zip(spec) {
        for (exp, bounds) in peaks[..groups].iter_mut().zip(EDGES.windows(2)) {
            let max = bins[bounds[0]..bounds[1]]
                .iter()
                .fold(0f32, |m, x| m.max(x.abs()));
            if max > 0. {
                *exp = ((max.log2().floor() as i32) + 1).clamp(-8, 23);
            }
        }
    }
    let budget = bytes * 8;
    // Increasing the step can only lower the number of magnitude and sign bits.
    let (mut lo, mut hi) = (-8, 23);
    while lo < hi {
        let gain = lo + (hi - lo) / 2;
        if count_bits(spec, &exponents, groups, gain) <= budget {
            hi = gain;
        } else {
            lo = gain + 1;
        }
    }
    let (mut base, used) = quantize(spec, ms, &exponents, groups, lo);
    if used > budget {
        return Err(Error::Budget);
    }
    if promote && base.gain <= 20 {
        promote_groups(&mut base, &exponents, groups, budget - used);
    }
    if trim && base.gain > -8 {
        let (mut finer, mut used) = quantize(spec, ms, &exponents, groups, lo - 1);
        if used > budget {
            used = trim_groups(&mut finer, &base, groups, used, budget);
        }
        if used <= budget {
            if promote && finer.gain <= 20 {
                promote_groups(&mut finer, &exponents, groups, budget - used);
            }
            if plan_error(&finer, groups) < plan_error(&base, groups) {
                return Ok(finer);
            }
        }
    }
    Ok(base)
}

fn trim_groups(
    finer: &mut Plan<'_>,
    base: &Plan<'_>,
    groups: usize,
    mut used: usize,
    budget: usize,
) -> usize {
    let step = 2f64.powi(finer.gain);
    let mut candidates = [(0., 0, 0, 0, 0); 16];
    let mut count = 0;
    for ch in 0..2 {
        for (group, &d) in finer.depth[ch][..groups].iter().enumerate() {
            let nd = match d {
                4.. => d - 1,
                3 if base.depth[ch][group] == 0 => 0,
                _ => continue,
            };
            let bins = EDGES[group]..EDGES[group + 1];
            let lim = (1u32 << nd) - 1;
            let mut max_x = 0f64;
            let mut saved = usize::from(d - nd) * bins.len();
            let mut old_err = 0.;
            let mut new_err = 0.;
            for k in bins {
                let x = f64::from(finer.spec[ch][k].abs());
                max_x = max_x.max(x);
                let q = finer.mag[ch][k];
                let clipped = q.min(lim);
                saved += usize::from(q != 0 && clipped == 0);
                old_err += (x - f64::from(q) * step).powi(2);
                new_err += (x - f64::from(clipped) * step).powi(2);
            }
            if nd > 0 && max_x * 0.97 > f64::from(lim) * step {
                continue;
            }
            candidates[count] = (
                GROUP_WEIGHT[group] * (new_err - old_err) / saved as f64,
                group,
                ch,
                nd,
                saved,
            );
            count += 1;
        }
    }
    let candidates = &mut candidates[..count];
    candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)).then(b.2.cmp(&a.2)));
    for &(_, group, ch, nd, saved) in candidates.iter() {
        if used <= budget {
            break;
        }
        finer.depth[ch][group] = nd;
        for q in &mut finer.mag[ch][EDGES[group]..EDGES[group + 1]] {
            *q = (*q).min((1 << nd) - 1);
        }
        used -= saved;
    }
    used
}

fn plan_error(plan: &Plan<'_>, groups: usize) -> f64 {
    let step = 2f64.powi(plan.gain);
    let mut error = 0.;
    for (group, bounds) in EDGES.windows(2).take(groups).enumerate() {
        let mut group_err = 0.;
        for ch in 0..2 {
            for k in bounds[0]..bounds[1] {
                group_err +=
                    (f64::from(plan.spec[ch][k].abs()) - f64::from(plan.mag[ch][k]) * step).powi(2);
            }
        }
        error += group_err * GROUP_WEIGHT[group];
    }
    error
}

fn promote_groups(
    plan: &mut Plan<'_>,
    exponents: &[[i32; 8]; 2],
    groups: usize,
    mut remaining: usize,
) {
    let step = 2f64.powi(plan.gain);
    let quantize = |x: f32| (f64::from(x.abs()) / step).round().min(7.) as u32;
    let mut candidates = [(0., 0, 0, 0); 16];
    let mut count = 0;
    for (ch, peaks) in exponents.iter().enumerate() {
        for (group, &peak) in peaks[..groups].iter().enumerate() {
            if plan.depth[ch][group] != 0 || !(0..=2).contains(&(peak - plan.gain)) {
                continue;
            }
            let bins = &plan.spec[ch][EDGES[group]..EDGES[group + 1]];
            let mut cost = 3 * bins.len();
            let mut benefit = 0.;
            for &x in bins {
                let q = quantize(x);
                cost += usize::from(q != 0);
                let x = f64::from(x.abs());
                benefit += x * x - (x - f64::from(q) * step).powi(2);
            }
            if benefit > 0. && cost <= remaining {
                candidates[count] = (GROUP_WEIGHT[group] * benefit / cost as f64, group, ch, cost);
                count += 1;
            }
        }
    }
    let candidates = &mut candidates[..count];
    candidates.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    for &(.., group, ch, cost) in candidates.iter() {
        if cost <= remaining {
            remaining -= cost;
            plan.depth[ch][group] = 3;
            for k in EDGES[group]..EDGES[group + 1] {
                plan.mag[ch][k] = quantize(plan.spec[ch][k]);
            }
        }
    }
}

fn squared_error(plan: &Plan<'_>, lr: &Spectrum, groups: usize) -> f64 {
    let step = 2f64.powi(plan.gain);
    let mut error = 0.;
    for (group, bounds) in EDGES.windows(2).take(groups).enumerate() {
        let mut group_err = 0.;
        for k in bounds[0]..bounds[1] {
            let bin = |ch: usize| {
                (f64::from(plan.mag[ch][k]) * step).copysign(f64::from(plan.spec[ch][k]))
            };
            let (a, b) = (bin(0), bin(1));
            let (l, r) = if plan.ms { (a + b, a - b) } else { (a, b) };
            group_err += (l - f64::from(lr[0][k])).powi(2) + (r - f64::from(lr[1][k])).powi(2);
        }
        error += group_err * GROUP_WEIGHT[group];
    }
    error
}

fn mid_side([l, r]: &Spectrum) -> Spectrum {
    [
        std::array::from_fn(|k| (l[k] + r[k]) * 0.5),
        std::array::from_fn(|k| (l[k] - r[k]) * 0.5),
    ]
}

fn choose_ms(last_ms: Option<bool>, lr: f64, ms: f64) -> bool {
    match last_ms {
        None => ms < lr,
        Some(false) => ms < 0.95 * lr,
        Some(true) => lr > 0. && lr >= 0.95 * ms,
    }
}

fn pack(
    policy: StereoPolicy,
    last_ms: Option<bool>,
    lr: &Spectrum,
    groups: usize,
    out: &mut [u8],
) -> Result<bool, Error> {
    let bytes = out.len();
    match policy {
        StereoPolicy::LeftRight => write_plan(plan(lr, false, bytes, groups, true, true)?, out),
        StereoPolicy::MidSide => {
            let ms = mid_side(lr);
            write_plan(plan(&ms, true, bytes, groups, true, true)?, out)
        }
        StereoPolicy::Auto => {
            let independent = plan(lr, false, bytes, groups, true, true)?;
            let ms = mid_side(lr);
            let joint = plan(&ms, true, bytes, groups, true, true)?;
            if choose_ms(
                last_ms,
                squared_error(&independent, lr, groups),
                squared_error(&joint, lr, groups),
            ) {
                write_plan(joint, out)
            } else {
                write_plan(independent, out)
            }
        }
    }
}

fn write_plan(
    Plan {
        spec,
        ms,
        gain,
        depth,
        mag,
    }: Plan<'_>,
    out: &mut [u8],
) -> Result<bool, Error> {
    out.fill(0);
    let mut w = Writer {
        buf: out,
        byte: 0,
        acc: 0,
        bits: 0,
    };
    w.put(0b0101110, 7)?;
    w.put(u32::from(ms), 2)?; // low_bitrate = 0, ms_flag
    w.put((gain + 8) as u32, 5)?;
    w.put(0, 3)?; // integer gain
    w.put(4, 3)?;
    w.put(0, 1)?; // absolute scale factors
    for channel in depth {
        for d in channel {
            let sf = if d == 0 {
                0
            } else {
                (gain + 8) as u32 + u32::from(d)
            };
            for _ in 0..4 {
                w.put(sf, 5)?;
            }
        }
    }
    for _ in 0..2 {
        w.put(3, 6)?;
    } // 4/2/1 tuple indices 0,0,3
    for ch in 0..2 {
        for high in [true, false] {
            for (&d, bounds) in depth[ch].iter().zip(EDGES.windows(2)) {
                if d == 0 {
                    continue;
                }
                for &q in &mag[ch][bounds[0]..bounds[1]] {
                    if high {
                        w.put(q >> (d - 3), 3)?;
                    } else {
                        w.put(q, d - 3)?;
                    }
                }
            }
        }
        for (&q, &s) in mag[ch].iter().zip(&spec[ch]) {
            if q != 0 {
                w.put(u32::from(s > 0.), 1)?;
            }
        }
    }
    // No refinement in this subset. Unused residual bits remain zero.
    w.finish();
    Ok(ms)
}

#[test]
fn writer_matches_bit_by_bit_reference() {
    for tail in 1..=8 {
        let mut actual = [0; 56];
        let mut expected = [0; 56];
        let mut w = Writer {
            buf: &mut actual,
            byte: 0,
            acc: 0,
            bits: 0,
        };
        let mut bit = 0;
        // 440 bits before the tail; 8 more fill the buffer exactly.
        for n in (1..=28).chain([0, 32, 2, tail]) {
            let value = 0xd35a_96b5;
            w.put(value, n).unwrap();
            for i in (0..n).rev() {
                expected[bit / 8] |= (((value >> i) & 1) as u8) << (7 - bit % 8);
                bit += 1;
            }
        }
        assert_eq!(w.put(0xff, 8), Err(Error::Budget));
        w.finish();
        assert_eq!(actual, expected, "tail = {tail}");
    }
}

#[cfg(test)]
mod transform_tests {
    use super::*;
    use std::array::from_fn;

    fn dct4_ref(x: &[f32; N]) -> [f64; N] {
        from_fn(|k| {
            let omega = PI * (k as f64 + 0.5) / N as f64;
            x.iter()
                .enumerate()
                .map(|(n, &v)| f64::from(v) * (omega * (n as f64 + 0.5)).cos())
                .sum::<f64>()
                / N as f64
        })
    }

    fn noise(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        *seed as i32 as f32 / 2147483648.
    }

    fn tone(n: usize) -> f32 {
        let t = 2. * PI * n as f64 / 48.;
        (0.4 * t.sin() + 0.23 * (8. * t).sin()) as f32
    }

    fn signals() -> Spectrum {
        let mut seed = 23;
        [from_fn(tone), from_fn(|_| 8e6 * noise(&mut seed))]
    }

    fn peak(x: &[f32; N]) -> f32 {
        x.iter().map(|v| v.abs()).fold(0., f32::max)
    }

    #[test]
    fn dct4_matches_exact_reference_multi_signal() {
        let dct = Dct4::new();
        let check = |x: [f32; N]| {
            let mut out = [0.; N];
            dct.transform(&x, &mut out);
            let (mut error, mut energy) = (0., 0.);
            let limit = 1e-6 * f64::from(peak(&x));
            for (v, expected) in out.into_iter().zip(dct4_ref(&x)) {
                let diff = f64::from(v) - expected;
                assert!(diff.abs() < limit);
                error += diff * diff;
                energy += expected * expected;
            }
            assert!((error / energy).sqrt() < 1e-6);
        };
        for i in [0, 1, 239, 479] {
            let mut impulse = [0.; N];
            impulse[i] = 1.;
            check(impulse);
        }
        check([1.; N]);
        check(from_fn(|i| if i % 2 == 0 { 1. } else { -1. }));
        for x in signals() {
            check(x);
        }
    }

    #[test]
    fn dct4_conserves_parseval_energy() {
        let dct = Dct4::new();
        let energy = |x: [f32; N]| x.into_iter().map(|v| f64::from(v).powi(2)).sum::<f64>();
        for x in signals() {
            let mut out = [0.; N];
            dct.transform(&x, &mut out);
            assert!((energy(out) / (energy(x) / (2 * N) as f64) - 1.).abs() < 1e-6);
        }
    }

    #[test]
    fn dct4_linearity_and_zero_invariance() {
        let dct = Dct4::new();
        let transform = |x| {
            let mut out = [f32::NAN; N];
            dct.transform(&x, &mut out);
            out
        };
        assert_eq!(transform([0.; N]), [0.; N]);
        let [x, noise] = signals();
        let y = noise.map(|v| v / 8e6);
        let mix = |a: [f32; N], b: [f32; N]| from_fn(|i| 0.75 * a[i] - 0.4 * b[i]);
        let expected = mix(transform(x), transform(y));
        let limit = 1e-5 * peak(&expected);
        for (v, w) in transform(mix(x, y)).into_iter().zip(expected) {
            assert!((v - w).abs() < limit);
        }
    }

    #[test]
    fn encoder_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Encoder>();
    }

    #[test]
    fn encoder_size_is_compact_and_heap_free() {
        assert!(std::mem::size_of::<Encoder>() <= 16_384);
    }

    fn quantized(lr: &Spectrum, bytes: usize, last_ms: &mut Option<bool>) -> Spectrum {
        let groups = groups_for_bytes(bytes);
        let frame = &mut [0; MAX_BYTES][..bytes];
        let ms = pack(StereoPolicy::Auto, *last_ms, lr, groups, frame).unwrap();
        *last_ms = Some(ms);
        // Recreate the plan selected by pack, including promotion and trimming.
        let joint = mid_side(lr);
        let p = plan(if ms { &joint } else { lr }, ms, bytes, groups, true, true).unwrap();
        let step = 2f32.powi(p.gain);
        let [a, b]: Spectrum =
            from_fn(|ch| from_fn(|k| (p.mag[ch][k] as f32 * step).copysign(p.spec[ch][k])));
        if ms {
            [from_fn(|k| a[k] + b[k]), from_fn(|k| a[k] - b[k])]
        } else {
            [a, b]
        }
    }

    fn imdct(spec: &[f32; N], window: &[f32; 2 * N]) -> [f64; 2 * N] {
        from_fn(|i| {
            let omega = PI * ((i + N / 2) as f64 + 0.5) / N as f64;
            let sum = spec
                .iter()
                .enumerate()
                .map(|(k, &v)| f64::from(v) * (omega * (k as f64 + 0.5)).cos())
                .sum::<f64>();
            2. * sum * f64::from(window[2 * N - 1 - i])
        })
    }

    fn round_trip(bytes: Option<usize>, reference: bool) -> (f64, f64) {
        let mut enc = Encoder::new();
        let mut seed = 73;
        let mut tail = [[0.; N]; 2];
        let (mut energy, mut error, mut max_err) = (0., 0., 0f64);
        // Keep broadband noise below the coded-band SNR floor for the quantized test.
        let level = if bytes.is_some() { 0.003 } else { 0.1 };
        for frame in 0..8 {
            let pcm: [f32; 2 * N] = from_fn(|i| {
                let n = frame * N + i / 2;
                let v = if i % 2 == 0 {
                    tone(n)
                } else {
                    0.8 * tone(n + 1)
                };
                0.05 + v + level * noise(&mut seed)
            });
            let mut time = [[0.; 2 * N]; 2];
            let mut spec = enc.spectra(&pcm, &mut time);
            if reference {
                for (bins, samples) in spec.iter_mut().zip(&time) {
                    let x = |i: usize| samples[i] * enc.window[i];
                    let folded = from_fn(|i| {
                        if i < M {
                            -x(3 * M - 1 - i) - x(3 * M + i)
                        } else {
                            x(i - M) - x(3 * M - 1 - i)
                        }
                    });
                    *bins = dct4_ref(&folded).map(|v| v as f32);
                }
            }
            if let Some(bytes) = bytes {
                spec = quantized(&spec, bytes, &mut enc.last_ms);
            }
            for ch in 0..2 {
                let y = imdct(&spec[ch], &enc.window);
                if frame >= 2 {
                    for i in 0..N {
                        let expected = f64::from(enc.previous[ch][i]) / 8388608.;
                        let diff = (tail[ch][i] + y[i]) / 8388608. - expected;
                        energy += expected * expected;
                        error += diff * diff;
                        max_err = max_err.max(diff.abs());
                    }
                }
                tail[ch].copy_from_slice(&y[N..]);
                enc.previous[ch].copy_from_slice(&time[ch][N..]);
            }
        }
        (max_err, 10. * (energy / error).log10())
    }

    #[test]
    fn mdct_imdct_tdac_round_trip() {
        let (max_err, snr) = round_trip(None, false);
        assert!(max_err < 1e-5 && snr > 110., "{max_err} {snr} dB");
    }

    #[test]
    fn count_bits_matches_quantize_across_all_gains() {
        let mut seed = 23;
        for gain in -8..=23 {
            let half = 2f32.powi(gain - 1);
            let mut spec: Spectrum = from_fn(|_| from_fn(|_| noise(&mut seed) * half * 16.));
            for row in &mut spec {
                row[..7].copy_from_slice(&[
                    0.,
                    half.next_down(),
                    half,
                    half.next_up(),
                    -half.next_down(),
                    -half,
                    -half.next_up(),
                ]);
            }
            // Keep boundary bins active even above the encoder's peak clamp.
            let exponents = [[gain + 3; 8], [gain + 2; 8]];
            for groups in 6..=8 {
                assert_eq!(
                    count_bits(&spec, &exponents, groups, gain),
                    quantize(&spec, false, &exponents, groups, gain).1,
                    "gain={gain}, groups={groups}"
                );
            }
        }
    }

    #[test]
    fn quantized_snr_matches_direct_reference_all_rates() {
        for bytes in [400, 660, 800, 880, 1200] {
            let fast = round_trip(Some(bytes), false).1;
            let direct = round_trip(Some(bytes), true).1;
            assert!(
                (fast - direct).abs() < 0.01,
                "{bytes}: {fast} vs {direct} dB"
            );
            if bytes != 660 {
                let floor = if bytes == 400 { 25. } else { 40. };
                assert!(fast.min(direct) > floor, "{bytes}: {fast} vs {direct} dB");
            }
        }
    }
}

#[test]
fn frame_size_limits_and_group_mapping() {
    assert_eq!((MIN_BYTES, MAX_BYTES), (120, 1200));
    for (bytes, groups) in [
        (120, 6),
        (121, 6),
        (400, 6),
        (401, 7),
        (880, 7),
        (882, 7),
        (883, 7),
        (1199, 7),
        (1200, 8),
    ] {
        assert_eq!(groups_for_bytes(bytes), groups, "{bytes} B");
    }
}

#[test]
fn standard_profiles_and_frame_size_errors() {
    let pcm = [0.25; 2 * N];
    let mut out = [0; MAX_BYTES];
    // Boundary sizes encode and fill exactly `bytes`.
    for bytes in [120, 121, 400, 401, 880, 882, 883, 1199, 1200] {
        assert_eq!(
            Encoder::new().encode_bytes(&pcm, bytes, &mut out),
            Ok(bytes)
        );
    }
    for bytes in [0, 119, 1201, usize::MAX] {
        assert_eq!(
            Encoder::new().encode_bytes(&pcm, bytes, &mut out),
            Err(Error::FrameSize)
        );
    }
    for (kbps, bytes) in [(320, 400), (528, 660), (640, 800), (960, 1200)] {
        let (mut a, mut b) = (Encoder::new(), Encoder::new());
        let (mut x, mut y) = ([0; MAX_BYTES], [0; MAX_BYTES]);
        for _ in 0..2 {
            assert_eq!(a.encode(&pcm, kbps, &mut x), Ok(bytes));
            assert_eq!(b.encode_bytes(&pcm, bytes, &mut y), Ok(bytes));
            assert_eq!(x[..bytes], y[..bytes]);
        }
    }
    for kbps in [0, 319, 480, 704, 961, u32::MAX] {
        assert_eq!(
            Encoder::new().encode(&pcm, kbps, &mut out),
            Err(Error::Bitrate)
        );
    }
}

#[test]
fn encode_bytes_error_precedence_and_state() {
    let mut enc = Encoder::new();
    let mut out = [11; MAX_BYTES];
    enc.encode(&[0.5; 2 * N], 320, &mut out).unwrap();
    let (previous, last_ms) = (enc.previous, enc.last_ms);
    assert_eq!(enc.encode_bytes(&[], 119, &mut []), Err(Error::FrameSize));
    assert_eq!(enc.encode_bytes(&[], 1201, &mut []), Err(Error::FrameSize));
    assert_eq!(
        enc.encode_bytes(&[], 880, &mut [0; 879]),
        Err(Error::Output)
    );
    assert_eq!(enc.encode_bytes(&[], 880, &mut [0; 880]), Err(Error::Input));
    assert_eq!(
        enc.encode_bytes(&[f32::NAN; 2 * N], 880, &mut [0; 880]),
        Err(Error::Input)
    );
    assert_eq!((enc.previous, enc.last_ms), (previous, last_ms));
}

#[test]
fn bandlimit_groups_by_bitrate() {
    let mut spec = [[0.; N]; 2];
    for row in &mut spec {
        row[256..].fill(1_000_000.);
    }
    for bytes in [400, 660, 800, 880, 1200] {
        let groups = groups_for_bytes(bytes);
        let p = plan(&spec, false, bytes, groups, true, true).unwrap();
        for ch in 0..2 {
            match bytes {
                400 => {
                    assert_eq!(p.depth[ch][6..], [0; 2]);
                    assert_eq!(p.mag[ch][256..], [0; 224]);
                }
                660 | 800 | 880 => {
                    assert!(p.depth[ch][6] >= 3);
                    assert_eq!(p.depth[ch][7], 0);
                    assert_eq!(p.mag[ch][352..], [0; 128]);
                }
                _ => assert!(p.depth[ch][6] >= 3 && p.depth[ch][7] >= 3),
            }
        }
    }
}

#[test]
fn uncoded_energy_does_not_mask_ms_improvement() {
    let mut lr = [[12345.; N]; 2];
    for row in &mut lr {
        row[352..].fill(1_000_000.);
    }
    let ms = mid_side(&lr);
    let independent = plan(&lr, false, 800, 7, true, true).unwrap();
    let joint = plan(&ms, true, 800, 7, true, true).unwrap();
    let switch = |groups| {
        choose_ms(
            Some(false),
            squared_error(&independent, &lr, groups),
            squared_error(&joint, &lr, groups),
        )
    };
    assert!(switch(7));
    assert!(!switch(8));
}

#[cfg(test)]
fn used_bits(p: &Plan<'_>) -> usize {
    let signs = p.mag.iter().flatten().filter(|&&q| q != 0).count();
    let bits: usize = p
        .depth
        .iter()
        .flatten()
        .zip(EDGES.windows(2).cycle())
        .map(|(&d, w)| d as usize * (w[1] - w[0]))
        .sum();
    HEADER + bits + signs
}

#[test]
fn trimming_one_peak_buys_a_finer_step() {
    let mut spec = [[0.; N]; 2];
    spec[0][..352].fill(65.);
    spec[0][176] = 128.1;
    let plain = plan(&spec, false, 400, 7, true, false).unwrap();
    let trimmed = plan(&spec, false, 400, 7, true, true).unwrap();
    assert_eq!(trimmed.gain, plain.gain - 1);
    assert_eq!(trimmed.depth[0], [7, 7, 7, 7, 7, 7, 7, 0]);
    assert_eq!(trimmed.mag[0][176], 127);
    assert!(used_bits(&trimmed) <= 400 * 8);
    assert!(plan_error(&trimmed, 7) < plan_error(&plain, 7));
    write_plan(trimmed, &mut [0; 400]).unwrap();
}

#[test]
fn trimming_rejects_heavy_peak_clipping() {
    let mut spec = [[0.; N]; 2];
    spec[0][..352].fill(65.);
    spec[0][176] = 140.;
    let plain = plan(&spec, false, 400, 7, true, false).unwrap();
    let trimmed = plan(&spec, false, 400, 7, true, true).unwrap();
    assert_eq!(trimmed.gain, plain.gain);
    assert_eq!(trimmed.depth, plain.depth);
    assert_eq!(trimmed.mag[0][176], plain.mag[0][176]);
}

#[test]
fn trimming_preserves_promoted_groups() {
    let mut spec = [[0.; N]; 2];
    spec[0][..26].fill(4.);
    let mut base = Plan {
        spec: &spec,
        ms: false,
        gain: 1,
        depth: [[0; 8]; 2],
        mag: [[0; N]; 2],
    };
    base.depth[0][1] = 3;
    base.mag[0][6..26].fill(2);
    let mut finer = Plan { gain: 0, ..base };
    finer.depth[0][0] = 3;
    finer.mag[0][..26].fill(4);
    let used = used_bits(&finer);
    let budget = used_bits(&base);
    assert_eq!(trim_groups(&mut finer, &base, 7, used, budget), budget);
    assert_eq!(finer.depth, base.depth);
    assert_eq!(finer.mag[0][..6], [0; 6]);
    assert_eq!(used_bits(&finer), budget);
}

#[test]
fn promotion_spends_only_leftover_bits() {
    let mut spec = [[0.; N]; 2];
    spec[0][..176].fill(4096.);
    spec[0][176..256].fill(1.);
    spec[0][256..351].fill(-2.25);
    spec[0][352..].fill(3.);
    let plain = plan(&spec, false, 400, 7, false, false).unwrap();
    let promoted = plan(&spec, false, 400, 7, true, false).unwrap();
    let coded = |p: &Plan<'_>| p.depth.iter().flatten().filter(|&&d| d != 0).count();
    assert!(coded(&promoted) > coded(&plain));
    assert_eq!(promoted.gain, plain.gain);
    assert_eq!(promoted.depth[0][5..], [0, 3, 0]);
    assert_eq!(promoted.mag[0][176..256], [0; 80]);
    assert_eq!(promoted.mag[0][256..351], [2; 95]);
    assert_eq!(promoted.mag[0][352..], [0; 128]);
    assert_eq!(used_bits(&promoted), 400 * 8);
    assert!(plan_error(&promoted, 7) < plan_error(&plain, 7));
    write_plan(promoted, &mut [0; 400]).unwrap();
}

#[test]
fn trimming_prefers_treble_over_cheaper_midrange() {
    let mut spec = [[0.; N]; 2];
    spec[0][EDGES[2]] = 4.;
    spec[0][EDGES[6]] = 7.;
    let mut peaks = [[-8; 8]; 2];
    peaks[0][2] = 3;
    peaks[0][6] = 3;
    let (base, _) = quantize(&spec, false, &peaks, 7, 1);
    let (mut finer, used) = quantize(&spec, false, &peaks, 7, 0);
    // Dropping a group saves three bits per bin plus one sign.
    assert!(spec[0][EDGES[2]].powi(2) / 109. < spec[0][EDGES[6]].powi(2) / 289.);
    assert_eq!(
        trim_groups(&mut finer, &base, 7, used, used - 1),
        used - 289
    );
    assert_eq!((finer.depth[0][2], finer.depth[0][6]), (3, 0));
}

#[test]
fn promotion_prefers_midrange_over_more_profitable_treble() {
    let mut spec = [[0.; N]; 2];
    spec[0][EDGES[2]] = 1.;
    spec[0][EDGES[6]] = 2.;
    let mut peaks = [[-8; 8]; 2];
    peaks[0][2] = 1;
    peaks[0][6] = 2;
    let (mut p, _) = quantize(&spec, false, &peaks, 7, 0);
    // Either promotion is exact, but only one fits.
    assert!(spec[0][EDGES[2]].powi(2) / 109. < spec[0][EDGES[6]].powi(2) / 289.);
    promote_groups(&mut p, &peaks, 7, 289);
    assert_eq!((p.depth[0][2], p.depth[0][6]), (3, 0));
}

#[cfg(test)]
fn unweighted_error(p: &Plan<'_>, lr: &Spectrum) -> f64 {
    let step = 2f64.powi(p.gain);
    let mut error = 0.;
    for k in 0..EDGES[7] {
        let [a, b] =
            [0, 1].map(|ch| (f64::from(p.mag[ch][k]) * step).copysign(f64::from(p.spec[ch][k])));
        let (l, r) = if p.ms { (a + b, a - b) } else { (a, b) };
        error += (l - f64::from(lr[0][k])).powi(2) + (r - f64::from(lr[1][k])).powi(2);
    }
    error
}

#[test]
fn plan_error_prefers_finer_midrange_despite_treble_clipping() {
    let mut spec = [[0.; N]; 2];
    spec[0][EDGES[2]] = 9.;
    spec[0][EDGES[6]..EDGES[6] + 2].fill(64.);
    let mut peaks = [[-8; 8]; 2];
    peaks[0][2] = 4;
    peaks[0][6] = 7;
    let (base, _) = quantize(&spec, false, &peaks, 7, 1);
    let (mut finer, used) = quantize(&spec, false, &peaks, 7, 0);
    trim_groups(&mut finer, &base, 7, used, used - 1);
    // Base rounds 9 to 10; finer clips two 64s to 63.
    assert!(unweighted_error(&base, &spec) < unweighted_error(&finer, &spec));
    assert!(plan_error(&finer, 7) < plan_error(&base, 7));
}

#[test]
fn stereo_prefers_ms_for_midrange_despite_higher_total_error() {
    let mut lr = [[0.; N]; 2];
    lr[0][EDGES[2]] = 9.;
    lr[1][EDGES[2]] = 9.;
    lr[0][EDGES[6]] = 16.;
    lr[1][EDGES[6]] = 13.;
    let ms = mid_side(&lr);
    let mut peaks = [[-8; 8]; 2];
    peaks[0][2] = 4;
    peaks[1][2] = 4;
    peaks[0][6] = 5;
    peaks[1][6] = 4;
    let (independent, _) = quantize(&lr, false, &peaks, 7, 1);
    peaks[1][2] = -8;
    peaks[0][6] = 4;
    peaks[1][6] = 1;
    let (joint, _) = quantize(&ms, true, &peaks, 7, 0);
    // L/R rounds three odd values up; M/S reconstructs treble as (15, 15).
    assert!(unweighted_error(&independent, &lr) < unweighted_error(&joint, &lr));
    assert!(choose_ms(
        None,
        squared_error(&independent, &lr, 7),
        squared_error(&joint, &lr, 7)
    ));
}

#[test]
fn stereo_mode_hysteresis() {
    assert!(!choose_ms(None, 1., 1.));
    assert!(choose_ms(None, 100., 99.));
    assert!(!choose_ms(Some(false), 100., 95.));
    assert!(choose_ms(Some(true), 95., 100.));
    assert!(choose_ms(Some(false), 100., 94.));
    assert!(!choose_ms(Some(true), 94., 100.));
    assert!(!choose_ms(Some(true), 0., 0.));
}

#[test]
fn full_scale_sine_stays_below_sf_ceiling() {
    let pcm: [f32; 2 * N] =
        std::array::from_fn(|i| (2. * PI * (i / 2) as f64 * 1000. / 48000.).sin() as f32);
    let mut enc = Encoder::new();
    enc.encode(&pcm, 320, &mut [0; 400]).unwrap();
    let spec = enc.spectra(&pcm, &mut [[0.; 2 * N]; 2]);
    let peak = spec
        .iter()
        .flatten()
        .map(|bin| bin.abs())
        .fold(0., f32::max);
    assert!(peak > 2_000_000. && peak < 4_194_304., "peak = {peak}");
}

#[test]
fn correlated_noise_at_320_kbps() {
    let mut seed = 23u32;
    let noise: [f32; N] = std::array::from_fn(|_| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed as i32 as f32 / 2147483648.
    });
    let (bytes, groups) = (400, groups_for_bytes(400));
    let mut frame = [0; MAX_BYTES];
    let pcm: [f32; 2 * N] = std::array::from_fn(|i| noise[i / 2]);
    let mut enc = Encoder::new();
    let lr = enc.spectra(&pcm, &mut [[0.; 2 * N]; 2]);
    assert_eq!(enc.encode(&pcm, 320, &mut frame), Ok(bytes));
    let ms = mid_side(&lr);
    let independent = plan(&lr, false, bytes, groups, true, true).unwrap();
    let joint = plan(&ms, true, bytes, groups, true, true).unwrap();
    let (chosen, other) = if frame[1] & 0x80 != 0 {
        (joint, independent)
    } else {
        (independent, joint)
    };
    assert!(squared_error(&chosen, &lr, groups) <= squared_error(&other, &lr, groups));
    assert_eq!(enc.last_ms, Some(chosen.ms));
    assert_eq!(enc.encode(&[], 320, &mut frame), Err(Error::Input));
    assert_eq!(enc.last_ms, Some(chosen.ms));
    enc.reset();
    assert_eq!(enc.last_ms, None);
}

#[test]
fn reset_preserves_forced_policy() {
    for policy in [StereoPolicy::LeftRight, StereoPolicy::MidSide] {
        let mut enc = Encoder::with_stereo(policy);
        let mut frame = [0; MAX_BYTES];
        for _ in 0..2 {
            enc.encode(&[0.5; 2 * N], 320, &mut frame).unwrap();
            assert_eq!(enc.last_ms, Some(policy == StereoPolicy::MidSide));
            assert_ne!(enc.previous, [[0.; N]; 2]);
            enc.reset();
            assert_eq!(enc.stereo, policy);
            assert_eq!(enc.last_ms, None);
            assert_eq!(enc.previous, [[0.; N]; 2]);
        }
    }
}

#[test]
fn planning_budget_error_leaves_output_untouched() {
    let groups = groups_for_bytes(660);
    for policy in [
        StereoPolicy::Auto,
        StereoPolicy::LeftRight,
        StereoPolicy::MidSide,
    ] {
        let mut out = [11; HEADER / 8];
        assert_eq!(
            pack(policy, None, &[[0.; N]; 2], groups, &mut out),
            Err(Error::Budget)
        );
        assert_eq!(out, [11; HEADER / 8]);
    }
}

#[test]
fn error_display_messages() {
    for (e, key) in [
        (Error::Bitrate, "960 kbps"),
        (Error::FrameSize, "120 and 1200"),
        (Error::Input, "960 finite"),
        (Error::Output, "too small"),
        (Error::Budget, "bit budget"),
    ] {
        assert!(e.to_string().contains(key), "{e:?}");
    }
}

#[test]
fn hra_window_shape() {
    let w = hra_window();
    assert!(w.iter().all(|&v| v.is_finite() && v <= 1.));
    assert!(w[..140].iter().chain(&w[769..]).all(|&v| v < 1e-3));
    assert!(w[286..=678].iter().all(|v| (0.999..=1.).contains(v)));
    assert!((w[201] - 0.5).abs() <= 0.02);
    assert!(w[120..=300].windows(2).all(|p| p[1] + 2e-4 >= p[0]));
    assert!(w[670..=800].is_sorted_by(|a, b| a >= b));
    for i in 0..N {
        assert!((w[i] * w[2 * N - 1 - i] + w[N + i] * w[N - 1 - i] - 1.).abs() < 1e-6);
    }
}
