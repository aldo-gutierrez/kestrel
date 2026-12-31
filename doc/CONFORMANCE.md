# KBC v1.0 Conformance Checks

Run the conformance and interpreter regression suite with:

```text
cargo test
```

The suite currently checks:

- The opcode table in `SPEC.md` lists each allocated v1.0 opcode exactly once:
  the 126 base opcodes (`0x00`–`0x7D`) and 8 additional SIMD opcodes
  (`0x80`–`0x87`).
- Combined assembly corpora exercise every allocated opcode at least once and
  pass assembly-time verification, disassembly and byte-for-byte reassembly.
- The scalar/vector corpus also executes in the reference interpreter before
  and after its round-trip, with the same expected result.
- The CPU instruction smoke corpus executes in the interpreter and passes
  through the AOT C generator. It covers one representative encoding of each
  scalar integer, scalar floating-point, and vector opcode; a MinGW command in
  `../examples/README.md` compiles and runs its generated C.
- The `gpr_type_conformance.kasm` fixture exercises always-enabled i32 and
  GPR-held f32 selector families and is compared between the interpreter and
  generated AOT C by the cross-language parity script.
- Interpreter unit tests cover operation semantics, malformed encodings and
  modules; CLI integration tests cover user-facing
  assembly, verification, disassembly and execution.
- V128 tests cover alias encoding and byte-for-byte round trips, 128-bit
  memory widths, active-lane/reduction/permute behavior, upper-half zeroing,
  internal signatures/calls, exception payloads, and tail-call
  validation.
- `arm64_v128_boundaries.kasm` checks ARM64 V128 selection across mixed mask
  widths and signed/unsigned conversion boundaries against the interpreter.
  `aot_call_state.kasm` checks direct-call register restoration and exception
  unwinding across AOT targets.
- ARM64 V128 and V256 checks cover mixed-width masks, aliasing, arithmetic
  boundaries, active and inactive masked-memory lanes, and F16/BF16
  conversion of every 16-bit input pattern. A generated differential corpus
  covers `vdot4`, `vpopcnt`, byte multiplication and shuffles, 32-bit add
  reductions, saturating conversions, integer add/subtract and sign operations,
  widening/narrowing, i64 multiplication and shifts, bitwise operations, and
  dependent select, masked-memory, and zip/unzip sequences across widths,
  modes, and register aliases. Gather checks cover permutations,
  duplicates, signed and unsigned indices, partial masks, unaligned addresses,
  boundary fallbacks, and out-of-bounds traps. F32 min/max checks include NaNs,
  signed zeros, infinities, and subnormals. The parity runner also checks
  masked-memory traps, F32 min/max, and F16 and V256 `f32`-to-`i32` fallback
  under non-default FPCR modes.

For compiler-backed cross-language checks, run `cargo run -p xtask -- parity`
from the repository root. It requires a C11 compiler and builds the C/Rust
references, KBC interpreter workloads, and generated SSE2, SSE4.1, AVX-only,
AVX2, and macOS ARM64 AOT C before comparing their result fingerprints. SSE2 output is
compiled without SSE3 or later extensions; SSE4.1 output is compiled without
SSE4.2 or later extensions; AVX output is compiled without AVX2/FMA3/F16C.
Optional dispatch is disabled during SSE2/SSE4.1 checks to exercise baseline
fallbacks. Each target runs when supported by the host; other targets are checked
for C generation only. The TLS/EH
AOT regression is included, and the host-import KBC workload is exercised
through the Rust test harness.

These are regression checks, not a proof of every selector-field combination
or host ABI behavior. When changing the specification or adding an encoding,
update the opcode inventory, relevant assembly corpus and semantic tests
together. Keep reserved encodings covered by verifier rejection tests.
