# x86 AOT CPU targets

The AOT generator supports SSE2-32, x86-64 SSE2, SSE4.1, AVX, and AVX2 CPU
targets. They share the KBC instruction selection and scalar/control-flow
emitter. SSE2-32 emits 32-bit x86 C with the same SSE2 vector lowering and
portable scalar helpers as the x86-64 SSE2 target. AVX2 uses native
256-bit integer lowering; AVX uses AVX1-safe integer helpers and native 256-bit
floating-point operations. SSE4.1 uses 128-bit XMM and software lane helpers
for the 256-bit vector representation. SSE2 also uses the shared software
vector layer, with SSE2-only fallbacks for operations that SSE4.1 and SSSE3
provide directly.

The [x86 target header emitter](../../src/aot_x86.rs) retains target feature
checks. Vector compatibility lowering is organized by operation family in
[aot_vector/compat](../../src/aot_vector/compat.rs); ARM64 also uses these
lowerings through its compatibility headers when no ARM64 fast path applies.
Common runtime, control-flow, scalar, vector, and memory emitters live under
[src/aot](../../src/aot.rs).

Select a target with `kbc aot <input.kasm> --cpu <auto|sse2-32|sse2|sse4.1|avx|avx2>`.
The default is `auto`: on x86-64 it selects AVX2 when the generator CPU reports
AVX2, FMA3, and F16C, otherwise AVX when available, then SSE4.1, then SSE2.
When the CLI itself runs on 32-bit x86, it selects SSE2-32 if SSE2 is available.
On macOS ARM64 it selects ARM64; on other non-x86 hosts it retains AVX2 as the
cross-generation default. AVX does not
imply AVX2, FMA3, or F16C.

Compile SSE2-32 output with GCC or Clang and a working 32-bit C toolchain:

```sh
cc -m32 -std=c11 -O2 -msse2 -mno-sse3 -mno-ssse3 -mno-sse4.1 -mno-sse4.2 \
  -mno-avx -mno-avx2 -mno-fma -mno-f16c -mno-popcnt -mno-lzcnt \
  -mno-sse4a -mno-bmi -mno-bmi2 generated.c -lm -o generated
```

The compiler and its C library must include 32-bit development support (for
example, the GCC multilib packages). SSE2-32 is an explicit cross-generation
target; `auto` selects SSE2-32 only when the KBC CLI itself is running as a
32-bit x86 program with SSE2.

## Measured instruction-kernel speedups

These are measured speedups on an AMD Ryzen 7 4800H with GCC 15.2.0. Each
microkernel runs 500,000 loop iterations; target and scalar-C times are medians
of seven in-process samples measured with `QueryPerformanceCounter`. The
`Scalar C` baseline is SSE2-targeted generated C compiled with
`-fno-tree-vectorize -fno-tree-slp-vectorize` and optional CPU dispatch disabled.
This disables compiler auto-vectorization, but explicit SSE2 operations in the
generated source remain. Each ISA target is compiled at `-O2` with its
target-specific flags below and optional CPUID dispatch enabled. The KBC
interpreter checks each kernel's result but is not the timing baseline.

The loop kernels feed results back and consume the active vector lanes to keep
the compiler from deleting unused work. These 49 cases cover representative
V256 forms of the vector instruction families and scalar special instructions;
they do not benchmark every lane type, selector, or V128 alias. Rows combining
mnemonics time that combined sequence, not an isolated instruction latency.
Ratios are scalar-C median divided by target median, rounded to two decimals;
they describe these kernels on this host, not portable whole-program guarantees.

To regenerate the measurements, run from the repository root on an x86-64
host supporting AVX2, FMA3, and F16C:

```powershell
python examples\target_cpu_benchmark.py --cc "C:\path\to\gcc.exe"
```

The compiler argument is optional when GCC or Clang is on `PATH` (or `CC` is
set). The script builds the KBC CLI and interpreter runner, verifies each
kernel's output against the interpreter, and writes the raw medians and a
copyable Markdown table under ignored `target\doc-cpu-bench`.

