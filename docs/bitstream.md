# L2HC V2 high-rate bitstream

This describes the raw frames emitted by [this encoder](../src/lib.rs),
not every V2 mode. Remove [transport headers](a2dp.md#media-packets)
and reassemble any fragments before parsing a frame.

| Property | Value |
| --- | --- |
| PCM | 48 kHz stereo |
| Hop | N = 480 samples per channel, 10 ms |
| Analysis span | 2N = 960 samples per channel |
| Fixed header | 353 bits |
| Raw frame | 120–1200 bytes (`MIN_BYTES..=MAX_BYTES`); standard profiles are `kbps × 10 / 8` |

## Fixed header

Read most significant bit first. Offsets are zero-based and inclusive.

| Bits | Width | Field | Encoding |
| --- | ---: | --- | --- |
| 0–6 | 7 | Sync | `0b0101110` |
| 7 | 1 | `low_bitrate` | 0 |
| 8 | 1 | `ms` | 0 = L/R, 1 = M/S; selected automatically or forced by [stereo policy](usage.md#stereo-policy) |
| 9–13 | 5 | Stored gain G | `gain + 8` |
| 14–16 | 3 | `frac_gain` | 0 |
| 17–19 | 3 | `band_table` | 4 |
| 20 | 1 | `abs_sf` | 0 |
| 21–340 | 320 | Scale factors | 2 channels × 8 groups × 4 identical copies × 5 bits |
| 341–352 | 12 | Tuple indices | 6 bits per channel: `000011`, i.e. 4/2/1-tuple indices `(0, 0, 3)` |

Scale factors are channel-major, then group-major. Read both channels'
scale factors before either tuple field. For `sf = 0`, skip the group.
Otherwise the magnitude depth is `d = sf − G`, with `d >= 3`.

## Payload

Start at bit 353 without byte alignment:

```text
[CH0 MSB3][CH0 LSB d-3][CH0 signs][CH1 MSB3][CH1 LSB d-3][CH1 signs][zero padding]
```

Each bracketed channel pass visits bins in ascending order. Skip uncoded
groups. First read three high bits per magnitude, then the remaining low
bits where `d > 3`. Only nonzero magnitudes carry a sign (1 positive,
0 negative). The remaining frame bits are zero padding.

Multiply signed magnitudes by `2^(G−8)` to recover spectral values.
For `ms = 0`, channels are L/R. For `ms = 1`, channels are M/S;
recover `L = M + S` and `R = M − S`.

See the independent [wire reader](../tests/vectors.rs).

## Frequency groups

`EDGES = [0, 6, 26, 62, 112, 176, 256, 352, 480]`. Each bin spans 50 Hz;
the upper bound is exclusive. Weights affect the encoder, not the header.

| Group | Bins | Edges (kHz) | GROUP_WEIGHT |
| ---: | --- | --- | ---: |
| 0 | 0..6 | 0–0.3 | 0.75 |
| 1 | 6..26 | 0.3–1.3 | 1.0 |
| 2 | 26..62 | 1.3–3.1 | 1.4 |
| 3 | 62..112 | 3.1–5.6 | 1.4 |
| 4 | 112..176 | 5.6–8.8 | 0.8 |
| 5 | 176..256 | 8.8–12.8 | 0.45 |
| 6 | 256..352 | 12.8–17.6 | 0.2 |
| 7 | 352..480 | 17.6–24.0 | 0.06 |

The encoder's `groups_for_bytes()` enables six groups for 120–400 bytes
(320 kbps and below), seven for 401–1199 bytes (528, 640 and 704 kbps) and
all eight at 1200 bytes (960 kbps). Inactive groups retain their
scale-factor slots with `sf = 0`. The single tested sink played a 120-byte
frame and was silent for 119 bytes.

## Analysis transform

Clamp PCM to unit range and multiply by `2^23`. For each channel, concatenate
the previous and current blocks. In `hra_window()`, define
`h(a,l) = sin²((π/2) × clamp((i + 0.5 − a)/l, 0, 1))`. Four ramps form the
asymmetric window:

```text
w[i] = (0.5 h(144,58) + 0.5 h(202,72)) × (1 − 0.5 h(682,84) − 0.5 h(702,50))
s[i] = w[i] w[2N−1−i] + w[N+i] w[N−1−i]     for 0 ≤ i < N
```

Divide both `w[i]` and `w[N+i]` by `sqrt(s[i])` for Princen–Bradley
normalization. Fold the windowed signal `x` by cosine symmetry:

```text
y[i]     = −x[3N/2−1−i] − x[3N/2+i]     for 0 ≤ i < N/2
y[N/2+i] =  x[i] − x[N−1−i]
```

Apply a DCT-IV scaled by `1/N`. Pre- and post-rotations around a mixed-radix
FFT of length `M = N/2 = 240 = 16 × 3 × 5` give an `O(N log N)` MDCT.

## Rate-distortion decisions

1. `StereoPolicy::Auto` plans L/R and M/S separately. Forced `LeftRight`
   and `MidSide` plan only the selected mode. For M/S, use
   `M = (L+R)/2` and `S = (L−R)/2`.
   Each active channel/group starts with `floor(log2(peak)) + 1` clamped to
   −8…23, or −8 for silence. Subtract integer gain to get candidate depth;
   initially omit depths below three.
2. Binary-search −8…23 for the smallest gain that fits. `count_bits` counts
   the header, magnitudes and signs. Round `abs(x) / 2^gain` to the nearest
   integer and cap at `2^d − 1`.
3. For `gain <= 20`, `promote_groups` spends spare bits on omitted groups
   with candidate depths 0–2. Consider only three-bit promotions that
   reduce weighted squared error, ranked by improvement per added bit,
   including signs.
4. Try one gain step finer if possible. If over budget, `trim_groups` ranks
   reductions by weighted error increase per bit saved. A retained group's
   new ceiling must cover at least 97% of its peak (3% clip guard). A
   three-bit group may be dropped only if absent from the base plan.
   Promote with spare bits and keep the finer plan only if it fits and
   lowers weighted error.
5. In `Auto` only, reconstruct both candidates in L/R and compare weighted
   squared errors over active groups. Initially choose M/S only for strictly
   lower error. With 5% hysteresis, enter M/S if `E_MS < 0.95 × E_LR`;
   leave it if `E_LR < 0.95 × E_MS` or `E_LR = 0`.

## Offline reference

Run `cargo run --release --example bench 500`. Recorded mean times span
roughly 31–60 µs per frame. The [benchmark](../examples/bench.rs) uses
`StereoPolicy::Auto` and resets the encoder between rates without resetting
the seeded PCM sequence. Compare hashes using the same policy, frame count
and rate order.

| kbps | Bytes | Hash |
| ---: | ---: | --- |
| 320 | 400 | `ffdb7911d6e2d004` |
| 528 | 660 | `5690e5d65bee0eed` |
| 640 | 800 | `dc4a53dac158705d` |
| 704 (`encode_bytes`, 880 B) | 880 | `6694dcd43fdd4446` |
| 960 | 1200 | `340d01f1abddde50` |

## Outside this subset

No fine 32-band boundaries, 2/4-tuple Huffman tables, nonzero fractional
gain or residual refinement are implemented. The encoder does not support
44.1, 88.2 or 96 kHz, low-bitrate mode or L2HC 3.0 and later.
