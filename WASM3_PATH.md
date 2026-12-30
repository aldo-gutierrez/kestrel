# WebAssembly Core 3.0 to KBC Path

## Goal

The target pipeline is:

```text
source compiler -> WebAssembly Core 3.0 module
                -> Wasm validator/translator -> KBC module
                -> host KBC runtime (interpreter today; JIT is a future goal)
```

The Wasm-to-KBC path should consume standard Wasm bytecode; it does not require
a C source compiler. KBC already has an assembler, verifier, Rust reference
interpreter, and an experimental x86-64 AVX2 AOT-to-C backend. There is not yet
a Wasm binary reader/validator, Wasm-to-KBC translator, or KBC JIT. The current
AOT-to-C workflow is separate and does require a native C compiler.

The intended scope is deliberately split: KBC defines low-level execution
semantics; a host runtime supplies higher-level services through imports.

## Status labels

| Label | Meaning |
|---|---|
| **Supported HW/SW** | KBC has an opcode and the reference interpreter implements it. A backend may use a matching host instruction when available or lower it to software. An opcode does not guarantee hardware acceleration on every target. |
| **Supported SW** | No dedicated KBC opcode is needed: the translator can emit a sequence of existing KBC instructions or a guest KBC helper function. It runs without a host-specific service. |
| **Runtime** | The host supplies state or services, usually through imported functions and a documented ABI. KBC does not define the corresponding managed runtime object or scheduler. |
| **Emulated** | There is no direct KBC instruction or guest sequence currently specified for the behavior, but an imported host helper can provide it. This is a host dependency, not an opcode mapping. |
| **TODO** | Wasm-to-KBC behavior, validation, or differential tests have not been implemented or fully specified. TODO does not mean impossible; unsupported features must be rejected rather than silently miscompiled. |

These labels distinguish KBC instruction support from translator/runtime
completion. For example, pairwise extended add can be sequence-lowered in KBC
and also has the dedicated core `vextadd.pair` opcode; a Wasm translator can
choose either form. A Wasm import named `sin` can be **Emulated** by a host math library, but
`sin` and `cos` are not WebAssembly Core instructions.

At the KBC layer, the reference interpreter implements all currently specified
v1.0 operations: the base opcodes for control/calls/traps, scalar integer and
FP, memory/atomics, and SIMD, plus `vextmul` and QMath operations.
That does not mean every opcode has a native instruction on each CPU or is
supported by the current AOT backend; a software lane loop is a valid
implementation of a KBC opcode.

## Current KBC and Wasm coverage

| Wasm Core 3.0 area | KBC status | Mapping and remaining work |
|---|---|---|
| i32/i64 add, subtract, multiply, bitwise operations, comparisons, shifts, counts | **Supported HW/SW** | KBC has typed i32 forms and 64-bit GPR operations. Wrapping arithmetic and masked shift counts match Wasm. Signedness is carried by comparisons and divide/remainder operations. |
| Integer divide and remainder | **Supported HW/SW**, with an edge-case audit | Divide-by-zero traps match. Wasm signed remainder returns zero for `MIN % -1`; KBC i32 remainder does too, but KBC i64 remainder currently traps. The translator must preserve Wasm semantics for that i64 case, for example with a check/sequence. |
| Scalar f32/f64 arithmetic, comparisons, rounding, FMA, and f32/f64 conversion | **Supported HW/SW**, with semantic differences to lower | Most scalar operations have KBC opcodes. KBC `fmin`/`fmax` prefer the numeric operand for a single NaN; Wasm propagates NaN. KBC float-to-int conversion saturates, while Wasm has both trapping and saturating forms. Translate mismatches explicitly. |
| Integer wrap/extend and integer-to-float conversions | **Supported HW/SW** | KBC i32 selectors, `sext`/`zext`, and `cvt.i2f` provide direct operations or short sequences. Validate source/destination width and signedness per Wasm opcode. |
| Trapping and saturating float-to-int conversions | **Mixed: Supported HW/SW plus Supported SW** | KBC `cvt.f2i.sat`/`vcvt.f2i.sat` cover saturating conversions when widths match. For Wasm trapping `trunc`, emit NaN/range checks and a KBC trap before conversion; exact boundary checks are required. |
| Structured control flow, locals, globals, direct calls | **Supported SW** | Convert Wasm stack values/locals to KBC registers and spills; lower `block`/`loop`/`if` to a control-flow graph and KBC branches. The translator and validator are still TODO. |
| Scalar and contiguous vector memory operations | **Supported HW/SW**, with runtime mapping needed | KBC has checked memory access instructions, vector loads/stores, globals, stack, and TLS. Wasm linear-memory offsets, bounds traps, alignment rules, initialization, and memory indices need explicit translation/runtime state. |
| Fixed strict V128 SIMD | **Supported HW/SW** for implemented opcode families | KBC V128 forms operate on the low half of `vr` and zero the upper half. The reference interpreter currently evaluates vector lanes with Rust scalar loops; the x86-64 AOT backend lowers supported operations to AVX2. Native ARM64/RVV backends are not implemented. |
| Widening multiply (`extmul` low/high, signed/unsigned) | **Supported HW/SW** | KBC `vextmul` covers i8→i16, i16→i32, and i32→i64, for both signednesses and halves. |
| Q15 rounded saturating multiply, signed i16 pairwise dot, and pairwise extended add | **Supported HW/SW** | KBC includes `vq15mulr.sat.i16`, `vdot2.i16.s`, and `vextadd.pair`. AVX2 AOT uses `VPMULHRSW` plus the required saturation fixup, `VPMADDWD`, and `VPMADDUBSW`/`VPMADDWD` sequences. |
| SIMD saturating add/subtract, lane loads/stores, and other absent lane forms | **Supported SW** for lowerable operations; otherwise **TODO** | Some can be built from KBC compares, widening/narrowing, selects, and memory instructions. Each lowering must preserve lane order, saturation, inactive-lane fault behavior, and Wasm traps. There is not yet a complete per-op SIMD translation inventory. |
| Relaxed SIMD | **TODO** | Wasm permits operation-specific implementation-dependent results. Do not silently substitute strict KBC operations unless the chosen result is allowed; define a deterministic policy or reject unsupported relaxed instructions. |
| Atomics | **Supported HW/SW** for existing atomic operations; **Runtime** for wait/notify | KBC implements atomic load/store/CAS/RMW/fence. Wasm `wait`/`notify` require host wait queues, blocking/wakeup, timeouts, and race-free coordination; expose them through imports. |
| Threads and shared-memory lifecycle | **Runtime** | KBC has atomics and TLS but no thread creation/scheduler model. The host can provide workers and shared-memory ownership through imports. |
| Linear-memory creation/growth, bulk memory, memory64, and multiple memories | **Runtime** plus **TODO** | KBC core does not define Wasm memory objects or `memory.grow`. A host runtime can own memory objects; the translator must preserve indices, limits, growth results, bounds, and bulk-operation traps. |
| Tables, function references, and `call_ref` | **Runtime** plus **TODO** | KBC has function addresses, typed `call.ind`, and static branch tables, but not Wasm dynamic tables or typed references. Host-managed tables need bounds/type checks and an import ABI. |
| GC structs/arrays, object/class/record models | **Runtime** | KBC core will not define a managed heap, garbage collector, classes, or records. A host language/runtime may provide these through imported allocation, access, and type-checking functions; raw pointers alone are not equivalent to Wasm references. |
| Console, WASI, browser APIs, and other host APIs | **Runtime** or **Emulated** via imports | These are not Core bytecode instructions. The host decides which APIs exist and provides imported functions/objects. WASI, browser APIs, and the component model remain outside this Core 3.0 plan. |
| Exceptions and tail calls | **Supported HW/SW** for KBC primitives; translation **TODO** for full parity | KBC has tagged exceptions and tail calls. Map only after catch ordering, payload types, unwinding, trap behavior, and stack-argument tail calls are matched. |
| Multi-value results | **Supported SW** for values fitting KBC's return banks; otherwise **TODO** | KBC returns up to two GPR-class and two vector-class results. Larger Wasm result lists need a wrapper/hidden result area or must be rejected by the selected profile. |

