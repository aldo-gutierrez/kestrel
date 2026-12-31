# macOS ARM64 AOT target

Use `kbc aot <input.kasm> --cpu arm64` to generate C for macOS ARM64. Compile
with `cc -std=c11 -O2 -ffp-contract=off generated.c -lm -o generated`. This is
also the `auto` target on Apple Silicon. See [ARM64.md](ARM64.md) for target
requirements and limitations.

## Measured vector kernels

The measurements below are historical, from before the native V128 selection,
conversion, and direct-call optimizations. They are not current performance
measurements for those paths.

The table measures generated ARM64 C on an Apple M2 Max, macOS 27.3, using
Apple clang 21.0.0 with `-O2 -ffp-contract=off`. Values are nanoseconds per
loop iteration: the median of seven in-process `CLOCK_MONOTONIC` samples,
each running 500,000 iterations, divided by 500,000. Lower is faster.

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
or Clang on `PATH`. Raw median sample durations and a Markdown table are written
under ignored `target/doc-arm64-bench`.

| Instruction / kernel | V128 ns/iteration | V256 ns/iteration |
|---|---:|---:|
| `vmov` | 3.70 | 3.13 |
| `vload.i32` + `vadd.i32` + `vstore.i32` | 9.65 | 10.06 |
| `vadd.i32` | 2.47 | 2.49 |
| `vsub.i16` | 33.04 | 23.88 |
| `vmul.i8` | 240.88 | 246.03 |
| `vmul.i64` | 4.75 | 5.35 |
| `vadd.f32` | 3.46 | 3.45 |
| `vfdiv.f32` | 4.31 | 4.29 |
| `vfma.f32` | 3.46 | 3.45 |
| `vfsqrt.f64` + `vadd.f64` | 7.19 | 7.21 |
| `vabs.i16` + `vneg.i16` | 64.57 | 55.74 |
| `vneg.i32` | 2.18 | 1.93 |
| `vabs.f32` + `vneg.f32` | 6.96 | 4.07 |
| `vneg.f64` | 4.22 | 4.03 |
| `vxor.i32` + `vadd.i32` | 5.99 | 6.00 |
| `vand` + `vadd.i32` | 6.01 | 6.08 |
| `vor` + `vadd.i32` | 6.01 | 6.00 |
| `vnot` + `vadd.i32` | 5.94 | 5.97 |
| `vmin.i32` + `vmax.u32` | 6.72 | 6.92 |
| `vmin.f32` + `vmax.f32` | 10.74 | 22.17 |
| `vfround.floor.f32` + `vadd.f32` | 4.47 | 4.33 |
| `vshift.gpr.sra.i64` | 8.46 | 8.42 |
| `vshift.vr.sra.i64` | 5.17 | 5.14 |
| `vcmp.eq.i32` + `vmask.any` | 2.76 | 2.66 |
| `vtail.mask.i32` + `vmask.not` + `vmask.all` | 4.92 | 4.66 |
| `vselect.i32` + `vadd.i32` | 45.07 | 47.64 |
| `vbroadcast.i32` | 1.03 | 0.88 |
| `vextract.i32` + `vinsert.i32` + `vadd.i32` | 3.78 | 3.27 |
| `vzip.lo.i32` + `vunzip.hi.i32` | 66.44 | 64.91 |
| `vreverse.i32` | 4.02 | 5.37 |
| `vpermute.i32` | 7.68 | 8.36 |
| `vshuffle128.b` + `vadd.i8` | 227.38 | 231.69 |
| `vreduce.add.i32` + `vadd.i32` | 5.36 | 117.65 |
| `vavg.i32` | 5.03 | 5.92 |
| `vcvt.i2f.s.f32` + `vadd.i32` | 2.05 | 2.22 |
| `vcvt.f2i.sat.s.f32` + `vadd.f32` | 128.75 | 127.03 |
| `vcvt.widen.lo.i8` + `vcvt.narrow.wrap.i16` | 73.63 | 75.59 |
| F16/BF16 widen+narrow conversions | 24.15 | 188.14 |
| `vextmul.lo.i8` + `vadd.i8` | 67.22 | 177.16 |
| `vq15mulr.sat.i16` + `vdot2.i16.s` | 57.53 | 152.66 |
| `vextadd.pair.s.i8` + `vadd.i8` | 66.94 | 168.17 |
| `vgather.i32.s.masked` | 9.40 | 10.57 |
| `vdot4.s8s8.wrap` + `vadd.i32` | 289.32 | 290.19 |
| `vpopcnt.i32` + `vadd.i32` | 242.17 | 250.21 |
| masked `vload.i32` + `vadd.i32` + `vstore.i32` | 7.75 | 16.90 |
