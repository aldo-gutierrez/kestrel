# kestrel
Kestrel VM

Kestrel is an experimental project for a portable, low-level CPU bytecode format called Kestrel Bytecode (KBC). KBC is designed as a deterministic, fixed-width binary target. This repository currently provides KBC v1.0 and its complete implemented instruction set, a Rust reference interpreter, an assembler and disassembler, a verifier, and x86 SSE2-32/SSE2/SSE4.1/AVX/AVX2 and macOS ARM64 AOT-to-C targets.

The fixed-width instructions and linear-pass verification are intended to make KBC straightforward to implement. This repository does not yet include a JIT or C, C++, or Rust source-to-KBC compiler frontend. The C and Rust sources in `examples/programs` are reference workloads or host libraries, not compiler frontends. The AOT backend generates C for 32-bit x86 with SSE2, x86-64, and macOS ARM64; RISC-V and other ARM64 platforms are not implemented.

The project roadmap includes exploring support for running .NET CLR, Java Virtual Machine bytecode, Python, PHP, WebAssembly, and other bytecode formats on top of KBC, as well as future bytecode-to-bytecode translation. These are planned directions, not capabilities provided by the current implementation.

See [WASM3_PLAN.md](WASM3_PLAN.md) for the proposed WebAssembly Core 3.0
comparison and bytecode translation roadmap.

See [WASM3_PATH.md](WASM3_PATH.md) for the KBC support categories, host-runtime
boundary, and planned Wasm-to-KBC execution path.

See

[SPEC.md](doc/SPEC.md) for more details.

[V128.md](doc/V128.md) for the always-available 128-bit vector mode and
encoding rules.

[MATRIX.md](doc/MATRIX.md) for a language and runtime matrix.

[programs/README.md](doc/programs/README.md) for the planned cross-language
workloads and benchmark contract.

## Rust reference interpreter

The Rust reference interpreter parses and verifies KBC v1.0 modules before
execution and implements the complete currently allocated instruction set.
TLS, exception handling, atomics, strict single-rounded FMA, gather, V128
operations, typed GPR selectors, and all SIMD operations are core v1.0
features. The interpreter implements scalar integer and
control-flow instructions, scalar floating-point arithmetic/FMA/rounding/conversions, direct/indirect and tail
calls (including typed `call.ind` / `call.ind.tail`), global, fixed-frame
stack, and per-thread TLS memory (`.tdata`/`.tbss`, `tls.addr`), structured
exception handling (`.tags`/`.eh`, `exnref`, `eh.throw`/`eh.throw.ref`/
`eh.drop`, and host-signaled imported tag exceptions), indexed scalar access,
constants, load-time relocations, library modules (`entry_func = 0xFFFFFFFF`),
C11 atomics backed by synchronized Rust atomic operations, strict single-rounded
FMA, and the full vector instruction set (arithmetic, memory, masked
loads/stores, indexed `vgather`, quantized `vdot4`, lane-wise `vpopcnt`,
masks, conversions, shuffles, permutes, widening/narrowing including
`f16`/`bf16`, rounding averages, horizontal reductions, signed/unsigned
`vextmul`, Q15 multiply, i16 dot, and pairwise extended add). V128 aliases use
the existing `vr` bank and zero the upper half of vector results. Scalar integer
instructions include `pext`, `pdep`, and width-selected
CRC-32C updates. Typed i32 scalar selectors and GPR-held f32 scalar instructions
plus the internal `f32.gpr` signature type use reserved selectors without
allocating opcodes or changing KBC v1.0.
Unsuffixed integer operations remain 64-bit, and ordinary f32 signatures and
scalar FP instructions remain routed through `vr`. Modules can resolve imports through the Rust `Host` callback
interface (with safe `GuestMemory` read/write access to `.rodata`, globals,
stack, and TLS memory) or the zero-dependency `HostRegistry` (which binds
typed Rust and `extern "C" fn` functions directly with signature checking),
and invoke exported or entry functions with `GuestRegisters`. Non-tail
internal calls and `extern c` signatures support stack-overflow arguments,
while tail calls strictly enforce register-only arguments per the
specification.

