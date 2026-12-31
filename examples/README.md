# Program Implementations

The workload specifications are in [`../doc/programs`](../doc/programs/README.md).
For compiler-backed builds and parity checks across the C, Rust, KBC, and AOT
implementations, run `cargo run -p xtask -- parity` from the repository root.
The runner uses GCC or Clang from `CC` or `PATH`; pass `--cc <compiler-path>`
to select one explicitly. AOT C is compiled and run for supported x86-64
targets and for macOS ARM64; other targets are checked for generation only.
The RLE codec, PPM image pipeline, quantized MLP, particle simulation, host
integration workload, and CPU instruction conformance workload have
implementations:

- `programs/rle_codec/rle_codec.kasm` — KBC assembly, including deterministic input generation,
  encoding, decoding, byte-for-byte roundtrip verification, and the result
  fingerprint in `r0`.
- `programs/rle_codec/rle_codec.c` — standalone C reference.
- `programs/rle_codec/rle_codec.rs` — standalone Rust reference.
- `programs/ppm-image-pipeline/ppm_image_pipeline.kasm` — KBC implementation of the 19-by-13 image
  pipeline, returning a fingerprint over output bytes, histogram, and lit count.
- `programs/ppm-image-pipeline/ppm_image_pipeline.c` — standalone C reference.
- `programs/ppm-image-pipeline/ppm_image_pipeline.rs` — standalone Rust reference.
- `programs/quantized_mlp/quantized_mlp.kasm` — KBC implementation of the deterministic 70-16-10
  quantized MLP; returns a fingerprint over accumulators, binary16 score bits,
  and predicted class.
- `programs/quantized_mlp/quantized_mlp.c` — standalone C reference.
- `programs/quantized_mlp/quantized_mlp.rs` — standalone Rust reference.
- `programs/particle_simulation/particle_simulation.kasm` — KBC implementation of the 9-particle,
  10-step binary64 simulation; returns a tolerance-stable state fingerprint.
- `programs/particle_simulation/particle_simulation.c` — standalone C reference.
- `programs/particle_simulation/particle_simulation.rs` — standalone Rust reference.
- `programs/host_integration/host_integration.kasm` — KBC module with a host `transform` import,
  exported worker and summary functions, atomics, per-thread TLS, and tagged
  exception handling.
- `programs/host_integration/host_integration.c` — C11 atomics/thread reference (uses `CreateThread` on
  Windows, pthreads on macOS, and C11 threads on other platforms).
- `programs/host_integration/host_integration.rs` — Rust thread-local, atomic, and tagged-error reference.
- `programs/invoices/invoices_c.kasm`, `programs/invoices/invoices_rust.kasm` — identical KBC invoice workloads
  linked against `programs/invoices/invoices_host.c` or `programs/invoices/invoices_host.rs`, respectively.
- `programs/ray_scene/ray_scene.kasm` — eight-pixel V256 ray tracer with an interactive camera.
- `programs/ray_scene/ray_scene.c`, `programs/ray_scene/ray_scene.rs` — scalar reference renderers; the C source
  also provides the AOT host's terminal and image-file services.
- `conformance/cpu_instruction_conformance.kasm` — a no-purpose instruction smoke
  program spanning scalar integer/FP and vector opcode families, with a
  reduction from VDOT4 and VGATHER as its observable result.
- `conformance/cpu_instruction_conformance.c` — scalar C reference for the expected
  VDOT4/GATHER reduction result.
- `conformance/cpu_instruction_conformance.rs` — Rust reference for the same result.
- `conformance/v128_width.kasm` — always-available V128 smoke fixture covering a V256 input passed
  through a V128 fastcall signature, V128 permute/reduction, and upper-half
  normalization, masked gather, dot product, FMA, and conversion; it returns
  `569`.
- `conformance/gpr_type_conformance.kasm` — representative portable i32 and GPR-held f32
  arithmetic, comparison, and conversion workload used for interpreter/AOT
  parity.
- `instructions/q15mulr_sat.kasm` — V128 proof of concept for Wasm's signed Q15 rounded,
  saturating multiply using the core `vq15mulr.sat.i16` opcode; returns `1`
  when all eight result lanes match.
