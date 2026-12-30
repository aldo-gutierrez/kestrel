# x86 AOT CPU targets

The AOT generator supports SSE2, SSE4.1, AVX, and AVX2 CPU targets. They share
the KBC instruction selection and scalar/control-flow emitter. AVX2 uses native
256-bit integer lowering; AVX uses AVX1-safe integer helpers and native 256-bit
floating-point operations. SSE4.1 uses 128-bit XMM and software lane helpers
for the 256-bit vector representation. SSE2 also uses the shared software
vector layer, with SSE2-only fallbacks for operations that SSE4.1 and SSSE3
provide directly.

Select a target with `kbc aot <input.kasm> --cpu <auto|sse2|sse4.1|avx|avx2>`.
The default is `auto`: on x86 it selects AVX2 when the generator CPU reports
AVX2, FMA3, and F16C, otherwise AVX when available, then SSE4.1, then SSE2. On
macOS ARM64 it selects ARM64; on other non-x86 hosts it retains AVX2 as the
cross-generation default. AVX does not
imply AVX2, FMA3, or F16C.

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
cc -std=c11 -O2 -mavx -mno-avx2 -mno-fma -mno-f16c generated.c -lm -o generated
```

The generated AVX source rejects compilation if AVX2, FMA3, or F16C compiler
features are enabled. Its 256-bit integer operations use software lane helpers,
and its FMA and half-precision conversions use the existing software/C-library
paths. SSE4.2 helpers are independently selected at runtime and have portable
fallbacks. AVX requires OS support for YMM state; the AVX CPU feature probe
includes OS-state validation.

Keep the shared instruction decoder/emitter in `src/aot_x86.rs`, AVX2-specific
native behavior in that tier's intrinsic output, AVX compatibility helpers in
`src/aot_x86_avx.rs`, and SSE-family vector helpers in
`src/aot_x86_sse41.rs` / `src/aot_x86_sse2.rs`.

See [SSE4.1.md](../SSE4.1.md), [AVX.md](../AVX.md), and
[AVX2.md](../AVX2.md) for target mappings and lowering coverage.
