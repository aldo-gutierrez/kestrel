# WebAssembly Core 3.0 Interoperability Plan

**Status:** Proposal; this document does not claim that Kestrel can currently
load or emit WebAssembly modules.

Here, “Wasm 3.0” means the standardized WebAssembly Core 3.0 binary format,
not the separate `wasm3` interpreter project. The goal is to run a defined
subset of Wasm modules on KBC and to provide a path for translating KBC
modules back to standard Wasm, without assigning KBC opcodes meanings borrowed
from Wasm.

## Current models

| Area | KBC | WebAssembly Core 3.0 |
|---|---|---|
| Binary instructions | Fixed 32-bit little-endian words, with KBC-specific fields and capabilities | Byte opcodes with variable-length immediates; instructions are embedded in function bodies and structured blocks |
| Execution model | Explicit GPR/vector registers, direct branches, fixed function frames | Typed operand stack, typed locals/globals, structured `block`/`loop`/`if` control flow |
| Scalar values | 64-bit GPRs, with always-enabled i32 selectors; scalar f32/f64 in `vr` | i32/i64/f32/f64 are distinct value types; signedness is selected by individual integer operations |
| SIMD | 256-bit `vr` bank with always-available 128-bit aliases | A single fixed-width `v128` value type; standard SIMD has no 256-bit value type |
| Memory | `.rodata`, fixed `.data`/`.bss`, guest stack, TLS; current interpreter checks accesses against those regions | One or more page-based linear memories, optional memory64, growth, bulk-memory operations, and explicit memory indices |
| Calls and results | Register-bank fastcall, typed indirect calls, limited register returns; vector-by-value `extern c` remains rejected | Typed functions, imports/exports, tables, indirect/reference calls, tail calls, and multi-value results |
| References and GC | Pointers and opaque `exnref`; no general managed heap or function-reference type system | Typed nullable references, function references, exception references, and GC-managed struct/array types |
| Exceptions | Always-enabled tagged exceptions, side-table protected regions, and KBC exception handles | Tagged exceptions with structured `try_table` handlers and exception references |

The most important vector mapping is straightforward but asymmetric:
WebAssembly `v128` can map to a KBC V128 value, while one KBC V256 value must
be represented as two Wasm `v128` values or handled by helper code. No Wasm
instruction or type should be assumed to have KBC V256 semantics.

## Translation contract

Use one typed intermediate representation (IR) between readers and writers.
Do not translate binary opcode bytes directly: the formats, control-flow
models, type systems, and immediate encodings differ.

1. **Wasm → KBC:** validate the source module against its declared Core 3.0
   feature set, lower its operand stack and structured control flow to the
   typed IR, then emit KBC instructions and sections.
2. **KBC → Wasm:** verify the KBC module first, recover typed values and a
   control-flow graph, structure that graph for Wasm, then emit standard Wasm
   sections and instruction encodings.
3. **Shared IR:** retain function types, value types, locals, globals, memory
   and table indices, imports/exports, data/element segments, exception tags,
   source feature requirements, and trap behavior.
4. **Unsupported features:** reject with a feature-specific diagnostic, or
   lower through a documented helper-runtime ABI. Never silently approximate
   an instruction, trap, bounds rule, or reference operation.
5. **Migration scope:** initial phases translate module bytecode only. Moving
   a live instance also requires a separate design for memory, table, global,
   TLS, and exception-state snapshots.

## Instruction and semantic mapping

