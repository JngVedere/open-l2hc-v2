# Encoder architecture

[Core and unit tests](../src/lib.rs) share one file. The crate depends only
on `std` and forbids unsafe code. The [wire tests](../tests/vectors.rs) and
[offline benchmark](../examples/bench.rs) consume the public API.

## Signal path (`StereoPolicy::Auto`)

```mermaid
flowchart TD
    pcm["480 stereo PCM pairs"] --> time["Validate and clamp<br/>Window previous and current blocks"]
    time --> fold["Fold 960 samples to 480 per channel"]
    fold --> mdct["DCT-IV via 240-point FFT"]
    mdct --> lr["L/R plan"]
    mdct --> ms["M/S plan<br/>Half-sum and half-difference"]
    lr --> pick["Compare weighted errors<br/>5% switching hysteresis"]
    ms --> pick
    pick --> frame["Write header, magnitudes, signs and padding"]
```

Only `StereoPolicy::Auto` builds and compares both plans. Forced `LeftRight`
and `MidSide` build only the requested plan and skip hysteresis. All policies
use the same [bit budget and group weights](bitstream.md).
The `encode()` method maps the four standard bitrates to frame lengths, and
`groups_for_bytes(bytes)` selects the active group count for any size in
`MIN_BYTES..=MAX_BYTES`.
The encoder returns raw frames; [A2DP transport](a2dp.md) runs outside the crate.

## One call

```mermaid
sequenceDiagram
    participant App
    participant Encoder
    participant Planner
    participant Writer
    alt Standard CIE profile
        App->>Encoder: encode(input, kbps, out)
        Encoder->>Encoder: Map supported kbps to bytes or return Bitrate
    else Explicit frame size
        App->>Encoder: encode_bytes(input, bytes, out)
    end
    Encoder->>Encoder: Validate frame size, output and input
    alt Invalid arguments
        Encoder-->>App: Bitrate, FrameSize, Output or Input error
    else Valid arguments
        Encoder->>Planner: Analyze PCM and apply stereo policy
        opt Plan selected
            Planner->>Writer: Clear frame slice and write bits
            Writer-->>Planner: Write result
        end
        Planner-->>Encoder: Selected mode or Budget error
        alt Success
            Encoder->>Encoder: Save current PCM and mode
            Encoder-->>App: Frame length
        else Budget exceeded
            Encoder-->>App: Budget error, state unchanged
        end
    end
```

## Persistent state

`last_ms` starts unset. A successful call saves the chosen mode and the
current clamped, scaled PCM. Errors preserve both. A reset clears both
without changing the encoder's `stereo: StereoPolicy` or rebuilding the window
or transform coefficients. The hysteresis transitions below apply only to
`StereoPolicy::Auto`.

```mermaid
stateDiagram-v2
    state "L/R" as LR
    state "M/S" as MS
    [*] --> Initial
    Initial --> LR : L/R wins or ties
    Initial --> MS : M/S wins
    LR --> MS : M/S reduces error by more than 5%
    MS --> LR : L/R reduces error by more than 5% or reaches zero
    LR --> LR : retain L/R
    MS --> MS : retain M/S
    LR --> Initial : reset
    MS --> Initial : reset
```

## Resource budget and checks

The encoder uses fixed arrays and no heap allocations. Persistent storage
is about 13.6 KB; a unit test requires `size_of::<Encoder>() <= 16_384`.
That bound excludes stack scratch space and caller buffers. Recorded mean
encode times were about 31–60 µs per 10,000 µs frame, not a deadline guarantee.

- **29 unit tests** cover transform accuracy, overlap cancellation, rate
  profiles, bit allocation, stereo hysteresis and state preservation.
  Relative DCT-IV error must stay below `1e-6`, unquantized round-trip SNR
  above 110 dB and quantized SNR within 0.01 dB of the direct reference.
  They also verify that `encode()` and `encode_bytes()` produce identical
  output for the four standard profiles.
- **16 integration tests** check the wire format, band limits, stereo
  policies, reset behavior and validation errors. Explicit `Auto` must
  match `Encoder::new()` byte for byte at the five tested frame sizes.
- **1 doctest** in the crate docs encodes silence at 640 kbps and 880 B.
- The benchmark times encoding and hashes the emitted bytes. Compare the
  [500-frame reference results](bitstream.md#offline-reference) separately from listening tests.
