# Kestrel Language and Runtime Matrix

Status reflects the requirements in `SPEC.md`, `ADDENDUM.md`, and `README.md`:

- **Supported**: specified directly by the v1.0 architecture (including optional v1.0 capabilities `CAP_TLS`, `CAP_EH`, `CAP_VGATHER`, `CAP_AI_TYPES`, `CAP_AI_ML`, `CAP_GPR_TYPES`, and `CAP_V128`).
- **Planned**: identified in the project description or intended by a capability, but no implementation is specified.
- **Not specified**: no current specification or implementation claim found.
- **N/A**: not applicable to that integration model.

| Language | AOT compiling to KBC | VM on top of KBC, GC and VM C/C++ compiled to KBC or C extern call  | Bytecode-to-bytecode AOT | Bytecode-to-bytecode JIT | Comments |
|---|---|---|---|---|---|
| C | **Supported** (v1.0) | N/A | N/A | N/A | Modern C99/C11/C17/C23 is supported directly. Heap allocation is delegated to host `extern c` functions; KBC has no built-in allocator or GC. |
| C++ | **Supported** (v1.0) | N/A | N/A | N/A | Core v1.0 supports C++ compiled with `-fno-exceptions`; optional v1.0 `CAP_EH` supports exceptions and unwinding. |
| Rust | **Supported** (v1.0) | N/A | N/A | N/A | `no_std` or a host-backed allocator and `panic = "abort"` are supported in core v1.0; `panic = "unwind"` uses optional v1.0 `CAP_EH`. |
| Java JVM | **Not specified** | **Planned** | **Planned** | **Planned** | `CAP_TLS` supports JVM thread-state pointers; GC and other runtime services remain host/runtime components, not built into KBC. |
| .NET C# | **Not specified** | **Planned** | **Planned** | **Planned** | CoreCLR/Mono interpreters and TLS/exception interoperability are intended `CAP_TLS`/`CAP_EH` consumers; the GC remains outside KBC. |
| WebAssembly 3.0 | **Planned / direct target path** | **Planned** | **Planned** | **Planned** | `CAP_EH` models WebAssembly 3.0 structured exception handling; Wasm threading and direct compilation are use cases, but a frontend is not specified. |
| Lua | **Not specified** | **Planned** | **Not specified** | **Not specified** | KBC excludes the legacy `setjmp`/`longjmp` pattern from core lowering. |
| PHP | **Not specified** | **Planned** | **Not specified** | **Not specified** | `CAP_EH` is designed to enable PHP exceptions; GC and runtime object services remain outside KBC. |
| Python | **Not specified** | **Planned** | **Not specified** | **Not specified** | `CAP_TLS` supports CPython thread states; a CPython frontend and GC implementation are not specified. CPython C extensions are not binary-compatible through `extern c`; they depend on CPython runtime APIs and object/GC/threading contracts. |
| Ruby | **Not specified** | **Planned** | **Not specified** | **Not specified** | CRuby C extensions are not binary-compatible through `extern c`; they depend on CRuby runtime APIs and object/GC/threading contracts. |
| JavaScript | **Not specified** | **Planned** | **Not specified** | **Not specified** | |


# Kestrel CPU -Targets

The entries below are a target roadmap, not a normative capability table yet: names such as `CAP_AVX2`, `CAP_AVX`, `CAP_SSE2`, `CAP_AVX512`, and `CAP_NEON`, along with their version assignments, are not defined in `SPEC.md`. The RISC-V target below is aligned with the spec: RV64GC + RVV 1.0, minimum VLEN 128 bits, with 256 bits preferred. Treat these CPU targets as backend implementation tiers, not module-level capability requirements, until their capability encoding is specified.

### x86-64 optional feature detection

These features are independent runtime dispatch inputs, not reasons to select SSE4.1 as a compatibility tier. Verify each exact CPUID flag and OS prerequisite before emitting the associated instruction; otherwise retain the portable lowering.

| Feature | Useful acceleration | Required fallback |
|---|---|---|
| SSE4A | Vendor-specific insert/extract/non-temporal sequences only where benchmarked | Portable XMM/scalar lowering |
| POPCNT | Scalar `popcnt` | Software bit count |
| LZCNT | Scalar `clz` | `bsr`-based lowering with explicit zero handling |
| MOVBE | Direct byte-swapping and big-endian scalar loads/stores | `bswap` plus portable load/store |
| CX16 | 128-bit compare-and-swap | Host lock emulation or portable atomic implementation |
| RDTSCP | Optional host timing/performance hook | Host timer or no observable-timing contract |

## X86-64

### AVX-2 (`CAP_AVX2`) v1.0

**Nuance:** AVX2 maps V256 operations directly and V128 aliases to the low 128 bits of the same KBC vector register. FMA3 is separately relevant to the spec's fast path for `fma`/`vfma`. CPU and OS support for AVX state must both be checked before dispatching to this backend.

**Tradeoff:** This is the best fit among the listed x86 tiers for core vector operations, but it excludes older x86-64 CPUs. KBC's fault-safe masked tails still need scalar handling for 8-/16-bit lanes, and some operations require multi-instruction sequences. AVX-512-only instructions are intentionally unavailable.