| Wasm feature | KBC mapping or gap | Required treatment |
|---|---|---|
| i32 arithmetic and comparisons | Typed i32 selectors or wider KBC integer operations | Prefer typed i32 operations. Preserve modulo-2^32 results, signed/unsigned interpretation, division traps, and Wasm remainder edge cases. |
| i64 arithmetic and comparisons | Existing 64-bit GPR operations | Map directly when overflow, divide-by-zero, and comparison semantics match. |
| f32/f64 operations | Existing scalar FP instructions | Audit NaNs, signed zero, min/max, rounding, conversions, and fused operations per opcode. Preserve single-rounded FMA semantics. |
| Trapping float-to-int conversions | KBC's existing saturating conversion is not equivalent | Emit explicit NaN/range checks and trap, or use a helper. Map Wasm saturating conversions to KBC saturation only after verifying result and edge-case equivalence. |
| Structured control flow | KBC branches and branch tables | Lower Wasm blocks to CFG labels. For KBC → Wasm, structure reducible graphs; use a state-machine loop with `br_table` or reject graphs that cannot be represented within the selected profile. |
| Locals, globals, and calls | KBC registers, stack slots, `.data`/`.bss`, direct and typed indirect calls | Allocate typed Wasm stack values to KBC registers/spills. Build signature adapters for argument-bank classification and result placement. |
| Wasm `v128` SIMD | Always-available 128-bit aliases and existing vector operations | Map exact V128 operations directly. Lower missing lane operations with scalar or vector sequences while preserving low-half and upper-zero rules. |
| KBC V256 SIMD | No native Wasm 256-bit vector type | Split each KBC value into low/high Wasm `v128` locals. Apply lane-wise operations to both halves; implement cross-half shuffles, reverse, permute, and reductions explicitly. |
| Masked loads, stores, and gathers | KBC has fault-safe masked operations and optional `vgather`; Wasm SIMD does not provide a general equivalent for all forms | Emit scalar lane checks or helper calls. Do not load inactive lanes and blend afterward; that would violate KBC fault-safety. Preserve lane masks and aliasing rules. |
| Relaxed SIMD | Wasm 3.0 permits selected implementation-dependent results | Strict KBC operations may not reproduce every allowed Wasm result. Translate only when the instruction's permitted result set is respected, or reject relaxed operations in deterministic mode. Do not map strict KBC operations to relaxed Wasm instructions. |
| Linear memory | KBC regions are not automatically Wasm memories | Initially support one fixed-size memory by explicitly checking Wasm offsets against its length before forming KBC addresses. Wasm permits unaligned accesses, so use KBC unaligned forms; when translating KBC aligned forms to Wasm, emit an explicit alignment check. Map `memory.size`, `memory.grow`, bulk memory, and multiple memories only with explicit runtime support. |
| Memory64 and multiple memories | KBC has 64-bit GPRs but no Wasm memory-index/growth model | Add runtime metadata for each memory's base, size, address type, and limits. Check effective-address overflow and bounds before access; do not treat a raw host pointer as a Wasm offset. |
| Atomics and threads | KBC atomics operate on shared memory with KBC ordering rules | Define the ordering conversion explicitly. A conservative Wasm lowering may strengthen KBC ordering to sequential consistency; the reverse direction must not claim equivalence without a memory-model proof. |
| Tables, function references, and `call_ref` | KBC has function indices and typed `call.ind`, but not Wasm's typed reference/table model | Add a table/reference runtime or use an explicit helper ABI with bounds and type checks. Do not represent arbitrary Wasm references as unchecked function indices. |
| Exceptions and tail calls | KBC exceptions and tail calls cover only part of Wasm 3.0 behavior | Map matching tagged exceptions and calls. Preserve catch ordering, payload typing, unwinding, and return compatibility. Transform tail calls with stack arguments or reject them until a correct ABI lowering exists. |
| GC structs/arrays and typed references | No KBC managed heap, recursive type system, or reference subtyping | Out of the initial translation profile. Later add a KBC heap/runtime capability or lower through a language-specific runtime; raw pointers alone are not an equivalent representation. |
| Multi-value results | KBC returns at most two GPR-class and two vector-class values in its fastcall banks | Support values fitting the KBC ABI directly. For larger result lists, define a wrapper/hidden result area or reject the function type. |

For V256-to-Wasm lowering, define the pair representation centrally:
`lo` is bytes 0–15 and `hi` is bytes 16–31. Cross-half operations must use
both halves; a simple pair of independent V128 operations is correct only for
lane-independent operations. Reductions must preserve the specified lane
order, and floating-point reductions need explicit care because changing the
tree can change rounding.

## Phased implementation

### Phase 0 — Compatibility profile and semantic inventory

- Pin the target to WebAssembly Core 3.0 and define a feature profile. Keep
  browser APIs, WASI, component-model linking, and host-specific ABIs outside
  Core translation until separately specified.
- Create a per-instruction mapping table with source type, destination type,
  traps, memory behavior, and required KBC capability.
- Mark each mapping **exact**, **sequence-lowered**, **helper-runtime**, or
  **unsupported**. Decide whether the translator promises exact equivalence or
  a documented refinement for stronger memory ordering.
- Do not assign new KBC capability bits or opcodes in this phase.

**Exit criteria:** reviewed semantic map for scalar core, memory, calls,
exceptions, SIMD, and every Core 3.0 extension; explicit unsupported-feature
diagnostics.

### Phase 1 — Shared IR and scalar Wasm-to-KBC subset

- Implement a Wasm binary reader and validator boundary. The translator must
  not execute invalid modules or infer types from unvalidated bytecode.
- Add a typed IR with structured control flow, stack values, locals, calls,
  globals, and one fixed-size memory.
- Lower constants, locals, integer/FP scalar arithmetic, comparisons,
  conversions, direct calls, and structured branches to existing KBC ops.
