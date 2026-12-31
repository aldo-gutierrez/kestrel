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
upper half. Masked memory operations and gathers use checked scalar accesses.
Strict FMA uses `fma`/`fmaf`, and implicit floating-point contraction must be
disabled. No SVE, optional CPU extensions, or x86 runtime dispatch are required.

V128 selects use NEON with the first mask byte of each selected lane, including
when the mask was produced at a different width. V128 signed and unsigned
`i32`/`f32` conversions use NEON, preserving saturating float-to-integer
behavior and zeroing the upper vector half. V256 retains the shared lowerings.

An entry function with no arguments and one GPR-class return value is required.
Native imports and exports are limited to the integer-only boundary documented
in [examples/programs/README.md](../../examples/programs/README.md#threaded-invoices);
imported exception tags and relocations are not supported. Generation reports
unsupported instructions rather than falling back to the interpreter. Run
`cargo run -p xtask -- parity` on macOS ARM64 for interpreter/native comparisons.
See [arm64/AOT_TARGETS.md](AOT_TARGETS.md) for measured V128 and V256
vector kernels.
