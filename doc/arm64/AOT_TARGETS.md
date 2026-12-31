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

The 45 cases reuse the vector kernels from the
[x86 benchmark](../x86/AOT_TARGETS.md), with V128 aliases and matching active
lane counts for the first column. Each result is checked against the KBC
interpreter. Labels identify representative operations, not necessarily every
operation in the loop: kernels also contain feedback, loop control, and in
some cases extra vector operations or memory accesses. `vmask.any` and
`vmask.all` are observed after their respective loops, not on every
iteration. Compiler optimizations can change or eliminate work, and the
timings include setup and result extraction. These are not isolated hardware
instruction latencies or guarantees for other CPUs, compilers, or workloads;
they are not directly comparable to the x86 scalar-C speedup ratios.

Regenerate on macOS ARM64 from the repository root:

```sh
python3 examples/arm64_target_benchmark.py --cc /usr/bin/clang
```

The compiler argument is optional; the script also accepts `CC`, or finds GCC
or Clang on `PATH`. Median sample durations and a Markdown table are written
under ignored `target/doc-arm64-bench`.

| Instruction / kernel | V128 ns/iteration | V256 ns/iteration |
|---|---:|---:|
| `vmov` | 1.64 | 2.18 |
| `vload.i32` + `vadd.i32` + `vstore.i32` | 6.45 | 10.10 |
| `vadd.i32` | 2.02 | 2.61 |
| `vsub.i16` | 35.59 | 24.98 |
| `vmul.i8` | 251.73 | 249.58 |
| `vmul.i64` | 4.91 | 5.16 |
| `vadd.f32` | 3.65 | 3.60 |
| `vfdiv.f32` | 4.40 | 4.34 |
| `vfma.f32` | 3.44 | 3.60 |
| `vfsqrt.f64` + `vadd.f64` | 7.32 | 7.33 |
| `vabs.i16` + `vneg.i16` | 44.20 | 40.77 |
| `vneg.i32` | 2.20 | 1.99 |
| `vabs.f32` + `vneg.f32` | 7.14 | 4.17 |
| `vneg.f64` | 4.50 | 4.26 |
| `vxor.i32` + `vadd.i32` | 6.42 | 6.15 |
| `vand` + `vadd.i32` | 6.25 | 6.09 |
| `vor` + `vadd.i32` | 6.32 | 6.16 |
| `vnot` + `vadd.i32` | 6.21 | 6.17 |
| `vmin.i32` + `vmax.u32` | 6.85 | 7.10 |
| `vmin.f32` + `vmax.f32` | 16.32 | 22.73 |
| `vfround.floor.f32` + `vadd.f32` | 4.49 | 4.31 |
| `vshift.gpr.sra.i64` | 8.96 | 8.88 |
| `vshift.vr.sra.i64` | 5.48 | 5.25 |
| `vcmp.eq.i32` + `vmask.any` | 2.79 | 2.66 |
| `vtail.mask.i32` + `vmask.not` + `vmask.all` | 3.71 | 4.98 |
| `vselect.i32` + `vadd.i32` | 5.81 | 6.22 |
| `vbroadcast.i32` | 1.04 | 0.88 |
| `vextract.i32` + `vinsert.i32` + `vadd.i32` | 3.71 | 3.34 |
| `vzip.lo.i32` + `vunzip.hi.i32` | 67.46 | 68.51 |
| `vreverse.i32` | 4.20 | 5.45 |
| `vpermute.i32` | 9.00 | 8.92 |
| `vshuffle128.b` + `vadd.i8` | 207.79 | 211.29 |
| `vreduce.add.i32` + `vadd.i32` | 4.95 | 116.23 |
| `vavg.i32` | 5.41 | 6.04 |
| `vcvt.i2f.s.f32` + `vadd.i32` | 2.09 | 2.18 |
| `vcvt.f2i.sat.s.f32` + `vadd.f32` | 3.83 | 129.11 |
| `vcvt.widen.lo.i8` + `vcvt.narrow.wrap.i16` | 16.91 | 35.04 |
| F16/BF16 widen+narrow conversions | 6.66 | 12.61 |
| `vextmul.lo.i8` + `vadd.i8` | 3.81 | 3.85 |
| `vq15mulr.sat.i16` + `vdot2.i16.s` | 4.44 | 4.43 |
| `vextadd.pair.s.i8` + `vadd.i8` | 3.68 | 3.68 |
| `vgather.i32.s.masked` | 7.85 | 10.28 |
| `vdot4.s8s8.wrap` + `vadd.i32` | 287.61 | 289.16 |
| `vpopcnt.i32` + `vadd.i32` | 247.30 | 253.95 |
| masked `vload.i32` + `vadd.i32` + `vstore.i32` | 6.60 | 6.79 |