All implemented instructions are part of KBC v1.0, whose module header has a
single supported version.

Known scope boundaries: `f32.gpr` is internal fastcall-only and is rejected
for `extern c` signatures; vector-by-value `extern c` signatures (`v128` and
`v256`) remain rejected; raw dynamic `*const c_void` OS C ABI trampolines are
deferred to the JIT/AOT backend, and v2.0 (`0xFE`/`0xFF`) extensions are not
implemented. i32 and GPR-f32 semantics are architecture
portable. The reference interpreter limits global and
TLS memory to 256 MiB each, each guest stack to 1 MiB, call depth to 1024, and
execution to 10 million instructions.

For embedding, `VerifiedModule::parse` verifies a program once, and
`instantiate` creates independent runtime instances with their own globals,
stack, TLS, and relocations. `Module::parse` remains a shortcut for parsing
and instantiating one instance.

```text
cargo test
cargo run -- asm path\to\program.kasm -o path\to\module.kbc
cargo run -- disasm path\to\module.kbc
cargo run -- verify path\to\module.kbc
cargo run -- info path\to\module.kbc
cargo run -- run path\to\module.kbc
```

`cargo test` runs the interpreter and verifier unit tests, CLI integration tests,
and the assembler/disassembler conformance checks. See
[CONFORMANCE.md](doc/CONFORMANCE.md) for what those checks cover.

## Linux and macOS development

