use open_l2hc::{Encoder, Error, MAX_BYTES, MIN_BYTES, SAMPLES, StereoPolicy};
use std::f32::consts::TAU;

// Independent reader for the emitted high-rate subset. No access to encoder
// internals. Returns M/S, signed bins, depths, stored gain and bits before padding.
type Bins = [[i32; SAMPLES]; 2];
fn parse(frame: &[u8]) -> (bool, Bins, Bins, i32, usize) {
    let mut cursor = 0;
    let mut read = |n: usize| {
        let mut value = 0;
        for _ in 0..n {
            value = (value << 1) | i32::from((frame[cursor / 8] >> (7 - cursor % 8)) & 1);
            cursor += 1;
        }
        value
    };
    assert_eq!(read(7), 46);
    assert_eq!(read(1), 0); // low_bitrate
    let ms = read(1) != 0;
    let gain = read(5);
    assert_eq!(read(3), 0);
    assert_eq!(read(3), 4);
    assert_eq!(read(1), 0);
    let mut depths = [[0; 480]; 2];
    for row in &mut depths {
        let mut offset = 0;
        for width in [6, 20, 36, 50, 64, 80, 96, 128] {
            let sf = read(5);
            for _ in 0..3 {
                assert_eq!(read(5), sf);
            }
            let bits = (sf - gain).max(0);
            assert!(sf == 0 || bits >= 3);
            row[offset..offset + width].fill(bits);
            offset += width;
        }
    }
    assert_eq!((read(6), read(6)), (3, 3));
    let mut samples = [[0; 480]; 2];
    for (bins, allocation) in samples.iter_mut().zip(depths) {
        for (v, d) in bins.iter_mut().zip(allocation) {
            if d > 0 {
                *v = read(3) << (d - 3);
            }
        }
        for (v, d) in bins.iter_mut().zip(allocation) {
            if d > 3 {
                *v |= read((d - 3) as usize);
            }
        }
        for v in bins {
            if *v != 0 && read(1) == 0 {
                *v = -*v;
            }
        }
    }
    let used = cursor;
    while cursor < frame.len() * 8 {
        assert_eq!((frame[cursor / 8] >> (7 - cursor % 8)) & 1, 0);
        cursor += 1;
    }
    (ms, samples, depths, gain, used)
}

#[test]
fn stereo_tones_and_reset() {
    let mut encoder = Encoder::new();
    let mut frame = [0u8; MAX_BYTES];
    let input: Vec<_> = (0..SAMPLES)
        .flat_map(|i| [1000., 3000.].map(|hz| 0.5 * (TAU * i as f32 * hz / 48000.).sin()))
        .collect();
    for bytes in [400, 660, 800, 880, 1200] {
        encoder.reset();
        let n = encoder.encode_bytes(&input, bytes, &mut frame).unwrap();
        assert_eq!(n, bytes);
        let first = frame;
        encoder.encode_bytes(&input, bytes, &mut frame).unwrap();
        assert_ne!(&first[..n], &frame[..n]);
        let (ms, bins, ..) = parse(&frame[..n]);
        assert!(!ms, "{bytes}");
        for (channel, center) in bins.iter().zip([20usize, 60]) {
            let peak = channel
                .iter()
                .enumerate()
                .max_by_key(|(_, x)| x.abs())
                .unwrap();
            assert!(
                peak.1.abs() > 0 && peak.0.abs_diff(center) <= 1,
                "{bytes}: {peak:?}"
            );
        }
        encoder.reset();
        encoder.encode_bytes(&input, bytes, &mut frame).unwrap();
        assert_eq!(first, frame);
    }
}

