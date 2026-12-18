//! Offline benchmark. Optional first argument sets frame count per bitrate.
use open_l2hc::{Encoder, MAX_BYTES};
use std::{hint::black_box, time::Instant};

fn main() {
    let count = std::env::args()
        .nth(1)
        .map(|s| s.parse::<usize>().unwrap())
        .unwrap_or(3000);
    assert!(count >= 100);
    let mut enc = Encoder::new();
    let mut pcm = [0f32; 960];
    let mut frame = [0; MAX_BYTES];
    let mut seed = 23u32;
    for rate in [320, 528, 640, 704, 960] {
        enc.reset();
        let mut ns = Vec::with_capacity(count);
        let mut hash = 0u64;
        for _ in 0..count {
            for s in &mut pcm {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                *s = (seed as i32) as f32 / 4294967296.;
            }
            let start = Instant::now();
            let n = if rate == 704 {
                enc.encode_bytes(black_box(&pcm), 880, &mut frame)
            } else {
                enc.encode(black_box(&pcm), rate, &mut frame)
            }
            .unwrap();
            ns.push(start.elapsed().as_nanos() as u64);
            assert_eq!(n, rate as usize * 5 / 4);
            hash = frame[..n]
                .iter()
                .fold(hash, |h, &b| h.rotate_left(5) ^ u64::from(b));
        }
        ns.sort_unstable();
        let mean = ns.iter().sum::<u64>() as f64 / count as f64 / 1000.;
        println!(
            "{rate} kbps n={count} mean={mean:.1}us p99={}us max={}us over10ms={} realtime={:.1}x hash={hash:016x}",
            ns[count * 99 / 100] / 1000,
            ns[count - 1] / 1000,
            ns.iter().filter(|&&v| v > 10_000_000).count(),
            10000. / mean
        );
    }
}
