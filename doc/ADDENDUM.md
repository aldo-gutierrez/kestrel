# Kestrel Bytecode (KBC) v1.0 — Additional Guidance

This document supplements the normative specification in [SPEC.md](SPEC.md).

## Scalar and Vector Integer Operations

Integer vector division is not an opcode; use scalar `div.s`/`div.u` in a lane
loop or explicit lane-wise lowering.

## Native Thread-Local Storage

TLS can support CoreCLR `GetThread()`, JVM and CPython thread-state pointers,
and multi-threaded WebAssembly.

For offsets at or above 1 MiB, emit `tls.addr rd, 0` and add the offset via
`ld.const` and `add`. The initialized TLS template is read-only. Relocations
from outside TLS may not point into `.tdata` or `.tbss`, since their addresses
vary per thread.

An interpreter or JIT may obtain a thread-local slot through
`pthread_getspecific`, `TlsGetValue`, or a pinned host thread-context register.

## Structured Exception Handling

The `.eh` side table eliminates the need for runtime `try_enter`/`try_exit`
opcodes. Implementations using pending-exception checks may still incur
per-call overhead inside protected regions.

After `eh.drop`, the released handle must not be reused as a live `exnref`.
An uncaught exception reaching an `extern c` entry trampoline must not unwind
blindly through native C frames.

## Indexed Vector Gather

Gather is useful for sparse tables, graph traversal, lookup-heavy algorithms,
and indirect array access. Examples of target-specific lowering include:

- **x86-64:** AVX2 `vpgatherdd`/`vpgatherqq` and `vgatherdps`/`vgatherqpd`;
  SSE2, SSE4.1, and AVX1 use scalar lane loops.
- **ARM64:** SVE/SVE2 indexed loads such as `ld1w`/`ld1d`.
- **RISC-V:** RVV `vluxei32.v`/`vluxei64.v`, with a scale shift via `vr15`.

## Quantized Dot Product

Examples of `vdot4` lowering include:

- **x86-64:** AVX-VNNI `vpdpbusd`/`vpdpbusds` for `u8×i8` and
  AVX-VNNI-INT8 `vpdpbssd`/`vpdpbuud` and saturating variants.
- **ARM64:** NEON DOTPROD `sdot`/`udot` for signed/signed and
  unsigned/unsigned inputs, and I8MM `usdot` for unsigned/signed inputs.
- **RISC-V:** `Zvqdotq` `vqdot.vv`/`vqdotu.vv`/`vqdotsu.vv`.

## `f16` / `bf16` Conversions

Examples of target instructions include x86-64 F16C `vcvtph2ps`/`vcvtps2ph`,
ARM64 `fcvtl`/`fcvtl2` and `fcvtn`/`fcvtn2` (or `bfcvtn` with BF16 support),
and RISC-V `Zvfhmin` `vfwcvt.f.f.v`/`vfncvt.f.f.w`.

## Typed i32 and GPR-Held f32

This repository implements these semantics in the reference interpreter and
x86-64 and macOS ARM64 AOT targets.

## 128-Bit Vector Aliases

See [V128.md](V128.md) for a separate summary of V128 operations.
