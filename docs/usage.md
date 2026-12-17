# Using the encoder

Use Rust 1.88 or newer (edition 2024). The crate uses only `std`, has no
external dependencies and enforces `#![forbid(unsafe_code)]`. For a sibling
checkout, add this to the consuming project's manifest:

```toml
[dependencies]
open-l2hc = { path = "../open-l2hc-v2" }
```

## Prepare one frame

Supply 48 kHz stereo in `L0, R0, L1, R1, …` order. Each call takes exactly
`SAMPLES = 480` samples per channel: 960 normalized `f32` values, or 10 ms.
Convert each signed sample without changing the interleaving:

```rust
fn from_i16(x: i16) -> f32 { x as f32 / 32768.0 }
fn from_left_aligned_i24(x: i32) -> f32 { (x >> 8) as f32 / 8388608.0 }
```

For a sign-extended, right-aligned 24-bit value, omit the shift.

## Encode a continuous stream

```rust
use open_l2hc::{Encoder, Error, MAX_BYTES, SAMPLES};

fn stream(
    frames: impl IntoIterator<Item = ([f32; 2 * SAMPLES], u32)>,
    mut send: impl FnMut(&[u8]),
) -> Result<(), Error> {
    let mut encoder = Encoder::new();
    let mut out = [0_u8; MAX_BYTES];
    for (pcm, kbps) in frames {
        let n = encoder.encode(&pcm, kbps, &mut out)?;
        send(&out[..n]);
    }
    Ok(())
}
```

Reuse the encoder to retain the previous PCM block and stereo decision.
Call `reset()` when reusing it across stream boundaries, after a disconnect
or on an explicit adaptive bitrate (ABR) reset.

| kbps | Raw bytes per frame | Upper band edge (kHz) |
| ---: | ---: | ---: |
| 320 | 400 | 12.8 |
| 528 | 660 | 17.6 |
| 640 | 800 | 17.6 |
| 704 | 880 | 17.6 |
| 960 | 1200 | 24.0 |

## Stereo policy

`Encoder::new()` and `Encoder::default()` use `StereoPolicy::Auto`, which
compares left/right and mid/side plans. To force one mode, import
`open_l2hc::StereoPolicy` and use `Encoder::with_stereo(StereoPolicy::LeftRight)`
or `Encoder::with_stereo(StereoPolicy::MidSide)`. A call to `reset()` clears
the PCM overlap and last mode but keeps the chosen policy.

## Errors and retries

| Error | Cause and action |
| --- | --- |
| `Error::Bitrate` | Unsupported kbps. Choose a row above. |
| `Error::Output` | Output slice too short. Allocate `MAX_BYTES` (1200) for any rate. |
| `Error::Input` | Wrong length, NaN or positive/negative infinity. Check the PCM source. |
| `Error::Budget` | Planning or writing exceeded the bit budget. Discard the output. |

In this pre-1.0 release, `Error` and `StereoPolicy` are `#[non_exhaustive]`.
Existing uses of `?` still work. External matches on either enum need a
wildcard arm (`_`), including previously exhaustive matches on `Error`.

Every error preserves encoder state. The first three checks run in table order
before writing. A late `Budget` failure can leave the frame slice cleared or
partially written: `write_plan()` zeroes it first. Send only a successful result.

## Troubleshooting

- **Is silence invalid?** No. All zeros are valid. Finite samples outside
  `[-1.0, 1.0]` are clamped, not rejected.
- **Can I switch rates without resetting?** Yes. Pass the new rate on the next
  frame. A normal ABR adjustment does not interrupt the overlap.
- **Why 704 kbps?** Its 880 bytes fit a single packet with 882 bytes of raw
  capacity, unlike 960 kbps. See [A2DP](a2dp.md) for the negotiation rules.
