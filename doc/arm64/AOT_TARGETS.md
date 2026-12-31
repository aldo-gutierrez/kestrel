# macOS ARM64 AOT target

Use `kbc aot <input.kasm> --cpu arm64` to generate C for macOS ARM64. Compile
with `cc -std=c11 -O2 -ffp-contract=off generated.c -lm -o generated`. This is
also the `auto` target on Apple Silicon. See [ARM64.md](ARM64.md) for target
requirements and limitations.

## Measured vector kernels

The table measures native scalar C and generated ARM64 C from a working tree
based on revision `470a223`, including the ARM64 fast-path changes, on an Apple
M2 Max, macOS 27.3, using Apple clang 21.0.0 on 2026-12-31. Values are
nanoseconds per loop iteration: the median of seven in-process
`CLOCK_MONOTONIC` samples, each running 500,000
iterations with seed `7`, divided by 500,000. Lower is faster.

V128 and V256 are **KBC logical widths**, not ARM instruction widths. ARM64
NEON is 128-bit; the backend uses selected NEON primitives and software helpers
for other operations. V256 can require multiple operations, while V128 results
also clear the upper half of the 256-bit KBC register. V256 processes twice as
many lanes: compare each vector column with the scalar column for the same
width, not with the other width.

The scalar columns use separately written C implementations with the same
active lanes, inputs, and loop-carried work. Both variants use `-O2` and
`-ffp-contract=off`; scalar C additionally uses `-fno-tree-vectorize` and
`-fno-tree-slp-vectorize`. These disable auto-vectorization but do not prevent
the compiler from using vector instructions for copies or scalar builtins.
The scalar code does not include KBC's guest register and memory checks, so
the comparison includes that overhead.

The iteration count and integer-lane seed are passed to both native executables
at runtime; the same values are assembled into the interpreter reference.
Both loops use a compiler memory barrier on the active bytes of the observed
output register on every iteration. This prevents whole-loop elimination, but
forces materialization and can add memory traffic or change register
allocation. The barrier itself is part of the measured workload.

The 46 cases include the vector kernels from the
[x86 benchmark](../x86/AOT_TARGETS.md), with V128 aliases and matching active
lane counts for each width, plus a zip/unzip feedback case. Scalar and vector
results are checked against the KBC interpreter using a lane-order-sensitive
checksum. Labels identify representative operations, not necessarily every
operation in the loop: kernels also contain feedback, loop control, and in
some cases extra vector operations or memory accesses. `vmask.any` and
`vmask.all` are observed after their respective loops, not on every
iteration. Individual operations can still be simplified inside a retained
loop, and the timings include setup and result extraction. A value below
`0.01` is below the reported precision, not a zero-cost instruction. These are
not isolated hardware instruction latencies or
guarantees for other CPUs, compilers, or workloads;
they are not directly comparable to the x86 scalar-C speedup ratios.

The compiler simplifies the original zip/unzip loop to lane moves, so its
timing does not measure those instructions. The separate feedback case
retains zip and unzip operations but also includes an add.

Regenerate on macOS ARM64 from the repository root:

```sh
python3 examples/arm64_target_benchmark.py --cc /usr/bin/clang --iterations 500000 --seed 7
```

The compiler argument is optional; the script also accepts `CC`, or finds GCC
or Clang on `PATH`. The seed must be in `0..15`; high iteration counts may
exceed the interpreter's instruction limit. Median sample durations, runtime
parameters, and a Markdown table are written under ignored
`target/doc-arm64-bench`.

Run `python3 -m unittest discover -s tests -p test_arm64_benchmark.py -v` to
check multiple runtime inputs against the interpreter and verify that each
compiled kernel contains a backward branch. The branch check detects removed
loops, not every possible instruction-level simplification.