- `instructions/i16_dot.kasm` — V128 proof of concept for Wasm's signed i16 pairwise dot
  product using the core `vdot2.i16.s` opcode; returns `1` when all four i32
  result lanes match, including i32 wraparound.
- `conformance/qmath_conformance.kasm` — V256 conformance fixture for Q15 saturation and
  signed i16 dot wraparound; exercises both core opcodes.
- `conformance/extmul_conformance.kasm` — V256 conformance fixture for all signed/unsigned
  widths and low/high halves of `vextmul`; returns `1` when all result lanes
  match.
- `instructions/pairwise_extadd.kasm` — V128 conformance example for the core
  `vextadd.pair` opcode, covering signed/unsigned i8→i16 and i16→i32 forms.
- `conformance/aot_tls_eh.kasm` — AOT regression fixture for TLS memory access, nested
  exception catches, `exnref` rethrow, and drop; the parity script compiles and
  runs its generated C.
- `conformance/aot_call_state.kasm` — direct-call register restoration and exception-unwind
  regression across AOT targets.
- `conformance/arm64_v128_boundaries.kasm` — ARM64 V128 selection, conversion, arithmetic,
  and masked-memory regression, including mixed-width masks and upper-half zeroing.
- `conformance/arm64_v256_boundaries.kasm` — ARM64 V256 selection, arithmetic, aliasing,
  and masked-memory regression, including mixed-width masks and partial stores.
- `conformance/arm64_v128_fp16_exhaustive.kasm`, `conformance/arm64_v256_fp16_exhaustive.kasm` —
  F16/BF16 widening and narrowing regressions over every 16-bit input pattern
  plus selected F32 rounding and NaN cases.
- `conformance/arm64_v128_masked_load_trap.kasm`, `conformance/arm64_v128_masked_store_trap.kasm`,
  `conformance/arm64_v256_masked_load_trap.kasm`, `conformance/arm64_v256_masked_store_trap.kasm` —
  active out-of-bounds masked-memory trap regressions.
- `conformance/vector_roundeven.kasm` — AOT regression for preserving negative zero when
  rounding vector lanes to nearest, ties to even.

## Interactive ray scene

This orthographic ray tracer renders three colored spheres and their directional
shadows on a backdrop. KBC computes eight pixels at a time using V256 floating-point
arithmetic, comparisons, masks, and square roots. The C and Rust programs are
scalar references. All three produce a 320-by-180 binary PPM image.

After each render, enter a command followed by Enter: `w`/`a`/`s`/`d` pan the
camera, `+`/`-` zoom, `r` resets, and `q` quits. Pan steps are 0.25 world units;
zoom has three levels. Each render **replaces `ray_scene.ppm` in the current
directory**. Open it in an image viewer and reload it after moving the camera.
EOF also quits.

On macOS ARM64, build and run the KBC AOT version from the repository root:

```sh
cargo build --bin kbc
target/debug/kbc aot examples/programs/ray_scene/ray_scene.kasm --cpu arm64 -o target/ray_scene_aot.c
cc -std=c11 -O2 -ffp-contract=off -DKBC_SCENE_HOST target/ray_scene_aot.c examples/programs/ray_scene/ray_scene.c -lm -o target/ray_scene_aot
target/ray_scene_aot
```

Build and run either reference with:

```sh
cc -std=c11 -O2 -ffp-contract=off examples/programs/ray_scene/ray_scene.c -lm -o target/ray_scene_c
rustc --edition=2024 -O examples/programs/ray_scene/ray_scene.rs -o target/ray_scene_rust
target/ray_scene_c
# or: target/ray_scene_rust
```

`cargo run -p xtask -- ray-scene` builds all three and compares the full images
across camera commands, allowing at most one value per color channel for
floating-point differences. It also checks invalid input and image-write
failures. The cross-language parity command includes these checks on supported
AOT hosts. The KBC module needs host imports for camera input and image output,
so `kbc run` alone cannot run it.

## Threaded invoices