The Rust CLI, assembler, verifier, and interpreter run on Linux x86-64 and
Apple Silicon macOS. Install stable Rust with [rustup](https://rustup.rs/), then
from the repository root run:

```sh
cargo fmt --all --check
cargo test
cargo run -- asm examples/programs/rle_codec.kasm -o target/debug/rle_codec.kbc
cargo run -- run target/debug/rle_codec.kbc
```

These Rust commands do not require a system C compiler. A native C compiler
(such as GCC or Clang) is only needed to compile standalone C examples or
generated AOT C. On Apple Silicon macOS, generate and compile native output with:

```sh
cargo run -- aot examples/programs/rle_codec.kasm --cpu arm64 -o target/rle_arm64.c
cc -std=c11 -O2 -ffp-contract=off target/rle_arm64.c -lm -o target/rle_arm64
target/rle_arm64
```

The pull-request workflow runs formatting, the full Rust test suite, and
cross-language parity checks on Linux x86-64 and macOS ARM64. The parity command
uses GCC or Clang from `PATH`, `CC`, or `--cc`; it compiles and runs the ARM64
corpus on Apple Silicon and checks x86-64 C generation without compiling it there.

The CLI includes a full KBC v1.0 assembler (`kbc asm`), disassembler
(`kbc disasm`), verifier (`kbc verify`), inspector (`kbc info`), interpreter
runner (`kbc run`), and an AOT-to-C backend (`kbc aot`).
Its CPU target defaults to `auto` (ARM64 on Apple Silicon); use `--cpu arm64`
for macOS ARM64, `--cpu sse2-32` for 32-bit x86 with SSE2 (compile generated C
with `-m32 -msse2`), `--cpu sse2` for x86-64 SSE2-baseline CPUs,
`--cpu sse4.1` for SSE4.1-only CPUs, or `--cpu avx` for AVX-only CPUs.
On hosts without an auto target, select an explicit target to generate C for
another architecture.
The executable is native Rust code. The AOT backend emits direct C control
flow, scalar operations, vector lowerings for V128 and V256 aliases, and supported
TLS/exception paths;
unsupported instructions are reported during generation. See
[SSE2.md](doc/x86/SSE2.md), [SSE4.1.md](doc/x86/SSE4.1.md), and [AVX2.md](doc/x86/AVX2.md) for target-specific
lowering coverage.
See [doc/x86/AOT_TARGETS.md](doc/x86/AOT_TARGETS.md) for target selection and
compiler flags, [ARM64.md](doc/arm64/ARM64.md) for the macOS ARM64 target, and
[doc/arm64/AOT_TARGETS.md](doc/arm64/AOT_TARGETS.md) for ARM64 vector benchmarks.
The AOT backend also supports a restricted native import/export boundary and one
host-managed shared heap allocation; see the invoice example in
[examples/programs/README.md](examples/programs/README.md) for its ABI and
thread-lifetime restrictions.

## Building C examples with CLion MinGW (Windows)

CLion's bundled MinGW compiler is under the CLion installation directory at
`bin\mingw\bin\gcc.exe`. On this machine, the path is
`C:\Program Files\JetBrains\CLion 2026.3.2.1\bin\mingw\bin\gcc.exe`; the
versioned CLion directory may differ on other machines. From PowerShell at the
repository root, locate the compiler and build the RLE example with:

```powershell
$gcc = Get-ChildItem 'C:\Program Files\JetBrains\CLion*\bin\mingw\bin\gcc.exe' -File -ErrorAction SilentlyContinue |
    Select-Object -First 1 -ExpandProperty FullName
if (-not $gcc) { throw 'CLion MinGW gcc.exe was not found' }
& $gcc -std=c11 -Wall -Wextra -Wpedantic -O2 examples\programs\rle_codec.c -o "$env:TEMP\rle_codec.exe"
```

If the compiler is not found, check CLion's installation location and look
under its `bin\mingw\bin` directory.

Running the AOT compiler requires Rust/Cargo on `PATH`. Building its generated C
requires a C compiler such as the CLion-bundled MinGW GCC above; it does not
have to be on `PATH` when invoked through `$gcc`. From the repository root,
generate and build the RLE program in the same PowerShell session:

```powershell
cargo run --release -- aot examples\programs\rle_codec.kasm --cpu avx2 -o "$env:TEMP\rle_codec_aot.c"
& $gcc -std=c11 -O2 -mavx2 -mfma -mf16c "$env:TEMP\rle_codec_aot.c" -o "$env:TEMP\rle_codec_aot.exe"
& "$env:TEMP\rle_codec_aot.exe"
```

The default `auto` target selects AVX2 when an x86-64 host supports AVX2, FMA3,
and F16C, then AVX, then SSE4.1, then SSE2. A 32-bit x86 CLI selects SSE2-32
when SSE2 is available. To target AVX-only processors such as Sandy Bridge
or Bulldozer, generate with `--cpu avx` and compile using the AVX flags in
[doc/x86/AOT_TARGETS.md](doc/x86/AOT_TARGETS.md). For SSE4.1-only CPUs such as Intel
Penryn, use `--cpu sse4.1` and compile with
`-msse4.1 -mno-sse4.2 -mno-avx -mno-fma -mno-f16c`. The RLE bytecode has no
vector instructions, so it does not exercise the vector-op
lowering; AVX-512 runtime dispatch is not implemented yet. Its `result=`
fingerprint matches the C/Rust
examples, but the AOT output does not yet print their detailed lengths, hashes,
and encoded hex dump.

For an SSE2-baseline CPU, use `--cpu sse2` and the compiler flags in
[doc/x86/AOT_TARGETS.md](doc/x86/AOT_TARGETS.md).

Run the compiler-backed cross-language parity checks (C, Rust, KBC interpreter,
and generated AOT C) from any supported platform with:

```sh
cargo run -p xtask -- parity
```

The runner selects `CC` or searches for `cc`, `clang`, and `gcc` on `PATH`.
Pass `--cc <compiler-path>` to choose one explicitly. It builds the standalone
examples and the TLS/EH AOT regression under `target/cross-language-parity`.

On Windows, after setting `$gcc` as shown in the CLion MinGW section above, run
these commands in PowerShell from the repository root:

```powershell
# Add MinGW to PATH for this PowerShell session only.
$env:Path = (Split-Path $gcc) + ';' + $env:Path
# Run from the repository root; GitHub Actions has GCC/Clang available on Linux and macOS.
cargo run -p xtask -- parity
```