#[test]
fn explicit_auto_matches_new_at_all_rates() {
    let mut default = Encoder::new();
    let mut auto = Encoder::with_stereo(StereoPolicy::Auto);
    let mut expected = [0; MAX_BYTES];
    let mut actual = [0; MAX_BYTES];
    for bytes in [400, 660, 800, 880, 1200] {
        for right in [1., 3.] {
            let pcm: Vec<_> = (0..SAMPLES)
                .flat_map(|i| [1., right].map(|khz| 0.5 * (TAU * i as f32 * khz / 48.).sin()))
                .collect();
            let n = default.encode_bytes(&pcm, bytes, &mut expected).unwrap();
            assert_eq!(auto.encode_bytes(&pcm, bytes, &mut actual), Ok(n));
            assert_eq!(&actual[..n], &expected[..n]);
        }
    }
}

#[test]
fn forced_left_right_on_centred_tone() {
    let pcm: Vec<_> = (0..SAMPLES)
        .flat_map(|i| [0.5 * (TAU * i as f32 / 48.).sin(); 2])
        .collect();
    let mut enc = Encoder::with_stereo(StereoPolicy::LeftRight);
    let mut frame = [0; 400];
    for _ in 0..2 {
        enc.encode(&pcm, 320, &mut frame).unwrap();
        assert!(!parse(&frame).0);
    }
}

#[test]
fn forced_mid_side_reconstructs_hard_panned_tones() {
    let mut enc = Encoder::with_stereo(StereoPolicy::MidSide);
    let mut frame = [0; 400];
    for active in 0..2 {
        enc.reset();
        let mut pcm = [0.; 2 * SAMPLES];
        for i in 0..SAMPLES {
            pcm[2 * i + active] = 0.5 * (TAU * i as f32 / 48.).sin();
        }
        enc.encode(&pcm, 320, &mut frame).unwrap();
        enc.encode(&pcm, 320, &mut frame).unwrap();
        let (ms, [mid, side], ..) = parse(&frame);
        assert!(ms);
        let mut peak = 0;
        let mut bin = 0;
        let mut leakage = 0;
        for (k, (m, s)) in mid.into_iter().zip(side).enumerate() {
            let lr = [(m + s).abs(), (m - s).abs()];
            if lr[active] > peak {
                peak = lr[active];
                bin = k;
            }
            leakage = leakage.max(lr[1 - active]);
        }
        assert!(peak > 0 && bin.abs_diff(20) <= 1);
        assert!(i64::from(leakage) * 1000 <= i64::from(peak));
    }
}

#[test]
fn centred_and_hard_panned_tone() {
    let mut enc = Encoder::new();
    let mut frame = [0; 400];
    for centred in [true, false] {
        enc.reset();
        let pcm: Vec<_> = (0..SAMPLES)
            .flat_map(|i| {
                let tone = 0.5 * (TAU * i as f32 * 1000. / 48000.).sin();
                [tone, if centred { tone } else { 0. }]
            })
            .collect();
        enc.encode(&pcm, 320, &mut frame).unwrap(); // Fill the MDCT overlap.
        enc.encode(&pcm, 320, &mut frame).unwrap();
        let (ms, [first, second], ..) = parse(&frame);
        assert_eq!(ms, centred);
        assert_eq!(second, [0; SAMPLES]);
        let peak = first
            .iter()
            .enumerate()
            .max_by_key(|(_, x)| x.abs())
            .unwrap();
        assert!(peak.1.abs() > 0 && peak.0.abs_diff(20) <= 1);
    }
}

#[test]
fn only_full_band_restores_19_khz() {
    let pcm: Vec<_> = (0..SAMPLES)
        .flat_map(|i| [0.5 * (TAU * i as f32 * 19. / 48.).sin(), 0.])
        .collect();
    let mut encoder = Encoder::new();
    let mut frame = [0; MAX_BYTES];
    for bytes in [660, 800, 880, 1200] {
        encoder.reset();
        encoder.encode_bytes(&pcm, bytes, &mut frame).unwrap();
        let n = encoder.encode_bytes(&pcm, bytes, &mut frame).unwrap();
        let (_, bins, depths, ..) = parse(&frame[..n]);
        if bytes == 1200 {
            let peak = bins[0]
                .iter()
                .enumerate()
                .max_by_key(|(_, q)| q.abs())
                .unwrap();
            assert!(peak.1.abs() > 0 && peak.0.abs_diff(380) <= 1);
        } else {
            for row in depths {
                assert_eq!(row[352..], [0; 128]);
            }
        }
    }
}

