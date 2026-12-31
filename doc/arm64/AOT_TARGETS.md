# macOS ARM64 AOT target

Use `kbc aot <input.kasm> --cpu arm64` to generate C for macOS ARM64. Compile
with `cc -std=c11 -O2 -ffp-contract=off generated.c -lm -o generated`. This is
also the `auto` target on Apple Silicon. See [ARM64.md](ARM64.md) for target
requirements and limitations.

## Measured vector kernels

The table measures native scalar C and generated ARM64 C from a working tree
based on revision `d09d361`, on an Apple M2 Max, macOS 27.3, using Apple
clang 21.0.0 on 2026-12-31. Values are nanoseconds per loop iteration: the
median of seven in-process `CLOCK_MONOTONIC` samples, each running 500,000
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
| `vmov` | 2.41 | 4.37 | 3.86 | 4.21 |
| `vload.i32` + `vadd.i32` + `vstore.i32` | 10.35 | 9.52 | 11.27 | 10.40 |
| `vadd.i32` | 1.24 | 2.45 | 2.40 | 2.47 |
| `vsub.i16` | 2.62 | 32.78 | 4.29 | 23.90 |
| `vmul.i8` | 4.04 | 3.46 | 10.69 | 3.48 |
| `vmul.i64` | 1.35 | 5.01 | 0.99 | 5.05 |
| `vadd.f32` | 3.73 | 3.49 | 3.52 | 3.46 |
| `vfdiv.f32` | 4.53 | 4.34 | 4.34 | 4.34 |
| `vfma.f32` | 3.46 | 3.46 | 3.49 | 3.44 |
| `vfsqrt.f64` + `vadd.f64` | 7.19 | 7.24 | 7.25 | 7.20 |
| `vabs.i16` + `vneg.i16` | 2.68 | 43.18 | 3.74 | 39.56 |
| `vneg.i32` | 0.94 | 2.21 | 2.05 | 1.97 |
| `vabs.f32` + `vneg.f32` | 4.03 | 7.16 | 4.13 | 4.04 |
| `vneg.f64` | 3.43 | 4.07 | 3.48 | 4.06 |
| `vxor.i32` + `vadd.i32` | 0.90 | 5.99 | 2.25 | 6.11 |
| `vand` + `vadd.i32` | 0.92 | 5.97 | 2.27 | 6.03 |
| `vor` + `vadd.i32` | 0.89 | 5.95 | 2.27 | 6.07 |
| `vnot` + `vadd.i32` | 0.94 | 6.03 | 2.28 | 6.01 |
| `vmin.i32` + `vmax.u32` | 2.49 | 6.99 | 4.63 | 7.16 |
| `vmin.f32` + `vmax.f32` | 4.59 | 15.64 | 4.68 | 26.75 |
| `vfround.floor.f32` + `vadd.f32` | 4.34 | 4.36 | 4.37 | 4.41 |
| `vshift.gpr.sra.i64` | 0.29 | 8.58 | 0.59 | 9.07 |
| `vshift.vr.sra.i64` | 0.52 | 5.18 | 1.03 | 5.30 |
| `vcmp.eq.i32` + `vmask.any` | 2.02 | 2.76 | 2.87 | 2.68 |
| `vtail.mask.i32` + `vmask.not` + `vmask.all` | 1.29 | 4.19 | 2.53 | 4.95 |
| `vselect.i32` + `vadd.i32` | 1.34 | 6.09 | 2.74 | 6.01 |
| `vbroadcast.i32` | 0.58 | 1.01 | 1.18 | 0.90 |
| `vextract.i32` + `vinsert.i32` + `vadd.i32` | 0.90 | 3.78 | 2.00 | 3.27 |
| `vzip.lo.i32` + `vunzip.hi.i32` | 0.57 | 0.70 | 1.14 | 0.60 |
| `vzip.lo.i32` + `vunzip.hi.i32` + `vadd.i32` (feedback) | 1.56 | 6.56 | 1.97 | 6.66 |
| `vreverse.i32` | 0.72 | 4.05 | 1.31 | 5.28 |
| `vpermute.i32` | 4.52 | 7.88 | 5.09 | 8.81 |
| `vshuffle128.b` + `vadd.i8` | 8.31 | 4.06 | 17.46 | 4.08 |
| `vreduce.add.i32` + `vadd.i32` | 1.11 | 5.22 | 2.02 | 4.89 |
| `vavg.i32` | 2.58 | 4.89 | 2.72 | 5.70 |
| `vcvt.i2f.s.f32` + `vadd.i32` | 1.70 | 2.02 | 3.23 | 2.15 |
| `vcvt.f2i.sat.s.f32` + `vadd.f32` | 3.55 | 3.60 | 7.10 | 3.72 |
| `vcvt.widen.lo.i8` + `vcvt.narrow.wrap.i16` | 3.78 | 16.46 | 12.94 | 34.81 |
| F16/BF16 widen+narrow conversions | 5.52 | 6.64 | 13.15 | 12.06 |
| `vextmul.lo.i8` + `vadd.i8` | 4.16 | 3.69 | 12.36 | 3.71 |
| `vq15mulr.sat.i16` + `vdot2.i16.s` | 6.38 | 4.36 | 14.42 | 4.45 |
| `vextadd.pair.s.i8` + `vadd.i8` | 4.44 | 3.64 | 12.22 | 3.63 |
| `vgather.i32.s.masked` | 2.40 | 7.41 | 4.54 | 9.91 |
| `vdot4.s8s8.wrap` + `vadd.i32` | 4.21 | 6.08 | 8.72 | 6.19 |
| `vpopcnt.i32` + `vadd.i32` | 4.96 | 7.09 | 5.69 | 7.21 |
| masked `vload.i32` + `vadd.i32` + `vstore.i32` | 1.45 | 6.40 | 2.69 | 6.58 |