The KBC program allocates one shared heap, generates 16-byte invoice records
(ID and amount in cents), and sums them in KBC worker callbacks on native
threads. The host chooses the available CPU count, capped at the invoice count,
and joins all workers. Each worker reports progress every 100 invoices and on
completion. The host writes the grand total in cents to `invoice_total.txt` in
the current directory, replacing any previous file. Enter a nonnegative count,
or press Enter (or provide EOF) for 10,000. Invoice amounts are pseudorandom
with a fixed seed so both implementations produce reproducible totals.

On macOS ARM64, build and run each variant from the repository root:

```sh
cargo build --bin kbc
target/debug/kbc aot examples/programs/invoices/invoices_c.kasm --cpu arm64 -o target/invoices_c.c
cc -std=c11 -O2 -ffp-contract=off target/invoices_c.c examples/programs/invoices/invoices_host.c -pthread -lm -o target/invoices_c
target/invoices_c

target/debug/kbc aot examples/programs/invoices/invoices_rust.kasm --cpu arm64 -o target/invoices_rust.c
rustc --edition=2024 -O --crate-type staticlib examples/programs/invoices/invoices_host.rs -o target/libinvoices_host.a
cc -std=c11 -O2 -ffp-contract=off target/invoices_rust.c target/libinvoices_host.a -pthread -lm -o target/invoices_rust
target/invoices_rust
```

`cargo run -p xtask -- invoices` builds and checks both hosts, including
input, totals, worker progress, and the output file. The broader parity command
also runs these checks on Linux and macOS. On x86-64, use the CPU target and compiler flags in
`../doc/x86/AOT_TARGETS.md` and a Rust static library compatible with the C linker.

The AOT native boundary currently supports `kbc_host_`/`kbc_export_` C symbol
names with up to eight `u64` arguments and one `u64` result. The host calls
`kbc_heap_alloc(size)` and `kbc_heap_free(ptr)` to manage a single 32-byte-aligned,
checked allocation; allocation must precede starting workers, and all workers must be
joined before freeing it. Concurrent callbacks use separate guest stacks;
same-thread reentry is rejected. A free while a callback is active fails. The
host must synchronize shared guest data and must not start a callback after the
heap is freed.
This is not yet a general allocator, dynamic linker, or interpreter heap API.
The interpreter can execute host calls, but cannot currently run this shared
heap/threaded workload.

## Other programs

From the repository root, run the KBC and Rust versions with:

```powershell
cargo run -- asm examples\programs\rle_codec\rle_codec.kasm -o target\debug\rle_codec.kbc
cargo run -- run target\debug\rle_codec.kbc
rustc --edition=2024 examples\programs\rle_codec\rle_codec.rs -o target\debug\rle_codec_rs.exe
target\debug\rle_codec_rs.exe
cargo run -- asm examples\programs\ppm-image-pipeline\ppm_image_pipeline.kasm -o target\debug\ppm.kbc
cargo run -- run target\debug\ppm.kbc
rustc --edition=2024 examples\programs\ppm-image-pipeline\ppm_image_pipeline.rs -o target\debug\ppm_rs.exe
target\debug\ppm_rs.exe
cargo run -- asm examples\programs\quantized_mlp\quantized_mlp.kasm -o target\debug\quantized_mlp.kbc
cargo run -- run target\debug\quantized_mlp.kbc
rustc --edition=2024 examples\programs\quantized_mlp\quantized_mlp.rs -o target\debug\quantized_mlp_rs.exe
target\debug\quantized_mlp_rs.exe
cargo run -- asm examples\programs\particle_simulation\particle_simulation.kasm -o target\debug\particle_simulation.kbc
cargo run -- run target\debug\particle_simulation.kbc
rustc --edition=2024 examples\programs\particle_simulation\particle_simulation.rs -o target\debug\particle_simulation_rs.exe
target\debug\particle_simulation_rs.exe
cargo run -- asm examples\conformance\cpu_instruction_conformance.kasm -o target\debug\cpu_instructions.kbc
cargo run -- run target\debug\cpu_instructions.kbc
cargo run -- asm examples\conformance\gpr_type_conformance.kasm -o target\debug\gpr_types.kbc
cargo run -- run target\debug\gpr_types.kbc
cargo run -- asm examples\instructions\q15mulr_sat.kasm -o target\debug\q15mulr_sat.kbc
cargo run -- run target\debug\q15mulr_sat.kbc
cargo run -- asm examples\instructions\i16_dot.kasm -o target\debug\i16_dot.kbc
cargo run -- run target\debug\i16_dot.kbc
cargo run -- asm examples\conformance\qmath_conformance.kasm -o target\debug\qmath_conformance.kbc
cargo run -- run target\debug\qmath_conformance.kbc
cargo run -- asm examples\conformance\extmul_conformance.kasm -o target\debug\extmul_conformance.kbc
cargo run -- run target\debug\extmul_conformance.kbc
cargo run -- asm examples\instructions\pairwise_extadd.kasm -o target\debug\pairwise_extadd.kbc
cargo run -- run target\debug\pairwise_extadd.kbc
rustc --edition=2024 examples\conformance\cpu_instruction_conformance.rs -o target\debug\cpu_instructions_rs.exe
target\debug\cpu_instructions_rs.exe
cargo test --test programs host_integration_matches_reference_fingerprint
rustc --edition=2024 examples\programs\host_integration\host_integration.rs -o target\debug\host_integration_rs.exe
target\debug\host_integration_rs.exe
cargo test --test programs
```

