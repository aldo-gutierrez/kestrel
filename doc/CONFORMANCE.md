# KBC v1.0 Conformance Checks

Run the conformance and interpreter regression suite with:

```text
cargo test
```

The suite currently checks:

- The opcode table in `SPEC.md` lists each allocated v1.0 opcode exactly once
  (`0x00`–`0x7D`).
- Combined assembly corpora exercise every allocated opcode at least once and
  pass assembly-time verification, disassembly and byte-for-byte reassembly.
- The scalar/vector corpus also executes in the reference interpreter before
  and after its round-trip, with the same expected result.
- The CPU instruction smoke corpus executes in the interpreter and passes
  through the AOT C generator. It covers one representative encoding of each
  scalar integer, scalar floating-point, and vector opcode; a MinGW command in
  `examples/programs/README.md` compiles and runs its generated C.
- The `gpr_type_conformance.kasm` fixture exercises capability-gated i32 and
  GPR-held f32 selector families and is compared between the interpreter and
  generated AOT C by the cross-language parity script.
- Interpreter unit tests cover operation semantics, capability-gated features,
  malformed encodings and modules; CLI integration tests cover user-facing
  assembly, verification, disassembly and execution.
- `CAP_V128` tests cover alias encoding and byte-for-byte round trips, 128-bit
  memory widths, active-lane/reduction/permute behavior, upper-half zeroing,
  internal signatures/calls, exception payloads, and capability/tail-call
  validation.

For compiler-backed cross-language checks, run
`.\tests\run-cross-language-parity.ps1` from PowerShell. It requires a C11
compiler and builds the C/Rust references, KBC interpreter workloads, and
generated AVX2 AOT C before comparing their result fingerprints. It also
compiles the TLS/EH AOT regression; the host-import KBC workload is exercised
through the Rust test harness.

These are regression checks, not a proof of every selector-field combination
or host ABI behavior. When changing the specification or adding an encoding,
update the opcode inventory, relevant assembly corpus and semantic tests
together. Keep reserved encodings covered by verifier rejection tests.
