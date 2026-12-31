# macOS ARM64 AOT target

Use `kbc aot <input.kasm> --cpu arm64` to generate C for macOS ARM64. Compile
with `cc -std=c11 -O2 -ffp-contract=off generated.c -lm -o generated`. This is
also the `auto` target on Apple Silicon. See [ARM64.md](ARM64.md) for target
requirements and limitations.

## Measured vector kernels

The table measures generated ARM64 C from a working tree based on revision
`a8babe2`, including the V128 and V256 NEON changes, on an Apple M2 Max, macOS
27.3, using Apple clang 21.0.0 with `-O2 -ffp-contract=off` on 2026-12-30.
Values are nanoseconds per loop iteration: the median of seven in-process
`CLOCK_MONOTONIC` samples, each running 500,000 iterations, divided by
500,000. Lower is faster.

V128 and V256 are **KBC logical widths**, not ARM instruction widths. ARM64
NEON is 128-bit; the backend uses selected NEON primitives and software helpers
for other operations. V256 can require multiple operations, while V128 results
also clear the upper half of the 256-bit KBC register. V256 processes twice as
many lanes, so the columns are not equal-work throughput comparisons.

The 46 cases include the vector kernels from the
[x86 benchmark](../x86/AOT_TARGETS.md), with V128 aliases and matching active
lane counts for the first column, plus a zip/unzip feedback case. Each result
is checked against the KBC interpreter. Labels identify representative
operations, not necessarily every operation in the loop: kernels also contain
feedback, loop control, and in
some cases extra vector operations or memory accesses. `vmask.any` and
`vmask.all` are observed after their respective loops, not on every
iteration. Compiler optimizations can change or eliminate work, and the
timings include setup and result extraction. These are not isolated hardware
instruction latencies or guarantees for other CPUs, compilers, or workloads;
they are not directly comparable to the x86 scalar-C speedup ratios.

The compiler simplifies the original zip/unzip loop to lane moves, so its
timing does not measure those instructions. The separate feedback case
retains zip and unzip operations but also includes an add.

Regenerate on macOS ARM64 from the repository root:

```sh
python3 examples/arm64_target_benchmark.py --cc /usr/bin/clang
```

The compiler argument is optional; the script also accepts `CC`, or finds GCC
or Clang on `PATH`. Median sample durations and a Markdown table are written
under ignored `target/doc-arm64-bench`.

| Instruction / kernel | V128 ns/iteration | V256 ns/iteration |
|---|---:|---:|
| `vmov` | 2.34 | 1.96 |
| `vload.i32` + `vadd.i32` + `vstore.i32` | 6.66 | 8.13 |
| `vadd.i32` | 2.91 | 2.27 |
| `vsub.i16` | 33.92 | 24.29 |
| `vmul.i8` | 3.54 | 3.56 |
| `vmul.i64` | 4.91 | 5.22 |
| `vadd.f32` | 3.63 | 3.61 |
| `vfdiv.f32` | 4.58 | 4.51 |
| `vfma.f32` | 3.58 | 3.58 |
| `vfsqrt.f64` + `vadd.f64` | 7.47 | 7.47 |
| `vabs.i16` + `vneg.i16` | 44.71 | 41.06 |
| `vneg.i32` | 2.26 | 2.01 |
| `vabs.f32` + `vneg.f32` | 7.31 | 4.18 |
| `vneg.f64` | 4.45 | 4.32 |
| `vxor.i32` + `vadd.i32` | 6.38 | 6.31 |
| `vand` + `vadd.i32` | 6.29 | 6.21 |
| `vor` + `vadd.i32` | 6.27 | 6.29 |
| `vnot` + `vadd.i32` | 6.18 | 6.36 |
| `vmin.i32` + `vmax.u32` | 6.91 | 6.97 |
| `vmin.f32` + `vmax.f32` | 16.14 | 24.42 |
| `vfround.floor.f32` + `vadd.f32` | 4.56 | 4.48 |
| `vshift.gpr.sra.i64` | 8.81 | 8.83 |
| `vshift.vr.sra.i64` | 5.42 | 5.49 |
| `vcmp.eq.i32` + `vmask.any` | 2.86 | 2.68 |
| `vtail.mask.i32` + `vmask.not` + `vmask.all` | 5.09 | 4.17 |
| `vselect.i32` + `vadd.i32` | 5.75 | 6.32 |
| `vbroadcast.i32` | 1.04 | 0.96 |
| `vextract.i32` + `vinsert.i32` + `vadd.i32` | 3.74 | 3.34 |
| `vzip.lo.i32` + `vunzip.hi.i32` | 0.54 | 0.60 |
| `vzip.lo.i32` + `vunzip.hi.i32` + `vadd.i32` (feedback) | 6.85 | 6.94 |
| `vreverse.i32` | 4.35 | 5.50 |
| `vpermute.i32` | 7.81 | 9.14 |
| `vshuffle128.b` + `vadd.i8` | 4.27 | 4.15 |
| `vreduce.add.i32` + `vadd.i32` | 5.30 | 5.10 |
| `vavg.i32` | 5.32 | 6.12 |
| `vcvt.i2f.s.f32` + `vadd.i32` | 2.06 | 2.21 |
| `vcvt.f2i.sat.s.f32` + `vadd.f32` | 3.73 | 3.81 |
| `vcvt.widen.lo.i8` + `vcvt.narrow.wrap.i16` | 16.88 | 36.18 |
| F16/BF16 widen+narrow conversions | 6.67 | 12.64 |
| `vextmul.lo.i8` + `vadd.i8` | 3.87 | 3.92 |
| `vq15mulr.sat.i16` + `vdot2.i16.s` | 4.45 | 4.70 |
| `vextadd.pair.s.i8` + `vadd.i8` | 3.72 | 3.78 |
| `vgather.i32.s.masked` | 7.74 | 10.06 |
| `vdot4.s8s8.wrap` + `vadd.i32` | 6.46 | 6.24 |
| `vpopcnt.i32` + `vadd.i32` | 7.29 | 7.40 |
| masked `vload.i32` + `vadd.i32` + `vstore.i32` | 6.51 | 6.70 |