#[test]
fn bandlimit_320_cuts_above_12_8_khz() {
    let mut encoder = Encoder::new();
    let mut frame = [0; MAX_BYTES];
    for (rate, khz, expected) in [
        (320, 14., None),
        (528, 14., Some(280)),
        (320, 10., Some(200)),
    ] {
        let pcm: Vec<_> = (0..SAMPLES)
            .flat_map(|i| [0.5 * (TAU * i as f32 * khz / 48.).sin(), 0.])
            .collect();
        encoder.reset();
        encoder.encode(&pcm, rate, &mut frame).unwrap();
        let n = encoder.encode(&pcm, rate, &mut frame).unwrap();
        let (_, bins, depths, ..) = parse(&frame[..n]);
        if let Some(center) = expected {
            let peak = bins[0]
                .iter()
                .enumerate()
                .max_by_key(|(_, q)| q.abs())
                .unwrap();
            assert!(peak.1.abs() > 0 && peak.0.abs_diff(center) <= 1);
        } else {
            for row in depths {
                assert_eq!(row[256..], [0; 224]);
            }
        }
    }
}

#[test]
fn trimmed_impulse_matches_the_wire_format() {
    let mut pcm = [0.; 2 * SAMPLES];
    // The first sample folds to -x at index 239. Group 5 alone peaks above 1024 steps.
    pcm[0] = 1024.1 * 16. * 480. / 8388608.;
    let mut frame = [0; 400];
    Encoder::new().encode(&pcm, 320, &mut frame).unwrap();
    let (ms, bins, depths, gain, used) = parse(&frame);
    assert!(!ms);
    assert_eq!(gain, 12);
    assert_eq!(depths[0][..256], [10; 256]); // SF = 22, including trimmed group 5.
    assert_eq!(depths[0][256..], [0; 224]);
    assert_eq!(depths[1], [0; SAMPLES]);
    for (k, &q) in bins[0][..256].iter().enumerate() {
        let x = -1024.1 * (std::f64::consts::PI * (k as f64 + 0.5) * 239.5 / 480.).cos();
        assert_eq!(q, x.round().clamp(-1023., 1023.) as i32);
    }
    assert_eq!(used, 353 + 256 * 10 + 256);
}

#[test]
fn weak_groups_are_transmitted_at_depth_three() {
    let mut enc = Encoder::new();
    let mut frame = [0; 400];
    let pcm: Vec<_> = (0..SAMPLES)
        .flat_map(|i| [0.5 * (TAU * (i % 6) as f32 / 6.).sin(), 0.])
        .collect();
    for _ in 0..2 {
        assert_eq!(enc.encode(&pcm, 320, &mut frame), Ok(400));
    }
    let (ms, bins, depths, ..) = parse(&frame);
    assert!(!ms);
    // A natural depth-3 group would have at least one magnitude >= 4.
    assert_eq!(depths[0][6..26], [3; 20]);
    let peak = bins[0][6..26].iter().map(|q| q.abs()).max().unwrap();
    assert!((1..=3).contains(&peak));
    assert_eq!(depths[0][256..], [0; 224]);
}

#[test]
fn clipped_square_stays_within_budget() {
    let mut enc = Encoder::new();
    let pcm: [f32; 2 * SAMPLES] = std::array::from_fn(|i| if i % 4 < 2 { 2. } else { -2. });
    let mut frame = [0; MAX_BYTES];
    for bytes in [400, 660, 800, 880, 1200] {
        assert_eq!(
            enc.encode_bytes(&pcm, bytes, &mut frame[..bytes]),
            Ok(bytes)
        );
        parse(&frame[..bytes]);
    }
}

