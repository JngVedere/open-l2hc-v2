# Hardware experiments

**Testbed:** Windows 11 desktop Bluetooth A2DP transmitter and a commercial
L2HC V2 sink. Capability discovery recorded SEID 26 and CIE suffix
`02 14 0F 40`. See [A2DP](../a2dp.md) for the complete capability.

## Playback and offline checks

| Trial | Change and rationale | Result |
| --- | --- | --- |
| T9-1 | Scale the MDCT by `1/N` instead of `2/N` to reduce level by 6.02 dB | Lowered the encoded level |
| T9-2 | Limit peak clipping during trimming to 3% | Rejected excessive peak cuts |
| T9-3 | Limit 320 kbps to 12.8 kHz | Reserved bits for the lower six groups |
| T9-4 | Normalize the asymmetric window to satisfy Princen–Bradley overlap | Clean playback after the four changes |
| A1–A3 | Replace the roughly 922 KB direct matrix with an `O(N log N)` FFT implementation | About 13.6 KB encoder state and 3.5× speedup; playback parity on the test sink |
| Rate sweep | Test each supported 48 kHz rate, including the single-packet ABR step | Playback verified at 320, 528, 640, 704 and 960 kbps |
| Frame-size floor | Shrink the frame below 400 bytes in the 48 kHz / 10 ms high-rate mode | 120 B played; 119 B was silent (`MIN_BYTES = 120`) |
| Perceptual weighting | Apply `GROUP_WEIGHT` to prioritize midrange error without changing the wire layout | Listening improvement verified at all five rates |

The rate sweep establishes playback at all five bitrates, not separate
hardware validation of each stereo policy. The 120/119 B result comes from
a single sink and does not guarantee other sinks accept such small frames.

The FFT comparison was offline: relative DCT-IV error below `1e-6` and
quantized SNR difference below 0.01 dB versus the direct reference.
Listening parity does not imply identical output bytes or an exact match
to the sink's window. See [offline checks](../architecture.md).

## Fractional gain

Both trials set the three-bit `frac_gain` field to a nonzero value and
assumed a step of `2^(gain + frac/8)`.

| Scale-factor assumption | Observed playback |
| --- | --- |
| `sf = (gain + 8) + d` | Severely garbled, unrecognizable audio |
| `sf = (gain + 8) + d + 1` | Severely garbled, unrecognizable audio |

A decoder bit-parsing mismatch is a **hypothesis**, not a proven cause.
Both changes were reverted. The writer always emits `frac_gain = 0`.

## Other sample rates

The observed mask `0x14` advertised 48 and 96 kHz only, not 44.1 or
88.2 kHz. A 96 kHz / 5 ms trial produced silence. Advertising a rate
does not establish compatibility with that frame duration. Only 48 kHz /
10 ms is implemented.

## Open checks

- [ ] Repeat playback tests on other L2HC sinks.
- [ ] Measure long-duration streaming stability.
- [ ] Investigate 96 kHz framing before enabling it.
