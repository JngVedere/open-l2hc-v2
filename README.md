# Open L2HC 2.0 Encoder (Work in Progress)

> **Status:** Work in progress. The public API and encoder tuning may change before `1.0`.

`open-l2hc` is an independent clean-room Rust encoder for L2HC 2.0 audio.
Currently supports 48 kHz stereo with 10 ms frames. Support for additional sample rates is planned.

It uses only `std`, has no external dependencies, and enforces `#![forbid(unsafe_code)]`.
It computes the analysis window and transform basis at initialization
without vendor libraries or extracted lookup tables.

## How it fits together

```mermaid
flowchart LR
    pcm["PCM audio<br/>48 kHz stereo f32<br/>480 samples/ch"] --> enc["L2HC encoder<br/>(this repo)"]
    enc -- "L2HC V2 frames<br/>10 ms, 400–1200 B<br/>320–960 kbps" --> a2dp["A2DP packets<br/>RTP + 1-byte header<br/>+ frame or fragment"]
    a2dp -- "Bluetooth<br/>vendor codec 0x027D / 0x4C37" --> sink["L2HC V2 sink"]
    enc -. "tests & bench" .-> check["Offline checks<br/>TDAC / SNR / hash"]
```

## Documentation

| Start here | Integration | Internals | Wire format | Research |
| --- | --- | --- | --- | --- |
| [Guide](docs/README.md) | [Usage](docs/usage.md) | [Architecture](docs/architecture.md) | [Bitstream](docs/bitstream.md) · [A2DP](docs/a2dp.md) | [Notes](docs/notes/) |

## Quick start

```rust
use open_l2hc::{Encoder, MAX_BYTES, SAMPLES};

fn main() {
    let mut encoder = Encoder::new();
    let pcm = [0.0_f32; 2 * SAMPLES];
    let mut out = [0_u8; MAX_BYTES];
    let n = encoder.encode(&pcm, 704, &mut out).unwrap();
    assert_eq!(out[..n].len(), 880);
}
```

Replace the silence with 480 normalized samples per channel, interleaved
left/right. Use only `&out[..n]` as the encoded frame. Reuse the encoder for
successive frames and call `reset()` before starting a new stream.

## Supported rates

| Bitrate (kbps) | Bytes per frame | Band limit (kHz) |
| ---: | ---: | ---: |
| 320 | 400 | 12.8 |
| 528 | 660 | 17.6 |
| 640 | 800 | 17.6 |
| 704 | 880 | 17.6 |
| 960 | 1200 | 24 |

## Algorithm

- Apply an asymmetric window normalized to satisfy the Princen–Bradley condition.
- Fold the overlapping input and compute the MDCT with a heap-free `O(N log N)` mixed-radix FFT DCT-IV scaled by `1/N`.
- Choose left/right or mid/side with 5% hysteresis by default, or [force a stereo mode](docs/usage.md#stereo-policy).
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

The offline benchmark encodes 500 frames with the command above (default: 3000, minimum: 100).
It reports timing and an output hash for each bitrate.

## Scope and licensing

Only the stereo high-rate subset above is implemented. Playback has been
verified on a single tested L2HC V2 sink at 320, 528, 640, 704 and 960 kbps.
Broad device compatibility remains unverified.

This independent clean-room project is not affiliated with or endorsed by
Huawei. All trademarks belong to their respective owners. The software
licenses do not grant rights to third-party patents. Check whether your use
requires a separate patent license.

Licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
