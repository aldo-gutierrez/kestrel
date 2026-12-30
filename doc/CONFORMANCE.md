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
  `examples/programs/README.md` compiles and runs its generated C.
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

For compiler-backed cross-language checks, run `cargo run -p xtask -- parity`
from the repository root. It requires a C11 compiler and builds the C/Rust
references, KBC interpreter workloads, and generated AVX2 AOT C before
comparing their result fingerprints. AOT C is compiled and run only on
x86-64 machines with AVX2, FMA, and F16C; elsewhere the runner still checks AOT
generation and reports the native compile/run portion as skipped. The TLS/EH
AOT regression is included, and the host-import KBC workload is exercised
through the Rust test harness.

These are regression checks, not a proof of every selector-field combination
or host ABI behavior. When changing the specification or adding an encoding,
update the opcode inventory, relevant assembly corpus and semantic tests
together. Keep reserved encodings covered by verifier rejection tests.