#[test]
fn every_frame_size_parses() {
    let mut seed = 7u32;
    let pcm: Vec<f32> = (0..2 * SAMPLES)
        .map(|i| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            0.3 * (seed as i32) as f32 / 2147483648. + 0.4 * (TAU * (i / 2) as f32 / 48.).sin()
        })
        .collect();
    let mut enc = Encoder::new();
    let mut frame = [0; MAX_BYTES];
    for bytes in MIN_BYTES..=MAX_BYTES {
        for _ in 0..2 {
            assert_eq!(
                enc.encode_bytes(&pcm, bytes, &mut frame[..bytes]),
                Ok(bytes)
            );
            let (.., used) = parse(&frame[..bytes]);
            assert!(used <= bytes * 8, "{bytes}");
        }
    }
}

#[test]
fn silence_at_528_kbps() {
    let mut frame = [0; 660];
    assert_eq!(
        Encoder::new().encode(&[0.; 2 * SAMPLES], 528, &mut frame),
        Ok(660)
    );
    assert_eq!(parse(&frame), (false, [[0; 480]; 2], [[0; 480]; 2], 0, 353));
}

#[test]
fn channel_isolation_silence_and_transients() {
    let mut enc = Encoder::new();
    let mut frame = [0u8; MAX_BYTES];
    let mut pcm = [0.; 960];
    for rate in [320, 640, 960] {
        for ch in 0..2 {
            enc.reset();
            pcm.fill(0.);
            let n = enc.encode(&pcm, rate, &mut frame).unwrap();
            assert_eq!(
                parse(&frame[..n]),
                (false, [[0; 480]; 2], [[0; 480]; 2], 0, 353)
            );
            pcm[24 + ch] = -1.;
            enc.encode(&pcm, rate, &mut frame).unwrap();
            let (ms, spec, ..) = parse(&frame[..n]);
            assert!(!ms);
            assert!(spec[ch].iter().any(|&q| q != 0));
            assert!(spec[1 - ch].iter().all(|&q| q == 0));
        }
    }
}
#[test]
fn validation_error_precedence() {
    let mut enc = Encoder::new();
    assert_eq!(enc.encode(&[], 480, &mut []), Err(Error::Bitrate));
    assert_eq!(enc.encode(&[], 704, &mut []), Err(Error::Bitrate));
    assert_eq!(enc.encode(&[], 320, &mut []), Err(Error::Output));
    assert_eq!(enc.encode(&[], 320, &mut [0; 400]), Err(Error::Input));
    assert_eq!(enc.encode_bytes(&[], 119, &mut []), Err(Error::FrameSize));
    assert_eq!(enc.encode_bytes(&[], 1201, &mut []), Err(Error::FrameSize));
    assert_eq!(enc.encode_bytes(&[], 120, &mut []), Err(Error::Output));
    assert_eq!(enc.encode_bytes(&[], 120, &mut [0; 120]), Err(Error::Input));
}

#[test]
fn errors_and_no_partial_writes() {
    let mut enc = Encoder::new();
    let mut out = [11; MAX_BYTES];
    assert_eq!(enc.encode(&[0.; 960], 480, &mut out), Err(Error::Bitrate));
    assert_eq!(enc.encode(&[0.; 959], 320, &mut out), Err(Error::Input));
    assert_eq!(
        enc.encode(&[f32::NAN; 960], 640, &mut out),
        Err(Error::Input)
    );
    assert_eq!(
        enc.encode(&[0.; 960], 960, &mut out[..1199]),
        Err(Error::Output)
    );
    assert_eq!(out, [11; MAX_BYTES]);
}

#[test]
fn errors_propagate_through_box_dyn_error() {
    fn propagate(bytes: bool) -> Result<(), Box<dyn std::error::Error>> {
        let mut enc = Encoder::new();
        if bytes {
            enc.encode_bytes(&[], 119, &mut [])?;
        } else {
            enc.encode(&[], 480, &mut [])?;
        }
        Ok(())
    }
    for bytes in [false, true] {
        let e = propagate(bytes).unwrap_err();
        assert!(!e.to_string().is_empty());
        assert!(e.downcast_ref::<Error>().is_some());
    }
}