| Instruction / kernel | Scalar C | SSE2 | SSE4.1 | AVX | AVX2 |
|---|---:|---:|---:|---:|---:|
| `vmov` | 1.00x | 6.36x | 6.34x | 7.32x | 8.81x |
| `vload.i32` + `vadd.i32` + `vstore.i32` | 1.00x | 1.06x | 1.07x | 2.24x | 11.35x |
| `vadd.i32` | 1.00x | 1.02x | 1.01x | 1.25x | 8.22x |
| `vsub.i16` | 1.00x | 1.02x | 1.01x | 1.18x | 12.51x |
| `vmul.i8` | 1.00x | 1.33x | 1.32x | 3.67x | 83.69x |
| `vmul.i64` | 1.00x | 1.01x | 1.00x | 1.46x | 21.43x |
| `vadd.f32` | 1.00x | 3.88x | 3.69x | 4.53x | 4.52x |
| `vfdiv.f32` | 1.00x | 3.03x | 3.12x | 4.30x | 4.31x |
| `vfma.f32` | 1.00x | 1.04x | 1.03x | 1.01x | 75.42x |
| `vfsqrt.f64` + `vadd.f64` | 1.00x | 1.55x | 1.63x | 3.18x | 3.18x |
| `vabs.i16` + `vneg.i16` | 1.00x | 1.00x | 0.99x | 1.32x | 35.80x |
| `vneg.i32` | 1.00x | 1.07x | 1.07x | 1.45x | 18.18x |
| `vabs.f32` + `vneg.f32` | 1.00x | 1.81x | 1.82x | 2.37x | 15.56x |
| `vneg.f64` | 1.00x | 2.13x | 2.15x | 2.29x | 7.63x |
| `vxor.i32` + `vadd.i32` | 1.00x | 1.01x | 1.01x | 1.50x | 14.37x |
| `vand` + `vadd.i32` | 1.00x | 1.00x | 1.00x | 1.51x | 14.52x |
| `vor` + `vadd.i32` | 1.00x | 1.01x | 1.00x | 1.50x | 14.48x |
| `vnot` + `vadd.i32` | 1.00x | 1.01x | 1.01x | 1.35x | 13.21x |
| `vmin.i32` + `vmax.u32` | 1.00x | 1.00x | 1.00x | 1.76x | 20.50x |
| `vmin.f32` + `vmax.f32` | 1.00x | 1.84x | 1.87x | 13.90x | 47.30x |
| `vfround.floor.f32` + `vadd.f32` | 1.00x | 1.76x | 2.75x | 8.18x | 8.17x |
| `vshift.gpr.sra.i64` | 1.00x | 1.00x | 1.00x | 1.33x | 17.84x |
| `vshift.vr.sra.i64` | 1.00x | 0.98x | 1.00x | 1.41x | 18.74x |
| `vcmp.eq.i32` + `vmask.any` | 1.00x | 0.98x | 1.00x | 1.28x | 14.87x |
| `vtail.mask.i32` + `vmask.not` + `vmask.all` | 1.00x | 1.20x | 1.19x | 1.38x | 52.19x |
| `vselect.i32` + `vadd.i32` | 1.00x | 1.01x | 1.01x | 1.79x | 38.15x |
| `vbroadcast.i32` | 1.00x | 6.84x | 6.82x | 8.20x | 10.25x |
| `vextract.i32` + `vinsert.i32` + `vadd.i32` | 1.00x | 1.00x | 0.99x | 1.06x | 3.70x |
| `vzip.lo.i32` + `vunzip.hi.i32` | 1.00x | 1.06x | 1.08x | 1.25x | 50.77x |
| `vreverse.i32` | 1.00x | 0.95x | 0.95x | 1.35x | 7.42x |
| `vpermute.i32` | 1.00x | 1.13x | 1.13x | 1.97x | 19.34x |
| `vshuffle128.b` + `vadd.i8` | 1.00x | 1.01x | 1.01x | 1.21x | 88.18x |
| `vreduce.add.i32` + `vadd.i32` | 1.00x | 0.94x | 0.94x | 1.12x | 24.37x |
| `vavg.i32` | 1.00x | 1.06x | 1.05x | 1.20x | 27.75x |
| `vcvt.i2f.s.f32` + `vadd.i32` | 1.00x | 0.97x | 0.99x | 1.45x | 15.64x |
| `vcvt.f2i.sat.s.f32` + `vadd.f32` | 1.00x | 1.15x | 1.16x | 2.07x | 111.87x |
| `vcvt.widen.lo.i8` + `vcvt.narrow.wrap.i16` | 1.00x | 1.00x | 1.02x | 1.32x | 35.55x |
| F16/BF16 widen+narrow conversions | 1.00x | 1.11x | 1.11x | 3.44x | 314.74x |
| `vextmul.lo.i8` + `vadd.i8` | 1.00x | 1.00x | 1.00x | 1.04x | 36.21x |
| `vq15mulr.sat.i16` + `vdot2.i16.s` | 1.00x | 1.01x | 1.01x | 1.58x | 72.81x |
| `vextadd.pair.s.i8` + `vadd.i8` | 1.00x | 1.08x | 1.08x | 1.28x | 60.17x |
| `vgather.i32.s.masked` | 1.00x | 1.01x | 1.00x | 1.21x | 2.84x |
| `vdot4.s8s8.wrap` + `vadd.i32` | 1.00x | 1.05x | 1.05x | 4.14x | 249.33x |
| `vpopcnt.i32` + `vadd.i32` | 1.00x | 1.05x | 1.05x | 1.46x | 73.54x |
| masked `vload.i32` + `vadd.i32` + `vstore.i32` | 1.00x | 1.05x | 1.01x | 1.46x | 1.67x |
| Scalar `popcnt` | 1.00x | 0.99x | 0.88x | 1.01x | 24.34x |
| Scalar `clz` + `ctz` | 1.00x | 1.00x | 0.89x | 0.99x | 0.99x |
| Scalar `pext` + `pdep` | 1.00x | 1.00x | 0.96x | 1.00x | 1.00x |
| Scalar `crc32c.i64` | 1.00x | 43.88x | 43.47x | 88.52x | 88.73x |

