# macOS ARM64 AOT target

Select `--cpu arm64` to generate C for Apple Silicon macOS. This is the `auto`
target when the generator runs on macOS ARM64; it can also be selected when
cross-generating on another host. Compile the output on macOS ARM64 with:

```sh
cc -std=c11 -O2 -ffp-contract=off generated.c -lm -o generated
```

The generated C requires AArch64 and macOS. It uses baseline NEON for selected
128-bit primitives and shared software lane helpers for other operations;
V256 values retain their 32-byte representation and V128 results clear the
upper half. V128 and V256 masked 32-bit loads and stores use a checked
contiguous NEON fast path when every lane is active; other masks and
non-contiguous ranges use checked lane-wise accesses. V256 masked 32-bit
gathers with scale 4 use a checked NEON table lookup when all eight indices
are a permutation of `0..7`; all other gathers use checked scalar accesses.
The table path reads exactly the same bytes as the eight active lanes.
Strict FMA uses `fma`/`fmaf`, and implicit floating-point contraction must be
disabled. No SVE, optional CPU extensions, or x86 runtime dispatch are required.

V128 and V256 selects use NEON with the first mask byte of each selected lane,
including when the mask was produced at a different width. V128 and V256 signed
and unsigned `i32`/`f32` conversions use NEON, preserving saturating
float-to-integer behavior and clearing the upper half for
V128 results. V128 and V256 8- and 16-bit integer adds, integer subtracts,
integer absolute value and negation, 8-bit multiplies, integer widening and
wrapping i16 narrowing, uniform arithmetic i64 shifts, widening multiplies,
Q15 multiplies, i16 dot products, pairwise extended adds, `vdot4`, `vpopcnt`,
byte shuffles, bitwise operations, and zip/unzip use one or two NEON halves.
Per-lane arithmetic i64 shifts use NEON; i64 multiplication uses native scalar
64-bit multiplication for each lane. Dependent i32 adds adjacent to bitwise,
select, zip/unzip, or masked-memory operations also use NEON. F32 min/max use
integer NEON comparisons to preserve NaN payloads, signed zero, and subnormals
independently of FPCR.
The V256 32-bit integer add reduction also uses NEON. F16/BF16 widening and
narrowing use NEON with explicit NaN handling; F16 and V256 saturating
`f32`-to-`i32` conversions fall back to exact software conversion when FPCR
is not in the required mode.

The ARM64 emitter is organized into a [dispatcher](../../src/aot_arm64.rs),
[operations](../../src/aot_arm64/operations.rs),
[conversions](../../src/aot_arm64/conversions.rs), and
[memory](../../src/aot_arm64/memory.rs). Shared checked memory fallbacks are
in [aot_vector.rs](../../src/aot_vector.rs); other compatibility lowerings are
in [aot_vector/compat](../../src/aot_vector/compat.rs).

An entry function with no arguments and one GPR-class return value is required.
Native imports and exports are limited to the integer-only boundary documented
in [examples/README.md](../../examples/README.md#threaded-invoices);
imported exception tags and relocations are not supported. Generation reports
unsupported instructions rather than falling back to the interpreter. Run
`cargo run -p xtask -- parity` on macOS ARM64 for interpreter/native comparisons.
See [arm64/AOT_TARGETS.md](AOT_TARGETS.md) for measured V128 and V256
vector kernels.