With MSVC available, build and run the C reference with:

```powershell
cl /nologo /std:c11 /O2 /W4 examples\programs\rle_codec\rle_codec.c /Fe:target\debug\rle_codec_c.exe
target\debug\rle_codec_c.exe
cl /nologo /std:c11 /O2 /W4 examples\programs\ppm-image-pipeline\ppm_image_pipeline.c /Fe:target\debug\ppm_c.exe
target\debug\ppm_c.exe
cl /nologo /std:c11 /O2 /W4 examples\programs\quantized_mlp\quantized_mlp.c /Fe:target\debug\quantized_mlp_c.exe
target\debug\quantized_mlp_c.exe
cl /nologo /std:c11 /O2 /W4 examples\programs\particle_simulation\particle_simulation.c /Fe:target\debug\particle_simulation_c.exe
target\debug\particle_simulation_c.exe
cl /nologo /std:c11 /O2 /W4 examples\conformance\cpu_instruction_conformance.c /Fe:target\debug\cpu_instructions_c.exe
target\debug\cpu_instructions_c.exe
```

The host integration KBC module requires a Rust host harness; it cannot run via
the standalone `kbc run` command or the current AOT backend. In the Cargo test
harness, module calls are mutex-protected because `Module` requires mutable
access, while each worker still runs on a distinct host thread and gets its own
KBC TLS block. The C11 MinGW executable depends on `libwinpthread-1.dll`; keep
CLion's MinGW `bin` directory on `PATH` when running it.

Build the host C reference with MinGW (with CLion's MinGW `bin` directory on
`PATH`):

```powershell
gcc -std=c11 -O2 examples\programs\host_integration\host_integration.c -o target\debug\host_integration_c.exe
target\debug\host_integration_c.exe
```

The CPU instruction corpus builds through the AVX2 AOT backend:

```powershell
cargo run -- aot examples\conformance\cpu_instruction_conformance.kasm -o target\debug\cpu_instructions_aot.c
gcc -std=c11 -O2 -mavx2 -mfma -mf16c target\debug\cpu_instructions_aot.c -lm -o target\debug\cpu_instructions_aot.exe
target\debug\cpu_instructions_aot.exe
```

The CPU corpus is a no-purpose smoke test: every scalar/FP/vector instruction
opcode appears in the KBC module, but only the VDOT4 and GATHER reductions
contribute to `result=594`. It checks assembly, AOT generation, compilation,
and execution; it is not exhaustive coverage of every instruction's lane
types, flags, or edge cases.

The GPR-type fixture separately exercises always-enabled i32 and GPR-held
f32 instructions and is compiled and compared by the cross-language parity
script.

The V128 fixture is compiled and compared between the interpreter and AVX2 AOT
by the cross-language parity script. It can also be run manually with:

```powershell
cargo run -- asm examples\conformance\v128_width.kasm -o target\debug\v128_width.kbc
cargo run -- run target\debug\v128_width.kbc
cargo run -- aot examples\conformance\v128_width.kasm -o target\debug\v128_width_aot.c
gcc -std=c11 -O2 -mavx2 -mfma -mf16c target\debug\v128_width_aot.c -lm -o target\debug\v128_width_aot.exe
target\debug\v128_width_aot.exe
```

