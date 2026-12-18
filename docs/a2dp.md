# A2DP integration

The crate returns [raw frames](bitstream.md). Negotiation, packetization
and adaptive bitrate selection belong to the transmitter. The following
rules describe one tested desktop A2DP implementation, not a universal
requirement for L2HC sinks.

Some sinks require a vendor-specific mode or handshake before advertising
an L2HC stream endpoint (SEP).

## Vendor codec information element

The 10-byte CIE below excludes the AVDTP media type and codec type.

| Byte offset | Field | Encoding |
| --- | --- | --- |
| 0–3 | Vendor ID | `0x027D` little-endian: `7D 02 00 00` |
| 4–5 | Codec ID | `0x4C37` little-endian: `37 4C` |
| 6 | Bit depth | `0x02` = 24-bit; independent of input PCM storage |
| 7 | Sample-rate mask | `0x02` 44.1, `0x04` 48, `0x08` 88.2, `0x10` 96 kHz |
| 8–9 | Bitrate mask | Big-endian: `0x0100` 320, `0x0200` 528, `0x0400` 640, `0x0800` 960 kbps |

All three messages start with the same six ID bytes.

| Message | Bytes 6–9 | Meaning |
| --- | --- | --- |
| Local source capability | `02 04 0F 00` | 24-bit, 48 kHz, four bitrate bits |
| Observed sink capability (example SEID 26) | `02 14 0F 40` | 24-bit, 48 and 96 kHz, remote mask `0x0F40` |
| `SET_CONFIGURATION` | `02 04` followed by `remote_rates & 0x0F00` in big-endian order | `02 04 0F 00` for this sink |

The complete observed CIE was `7D 02 00 00 37 4C 02 14 0F 40`.
The reference transmitter ignores `0x0040`; its meaning is unknown.
It requires 24-bit depth, 48 kHz support and a nonempty shared bitrate mask.

## Media packets

Each packet carries a 12-byte RTP header, a one-byte fragment flag and raw
frame data. The flag is `0x01` for the first or only packet and `0x00` for
each continuation. All fragments share the frame timestamp. Advance by
480 ticks once per 10 ms frame at 48 kHz.

A media payload MTU of 883 bytes **already excludes RTP**. Subtract only
the flag: `max_raw = 882` bytes. The packetizer computes
`count = ceil(frame_bytes / max_raw)` and chunks the frame at
`ceil(frame_bytes / count)` bytes.

| kbps | Frame bytes | Raw bytes per packet at this MTU |
| ---: | ---: | --- |
| 704 | 880 | 880 |
| 960 | 1200 | 600 + 600 |

## Adaptive bitrate

The normal ABR ladder uses shared rates from `320 / 640 / 960`. Insert
704 immediately below 960 only when 960 is shared and `max_raw >= 880`.
704 is a single-packet operating point, **not** a CIE bitrate bit, so
`encode()` rejects it; produce it with `encode_bytes(&pcm, 880, &mut out)`.
The encoder's [stereo policy](usage.md#stereo-policy) does not change
the CIE, frame length or fragmentation rules.
528 is available for fixed-rate use but omitted from the normal ladder.
If it is the only shared rate, the transmitter stays at 528.
