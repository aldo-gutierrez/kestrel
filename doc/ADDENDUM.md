# Kestrel Bytecode (KBC) — Optional and Future Capability Extensions

This document specifies optional KBC v1.1 capabilities. The mandatory v1.0 instruction set, including its normative addendum changes, is defined in [SPEC.md](SPEC.md). These extensions are gated by `cap_required`; hosts that do not support a required capability must reject the module. Instructions remain fixed-width 32-bit little-endian.

## v1.0 Core Opcode Allocation

The following instructions are core v1.0 opcodes, not capability-gated v1.1 additions. Their normative encodings and semantics are defined in [SPEC.md](SPEC.md):

|**Opcode**|**Instruction**|**Purpose**|
|---|---|---|
|`0x48`|`prefetch`|Non-binding cache prefetch hint.|
|`0x49`|`bswap`|Scalar 32-/64-bit byte reversal.|
|`0x4A`|`rol`|Scalar 64-bit left rotate.|
|`0x4B`|`ror`|Scalar 64-bit right rotate.|
|`0x6C`|`vavg`|Integer vector rounding average.|
|`0x7A`|`pause`|Spin-loop pause/yield hint.|

These allocations leave **8 unallocated opcode slots** in `0x00`–`0x7F`: `0x6D`–`0x6F` and `0x7B`–`0x7F`. Integer vector division is intentionally not an opcode; use scalar `div.s`/`div.u` in a lane loop or explicit lane-wise lowering. The v1.1 capability opcodes remain `tls.addr` (`0x74`, `CAP_TLS`) and `eh.throw`/`eh.throw.ref`/`eh.drop` (`0x77`–`0x79`, `CAP_EH`). Scalar rotates `rol` and `ror` are core v1.0 opcodes `0x4A` and `0x4B`.

# Optional Extensions

These extensions are **strictly optional**, gated by `cap_required` bits, and must be rejected immediately by pure v1.0 hosts that do not advertise support. Every instruction remains strictly **32-bit little-endian**.

## `CAP_TLS` (Bit `7`) — Native Thread-Local Storage

Supports CoreCLR (`GetThread()`), JVM thread-state pointers, C `_Thread_local` / `errno`, CPython thread states, and multi-threaded WebAssembly.

### Capability & Opcode

- **Capability Bit:** Bit **`7`** (`CAP_TLS = 1 << 7`) in `cap_required`.
    
- **Opcode:**
    

|**Op**|**Mnemonic**|**Fmt**|**Operands**|**Encoding & Semantics**|
|---|---|---|---|---|
|**`0x74`**|`tls.addr`|`K20`|`rd, imm20`|Loads address of the current thread's instance of `.tdata`/`.tbss` at unsigned byte offset `imm20` into GPR `rd`. (For offsets at or above `1 MiB`, emit `tls.addr rd, 0` and add offset via `ld.const` + `add`.)|

### New Sections (32-Byte Runtime Alignment)

|**Section ID**|**Name**|**File Alignment**|**Contents**|
|---|---|---|---|
|**`12`**|**`.tdata`**|**32-byte**|Read-only initialized TLS template bytes copied into each thread's private TLS block (`[0 .. tdata_size)`).|
|**`13`**|**`.tbss`**|**32-byte** _(runtime)_|Zero-initialized TLS byte count (`0` bytes on disk; zeroed immediately following `.tdata` at `[tdata_size .. tdata_size + tbss_size)`).|

- **Relocations (`.reloc`):** Any `.reloc` entry targeting `.tdata` (`target_section = 12`) is applied **once** to the loaded `.tdata` template at module instantiation time (before any thread clones it), keeping per-thread initialization a pure `memcpy` + `memset`. Target offsets pointing into `.tdata` or `.tbss` from outside TLS are forbidden (addresses vary per thread).
    

### Runtime Contract, Verifier & Lowering

- **Per-Thread Lifecycle:** Each thread (lazily on first `tls.addr` or eagerly on thread spawn) receives a **32-byte-aligned** allocation of `tdata_size + tbss_size` bytes initialized by copying `.tdata` and zeroing `.tbss`. Freed automatically on thread exit (or module unload).
    
