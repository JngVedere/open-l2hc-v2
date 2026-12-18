# Contributing to Open L2HC 2.0 Encoder

`open-l2hc` is an independent clean-room Rust encoder for L2HC 2.0 audio.
The public API and encoder tuning may change before `1.0`.

## Scope and design constraints

The encoder currently supports 48 kHz stereo with 10 ms frames. It emits
raw frames; A2DP negotiation and packetization belong outside the crate.

- Keep `#![forbid(unsafe_code)]` and use only `std`, with no external dependencies.
- Keep the encoder heap-free and preserve `size_of::<Encoder>() <= 16_384`.
  This bound excludes stack scratch space and caller buffers.
- Maintain compatibility with Rust 1.88 (MSRV, edition 2024).
- Keep the default formatting settings in [rustfmt.toml](rustfmt.toml).

See the [encoder architecture](docs/architecture.md) and
[bitstream description](docs/bitstream.md) before changing the signal
path or frame layout.

## Clean-room requirements

Read [Clean-room practice](docs/notes/01-clean-room.md) before contributing.

- Use standard signal processing, independently derived mathematics and
  observable wire fields.
- Do not use vendor binaries, disassembly or third-party proprietary data
  tables, Huffman tables or band boundaries.
- Do not copy or translate outside code, comments or implementation
  structure, including GPL-licensed material.
- Record observations in your own words. Distinguish observed behavior
  from design choices and hypotheses.

Keep private fact sheets outside the repository. If one informed a change,
identify the topic, not the source, in the pull request.

The same boundary applies to code, documentation, commit messages,
pull requests and release notes.

## Before opening a pull request

Run these checks from the repository root:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --release
cargo doc --no-deps
cargo run --release --example bench 500
```

Compare the output hashes with the
[500-frame reference results](docs/bitstream.md#offline-reference)
using the same stereo policy, frame count and rate order.

Before the first crates.io release, also run `cargo publish --dry-run` to
check the package metadata and contents.

Explain and document any change to the bitstream or output hashes.
Include the affected rates and before-and-after hashes in the pull
request. Update the reference results and wire-format documentation
where applicable.

## Hardware, sample rates and tuning

Keep offline results separate from hardware observations.

- Mathematical tests establish transform accuracy and overlap cancellation.
- Parser tests check the fields, ordering and padding the encoder emits.
- Playback tests establish what the tested sink played, not compatibility
  with other devices or the sink's internal algorithm.

For hardware tests, report the test setup, sample rate, frame duration,
bitrate or frame size, stereo policy and observed result. Include failed
trials as well as successful ones.

An advertised sample rate does not establish playback at a particular
frame duration. For new sample rates, state which combinations were tested
and which remain unverified.

For tuning changes, explain the trade-off and provide before-and-after
measurements or listening results. Identify offline-only results explicitly.

See [Hardware experiments](docs/notes/02-hardware-experiments.md) for
existing observations and open checks.

## Pull requests

Open pull requests against the `develop` branch; `main` is updated only for
releases. Keep each pull request small and focused. Describe the motivation,
what changed and how you verified it. Add or update tests for changed behavior
and keep the relevant documentation in sync.

## Licensing

This project is dual-licensed under [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option (`MIT OR Apache-2.0`).

By submitting a contribution, you agree to license it under the same
dual license.