The SSE2/SSE4.1/AVX/AVX2 target binaries keep runtime CPUID dispatch enabled.
On this Zen 2 CPU, CRC32C uses the SSE4.2 path, while the backend's AMD-family
policy leaves BMI2 PEXT/PDEP on the software fallback. GCC 15.2 with
`-mavx2 -mfma -mf16c` also enabled POPCNT and lowered the scalar helper to the
hardware instruction for the AVX2 result. These optional paths explain the
special-instruction rows and are not guarantees of every CPU in each target
tier. The earlier AVX2-only measurements in [AVX2.md](AVX2.md) use different
kernels and a different scalar baseline; their ratios are not directly
comparable to this table.

Compile SSE2-targeted output with GCC or Clang using:

```sh
cc -std=c11 -O2 -msse2 -mno-sse3 -mno-ssse3 -mno-sse4.1 -mno-sse4.2 \
  -mno-avx -mno-avx2 -mno-fma -mno-f16c -mno-popcnt -mno-lzcnt \
  -mno-sse4a -mno-bmi -mno-bmi2 generated.c -lm -o generated
```

The generated SSE2 source rejects compiler targets that enable extensions
beyond SSE2. SSE3, SSSE3, SSE4a, POPCNT, and LZCNT are not assumed or needed;
SSE4.2 CRC32 and BMI2 helpers remain separately runtime-dispatched
optimizations with portable fallbacks.

Compile SSE4.1-targeted output with GCC or Clang using:

```sh
cc -std=c11 -O2 -msse4.1 -mno-sse4.2 -mno-avx -mno-avx2 -mno-fma -mno-f16c \
  -mno-popcnt -mno-lzcnt -mno-sse4a -mno-bmi -mno-bmi2 generated.c -lm -o generated
```

The generated SSE4.1 source rejects compiler targets that enable SSE4.2, AVX,
POPCNT, LZCNT, SSE4a, BMI, FMA3, or F16C. SSE4.2 CRC32 and BMI2 helpers remain
separate runtime-dispatched optimizations with portable fallbacks, so they are
not required by SSE4.1-only CPUs such as Penryn or VIA Nano.

Compile AVX-targeted output with GCC or Clang using:

```sh
cc -std=c11 -O2 -mavx -mno-avx2 -mno-fma -mno-f16c -mno-popcnt \
  -mno-lzcnt -mno-sse4a -mno-bmi -mno-bmi2 generated.c -lm -o generated
```

The generated AVX source rejects compilation if AVX2, POPCNT, LZCNT, SSE4a,
BMI, FMA3, or F16C compiler features are enabled. Its 256-bit integer
operations use software lane helpers, and its FMA and half-precision
conversions use the existing software/C-library paths. SSE4.2 helpers are
independently selected at runtime and have portable fallbacks. AVX requires OS
support for YMM state; the AVX CPU feature probe includes OS-state validation.

Keep the shared instruction decoder/emitter in `src/aot_x86.rs`, AVX2-specific
native behavior in that tier's intrinsic output, AVX compatibility helpers in
`src/aot_x86_avx.rs`, and SSE-family vector helpers in
`src/aot_x86_sse41.rs` / `src/aot_x86_sse2.rs`.

See [SSE4.1.md](SSE4.1.md), [AVX.md](AVX.md), and
[AVX2.md](AVX2.md) for target mappings and lowering coverage.
