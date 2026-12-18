# Using the encoder

Use Rust 1.88 or newer (edition 2024). The crate uses only `std`, has no
external dependencies and enforces `#![forbid(unsafe_code)]`. For a sibling
checkout named `open-l2hc-v2`, add this to your `Cargo.toml`:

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

`encode()` takes one of the four standard profiles. Use `encode_bytes()` for
other frame sizes (see [Frame sizes](#frame-sizes)).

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

To end finite audio cleanly, pad the last partial frame with silence if needed.
Then encode one more silent PCM frame with the same encoder to flush the
remaining overlap from the second half of the asymmetric analysis window.
After that, call `reset()` or drop the encoder. Do not do this when a live
stream is aborted.

| kbps | Raw bytes per frame | Upper band edge (kHz) |
| ---: | ---: | ---: |
| 320 | 400 | 12.8 |
| 528 | 660 | 17.6 |
| 640 | 800 | 17.6 |
| 960 | 1200 | 24.0 |

## Frame sizes

`encode_bytes(&pcm, bytes, &mut out)` writes exactly `bytes` bytes for any
`MIN_BYTES..=MAX_BYTES` (120 to 1200). For example, 880 bytes is 704 kbps,
which `encode()` rejects with `Error::Bitrate`:

```rust
let n = encoder.encode_bytes(&pcm, 880, &mut out)?;
send(&out[..n]);
```

Use this instead of `encode()` for a fixed 880-byte frame (704 kbps).

For the four standard profiles, `encode()` and `encode_bytes()` produce
identical bytes given the same PCM, stereo policy and encoder state, with
`bytes = kbps × 10 / 8`.

| Frame bytes | Active groups | Upper band edge (kHz) |
| ---: | ---: | ---: |
| 120–400 | 6 | 12.8 |
| 401–1199 | 7 | 17.6 |
| 1200 | 8 | 24.0 |

On the single tested sink, a 120-byte frame played and a 119-byte frame was
silent. `MIN_BYTES` records that observation, not a guarantee for other sinks.

## Stereo policy

`Encoder::new()` and `Encoder::default()` use `StereoPolicy::Auto`, which
compares L/R and M/S plans with 5% switching hysteresis.

To skip the comparison, import `open_l2hc::StereoPolicy` and construct the
encoder with `Encoder::with_stereo(StereoPolicy::LeftRight)` or
`Encoder::with_stereo(StereoPolicy::MidSide)`.

The policy is fixed at construction. `reset()` clears the PCM overlap
and previous mode without changing the policy.

## Errors and retries

| Error | Cause and action |
| --- | --- |
| `Error::Bitrate` | `encode()` kbps is not 320, 528, 640 or 960. Pick a row above or use `encode_bytes()`. |
| `Error::FrameSize` | `encode_bytes()` size is outside `MIN_BYTES..=MAX_BYTES` (120–1200). |
| `Error::Output` | Output slice too short. Allocate `MAX_BYTES` (1200) for any frame size. |
| `Error::Input` | Wrong length, NaN or positive/negative infinity. Check the PCM source. |
| `Error::Budget` | Planning or writing exceeded the bit budget. Discard the output. |

Both `Error` and `StereoPolicy` are `#[non_exhaustive]`. Matches outside
the crate require a wildcard arm (`_`), including previously exhaustive
matches on `Error`. Error propagation with `?` is unchanged.

All errors preserve encoder state, so you can retry the same frame.
Validation runs in the order shown above. Validation and planning failures
leave `out` untouched. A `Budget` error during writing may leave the frame
slice cleared or partially written. Send only `&out[..n]` after success.

## Troubleshooting

- **Is silence invalid?** No. All zeros are valid. Finite samples outside
  `[-1.0, 1.0]` are clamped, not rejected.
- **Can I switch rates without resetting?** Yes. Pass the new rate on the next
  frame. A normal ABR adjustment does not interrupt the overlap.
- **Why 704 kbps (880 bytes)?** At the [example MTU](a2dp.md#media-packets), an
  880-byte frame fits in one packet, while a 1200-byte frame needs two. Use
  `encode_bytes(&pcm, 880, &mut out)`.

## API reference

### Constants

| Name | Type | Value | Meaning |
| --- | --- | ---: | --- |
| `SAMPLES` | `usize` | `480` | Samples per channel in one 10 ms frame at 48 kHz (`input.len()` is `2 * SAMPLES` = `960`). |
| `MIN_BYTES` | `usize` | `120` | Minimum raw frame size accepted by `encode_bytes()` (96 kbps; single-sink observation). |
| `MAX_BYTES` | `usize` | `1200` | Maximum raw frame size accepted by `encode_bytes()` (960 kbps). |

### Types

- `StereoPolicy` (`#[non_exhaustive]`, `Default = Auto`):
  - `Auto`: Compare L/R and M/S plans with 5% switching hysteresis.
  - `LeftRight`: Always encode L/R independently.
  - `MidSide`: Always encode M/S (`(L+R)/2`, `(L-R)/2`).
- `Encoder` implements `Debug`, `Default`, `Send` and `Sync`.
- `Error` (`#[non_exhaustive]`, `Debug`, `Display`, `PartialEq`, `Eq`, `std::error::Error`):
  - `Bitrate`, `FrameSize`, `Input`, `Output`, `Budget` (see [Errors and retries](#errors-and-retries)).

### `Encoder` methods

| Method | Parameters & allowed values | Returns | Possible errors |
| --- | --- | --- | --- |
| `Encoder::new()` / `Default::default()` | None | `Encoder` (`StereoPolicy::Auto`) | — |
| `Encoder::with_stereo(policy)` | `policy: StereoPolicy` (`Auto`, `LeftRight`, `MidSide`) | `Encoder` (policy fixed for lifetime) | — |
| `encode(&mut self, input, kbps, out)` | `input: &[f32]` (len `960`, interleaved `L,R`, finite, clamped to `[-1.0, 1.0]`); `kbps: u32` (`320`, `528`, `640`, or `960`); `out: &mut [u8]` (len `>= kbps * 10 / 8`) | `Result<usize, Error>` (bytes written) | `Bitrate`, `Output`, `Input`, `Budget` |
| `encode_bytes(&mut self, input, bytes, out)` | `input: &[f32]` (same as above); `bytes: usize` (`MIN_BYTES..=MAX_BYTES`, i.e. `120..=1200`); `out: &mut [u8]` (len `>= bytes`) | `Result<usize, Error>` (bytes written `== bytes`) | `FrameSize`, `Output`, `Input`, `Budget` |
| `reset(&mut self)` | None (clears PCM overlap & last stereo mode; keeps `StereoPolicy`) | `()` | — |