Measure the reference interpreter's `vextmul` versus widen-plus-multiply
sequence, and emit the corresponding AOT C for native comparison:

```powershell
cargo run --release --example extmul_benchmark
gcc -std=c11 -O2 -mavx2 -mfma -mf16c target\extmul-benchmark\sequence.c -o target\extmul-benchmark\sequence.exe
gcc -std=c11 -O2 -mavx2 -mfma -mf16c target\extmul-benchmark\extended.c -o target\extmul-benchmark\extended.exe
Measure-Command { target\extmul-benchmark\sequence.exe | Out-Null }
Measure-Command { target\extmul-benchmark\extended.exe | Out-Null }
```

Compare the Q15 and i16-dot opcodes against their KBC software sequences.
The benchmark checks matching results, measures the interpreter, and emits AOT
C files for the AVX2 timing comparison:

```powershell
cargo run --release --example qmath_benchmark
gcc -std=c11 -O2 -mavx2 -mfma -mf16c target\qmath-benchmark\q15_sequence.c -o target\qmath-benchmark\q15_sequence.exe
gcc -std=c11 -O2 -mavx2 -mfma -mf16c target\qmath-benchmark\q15_opcode.c -o target\qmath-benchmark\q15_opcode.exe
gcc -std=c11 -O2 -mavx2 -mfma -mf16c target\qmath-benchmark\dot_i16_sequence.c -o target\qmath-benchmark\dot_i16_sequence.exe
gcc -std=c11 -O2 -mavx2 -mfma -mf16c target\qmath-benchmark\dot_i16_opcode.c -o target\qmath-benchmark\dot_i16_opcode.exe
Measure-Command { target\qmath-benchmark\q15_sequence.exe | Out-Null }
Measure-Command { target\qmath-benchmark\q15_opcode.exe | Out-Null }
Measure-Command { target\qmath-benchmark\dot_i16_sequence.exe | Out-Null }
Measure-Command { target\qmath-benchmark\dot_i16_opcode.exe | Out-Null }
```

The references print their detailed byte output, summaries, and checksums. Each
KBC entry returns the same 64-bit result fingerprint as `result=` in its
references; the CLI displays it as a decimal `r0` value. The PPM AOT output
uses AVX2 loads/stores for the 224-byte output prefix and scalar accesses for
the 23-byte tail.

Generate and compile the PPM AOT version with an AVX2/FMA3/F16C-enabled C compiler:

```powershell
cargo run -- aot examples\programs\ppm-image-pipeline\ppm_image_pipeline.kasm -o target\debug\ppm_aot.c
gcc -std=c11 -O2 -mavx2 -mfma -mf16c target\debug\ppm_aot.c -o target\debug\ppm_aot.exe
target\debug\ppm_aot.exe
```

The quantized MLP also builds through `kbc aot` and the AVX2/FMA3/F16C-enabled C compiler:

```powershell
cargo run -- aot examples\programs\quantized_mlp\quantized_mlp.kasm -o target\debug\quantized_mlp_aot.c
gcc -std=c11 -O2 -mavx2 -mfma -mf16c target\debug\quantized_mlp_aot.c -o target\debug\quantized_mlp_aot.exe
target\debug\quantized_mlp_aot.exe
```

The particle simulation AOT executable uses scalar floating-point lowering and
links the math library:

```powershell
cargo run -- aot examples\programs\particle_simulation\particle_simulation.kasm -o target\debug\particle_simulation_aot.c
gcc -std=c11 -O2 -mavx2 -mfma -mf16c -ffp-contract=off target\debug\particle_simulation_aot.c -lm -o target\debug\particle_simulation_aot.exe
target\debug\particle_simulation_aot.exe
```

Generate and compile the instruction corpus AOT version:

```powershell
cargo run -- aot examples\conformance\cpu_instruction_conformance.kasm -o target\debug\cpu_instructions_aot.c
gcc -std=c11 -O2 -mavx2 -mfma -mf16c target\debug\cpu_instructions_aot.c -lm -o target\debug\cpu_instructions_aot.exe
target\debug\cpu_instructions_aot.exe
```