**Plan:** Keep this as the optimized x86 baseline, but state clearly whether FMA3 is required or optional and provide feature detection plus a correct fallback path. Validate exact KBC semantics in the fallback rather than assuming similar native instructions are equivalent.

### AVX (`CAP_AVX`) v1.1

**Nuance:** AVX provides 256-bit floating-point vectors, but not AVX2's 256-bit integer operations. V128 integer aliases fit XMM; V256 integer operations need 128-bit halves, scalar lowering, or multi-instruction sequences. FMA also requires the separate FMA3 feature.

**Tradeoff:** It broadens coverage beyond AVX2 systems but can substantially slow integer-heavy code and complicate lowering. The wider register encoding also requires OS-enabled AVX state.

**Plan:** Treat AVX as a fallback tier, not as an equivalent-performance implementation. Add feature-specific lowering and benchmarks for integer, shuffle, and masked-tail workloads before promising comparable performance.

### SSE-4.1 (`CAP_SSE41`) v1.2

**Nuance:** SSE4.1 operates on 128-bit vectors, so V128 aliases fit one XMM register and V256 operations use two halves. It has useful integer operations beyond SSE2; strict fault-safe tails still require scalar work where the ISA cannot guarantee them.

**Tradeoff:** This tier can reach older machines, at the cost of more instructions, cross-half coordination, and register pressure. It is not a drop-in performance equivalent to AVX2.

**Plan:** Support it as a compatibility backend only after splitting and recombining vectors are covered by conformance tests; measure the extra costs and do not infer AVX/AVX2 capabilities from SSE4.1.

### SSE2 (`CAP_SSE2`) v1.2

**Nuance:** SSE2 is a 128-bit baseline with limited integer-vector operations compared with later tiers. V128 aliases fit one XMM register; V256 operations require paired halves, and many operations need emulation or scalar sequences.

**Tradeoff:** It offers the widest legacy x86 reach but is likely the slowest listed x86 tier for vector-heavy programs. Preserving exact rounding, saturation, masks, and trap behavior can cost more than a direct native mapping.

**Plan:** Keep it optional and lower-priority: implement only with a defined feature contract and shared conformance tests, then benchmark representative scalar and vector workloads before deciding whether maintaining it is worthwhile.

### AVX-512 (`CAP_AVX512`) v2.0

**Nuance:** AVX-512 can accelerate selected operations, but KBC v1.x vectors remain 256 bits. Wider hardware does not change bytecode semantics or automatically make every operation faster; CPU models also differ in which AVX-512 subsets they implement.

**Tradeoff:** Requiring it would exclude many otherwise capable systems and complicate dispatch. Using wider vectors for multiple KBC values can improve throughput, but may increase register pressure or affect frequency and must respect KBC's fixed-width operations and memory behavior.

**Plan:** Keep it an optional v2.0 optimization tier with per-subset runtime checks. Add specialized lowering only where benchmarks show a gain, retaining the AVX2 path as the portable x86 implementation.


## ARM64

### NEON (`CAP_NEON`) v1.0

**Nuance:** NEON is 128-bit, so V128 aliases map to one register and V256 operations to a pair. SVE/SVE2 may offer a faster implementation on some hosts, but it is not the NEON baseline and must preserve the selected fixed KBC width. NEON does not provide the spec's strict fault-safe masked loads/stores, so those tails use scalar checks.

**Tradeoff:** Broad ARM64 availability comes with split-vector overhead for cross-half shuffles, reductions, and some lane operations. Platform ABI differences also need to be handled at `extern c` boundaries.

**Plan:** Implement and validate NEON as the baseline ARM64 backend, including split-vector and masked-tail cases. Add SVE/SVE2 only as optional host-detected acceleration, without changing the module's required capability or result semantics.

## RISC-V

### RV64GC + RVV 1.0 (v1.0 target)

**Nuance:** The intended target is RV64GC with the RVV 1.0 vector extension; scalar RV64GC without `V` is not sufficient for this vector backend. RVV implementations must provide at least 128-bit VLEN. V128 aliases use the 128-bit active width; V256 operations use LMUL=2 or two 128-bit chunks at VLEN=128 and LMUL=1 at VLEN=256. For wider VLEN, operate on the selected KBC logical width rather than changing bytecode semantics. `Zba` and `Zabha` remain optional extensions that can improve indexed addressing and subword atomics, respectively.

**Tradeoff:** RVV's vector-length agnostic design supports a range of hardware, but mapping a fixed-width KBC operation requires more setup or multiple groups when VLEN is only 128 bits. RVV predication provides native fault-safe masked tails. Without optional `Zba` or `Zabha`, indexed addressing and i8/i16 atomic lowering may need extra instructions or CAS loops; deterministic divide traps also require checks where native divide behavior differs.

**Plan:** Target RV64GC + RVV 1.0 with VLEN >= 128; optimize first for VLEN=256 and retain the two-group/LMUL=2 path for VLEN=128. Detect `V`, `Zba`, and `Zabha` independently, and test both 128- and 256-bit VLEN implementations to verify identical fixed-width results. A scalar-only backend, if desired, should be specified as a separate fallback target rather than implied by this vector target.