- For Wasm memory32, preserve unsigned offsets and explicit bounds checks.
  Translate data segments and imports/exports only for the supported profile.
- Add differential tests against a pinned Wasm reference validator/runtime.

**Exit criteria:** a scalar-only Wasm module can be validated, translated to
KBC, assembled, verified, executed, and compared for results, traps, and
memory writes.

### Phase 2 — KBC-to-Wasm scalar emitter

- Reuse the IR and emit standard Wasm types, imports/exports, function bodies,
  locals, globals, data segments, and code sections.
- Convert KBC register dataflow to Wasm locals and stack operands.
- Structure KBC control flow; use a documented dispatcher-loop fallback for
  irreducible graphs, otherwise reject unsupported CFGs.
- Add round-trip tests for the common scalar subset in both directions.

**Exit criteria:** emitted modules pass a Core 3.0 validator and match KBC
execution for scalar results, traps, and supported memory effects.

### Phase 3 — V128 SIMD and V256 splitting

- Map WebAssembly `v128` parameters/results and vector instructions to KBC
  `v128` signatures and aliases.
- Map KBC V128 aliases to WebAssembly `v128`; keep the KBC ABI's zeroed upper
  half at the KBC boundary.
- Map KBC V256 values to `(lo: v128, hi: v128)` in Wasm. Implement
  lane-wise, mask, conversion, shuffle, reduction, gather, and memory
  operations with explicit split/cross-half rules.
- Start with strict SIMD. Add relaxed SIMD only after a separate determinism
  policy and legal-result-set test suite are approved.

**Exit criteria:** interpreter-versus-translated parity for every supported
vector family, including aliasing, inactive-lane fault safety, alignment,
upper-half behavior, and NaN/rounding cases.

### Phase 4 — Runtime-backed Core 3.0 features

- Add explicit runtime objects for growable and multiple linear memories,
  tables, and element/data segment state before accepting `memory.grow`,
  memory64, multi-memory, or dynamic table operations.
- Extend call adapters for multi-value signatures, tables, tail calls, and
  typed function references without relying on the host C ABI.
- Map compatible exception tags and handlers to/from KBC, then test
  cross-boundary unwinding and payload classification.
- Define the Wasm/KBC atomic ordering and shared-memory contract before
  translating thread/atomic modules.

**Exit criteria:** each feature has a written semantic mapping, validator
coverage, a differential test, and explicit capability negotiation.

### Phase 5 — GC and remaining typed references

- Specify object layout, allocation, collection, identity, subtyping, null
  checks, and lifetime before mapping Wasm GC structs/arrays or typed
  references.
- Choose either a new KBC managed-heap/runtime capability or a helper-runtime
  ABI. Keep `extern c` pointer values distinct from Wasm references.
- Add `call_ref`, reference casts, and exception references only after typed
  table/heap checks are represented end to end.

**Exit criteria:** GC modules pass the Core 3.0 validator and preserve
allocation, type-check, trap, and reference identity behavior under both
translation directions.

## Conformance and release gates

- Maintain separate Wasm→KBC and KBC→Wasm instruction coverage inventories.
- Validate every emitted Wasm module with an independent Core 3.0 validator;
  run both outputs in an independent reference engine where the feature is
  supported.
- Compare normal results, traps, exception tags/payloads, memory bytes,
  table contents, and floating-point edge cases.
- Test binary parsing/encoding, function-type round trips, imports/exports,
  data/element initialization, branch tables, multi-value signatures, and
  feature rejection.
- For SIMD, test V128 and split V256 operands with high-half sentinels,
  destination/source aliasing, out-of-range permutes, masked OOB lanes,
  aligned/unaligned memory, and all supported lane types.
- Publish a feature matrix with an exact supported Core 3.0 subset. “Wasm 3.0
  support” must not be claimed while GC, memory64, multi-memory, or other
  enabled features are silently dropped.

## References

- [WebAssembly Core Specification, Release 3.0](https://webassembly.github.io/spec/core/)
- [Wasm 3.0 completed: feature overview](https://webassembly.org/news/2025-09-17-wasm-3.0/)
- [Core instruction syntax and semantics](https://webassembly.github.io/spec/core/syntax/instructions.html)
- [Core binary instruction encoding](https://webassembly.github.io/spec/core/binary/instructions.html)
- [Core value, vector, and reference types](https://webassembly.github.io/spec/core/syntax/types.html)
- KBC baseline: [SPEC.md](doc/SPEC.md), [V128.md](doc/V128.md), and [MATRIX.md](doc/MATRIX.md)
