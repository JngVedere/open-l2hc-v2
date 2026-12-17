# Encoder architecture

[Core and unit tests](../src/lib.rs) share one file. The crate depends only
on `std` and forbids unsafe code. The [wire tests](../tests/vectors.rs) and
[offline benchmark](../examples/bench.rs) consume the public API.

## Signal path (StereoPolicy::Auto)

```mermaid
flowchart TD
    pcm["Interleaved PCM<br/>480 stereo pairs"] -- "validate and clamp" --> time["Previous and current blocks<br/>asymmetric window"]
    time -- "fold 960 to 480" --> mdct["DCT-IV<br/>240-point FFT"]
    mdct -- "independent" --> lr["L/R plan"]
    mdct -- "sum and difference" --> ms["M/S plan"]
    lr -- "weighted error" --> pick["Stereo selection<br/>5% hysteresis"]
    ms -- "weighted error" --> pick
    pick -- "selected plan" --> frame["Header, magnitudes, signs<br/>zero padding"]
```

Only `StereoPolicy::Auto` builds and compares both plans. Forced `LeftRight`
and `MidSide` build only the requested plan and skip hysteresis. All policies
use the same [bit budget and group weights](bitstream.md). The internal
`rate_profile(kbps)` validates the rate and supplies frame bytes and active groups.
The encoder returns raw frames; [A2DP transport](a2dp.md) runs outside the crate.

## One call

```mermaid
sequenceDiagram
    participant App
    participant Encoder
    participant Planner
    participant Writer
    App->>Encoder: encode(input, kbps, out)
    Encoder->>Encoder: Validate arguments
    alt Invalid arguments
        Encoder-->>App: Bitrate, Output or Input error
    else Valid arguments
        Encoder->>Planner: Analyze overlap and plan according to stereo policy
        opt Plan selected
            Planner->>Writer: Clear frame slice and write bits
            Writer-->>Planner: Write result
        end
        Planner-->>Encoder: Mode or Budget error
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
    LR --> MS : M/S clears threshold
    MS --> LR : L/R clears threshold or has zero error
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

- Unit tests require relative DCT-IV error below `1e-6` for the fast transform
  compared with the direct transform, check
  unquantized MDCT/IMDCT time-domain alias cancellation (SNR above 110 dB)
  and require quantized SNR to differ by less than 0.01 dB at every rate.
- The independent parser checks field order, depths, signs and padding.
  Signal tests exercise band limits, stereo, silence, transients and reset.
- The benchmark times encoding and hashes the emitted bytes. Compare the
  [500-frame reference results](bitstream.md#offline-reference) separately from listening tests.
