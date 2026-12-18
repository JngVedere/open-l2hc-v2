# Open L2HC 2.0 Encoder (Work in Progress)

> **Status:** Work in progress. The public API and encoder tuning may change before `1.0`.

`open-l2hc` is an independent clean-room Rust encoder for L2HC 2.0 audio.
Currently supports 48 kHz stereo with 10 ms frames. Support for additional sample rates is planned.

It uses only `std`, has no external dependencies, and enforces `#![forbid(unsafe_code)]`.
It computes the analysis window and transform basis at initialization
from closed-form mathematics without vendor libraries.

## How it fits together

```mermaid
flowchart LR
    pcm["48 kHz stereo PCM"] --> enc["L2HC encoder"]
    enc --> raw["Raw frame<br/>10 ms, 120–1200 bytes"]
    raw --> tx["A2DP transmitter"]
    tx --> sink["L2HC V2 sink"]
    enc -.-> check["Offline tests and benchmark"]
```

## Documentation

| Start here | Integration | Internals | Wire format | Research |
| --- | --- | --- | --- | --- |
| [Guide](docs/README.md) | [Usage](docs/usage.md) | [Architecture](docs/architecture.md) | [Bitstream](docs/bitstream.md) · [A2DP](docs/a2dp.md) | [Notes](docs/notes/) |

See [Contributing](CONTRIBUTING.md) for clean-room requirements and pre-PR checks.

## Quick start

[Add the crate to your project](docs/usage.md#using-the-encoder), then encode one frame:

```rust
use open_l2hc::{Encoder, Error, MAX_BYTES, SAMPLES};

fn main() -> Result<(), Error> {
    let mut encoder = Encoder::new();
    let pcm = [0.0_f32; 2 * SAMPLES];
    let mut out = [0_u8; MAX_BYTES];

    // Standard CIE profile: 640 kbps
    let n = encoder.encode(&pcm, 640, &mut out)?;
    assert_eq!(n, 800);

    // Alternatively, replace the two lines above with:
    // let n = encoder.encode_bytes(&pcm, 880, &mut out)?;
    // assert_eq!(n, 880); // 704 kbps
    Ok(())
}
```

Replace the silence with 480 normalized samples per channel, interleaved
left/right. Use only `&out[..n]` as the encoded frame. Reuse the encoder
across frames and call `reset()` between streams.
`encode()` accepts the four A2DP CIE standard profiles below. For any other
frame size from `MIN_BYTES` (120) to `MAX_BYTES` (1200), call
`encode_bytes(&pcm, bytes, &mut out)`; for example, 880 bytes is 704 kbps.
`Encoder::new()` uses [automatic stereo selection](docs/usage.md#stereo-policy).

## Supported rates

`encode()` accepts these standard profiles. Any other `kbps`, including 704,
returns `Error::Bitrate`.

| Bitrate (kbps) | Bytes per frame | Band limit (kHz) |
| ---: | ---: | ---: |
| 320 | 400 | 12.8 |
| 528 | 660 | 17.6 |
| 640 | 800 | 17.6 |
| 960 | 1200 | 24 |

`encode_bytes()` accepts any size from 120 to 1200 bytes and returns
`Error::FrameSize` outside that range. Active bands follow the size:
120–400 bytes use six groups (12.8 kHz), 401–1199 bytes seven (17.6 kHz)
and 1200 bytes all eight (24 kHz). A frame of 880 bytes (704 kbps) is not a
standard profile but fits one packet at a common MTU.

## Algorithm

- Apply an asymmetric window normalized to satisfy the Princen–Bradley condition.
- Fold the overlapping input and compute the MDCT with a heap-free `O(N log N)` mixed-radix FFT DCT-IV scaled by `1/N`.
- Choose L/R or M/S with 5% hysteresis by default, or force a mode with
  [`Encoder::with_stereo()`](docs/usage.md#stereo-policy).
- Weight errors across eight frequency groups (`GROUP_WEIGHT`) to prioritize vocals and other midrange sounds.
- Spend leftover bits to promote eligible groups to a depth of three bits.
- Use rate-distortion optimization (RDO) to trim peaks for finer quantization,
  subject to a 3% clipping-ratio guard.

## Build and verify

Requires Rust 1.88 or newer (edition 2024).

```sh
cargo build --release
cargo test --release
cargo clippy --all-targets -- -D warnings
cargo doc --no-deps
cargo run --release --example bench 500
```

The command above encodes 500 frames per bitrate (2,500 total). The default is
3,000 frames per bitrate, with a minimum of 100.
It reports timing and an output hash for each bitrate.

## Scope and licensing

Only the stereo high-rate subset above is implemented. Playback has been
verified on a single tested L2HC V2 sink at 320, 528, 640, 704 and 960 kbps.
On that sink a 120-byte frame played and a 119-byte frame was silent, hence
`MIN_BYTES = 120`. Broad device compatibility remains unverified.

This independent clean-room project is not affiliated with or endorsed by
Huawei. All trademarks belong to their respective owners. The software
licenses do not grant rights to third-party patents. Check whether your use
requires a separate patent license.

Licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
