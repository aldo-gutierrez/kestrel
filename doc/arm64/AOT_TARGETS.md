# macOS ARM64 AOT target

Use `kbc aot <input.kasm> --cpu arm64` to generate C for macOS ARM64. Compile
with `cc -std=c11 -O2 -ffp-contract=off generated.c -lm -o generated`. This is
also the `auto` target on Apple Silicon. See [ARM64.md](ARM64.md) for target
requirements and limitations.

## Measured vector kernels

The table measures native scalar C and generated ARM64 C from a working tree
based on revision `ca2641f`, including the ARM64 fast-path changes, on an Apple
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

The combined KBC input includes a non-taken path from its entry function to
every kernel so AOT reachability pruning keeps them in the generated C; the
native wrapper invokes each kernel directly.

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
| `vmov` | 2.17 | 2.32 | 2.24 | 3.41 |
| `vload.i32` + `vadd.i32` + `vstore.i32` | 7.55 | 8.77 | 10.58 | 10.40 |
| `vadd.i32` | 1.43 | 2.61 | 2.47 | 2.60 |
| `vsub.i16` | 3.07 | 4.35 | 4.43 | 4.29 |
| `vmul.i8` | 4.85 | 4.19 | 10.76 | 3.88 |
| `vmul.i64` | 1.50 | 2.77 | 0.98 | 2.68 |
| `vadd.f32` | 4.00 | 3.76 | 3.86 | 3.64 |
| `vfdiv.f32` | 4.69 | 4.56 | 6.29 | 4.47 |
| `vfma.f32` | 3.74 | 3.59 | 4.63 | 3.47 |
| `vfsqrt.f64` + `vadd.f64` | 7.45 | 7.50 | 7.84 | 7.47 |
| `vabs.i16` + `vneg.i16` | 2.77 | 4.44 | 4.08 | 4.38 |
| `vneg.i32` | 0.96 | 6.09 | 2.12 | 6.50 |
| `vabs.f32` + `vneg.f32` | 4.17 | 7.43 | 4.13 | 4.16 |
| `vneg.f64` | 3.61 | 4.25 | 3.71 | 4.04 |
| `vxor.i32` + `vadd.i32` | 0.98 | 4.18 | 2.38 | 4.15 |
| `vand` + `vadd.i32` | 0.93 | 4.28 | 2.40 | 4.12 |
| `vor` + `vadd.i32` | 0.92 | 4.12 | 2.38 | 4.13 |
| `vnot` + `vadd.i32` | 1.04 | 4.16 | 2.34 | 4.13 |
| `vmin.i32` + `vmax.u32` | 2.56 | 7.07 | 4.73 | 6.90 |
| `vmin.f32` + `vmax.f32` | 4.67 | 11.71 | 4.83 | 11.83 |
| `vfround.floor.f32` + `vadd.f32` | 4.51 | 4.52 | 4.41 | 4.47 |
| `vshift.gpr.sra.i64` | 0.29 | 3.60 | 0.59 | 3.63 |
| `vshift.vr.sra.i64` | 0.51 | 3.50 | 1.03 | 3.52 |
| `vcmp.eq.i32` + `vmask.any` | 2.15 | 2.84 | 2.86 | 2.68 |
| `vtail.mask.i32` + `vmask.not` + `vmask.all` | 1.30 | 3.75 | 2.51 | 4.67 |
| `vselect.i32` + `vadd.i32` | 1.35 | 4.10 | 2.76 | 4.18 |
| `vbroadcast.i32` | 0.59 | 1.03 | 1.19 | 0.90 |
| `vextract.i32` + `vinsert.i32` + `vadd.i32` | 0.93 | 3.70 | 1.96 | 3.32 |
| `vzip.lo.i32` + `vunzip.hi.i32` | 0.60 | 0.68 | 1.19 | 0.63 |
| `vzip.lo.i32` + `vunzip.hi.i32` + `vadd.i32` (feedback) | 0.72 | 4.76 | 1.99 | 4.69 |
| `vreverse.i32` | 0.77 | 4.12 | 1.32 | 5.49 |
| `vpermute.i32` | 4.56 | 8.03 | 4.93 | 8.95 |
| `vshuffle128.b` + `vadd.i8` | 8.48 | 4.29 | 17.93 | 4.09 |
| `vreduce.add.i32` + `vadd.i32` | 1.22 | 5.10 | 2.10 | 4.95 |
| `vavg.i32` | 2.69 | 7.50 | 2.84 | 7.93 |
| `vcvt.i2f.s.f32` + `vadd.i32` | 1.72 | 2.09 | 3.35 | 2.18 |
| `vcvt.f2i.sat.s.f32` + `vadd.f32` | 3.66 | 3.79 | 7.37 | 3.83 |
| `vcvt.widen.lo.i8` + `vcvt.narrow.wrap.i16` | 4.07 | 4.28 | 13.39 | 3.90 |
| F16/BF16 widen+narrow conversions | 5.68 | 6.69 | 13.54 | 12.53 |
| `vextmul.lo.i8` + `vadd.i8` | 4.28 | 3.82 | 12.55 | 3.94 |
| `vq15mulr.sat.i16` + `vdot2.i16.s` | 6.54 | 4.52 | 14.95 | 4.54 |
| `vextadd.pair.s.i8` + `vadd.i8` | 4.72 | 3.84 | 12.27 | 3.91 |
| `vgather.i32.s.masked` | 2.50 | 4.54 | 4.43 | 4.65 |
| `vdot4.s8s8.wrap` + `vadd.i32` | 4.46 | 6.31 | 8.82 | 6.15 |
| `vpopcnt.i32` + `vadd.i32` | 5.24 | 7.28 | 5.88 | 7.44 |
| masked `vload.i32` + `vadd.i32` + `vstore.i32` | 1.46 | 5.73 | 2.73 | 3.83 |