- **Verifier Rules:**
    
    - Reject `tls.addr` (`0x74`), `.tdata`, or `.tbss` if `CAP_TLS` is not set in `cap_required` (and reject module if host does not support `CAP_TLS`).
        
    - Verify `rd != r15` (`sp`).
        
    - Verify `imm20` is strictly less than `tdata_size + tbss_size`.
        
- **Lowering:**
    
    - **AOT Native:** Lower to OS-native TLS segments/models (ELF `fs:` / `TPIDR_EL0` / `tp`, Mach-O TLV, PE `.tls`).
        
    - **JIT / Interpreter:** Lower to an inline thread-local slot read or host-registered fast TLS getter (e.g., `pthread_getspecific` / `TlsGetValue`, or a pinned host thread-context register if available).
        
- **Tail-Call Compatibility:** Fully compatible with `call.tail` / `call.ind.tail`.
    

## `CAP_EH` (Bit `8`) — WebAssembly 3.0-Style Structured Exception Handling (`exnref`)

Provides portable, zero-cost-on-happy-path exception unwinding modeled on **WebAssembly 3.0's `try_table` / `exnref` specification**—avoiding DWARF `.eh_frame`, Windows SEH `.pdata`/`.xdata`, and language-specific personality routines. Designed to unlock stock CoreCLR/Mono interpreters, direct WebAssembly 3.0 compilation, Rust `panic = "unwind"`, C++ exceptions, and fast PHP exceptions.

### Core Concepts

- **Tags (`.tags`):** An exception consists of an **exception tag** (identified by index in `.tags`, referencing a `.sigs` payload signature with empty return list) and its runtime **payload values**.
    
- **`exnref` (`.sigs` type ID `0x13`):** An **opaque 64-bit handle** stored in a GPR representing a live caught exception instance (`0` = null `exnref`). Bytecode may move, store, pass internally, rethrow via `eh.throw.ref`, or release via `eh.drop`. Bytecode must **not** dereference `exnref` as a pointer or pass raw `exnref` across `extern c` boundaries.
    
- **Zero-GC Deterministic Ownership Model:** Because KBC has no built-in garbage collector, exception object storage is managed by the host runtime's `CAP_EH` support layer using explicit ownership transfer:
    
    1. `eh.throw` creates a live exception object and transfers ownership to the active unwinder.
        
    2. `catch` and `catch.all` copy out the payload (for `catch`) and **automatically release** the exception object before entering the handler.
        
    3. `catch.ref` and `catch.all.ref` **transfer ownership** of the live `exnref` into GPR **`r8`**. The handler must either rethrow it via `eh.throw.ref` (which transfers ownership back to the unwinder) or explicitly free it via `eh.drop`. (Hosts may additionally track/clean leaked handles on instance teardown, though well-formed guest code drops or rethrows every `exnref`.)
        
