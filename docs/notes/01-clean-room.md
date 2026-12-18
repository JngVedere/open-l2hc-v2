# Clean-room practice

The [encoder](../../src/lib.rs) uses standard signal processing, independently
derived mathematics and observable wire fields. It synthesizes its window
and transform coefficients at initialization. The [group weights](../bitstream.md#frequency-groups)
and [stereo policy](../usage.md#stereo-policy) are encoder design choices,
not sink requirements.

| Evidence | What it establishes |
| --- | --- |
| Direct mathematical references and round-trip tests | Transform accuracy and overlap cancellation in our model |
| [Independent frame parser](../../tests/vectors.rs) | The fields, ordering and padding our writer emits |
| [Black-box playback](02-hardware-experiments.md) | What the tested device played, not its internal algorithm |

Do not use vendor binaries, disassembly, or
proprietary data tables, Huffman tables or band boundaries from third parties.
Do not copy or translate outside code, comments or implementation structure.
Record observable facts in your own words,
separating observations from design choices and hypotheses.

Keep private fact sheets outside the repository. The same boundary applies
to code, documentation, commit messages, pull requests and release notes.
If a fact sheet informed a change, identify the topic, not the source, in
the pull request.

The [software licenses](../../README.md) do not grant third-party patent
rights. Check whether separate licensing is needed. Trademarks belong to
their owners; this independent project is not endorsed by Huawei.