| Instruction / kernel | Scalar 128 ns/iteration | V128 ns/iteration | Scalar 256 ns/iteration | V256 ns/iteration |
|---|---:|---:|---:|---:|
| `vmov` | 1.95 | 1.95 | 1.80 | 2.23 |
| `vload.i32` + `vadd.i32` + `vstore.i32` | 9.37 | 6.92 | 7.78 | 8.27 |
| `vadd.i32` | 1.12 | 2.14 | 2.08 | 2.45 |
| `vsub.i16` | 2.47 | 3.86 | 3.95 | 3.96 |
| `vmul.i8` | 4.00 | 3.77 | 11.55 | 4.00 |
| `vmul.i64` | 1.33 | 5.34 | 1.07 | 5.68 |
| `vadd.f32` | 3.71 | 3.69 | 3.63 | 3.78 |
| `vfdiv.f32` | 4.45 | 4.48 | 4.58 | 4.50 |
| `vfma.f32` | 3.54 | 3.66 | 3.66 | 3.55 |
| `vfsqrt.f64` + `vadd.f64` | 7.36 | 7.61 | 7.75 | 7.61 |
| `vabs.i16` + `vneg.i16` | 2.72 | 4.55 | 3.96 | 4.44 |
| `vneg.i32` | 0.94 | 6.18 | 2.08 | 6.29 |
| `vabs.f32` + `vneg.f32` | 4.14 | 7.47 | 4.26 | 4.14 |
| `vneg.f64` | 3.58 | 4.15 | 3.90 | 4.17 |
| `vxor.i32` + `vadd.i32` | 0.92 | 4.29 | 2.35 | 4.24 |
| `vand` + `vadd.i32` | 0.92 | 4.27 | 2.43 | 4.21 |
| `vor` + `vadd.i32` | 0.92 | 4.17 | 2.34 | 4.21 |
| `vnot` + `vadd.i32` | 0.96 | 4.20 | 2.35 | 4.32 |
| `vmin.i32` + `vmax.u32` | 2.50 | 6.64 | 4.93 | 7.20 |
| `vmin.f32` + `vmax.f32` | 4.75 | 12.24 | 5.18 | 12.03 |
| `vfround.floor.f32` + `vadd.f32` | 4.43 | 4.60 | 4.68 | 4.49 |
| `vshift.gpr.sra.i64` | 0.29 | 3.57 | 0.61 | 3.56 |
| `vshift.vr.sra.i64` | 0.53 | 5.38 | 1.08 | 5.39 |
| `vcmp.eq.i32` + `vmask.any` | 2.03 | 2.84 | 2.98 | 2.70 |
| `vtail.mask.i32` + `vmask.not` + `vmask.all` | 1.30 | 3.77 | 2.66 | 4.79 |
| `vselect.i32` + `vadd.i32` | 1.30 | 6.28 | 3.08 | 6.39 |
| `vbroadcast.i32` | 0.59 | 1.07 | 1.24 | 0.92 |
| `vextract.i32` + `vinsert.i32` + `vadd.i32` | 0.92 | 3.51 | 1.99 | 3.36 |
| `vzip.lo.i32` + `vunzip.hi.i32` | 0.59 | 0.70 | 1.22 | 0.60 |
| `vzip.lo.i32` + `vunzip.hi.i32` + `vadd.i32` (feedback) | 1.88 | 6.88 | 2.01 | 6.92 |
| `vreverse.i32` | 0.74 | 4.29 | 1.33 | 5.44 |
| `vpermute.i32` | 4.56 | 7.97 | 5.10 | 8.41 |
| `vshuffle128.b` + `vadd.i8` | 8.37 | 4.28 | 18.00 | 4.22 |
| `vreduce.add.i32` + `vadd.i32` | 1.14 | 5.09 | 2.08 | 5.03 |
| `vavg.i32` | 2.57 | 5.04 | 2.84 | 5.88 |
| `vcvt.i2f.s.f32` + `vadd.i32` | 1.69 | 2.08 | 3.29 | 2.15 |
| `vcvt.f2i.sat.s.f32` + `vadd.f32` | 3.54 | 3.79 | 7.23 | 3.96 |
| `vcvt.widen.lo.i8` + `vcvt.narrow.wrap.i16` | 3.73 | 4.17 | 13.14 | 3.85 |
| F16/BF16 widen+narrow conversions | 5.60 | 6.89 | 13.16 | 12.76 |
| `vextmul.lo.i8` + `vadd.i8` | 4.24 | 3.79 | 12.32 | 4.00 |
| `vq15mulr.sat.i16` + `vdot2.i16.s` | 6.60 | 4.49 | 14.80 | 4.69 |
| `vextadd.pair.s.i8` + `vadd.i8` | 4.41 | 3.71 | 12.32 | 3.78 |
| `vgather.i32.s.masked` | 2.53 | 4.57 | 4.65 | 4.39 |
| `vdot4.s8s8.wrap` + `vadd.i32` | 4.20 | 6.19 | 8.82 | 6.34 |
| `vpopcnt.i32` + `vadd.i32` | 5.36 | 7.24 | 5.88 | 7.45 |
| masked `vload.i32` + `vadd.i32` + `vstore.i32` | 1.39 | 6.45 | 2.75 | 6.77 |