- **Zero-Cost Happy Path (`.eh` Side Table):** There are no runtime `try_enter`/`try_exit` opcodes in `.code`. Protected PC ranges and catch clauses live entirely in the `.eh` side table (analogous to Wasm 3.0's `try_table` concept), keeping non-throwing execution at **zero instruction overhead**.
    
- **Traps Are Never Caught:** Consistent with WebAssembly 3.0, deterministic traps (`trap`, `trap.cond`, div/rem by zero, `INT64_MIN / -1`, misaligned atomics/`vload.a`, null `exnref` in `eh.throw.ref`), stack overflow, and OOM **never** match `.eh` catch clauses.
    

### Capability, `.sigs` Type & Opcodes

- **Capability Bit:** Bit **`8`** (`CAP_EH = 1 << 8`) in `cap_required`.
    
- **New `.sigs` Type Descriptor:** **`0x13`** = `exnref` (valid in internal `fastcall` signatures and local variables; **illegal** in `extern c` signatures and `.tags` signatures in v1.1).
    
- **Opcodes (3 slots: `0x77`–`0x79`):**
    

|**Op**|**Mnemonic**|**Fmt**|**Operands**|**Encoding & Semantics**|
|---|---|---|---|---|
|**`0x77`**|`eh.throw`|`K20`|`imm20`|Creates exception tagged `.tags[imm20]` using payload values from `fastcall` argument registers (`r0`–`r7`, `vr0`–`vr7`) matching `.tags[imm20].sig_idx`, and begins unwinding. `rd` must be `0`. Treated as an **unconditional terminator** for straight-line flow.|
|**`0x78`**|`eh.throw.ref`|`R3`|`ra`|Rethrows the opaque `exnref` in GPR `ra` (ownership transfers to unwinder). If `ra == 0`, triggers a **deterministic trap**. `rd`, `rb`, `type4`, `flags8` must be `0`. Treated as an **unconditional terminator**.|
|**`0x79`**|`eh.drop`|`R3`|`ra`|Releases the opaque `exnref` handle in GPR `ra` (no-op if `ra == 0`). Caller should not reuse `ra` as a live `exnref` afterward. `rd`, `rb`, `type4`, `flags8` must be `0`.|

_(Note: Payload registers on `eh.throw` follow the same positional bank assignment as `fastcall` arguments—first integer/pointer args in `r0`, `r1`, ... up to `r7`; first FP/vector args in `vr0`, `vr1`, ... up to `vr7`.)_

### New Sections (`.tags` and `.eh`)

#### `.tags` — Section ID `14` (4-Byte Aligned)

Flat array of **12-byte** exception tag descriptors:

|**Offset**|**Size (B)**|**Field**|**Type**|**Description**|
|---|---|---|---|---|
|`0x00`|4|`sig_idx`|`u32`|Index into `.sigs`. Must satisfy `cc == 0` (`fastcall`), `ret_count == 0`, all payload args fit in registers (`r0`–`r7`, `vr0`–`vr7`), and no `exnref` payload in v1.1.|
|`0x04`|4|`attr`|`u32`|Bit `0`: `0` = local module tag (fresh identity per module instance), `1` = imported tag (resolved by host name lookup). Bits `31:1` must be `0`.|
|`0x08`|4|`name_offset`|`u32`|Offset into `.strings` for imported/named tags, or `0xFFFFFFFF` for unnamed local tags.|

#### `.eh` — Section ID `15` (4-Byte Aligned)

Consists of an **8-byte header**, followed by `region_count` × **24-byte `try_table` region descriptors**, followed by `clause_count` × **12-byte catch clauses**:

- **`.eh` Header (8 Bytes):** `region_count: u32`, `clause_count: u32`.
    
- **`try_table` Region Descriptor (24 Bytes):**
    

|**Offset**|**Size (B)**|**Field**|**Type**|**Description**|
|---|---|---|---|---|
|`0x00`|4|`func_idx`|`u32`|Enclosing function index in `.funcs`.|
|`0x04`|4|`start_word`|`u32`|Inclusive function-relative instruction index.|
|`0x08`|4|`end_word`|`u32`|Exclusive function-relative instruction index (`start_word` less than `end_word` and at most `func.insn_count`).|
|`0x0C`|4|`parent_idx`|`u32`|Index of immediately enclosing region in the same function, or `0xFFFFFFFF` if top-level.|
|`0x10`|4|`clause_start`|`u32`|Starting index into the catch clause array.|
|`0x14`|4|`clause_count`|`u32`|Number of consecutive catch clauses evaluated in order.|

- **Catch Clause Record (12 Bytes):**
    

|**Offset**|**Size (B)**|**Field**|**Type**|**Description**|
|---|---|---|---|---|
|`0x00`|4|`kind`|`u32`|`0x00` = **`catch`**, `0x01` = **`catch.ref`**, `0x02` = **`catch.all`**, `0x03` = **`catch.all.ref`** (4 clause types matching WebAssembly 3.0).|
|`0x04`|4|`tag_idx`|`u32`|`.tags` index for `catch`/`catch.ref`; must be `0xFFFFFFFF` for `catch.all`/`catch.all.ref`.|
|`0x08`|4|`target_word`|`u32`|Function-relative instruction index of the handler entry point (must lie **outside** `[start_word, end_word)`).|

### Unwind, Handler Entry & Register Preservation Semantics

1. **Search Rule:** On `eh.throw` or `eh.throw.ref` at instruction `pc` (or propagating out of an unwound callee call site at `pc`), inspect the innermost `.eh` region covering `pc` in the active function. Test its clauses sequentially from `clause_start` for `clause_count` entries.
    
2. **Matching & Transfer:**
    
    - **`catch` (`0x00`):** Matches if thrown tag equals `tag_idx`. Writes payload values into `r0`–`r7` / `vr0`–`vr7` per tag signature, auto-releases exception object, and jumps to `target_word`.
        
    - **`catch.ref` (`0x01`):** Matches if thrown tag equals `tag_idx`. Writes payload values into `r0`–`r7` / `vr0`–`vr7`, writes opaque `exnref` handle into **`r8`** (never collides with `r0`–`r7` payloads!), and jumps to `target_word`.
        
    - **`catch.all` (`0x02`):** Matches any exception. Auto-releases exception object and jumps to `target_word`.
        
    - **`catch.all.ref` (`0x03`):** Matches any exception. Writes opaque `exnref` handle into **`r8`** and jumps to `target_word`.
        
    - **No match in region:** Continue searching `parent_idx` within the same function. If `parent_idx == 0xFFFFFFFF` (no enclosing region matches), unwind the current frame (restoring its `callee_saved_mask` registers and freeing `frame_bytes`), and resume searching at the caller's call-site `pc`.
        
3. **Register State on Handler Entry:**
    
    - **Callee-saved (`r10`–`r13`, `vr10`–`vr13`, `sp`):** Restored across every _unwound_ callee frame so the catching function sees its own intact callee-saved registers and stack frame (32-byte aligned `sp`).
        
    - **Caller-saved (`r0`–`r9`, `vr0`–`vr9`, `vr14`, `vr15`):** Undefined on handler entry **except** the payload registers (`r0`–`r7`/`vr0`–`vr7`) and `r8` (`exnref`) populated by the matching clause.
        
4. **Tail-Call Rule:** Because `call.tail` and `call.ind.tail` tear down the caller's frame prior to jumping, exceptions thrown inside a tail-called callee **cannot** be caught by the tail-calling function's `.eh` regions; they unwind straight to the earlier caller frame (matching WebAssembly 3.0 `return_call`).
    
5. **`extern c` Boundary Rule:**
    
    - **Inbound (`C → KBC`):** An uncaught exception reaching an `extern c` entry trampoline must **never** unwind blindly through native C frames. Either deliver it to a host-registered exception-status channel on the `CAP_EH` runtime interface, or terminate via a deterministic uncaught-exception trap.
        
    - **Outbound (`KBC → C`):** Standard C `extern c` calls do not throw KBC exceptions. A host function may optionally signal a KBC exception via the host runtime API (only for registered/imported tags), which resumes KBC unwinding immediately upon returning to the `call.ffi` trampoline.
        

### `CAP_EH` Static Verifier Rules

- Reject `0x77`–`0x79`, `.tags`, `.eh`, or `.sigs` type `0x13` if `CAP_EH` is absent from `cap_required` (and reject immediately if host lacks `CAP_EH`).
    
- Reject `0x13` (`exnref`) inside any `.sigs` entry referenced by `.imports`, `extern c` exports/callbacks, or `.tags`.
    
- Validate every `.tags` record: `sig_idx` in bounds of `.sigs`, `cc == 0`, `ret_count == 0`, no stack-overflow payload args, `attr` bits `31:1 == 0`, and valid `name_offset` if `attr & 1`.
    
- Validate `.eh` header sizes match section byte length exactly (`8 + region_count * 24 + clause_count * 12 == eh_size`).
    
- Validate `.eh` regions are sorted by `(func_idx, start_word)`, strictly nested (every child `[start, end)` lies completely inside its `parent_idx` region; no partial overlaps; non-overlapping siblings), with `start_word` less than `end_word` and at most `func.insn_count`.
    
- Validate every clause: `kind` in `0x00..0x03`, `tag_idx` in bounds for `0x00`/`0x01` and `0xFFFFFFFF` for `0x02`/`0x03`, no clauses appearing **after** a `catch.all` / `catch.all.ref` in the same region, and `target_word` in `[0, func.insn_count)` and **outside** `[start_word, end_word)`.
    
- Validate `eh.throw` `imm20` is less than `tag_count` and `rd == 0`; validate `eh.throw.ref` and `eh.drop` have `ra != r15` (`sp`) and unused fields equal to `0`.
    

### Implementation Lowering Notes

- **Interpreter / Baseline JIT:** Maintain an explicit frame chain of `(func_idx, pc, saved_regs, sp)`. On `eh.throw`/`eh.throw.ref`, binary-search or walk `.eh` for `(func_idx, pc)` and parent links, restore callee-saved regs per unwound frame, write payload/`r8`, and jump to `target_word`.
    
- **Optimizing JIT / AOT:** Zero-cost side-table unwinding using internal compact PC-to-region tables (no DWARF/SEH bloat in `.kbc`). Alternatively, on targets lacking custom unwinders (or when compiling to C via `kbc2c`), lower each call inside a `.eh` region to check a per-thread pending-exception slot on return (returning early after restoring frame state) — exact behavioral equivalence without OS unwind libraries.

# Future v1.2 Vector Gather Extension (`CAP_VGATHER`)

`CAP_VGATHER` reserves a v1.2 capability for indexed vector loads. It is not part of core v1.0 or v1.1 and modules must set capability bit `9` in `cap_required`.

## Purpose

Vector gather loads read one element for every active vector lane from addresses selected by a lane-index vector. Gather support is useful for sparse tables, graph traversal, lookup-heavy algorithms, and indirect array access.

## Required Semantics

- Fixed KBC vector width remains 256 bits.
- Index and element widths must be explicit for `i32`/`u32` and `i64`/`u64`.
- Address calculation is `base + (index << scale)` for scale `1`, `2`, `4`, or `8`.
- Masked gathers must use the existing opaque `vr14` mask.
- Inactive masked lanes are zeroed and must not perform memory accesses or fault.
- Active gather loads are subject to normal bounds and alignment policy defined by the host runtime; page faults follow the same trap model as scalar and contiguous vector loads.
- Gather results and index values use the existing lane `type4` encoding.
- Hosts without native gather must lower the operation to a scalar lane loop or equivalent sequence.

## Lowering

- **x86-64:** AVX2 variable gathers for 32-/64-bit lanes; AVX-512 masked gathers where available.
- **ARM64:** NEON lowering uses scalar or table-based lane sequences; SVE/SVE2 may lower through native indexed loads.
- **RISC-V:** RVV indexed loads (`vluxei`/`vloxei`) or `vrgather` where the operation is a permutation rather than a memory load.

The exact v1.2 opcode allocation and encoding remain reserved for the v1.2 specification. No `0x80`–`0xFD` opcode or `0xFF` sub-opcode is allocated by this addendum.

# Future v2.0 AI/ML Extension (`CAP_AI_ML`)

`CAP_AI_ML` reserves v2.0 AI/ML instructions and types, separate from but compatible with `CAP_AI_TYPES`. It is not part of v1.0–v1.2 and modules must set capability bit `10` in `cap_required`.

## DOT4

A DOT4 operation must perform one result per 4 source lanes. The initial portable form is:

- Input lanes: `i8` or `u8`.
- Accumulation: `i32` or `u32`.
- Output: one accumulated 32-bit lane per four input lanes.
- Signedness and saturation behavior must be explicit in the extended encoding.
- Overflow is defined by the selected accumulation type and must not rely on native mixed instruction behavior.
- No implicit FP contraction is permitted unless a separate FP DOT4 variant is specified.

DOT4 is intended for quantized neural-network inference and similar ML kernels. Native lowering is:

- **x86-64:** AVX2 widening multiply/add sequences, or VNNI/DOT-product instructions when the selected type and host feature are available.
- **ARM64:** NEON widening sequences, or `SDOT`/`UDOT` on DOTPROD-capable hosts.
- **RISC-V:** RVV widening multiply/add sequences, or a future standardized vector dot-product extension.

The exact v2.0 opcode, sub-opcode, lane type, and overflow encoding remains reserved under `0xFF`/`CAP_EXT_V2_OPS`. No DOT4 instruction is allocated to core v1.0, v1.1, or v1.2.
