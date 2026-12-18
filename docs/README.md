# Open L2HC 2.0 Encoder Documentation (Work in Progress)

Currently supports 48 kHz stereo with 10 ms frames. Support for additional sample rates is planned.

The [encoder](../README.md) turns 10 ms of stereo PCM into one raw frame.
The transmitter negotiates the stream and packetizes that frame.

| I want to… | Read |
| --- | --- |
| Integrate the crate, convert PCM, choose a stereo policy or handle errors | [Usage](usage.md) |
| Trace one call and see what persists between calls | [Architecture](architecture.md) |
| Parse a frame or inspect bit allocation | [Bitstream](bitstream.md) |
| Check codec negotiation, MTU or fragmentation | [A2DP](a2dp.md) |
| Understand the evidence and licensing boundaries | [Clean-room practice](notes/01-clean-room.md) |
| Check device results and failed trials | [Hardware experiments](notes/02-hardware-experiments.md) |
| Prepare a pull request | [Contributing](../CONTRIBUTING.md) |

Playback is verified at 320, 528, 640, 704 and 960 kbps, and down to 120-byte frames, on a single tested L2HC V2 sink.
Other sinks remain unverified.