KBC-core policy: managed allocation/deallocation, GC, thread scheduling,
console I/O, objects/classes/records, and dynamic Wasm function tables are host
services, not new KBC instruction families. KBC's fixed `.data`/`.bss`, stack,
TLS, atomics, function addresses, and branch tables remain low-level mechanisms;
they are not equivalents of Wasm's growable memories, heap, scheduler, or table
reference system.

### Semantic cases to audit per opcode

“Wrap,” “saturate,” and “extend” are not blanket TODOs:

- Wasm i32/i64 add, subtract, and multiply wrap; KBC has matching wrapping
  operations. Wasm `i32.wrap_i64` and `i64.extend_i32_{s,u}` map to typed i32
  operations and sign/zero extension.
- KBC already has saturating float-to-int conversion, saturating vector
  narrowing, Q15 rounded saturation, and QMath opcodes. Wasm SIMD saturating
  add/subtract operations still need direct mappings or verified KBC
  sequences.
- Wasm scalar float-to-int `trunc` traps on invalid inputs; KBC's existing
  conversion saturates. Translate with exact NaN/range checks and a KBC trap.
- Wasm float `min`/`max` propagate NaN; KBC `fmin`/`fmax` and `vmin`/`vmax`
  use number-preferring `minNum` semantics. A translator needs a NaN-aware
  sequence or another explicitly specified mapping.
- KBC i32 signed remainder matches Wasm's `MIN % -1` result of zero; KBC i64
  signed remainder currently traps for that case, unlike Wasm.

## Translation plan

1. **Pin a feature profile.** Name the accepted Wasm Core 3.0 features and
   reject everything else with a feature-specific diagnostic.
2. **Build a validated reader and typed IR.** Preserve types, function/local
   indices, memory/table indices, imports/exports, segments, traps, exception
   tags, and source feature requirements. Do not translate raw opcode bytes.
3. **Implement scalar Wasm-to-KBC.** Lower stack operations and structured
   control flow, then add exact memory32 checks and scalar conversion/trap
   semantics. Differential-test outputs, traps, and memory effects.
4. **Add strict V128 SIMD.** Use direct KBC opcodes when equivalent, KBC
   sequences for lowerable operations such as pairwise extended add, and
   explicit rejection/helper imports for remaining gaps. Keep V256 represented
   as two Wasm V128 values when translating KBC to Wasm.
5. **Add runtime-backed features.** Define host ABIs for linear memories,
   growth/bulk memory, tables, references, wait/notify, and host APIs before
   accepting modules that use them. GC remains a host-runtime concern.
6. **Add a KBC JIT.** The target runtime should execute verified KBC directly;
   the existing AOT-to-C backend is an optional development path, not a
   requirement for Wasm-to-KBC compilation or execution.

The detailed mapping and phase gates are in [WASM3_PLAN.md](WASM3_PLAN.md).
The KBC opcode and container contract is in [doc/SPEC.md](doc/SPEC.md).
