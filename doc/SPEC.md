# Kestrel Bytecode (KBC) v1.0 — Complete Architecture & Binary Specification

This document is the self-contained, authoritative reference specification for **Kestrel Bytecode (KBC) v1.0** (`.kbc` container format). All currently implemented operations are part of this version. KBC is designed as a portable, predictable, low-level CPU assembly and bytecode target—conceptually analogous to Vulkan / SPIR-V for CPUs—compiling cleanly to **x86-64**, **ARM64**, and **RISC-V** via a reference interpreter, JIT compiler, or AOT compiler.

## 1. Design Goals, Scope & Language Compatibility

### 1.1 Primary Targets

- **x86-64:** AVX2 + FMA3 recommended for optimal v1.0 execution; AVX, SSE4.1, and SSE2 AOT output are also supported (see Sections 5.2, 5.3, and 7.4).
    
- **ARM64 (AArch64):** Baseline NEON (V256 operations on each `vr` use a pair of 128-bit NEON registers; V128 operations use one). SVE/SVE2 compatible in backend lowering.
    
- **RISC-V:** RV64GC with RVV 1.0 and `VLEN >= 128` bits. KBC vector registers are always 256 bits; operations select 128 or 256 logical bits. Use `LMUL=1` for V128 and `LMUL=2` (or two 128-bit groups) for V256 at `VLEN=128`; `VLEN=256` with `LMUL=1` is the preferred V256 mapping. Wider VLEN implementations must preserve each selected logical width.

The bytecode semantics are portable across these architectures. This repository implements the reference interpreter and 32-bit x86 SSE2, x86-64 SSE2/SSE4.1/AVX/AVX2, and macOS ARM64 AOT-to-C targets; other ARM64 platforms and RISC-V AOT are not currently implemented.
    

### 1.2 Architectural Comparison & Positioning

KBC v1.0 trades peak single-microarchitecture specialization (e.g., hand-tuned AVX-512 `vpcompressd` scheduling) for simplicity, determinism, safety, and portability. Under a clean AOT compiler or optimizing JIT, compiled KBC typically performs within ~90%–98% of native C compiled at `-O2`/`-O3`.

|**Dimension**|**KBC v1.0**|**x86-64 (AVX2)**|**ARM64 (NEON)**|**RISC-V (RV64GC + RVV)**|
|---|---|---|---|---|
|**Allocated Opcodes**|**126 base opcode IDs**, 4 added V256 SIMD opcodes, and 47 V128 aliases|1,500+|~400+|~150+ (plus RVV)|
|**Instruction Width**|Fixed 32-bit (v1.0)|Variable (1–15 bytes)|Fixed 32-bit|Fixed 32-bit (or 16-bit C)|
|**Condition Flags Register**|None (flagless)|`RFLAGS` (implicit clobbers)|`NZCV`|None (flagless)|
|**SIMD Width & Predication**|256-bit `vr` bank; operations select V128 or V256, with opaque `vr14`|128/256-bit, MSB masks, 128-bit lane boundaries|128-bit, per-bit masks|Vector-length agnostic, low-bit masks; map each selected fixed KBC width to RVV groups|
|**Calling Conventions**|1 internal `fastcall` + `extern c`|Win64 vs. SysV (incompatible)|AAPCS64 (macOS quirks)|LP64D|
|**Load-Time Verification**|Single-pass O(N) static verifier|None|None|None|

### 1.3 Vulkan / SPIR-V Structural Parallels

- **`.kbc` container ↔ SPIR-V binary:** Compact, fixed-width binary IR with a 64-byte header and hot/cold sections suitable for `mmap`.
    
- **Explicit opcode allocation:** Every valid opcode and alias is defined by this specification; unassigned encodings are rejected.
    
- **Single-pass O(N) verifier ↔ Validation layers:** Enforces structural and memory-safety invariants at load time so hot loops run without runtime validation checks.
    
- **Host-owned memory, `align(N)`, C11 atomics ↔ Explicit GPU memory & synchronization:** No built-in allocator, garbage collector, or runtime scheduler.
    
- **Thin JIT / AOT backend ↔ GPU driver compiler:** Write or compile once, lower predictably to x86-64, ARM64, or RISC-V.
    

### 1.4 High-Level Language Support (C, Rust, C++)

- **Supported directly in v1.0:** Modern C (C99 / C11 / C17 / C23), Rust (`no_std` or host-backed allocator with `panic = "abort"`), and C++ compiled with `-fno-exceptions`.
- **Supported in v1.0:** C++ exceptions, Rust `panic = "unwind"`, and WebAssembly-style structured exception handling.
    
- **Supported via standard compiler lowering:**
    
    - **`i128` / `u128` arithmetic:** Lowered to 3–4 flagless instructions for add/sub (using `add` and `set.cond lt.u` for carry/borrow propagation, matching RISC-V conventions), plus native `mulh.s` / `mulh.u` for 128-bit multiplication.
        
    - **Rust `panic = "abort"`:** Maps directly to the `trap` opcode.
        
    - **Heap allocation (`malloc`, `free`, `Box`, `Vec`):** Delegated to host functions imported via `extern c`.
        
    - **Mutable globals, vtables, and callbacks:** Supported via `.data`, `.bss`, `.reloc`, `lea.global`, and `lea.func`.
        
    - **Dense `switch` / `match` lowering:** Supported via verified `br.table`.
        
    - **Packed structs / `ptr::read_unaligned`:** Supported via unaligned-safe scalar `ld`, `st`, `ld.idx`, and `st.idx`.
        

### 1.5 Deferred vs. Permanently Excluded Features

|**Feature**|**Status in KBC**|**Rationale & Language Impact**|
|---|---|---|
|**Thread-Local Storage (`.tdata` / `.tbss`, `tls.addr`)**|**Always implemented in v1.0**|Needed for C `errno` / `_Thread_local` and Rust `thread_local!`; all v1.0 modules may use KBC TLS directly.|
|**Defining Variadic Bytecode Functions (`...`)**|**Deferred**|Calling variadic host `extern c` functions may be declared explicitly; defining variadic functions inside KBC is not currently supported.|
|**Stack Unwinding (C++ `try`/`catch`, Rust `panic = "unwind"`)**|**Always implemented in v1.0**|Implemented portably using WebAssembly 3.0-style `try_table` regions and `exnref` exception references. Traps are never catchable.|
|**`setjmp` / `longjmp`**|**Permanently Excluded**|Still present in C standards for legacy libraries (e.g., `libpng`, `libjpeg`, `Lua`, `PostgreSQL`), but avoided in modern C because it bypasses control flow and breaks optimization.|
|**Dynamic Stack Allocation (`alloca`, C VLAs)**|**Permanently Excluded**|Legacy dynamic stack manipulation conflicts with static fixed-frame verification and 32-byte call-boundary alignment guarantees.|
|**CPython / CRuby C-extension binary compatibility**|**Not supported**|A native C ABI call does not provide Python/Ruby object layouts, reference-counting or GC integration, or GIL/GVL guarantees. Ordinary C libraries can be called through `extern c`; extension glue must instead be adapted to the host runtime's supported API.|

## 2. Register Architecture & Opaque Mask Model

Every register specifier in the 32-bit instruction encoding is a **4-bit field (`0`–`15`)**. Both register banks are completely flat and uniform.

### 2.1 General-Purpose Register Bank (`r0`–`r15`, 64-bit)

|**Register(s)**|**Count**|**Internal fastcall Role**|**Preserved Across Calls?**|**Notes**|
|---|---|---|---|---|
|`r0`–`r1`|2|Arguments 0–1 & Return Values 0–1|No (Caller-saved / Volatile)|Enables 2-value / 128-bit returns (e.g., `Result`, tuple, value+error) without hidden return-pointer indirection.|
|`r2`–`r7`|6|Arguments 2–7|No (Caller-saved / Volatile)|Total of 8 register args in GPR bank.|
|`r8`–`r9`|2|General Scratch|No (Caller-saved / Volatile)|10 volatile GPRs total (`r0`–`r9`).|
|`r10`–`r13`|4|General Preserved|**Yes (Callee-saved)**|4 callee-saved GPRs total; callees save/restore any used register listed in `.funcs.callee_saved_mask`.|
|`r14`|1|Reserved (`fp` / backend scratch)|Role-dependent|Optional frame pointer or backend lowering scratch. Not counted in the 14 general allocatable GPRs.|
|`r15`|1|Reserved (`sp`, stack pointer)|**Yes (Maintained)**|Must remain **32-byte aligned** at every `call`, `call.ind`, and `call.ffi` boundary. Illegal as a general arithmetic destination.|

_Summary: 14 allocatable GPRs (`r0`–`r13`) plus 2 reserved roles (`r14` optional `fp`/scratch, `r15` stack pointer `sp`)._ _(Canonical numeric assignment specified here so assemblers and verifiers share exact 4-bit encodings for `sp` and `fp`/scratch.)_

All GPRs remain physically 64-bit. The always-enabled typed `i32`/`u32`
operations consume only the low 32 bits and zero-extend results; signed
operations interpret those bits as `i32`, unsigned operations as `u32`.
`f32.gpr` stores an IEEE-754 binary32 bit pattern in the low 32 bits and
zeroes the upper 32 bits. These typed operations do not change the default
64-bit behavior of unsuffixed integer instructions.

### 2.2 Unified Vector & Scalar Floating-Point Bank (`vr0`–`vr15`, 256-bit)

Existing scalar floating-point values (`f32` and `f64`) occupy the **lowest
lane** of `vr0`–`vr13`; ordinary `f32` signatures and scalar FP instructions
continue to use this bank. `f32.gpr` is a separate, always-enabled internal
fastcall type whose value is the low 32-bit IEEE-754 bit pattern in a GPR.

|**Register(s)**|**Count**|**Internal fastcall Role**|**Preserved Across Calls?**|**Notes**|
|---|---|---|---|---|
|`vr0`–`vr1`|2|Arguments 0–1 & Return Values 0–1|No (Caller-saved / Volatile)|Up to 2 scalars or 2 vector values (V128/V256) returned directly.|
|`vr2`–`vr7`|6|Arguments 2–7|No (Caller-saved / Volatile)|Total of 8 register args in FP/vector bank.|
|`vr8`–`vr9`|2|General Scratch|No (Caller-saved / Volatile)|10 volatile `vr` registers total (`vr0`–`vr9`).|
|`vr10`–`vr13`|4|General Preserved|**Yes (Callee-saved)**|4 callee-saved `vr` registers total.|
|`vr14`|1|**Hidden Predicate / Mask Register**|No (Volatile)|**Completely opaque** to bytecode. Writable only by `vcmp`, `vtail.mask`, and `vmask.op`. Readable only by `vselect`, `vload.masked`, `vstore.masked`, `vmask.op`, and `vmask.test`.|
|`vr15`|1|**Backend Scratch Register**|No (Volatile)|**Strictly forbidden in user bytecode.** Reserved exclusively for backend emulation sequences (e.g., `vmul` on `i64`/`i8`, `vshift` arithmetic right on `i64`, horizontal reductions).|

_Summary: 14 allocatable unified 256-bit vector / scalar FP registers (`vr0`–`vr13`), plus opaque predicate register `vr14` and inaccessible backend scratch register `vr15`._

### 2.3 Opaque Mask Semantics (`vr14`) Across Architectures

Because target CPUs disagree on how vector masks are represented, **bytecode programs must never assume a specific bit layout inside `vr14`.**

|**Architecture**|**What Vector Compare Writes**|**What Mask / Select Reads**|
|---|---|---|
|**x86-64 (AVX2)**|All `1`s (`0xFF…FF`) or all `0`s (`0x00…00`) per lane|**Highest bit (MSB / sign bit)** of each lane or byte (`vblendvps`, `vpblendvb`, `vpmaskmovd`, `vpmaskmovq`, `vmaskmovps`, `vmaskmovpd`)|
|**ARM64 (NEON)**|All `1`s (`0xFF…FF`) or all `0`s (`0x00…00`) per lane|**Every bit** individually (`BSL`, `BIT`, `BIF` act as bitwise per-bit selects)|
|**RISC-V (RVV 1.0)**|1 bit per lane packed into the **lowest bits** of `v0`|**Lowest `vl` bits** of `v0` (bit `0` = lane `0`, bit `1` = lane `1`, etc.)|

_Note: AVX-512 `k` registers and ARM SVE `P` predicate registers behave like RVV (1 bit per lane starting at bit `0`)._

- **Canonical Contract:** Every `vcmp`, `vtail.mask`, or `vmask.op` instruction leaves `vr14` in the host backend's valid native canonical mask representation.
    
- **Portable Extraction:** Whenever bytecode requires an integer bitmask in a GPR, `vmask.test` with mode `to_gpr` converts `vr14` into a canonical little-endian bitmask where **bit `0` controls lane `0`**, **bit `1` controls lane `1`**, and so forth.
    

## 3. Instruction Encoding & Immediate Policy

### 3.1 Fixed 32-Bit v1.x Rule & v2.0 Escape Policy

- **Strictly fixed 32-bit (4 bytes, little-endian)** for every instruction in v1.x.
    
- No variable-length instructions exist in v1.x, eliminating hot-loop decoder branching and instruction-boundary bitmaps in the verifier. Every 4-byte-aligned offset inside a function is automatically a valid instruction boundary.
    
- **Wide Constants in v1.0:** All integer constants that do not fit in signed `imm12`, all `f32`/`f64`/`i64` constants, and vector constants are stored in `.rodata`. V256 constants use 32-byte alignment and V128 constants use 16-byte alignment; `vload.const` selects the matching size. Scalars may also be replicated via `vbroadcast`.

- **V128 Opcode Aliases:** The 32-bit formats have no selector field shared safely by all vector instructions: I12 and K20 vector memory forms use every immediate bit. V128 therefore uses explicit aliases in the previously reserved extension bank. For vector opcodes `0x2C`–`0x32` and `0x4C`–`0x6F`, the V128 opcode is `base_opcode | 0x80` (`0xAC`–`0xB2` and `0xCC`–`0xEF`). The alias keeps the original operand layout and selects the low 128 bits of the same `vr` register. Base opcodes retain their v1.0 V256 meanings; all aliases are always enabled. No instruction grows beyond 32 bits and no existing encoding is reinterpreted.

- **Widening and quantized SIMD encodings:** `vextmul` uses `0x80`/`0x81` for V256/V128; `vq15mulr.sat.i16` uses `0x82`/`0x83`; `vdot2.i16.s` uses `0x84`/`0x85`; and `vextadd.pair` uses `0x86`/`0x87`. These explicit V128 aliases use R3 operands and are not derived by OR-ing the base opcode with `0x80`.

| Logical width | Opcode encoding |
|---|---|
| V256 | Existing base vector opcode |
| V128 | `base_opcode | 0x80` for only the vector opcode ranges above |
| `vextmul` V256/V128 | `0x80` / `0x81` |
| Q15 multiply V256/V128 | `0x82` / `0x83` |
| i16 pairwise dot V256/V128 | `0x84` / `0x85` |
| Pairwise extended add V256/V128 | `0x86` / `0x87` |

- **Assembler Width Spelling:** Append `.v128` to the canonical base mnemonic, after its element/operation qualifiers (for example, `vadd.i32.v128`, `vload.a.v128`, and `vload.const.v128`). Unsuffixed vector instructions remain V256.
    
- **Reserved v2.0 Escapes (Illegal in v1.0):**
    
    - **`0xFE`:** Reserved to signal an inline 32-bit immediate (`imm32` or `f32`) in the immediately following 32-bit word.
        
    - **`0xFF`:** Reserved to signal an extended sub-opcode, flags, or parameter payload in the immediately following 32-bit word (e.g., transcendentals, `bf16`/`f8`/`i4`, exotic rounding modes, relaxed FP flags).
        

### 3.2 Hardware Immediate Reference (Why `.rodata` + Reserved `0xFE` Matches Hardware)

|**Feature**|**x86-64 (Variable 1–15 B)**|**ARM64 (Fixed 32-bit)**|**RISC-V RV64I (Fixed 32-bit)**|
|---|---|---|---|
|**ALU Immediate**|8-bit or 32-bit (sign-extended to 64-bit)|12-bit unsigned (optional shift left by 12) for `ADD`/`SUB`; repeating 13-bit bitmask encoding for `AND`/`ORR`/`EOR`|12-bit signed (`-2048` to `+2047`)|
|**Full 32-bit Constant**|1 instruction (`mov r32, imm32`)|Up to 2 instructions (`MOVZ` + `MOVK`)|Up to 2 instructions (`LUI` + `ADDIW`)|
|**Full 64-bit Constant**|1 instruction (`movabs r64, imm64`, 10 bytes)|Up to 4 instructions (`MOVZ` + 3 × `MOVK`), or literal pool `LDR`|PC-relative constant pool (`auipc` + `ld`), or ~6–8 ALU instructions|
|**Direct Memory Offset**|8-bit or 32-bit signed|12-bit scaled unsigned (or 9-bit signed unscaled)|12-bit signed|
|**FP Immediate (`f32`/`f64`)**|None (load from memory or move via GPR)|8-bit subset in `FMOV` (simple values such as `1.0`, `0.5`, `-2.0`)|None (`fmv.w.x`/`fmv.d.x` from GPR or constant pool)|

### 3.3 Instruction Formats (32 Bits Total)

|**Format**|**Bits 31:24**|**Bits 23:20**|**Bits 19:16**|**Bits 15:12**|**Bits 11:8**|**Bits 7:0**|**Primary Usage**|
|---|---|---|---|---|---|---|---|
|**`R4`**|`opcode` (8)|`rd` (4)|`ra` (4)|`rb` (4)|`rc` (4)|`flags8` (8)|4-operand non-destructive (`fma`, `vfma`, `select`, `fselect`, `atomic.cas`)|
|**`R3`**|`opcode` (8)|`rd` (4)|`ra` (4)|`rb` (4)|`type4` (4)|`flags8` (8)|3-reg ALU, vector ops, shuffles, reductions, scaled loads/stores, atomics|
|**`I12`**|`opcode` (8)|`rd` (4)|`ra` (4)|`imm12` (12, bits `15:4`)|_(in `imm12`)_|`type4` (4, bits `3:0`)|Immediate ALU/shifts, `[ra + sext(imm12)]` scalar & vector loads/stores|
|**`B12`**|`opcode` (8)|`ra` (4)|`rb` (4)|`off12` (12, bits `15:4`)|_(in `off12`)_|`cond4` (4, bits `3:0`)|Flagless compare-and-branch (word offset relative to `pc + 1`)|
|**`K20`**|`opcode` (8)|`rd` (4)|`imm20` (20, bits `19:0`)|_(in `imm20`)_|_(in `imm20`)_|_(in `imm20`)_|`ld.const`, `vload.const`, `br.z`/`br.nz`, `br.table`, `lea.global`, `lea.func`, `trap`|
|**`J24`**|`opcode` (8)|`off24` (24, bits `23:0`)|_(in `off24`)_|_(in `off24`)_|_(in `off24`)_|_(in `off24`)_|`jmp`, `call`, `call.ffi`, `nop`, `ret`|

- **Offset Scaling:** All PC-relative branch/jump offsets (`off12`, `off24`, and `K20` on `br.z`/`br.nz`) are **signed 32-bit word offsets** relative to the **next instruction (`pc + 1`)**:
    
    - `off12`: `-2,048` to `+2,047` words (±8 KB range).
        
    - `K20` (`br.z` / `br.nz`): `-524,288` to `+524,287` words (±2 MB range).
        
    - `off24` (`jmp`): `-8,388,608` to `+8,388,607` words (±32 MB range).
        
- **Store Operand Convention (`I12` and `ld.idx`/`st.idx`):** For all store instructions (`st`, `vstore`, `vstore.a`, `vstore.masked`, `st.idx`), the `rd` field holds the **source register** whose value is written to memory.
    

### 3.4 Shared Sub-Field Encodings

#### `type4` (4 bits) — Element / Operand Type

|**Code**|**Type**|**Lane Count in 256-bit vr**|**Notes**|
|---|---|---|---|
|`0x0`|`i8`|32|Signed 8-bit integer|
|`0x1`|`u8`|32|Unsigned 8-bit integer|
|`0x2`|`i16`|16|Signed 16-bit integer|
|`0x3`|`u16`|16|Unsigned 16-bit integer|
|`0x4`|`i32`|8|Signed 32-bit integer|
|`0x5`|`u32`|8|Unsigned 32-bit integer|
|`0x6`|`i64`|4|Signed 64-bit integer|
|`0x7`|`u64`|4|Unsigned 64-bit integer|
|`0x8`|`f32`|8|IEEE-754 single-precision float|
|`0x9`|`f64`|4|IEEE-754 double-precision float|
|`0xA`|`f16`|16|IEEE-754 binary16 half-precision float|
|`0xB`|`bf16`|16|bfloat16|
|`0xC`|`f32.gpr`|—|Scalar selector; low-32-bit f32 value is held in GPRs, not a vector lane|
|`0xD`–`0xF`|_(reserved)_|—|Illegal in v1.0|

For `shri` (`0x23`) and immediate ALU (`0x24`), the low selector nibble has
opcode-specific meanings; see the canonical typed GPR selector table below.
Unused selector values remain illegal.

#### Canonical Typed GPR Selectors (Always Enabled)

No opcode IDs are added or reassigned. Unsuffixed integer instructions and
existing VR scalar FP encodings retain their v1.0 meanings.

|**Instruction family**|**Selector field**|**Canonical selector(s)**|**Assembler spelling / meaning**|
|---|---|---|---|
|`addi` (`0x11`), integer R3 ALU (`0x12`–`0x21`, except reserved encodings), `clz`/`ctz`/`popcnt` (`0x25`), `rol`/`ror` (`0x4A`/`0x4B`), `set.cond` (`0x0B`)|`type4` (`0x0B`, R3) or low `type4` nibble (`addi`)|`0x4`|`.i32`: consume low 32-bit operands and zero-extend the 32-bit result|
|`shli` (`0x22`)|low selector nibble|`0x4`|`shli.i32`; shift count masked by 31|
|`shri` (`0x23`)|low selector nibble|`0x4` logical, `0x5` arithmetic|`shri.u.i32`, `shri.s.i32`; count masked by 31|
|`andi`/`ori`/`xori` (`0x24`)|low selector nibble|`0x4` AND, `0x5` OR, `0x6` XOR|`.i32`; sign-extend `imm12`, then use its low 32 bits|
|Scalar FP arithmetic, FMA, unary/special ops, rounding, `fset`, `fselect`, `cvt.i2f`, `cvt.f2i.sat` (`0x38`–`0x46`)|`type4`, or `flags8[7:4]` for `fma`/`fselect`|`0xC`|`.f32.gpr`; GPR operands/results carry f32 bits in their low 32 bits|
|`cvt.f2f` (`0x47`) target GPR f32|`type4`|`0xC`, `flags8=0`|`cvt.f2f.f32.gpr`; convert VR f64 to GPR f32|
|`cvt.f2f` (`0x47`) source GPR f32|`type4=0x9`, `flags8=1`|`0x9/1`|`cvt.f2f.gpr.f64`; convert GPR f32 to VR f64|

Typed signed i32 division traps on zero and `INT32_MIN / -1`; signed
remainder traps on zero but returns zero for `INT32_MIN % -1`, matching Wasm
i32 behavior. `mulh.s.i32` and `mulh.u.i32` return the high 32 bits of the
corresponding 32×32 product, zero-extended. `clz.i32`/`ctz.i32` return 32 on
zero. For i32 comparison-and-branch/trap, emit `set.cond.i32` followed by
`br.z`/`br.nz` or a conditional trap sequence. B12 branch/trap encodings have
no spare width selector and are not reinterpreted.

For every GPR-held f32 result, including NaNs and signed zero, the upper GPR
bits are zero. GPR f32 arithmetic is performed as IEEE-754 f32 arithmetic,
not as integer arithmetic on the bit pattern.

#### `cond4` (4 bits) — Integer & Scalar/Vector Compare Conditions

|**Code**|**Mnemonic**|**Meaning (Integer)**|**Meaning (FP via fset.cond / vcmp)**|
|---|---|---|---|
|`0x0`|`eq`|Equal (`ra == rb`)|Quiet equal (`NaN` → `false`)|
|`0x1`|`ne`|Not equal (`ra != rb`)|Quiet not equal (`NaN` → `true`)|
|`0x2`|`lt.s`|Signed less than|Quiet less than (`NaN` → `false`)|
|`0x3`|`ge.s`|Signed greater than or equal|Quiet greater than or equal (`NaN` → `false`)|
|`0x4`|`le.s`|Signed less than or equal|Quiet less than or equal (`NaN` → `false`)|
|`0x5`|`gt.s`|Signed greater than|Quiet greater than (`NaN` → `false`)|
|`0x6`|`lt.u`|Unsigned less than|Illegal for FP|
|`0x7`|`ge.u`|Unsigned greater than or equal|Illegal for FP|
|`0x8`|`le.u`|Unsigned less than or equal|Illegal for FP|
|`0x9`|`gt.u`|Unsigned greater than|Illegal for FP|
|`0xA`–`0xF`|_(reserved)_|Illegal in v1.0|Illegal in v1.0|

- **Canonical `br.fcond` (`0x06`, `B12`) `cond4` Sub-Field:** Because FP comparisons only require codes `0x0`–`0x5` (3 bits) and `B12` has no separate `type4` field, `br.fcond` uses `cond4[2:0]` for condition (`0`=`eq`, `1`=`ne`, `2`=`lt`, `3`=`ge`, `4`=`le`, `5`=`gt`; `6`–`7` illegal) and `cond4[3]` for scalar FP width (`0`=`f32`, `1`=`f64`).
    

#### `flags8` (8 bits) — Exact Bit Assignments by Opcode Group

- **FMA (`fma` `0x3C`, `vfma` `0x51`):**
    
    - Bits `[1:0]`: `0` = `fmadd` (`ra × rb + rc`), `1` = `fmsub` (`ra × rb - rc`), `2` = `fnmadd` (`-(ra × rb) + rc`), `3` = `fnmsub` (`-(ra × rb) - rc`).
        
    - Bits `[3:2]`: Must be `0`.
        
    - Bits `[7:4]`: `type4` (`0x8` = VR `f32`, `0x9` = VR `f64`, `0xC` = GPR-held `f32`).
        
- **C11 Atomics (`atomic.load` `0x33`, `atomic.store` `0x34`, `atomic.cas` `0x35`, `atomic.rmw` `0x36`, `atomic.fence` `0x37`):**
    
    - Bits `[2:0]`: Memory ordering `ord`: `0` = `relaxed`, `1` = `acquire`, `2` = `release`, `3` = `acq_rel`, `4` = `seq_cst` (`5`–`7` illegal).
        
    - Bits `[4:3]`: Access width: `0` = `i8` (1 B), `1` = `i16` (2 B), `2` = `i32` (4 B), `3` = `i64` (8 B). Must be `0` for `atomic.fence`.
        
    - Bits `[7:5]`: RMW op (used only by `atomic.rmw`; must be `0` for all other atomics): `0` = `xchg`, `1` = `add`, `2` = `sub`, `3` = `and`, `4` = `or`, `5` = `xor` (`6`–`7` illegal).
        
    - _For `atomic.cas`:_ Single ordering `ord` applies on success; on failure, ordering weakens per standard C11 rules (`seq_cst` → `seq_cst`, `acq_rel` → `acquire`, `acquire` → `acquire`, `release` → `relaxed`, `relaxed` → `relaxed`).
        
- **Scaled Addressing (`ld.idx` `0x70`, `st.idx` `0x71`):**
    
    - Bits `[1:0]`: Scale shift `s` (`0` = ×1, `1` = ×2, `2` = ×4, `3` = ×8).
        
    - Bits `[7:2]`: Must be `0`.
        
- **Scalar Bit-Counts (`clz`/`ctz`/`popcnt` `0x25`):** `flags8` `0` = `clz`, `1` = `ctz`, `2` = `popcnt`; `type4=0` selects 64-bit input, and `type4=4` selects i32 input (counts return 32 for zero).

- **Scalar Rotates (`rol`/`ror` `0x4A`/`0x4B`):** `type4=0` rotates 64-bit GPR values with count masked by `63`; `type4=4` rotates the low 32 bits with count masked by `31`, then zero-extends. `flags8` must be `0`.

- **Byte Swap (`bswap` `0x49`):** `rb` and `flags8` must be `0`. `type4` must select `i32`/`u32` or `i64`/`u64`; the sign interpretation does not change the reversed bit pattern.

- **Sign/Zero Extend (`sext`/`zext` `0x26`):** Bit `[0]`: `0` = `sext`, `1` = `zext`; `type4` = source width (`i8`, `i16`, `i32`).
    
- **Bitcast (`0x27`):** Bit `[0]`: `0` = `bitcast.g2v` (GPR `ra` → low lane of `vr[rd]`), `1` = `bitcast.v2g` (low lane of `vr[ra]` → GPR `rd`); `type4` = `i32`/`f32` (32-bit) or `i64`/`f64` (64-bit).
    
- **Unary Sign Ops (`fabs`/`fneg` `0x3E`, `vabs`/`vneg` `0x53`):** Bit `[0]`: `0` = `abs`, `1` = `neg`.
    
- **Explicit FP Rounding (`fround` `0x42`, `vfround` `0x57`):** Bits `[1:0]`: `0` = `floor`, `1` = `ceil`, `2` = `trunc`, `3` = `roundeven`.
    
- **FP Conversions (`cvt.i2f` `0x45`, `cvt.f2i.sat` `0x46`, `vcvt.i2f` `0x68`, `vcvt.f2i.sat` `0x69`):** `type4` = FP type (`f32`/`f64`); bit `[0]` = `0` signed / `1` unsigned; bits `[2:1]` (scalar `0x45`/`0x46`) = int width (`0`=`i64`, `1`=`i32`, `2`=`i16`, `3`=`i8`); scalar selector `type4=0xC` uses GPR-held f32 input/output. A GPR f32 to signed/unsigned i32 conversion zero-extends its 32-bit result. Vector `0x68`/`0x69` converts between matching-width lanes (`i32`/`u32` ↔ `f32`, `i64`/`u64` ↔ `f64`).
    
- **`cvt.f2f` (`0x47`):** `type4` = target FP type (`f32` or `f64`, converting from the opposite width).
    
- **`fselect` (`0x44`):** Bits `[7:4]` = `type4` (`f32`, `f64`, or `f32.gpr`); bits `[3:0]` = `0`. GPR mode selects between GPR-held f32 bit patterns using the condition GPR in the `type4` register field.
    
- **Vector Bitwise (`0x54`):** Bits `[1:0]`: `0` = `vand`, `1` = `vor`, `2` = `vxor`, `3` = `vnot` (`rb` ignored/`0` for `vnot`).
    
- **Vector Shifts (`vshift.gpr` `0x58`, `vshift.vr` `0x59`):** Bits `[1:0]`: `0` = `sll` (logical left), `1` = `srl` (logical right), `2` = `sra` (arithmetic right).
    
- **Vector Compare (`vcmp` `0x5A`):** Bits `[3:0]` = `cond4` (`0`–`9` for integers, `0`–`5` for `f32`/`f64`). Bits `[5:4]` = combine mode into `vr14`: `0` = `set` (`vr14 = cmp`), `1` = `and` (`vr14 &= cmp`), `2` = `or` (`vr14 |= cmp`), `3` = `xor` (`vr14 ^= cmp`). Bits `[7:6]` must be `0`.
    
- **Vector Mask Logic (`vmask.op` `0x5C`):** Bits `[2:0]`: `0` = `and`, `1` = `or`, `2` = `xor`, `3` = `not`, `4` = `from_gpr` (`5`–`7` illegal); bits `[7:3]` must be `0`. `rd` must be `14` (`vr14`). For unary `not` (`3`), `ra` must be `14` and `rb`/`type4` must be `0`. For `and`/`or`/`xor` (`0`–`2`), `ra` must be `14`, GPR `rb` supplies a packed lane bitmask (matching `vmask.test to_gpr`, bit `0` = lane `0`), and `type4` selects lane width (`0`–`9`). For `from_gpr` (`4`), `ra` must be `0`, expanding GPR `rb` into `vr14` for lane width `type4`.
    
- **Vector Mask Test (`vmask.test` `0x5D`):** Bits `[1:0]`: `0` = `any` (returns `1` if any lane active), `1` = `all` (returns `1` if all lanes active), `2` = `to_gpr` (returns packed bitmask with bit `0` = lane `0`). `type4` sets lane width so lane count matches (32/16/8/4 bits).
    
- **Broadcast / Extract / Insert (`0x5F`–`0x61`):**
    
    - `vbroadcast` (`0x5F`): Bit `[7]` = `0` splat GPR `ra` into all lanes; `1` splat lane `flags8[4:0]` of `vr[ra]` into all lanes.
        
    - `vextract` (`0x60`): Bits `[4:0]` = lane index (`0`–`31`, validated against `type4` lane count); bit `[7]` = `0` destination is GPR `rd`, `1` destination is low lane of `vr[rd]`.
        
    - `vinsert` (`0x61`): Copies `vr[ra]` to `vr[rd]` replacing lane `flags8[4:0]`; bit `[7]` = `0` source is GPR `rb`, `1` source is low lane of `vr[rb]`.
        
- **Zip / Unzip (`0x62`–`0x63`):** Bit `[0]`: `0` = `lo` / even, `1` = `hi` / odd. Both operations are independent within each 128-bit half of the 256-bit vector.
- **Byte Shuffle (`vshuffle128.b` `0x66`):** Each 128-bit half uses its own 16-byte source half. Control bytes `0..15` select a byte; `128..255` produce zero. In strict mode (`flags8[0] == 0`), `16..127` also produce zero. Relaxed mode (`flags8[0] == 1`) leaves `16..127` implementation-defined; the reference interpreter produces zero for them.
- **Full-Vector Permute (`vpermute` `0x65`):** Lane indices are unsigned; an index greater than or equal to the lane count produces a zero lane.
- **Widen / Narrow (`0x6A`–`0x6B`):**
    - `vcvt.widen` (`0x6A`): `flags8[0]` selects the low (`0`) or high (`1`) half of input lanes (`type4` = source element type; signed integers sign-extend, unsigned integers zero-extend, `f32` widens to `f64`). `type4 = 0xA` (`f16`) and `type4 = 0xB` (`bf16`) widen 8 half-precision lanes into 8 `f32` lanes.
    - `vcvt.narrow` (`0x6B`): concatenates narrowed lanes from `vr[ra]` (low half) and `vr[rb]` (high half) into `vr[rd]` (`type4` = source element type; integer `flags8[0]` selects wrapping/truncation (`0`) or saturation (`1`); `f64` → `f32` requires `flags8 = 0` and uses RNE). `type4 = 8` (`f32`) narrows 16 `f32` lanes into 16 `f16` (`flags8 = 0`, IEEE RNE) or 16 `bf16` (`flags8 = 1`, RNE) lanes.
    
- **Horizontal Reduction (`vreduce` `0x67`):** Bits `[2:0]`: `0` = `add`, `1` = `min`, `2` = `max`, `3` = `and`, `4` = `or`, `5` = `xor`. Result written to low lane of `vr[rd]`.

- **Rounding Average (`vavg` `0x6C`):** `type4` must select an integer lane type (`i8`, `u8`, `i16`, `u16`, `i32`, `u32`, `i64`, or `u64`) and `flags8` must be `0`.

- **Vector Gather (`vgather` `0x6D`):** Always enabled. `type4` selects matching element and index width (`i32`/`u32`/`f32` = 8 lanes of 32-bit indices and elements; `i64`/`u64`/`f64` = 4 lanes of 64-bit indices and elements). `flags8[1:0]` = `scale` (`0`=×1, `1`=×2, `2`=×4, `3`=×8); `flags8[2]` = `0` unmasked / `1` masked by `vr14` (inactive lanes zeroed and fault-safe); `flags8[3]` = `0` signed index / `1` unsigned index; `flags8[7:4]` must be `0`.

- **Vector 4-Way 8-Bit Dot-Product Accumulate (`vdot4` `0x6E`, `R4`):** Computes 8 lanes of 4-element 8-bit dot products accumulated into 32-bit lanes of `vr[rc]` (`vr[rd][k] = vr[rc][k] + sum_{j=0..3} vr[ra][4k+j] * vr[rb][4k+j]`). `flags8[1:0]` selects input/accumulator signedness (`0`=`i8×i8→i32`, `1`=`u8×u8→u32`, `2`=`u8×i8→i32`, `3` illegal); `flags8[2]` selects overflow (`0`=wrapping, `1`=saturating); `flags8[7:3]` must be `0`.
- **Vector Population Count (`vpopcnt` `0x6F`):** `type4` selects `i8`/`u8` through `i64`/`u64` lane width; each destination lane contains the number of set bits in the corresponding source lane. Signedness is ignored; `rb` and `flags8` must be zero.
- **Scalar Bit Extract/Deposit (`pext` `0x7B`, `pdep` `0x7C`):** `R3`, `type4 = flags8 = 0`; `pext` packs source bits selected by mask `rb` into contiguous low bits, while `pdep` deposits low source bits into the selected positions of mask `rb`.
- **Scalar CRC-32C (`crc32c` `0x7D`):** `R3`, `type4` selects 8/16/32/64 source bits (`iN`/`uN` aliases), `flags8 = 0`; feed the low source bytes from `rb`, least-significant byte first, into the raw 32-bit accumulator in `ra`, and zero-extend the updated accumulator to `rd`.


_(Note on specification precision: all `flags8` bit assignments above that were previously summarized only at the family level have been fixed to exact bit offsets so assemblers, verifiers, and backends stay wire-compatible. Unused bits in `flags8`, `type4`, and unused register fields must be encoded as `0` and checked by the verifier.)_

### 3.5 Mnemonic Naming Convention

Canonical KBC mnemonics are lowercase. Use dots to separate an instruction family from semantic qualifiers or operand forms; do not use underscores in KBC mnemonics or opcode names.

- `f` prefixes scalar floating-point-only operations; `vf` prefixes vector floating-point-only operations. `v` identifies vector-register operations whose supported lane types are specified per opcode and may include integer, floating-point, or both. For example, `vfdiv` is floating-point-only, while `vadd` is type-polymorphic.
- Use `.s` and `.u` to distinguish signed- and unsigned-integer forms when the operation's semantics differ by signedness, as in `div.s` / `div.u` and `shr.s` / `shr.u`. Use `.i` for an integer-only form that is valid for either signed or unsigned bit patterns when the family needs that distinction. These suffixes are semantic qualifiers, not general type annotations; do not add them where the base mnemonic is already unambiguous, as with `add`.
- Use explicit operand-form qualifiers when a shorter suffix would be ambiguous. Vector shifts are named `vshift.gpr` (one GPR supplies a uniform count) and `vshift.vr` (each lane supplies its own count); `.s` is not used for “scalar count.”
- Conversion names follow `cvt.<source>2<destination>`, optionally followed by a semantic qualifier such as `.sat`. Register-bank bitcasts use paired names `bitcast.g2v` and `bitcast.v2g`.
- Condition operations retain `br.cond`, `br.fcond`, `set.cond`, and `fset.cond`. `fset.cond` is the deliberate ordering exception: it writes an integer result from an FP comparison, while `br.fcond` branches on an FP condition. The names are fixed by this specification rather than a general word-order rule.
- Compound exception operation names use dots: the canonical mnemonic is `eh.throw.ref`. Exception-clause kinds follow the same spelling: `catch`, `catch.ref`, `catch.all`, and `catch.all.ref`.

Mnemonic names are assembler-facing spellings. The opcode table and encoding rules define how aliases and selector fields represent behaviors sharing one opcode; they remain authoritative if a mnemonic's operation is selected by flags.

## 4. Complete Opcode Table (`0x00`–`0xFF`)

The following table defines all KBC v1.0 opcodes and reserved ranges. Every opcode uses one of the 6 strictly 32-bit formats (`R4`, `R3`, `I12`, `B12`, `K20`, `J24`).

### 4.1 `0x00`–`0x0F` · Control Flow, Calls & Traps (16 active)

|**Op**|**Mnemonic**|**Fmt**|**Operands**|**Semantics**|
|---|---|---|---|---|
|`0x00`|`nop`|`J24`|`off24=0`|No operation (`off24` must be `0`).|
|`0x01`|`trap`|`K20`|`imm20`|Deterministic trap with error code `imm20` (`rd` must be `0`).|
|`0x02`|`jmp`|`J24`|`off24`|Unconditional PC-relative jump (`pc = pc + 1 + sext(off24)`).|
|`0x03`|`br.cond`|`B12`|`ra, rb, off12, cond4`|Flagless integer compare-and-branch; jumps if `ra cond4 rb` holds.|
|`0x04`|`br.z`|`K20`|`rd, imm20`|Jumps if GPR `rd == 0` (`pc = pc + 1 + sext(imm20)`).|
|`0x05`|`br.nz`|`K20`|`rd, imm20`|Jumps if GPR `rd != 0` (`pc = pc + 1 + sext(imm20)`).|
|`0x06`|`br.fcond`|`B12`|`vr[ra], vr[rb], off12, cond4`|Quiet IEEE-754 scalar FP compare-and-branch (`cond4[3]` width, `cond4[2:0]` cond; `NaN` evaluates false, except `ne` evaluates true).|
|`0x07`|`call`|`J24`|`off24`|Internal `fastcall` to `.funcs[off24]` (unsigned index).|
|`0x08`|`call.ind`|`R3`|`ra[, sig16]`|Indirect internal `fastcall` to function pointer in GPR `ra`. `rd = 0` is untyped (bits `15:0` must be `0`); `rd = 1` is typed and checks the target against `.sigs[bits 15:0]` (deterministic trap on mismatch); `rd >= 2` is illegal.|
|`0x09`|`call.ffi`|`J24`|`off24`|Boundary `extern c` call to `.imports[off24]` (unsigned index).|
|`0x0A`|`ret`|`J24`|`off24=0`|Return from current function (`r0:r1` / `vr0:vr1`). `off24` must be `0`.|
|`0x0B`|`set.cond`|`R3`|`rd, ra, rb, type4, flags8`|Writes `0` or `1` to GPR `rd` from integer `ra cond4 rb` (`flags8[3:0] = cond4`); `type4=0` is i64, `type4=4` is i32.|
|`0x0C`|`select`|`R4`|`rd, ra, rb, rc`|Conditional integer move: `rd = (rc != 0) ? ra : rb`.|
|`0x0D`|`br.table`|`K20`|`rd, imm20`|Verified jump table: reads unsigned index from GPR `rd`; looks up `.rodata` descriptor at byte offset `imm20` (4-byte aligned); jumps to table entry, or default entry if out of bounds.|
|`0x0E`|`call.tail`|`J24`|`off24`|Guaranteed tail call to internal `fastcall` function `.funcs[off24]`. Reuses the caller frame and is an unconditional terminator.|
|`0x0F`|`call.ind.tail`|`R3`|`ra[, sig16]`|Guaranteed indirect tail call to an internal `fastcall` function pointer in GPR `ra`. Uses the same `rd` mode as `call.ind`: `rd = 0` untyped (bits `15:0` must be `0`), `rd = 1` typed against `.sigs[bits 15:0]`, `rd >= 2` illegal.|

### 4.2 `0x10`–`0x27` · Scalar Integer ALU & Bit Manipulation (64-bit default, 24 active)

|**Op**|**Mnemonic**|**Fmt**|**Operands**|**Semantics**|
|---|---|---|---|---|
|`0x10`|`mov`|`R3`|`rd, ra`|`rd = ra` (`rb`, `type4`, `flags8` = `0`).|
|`0x11`|`addi`|`I12`|`rd, ra, imm12, selector`|Default `type4=0`: 64-bit wrapping add. `type4=4`: add low 32 bits and zero-extend the result.|
|`0x12`|`add`|`R3`|`rd, ra, rb, type4`|Default `type4=0`: 64-bit wrapping add. `type4=4`: wrapping i32 add, zero-extended.|
|`0x13`|`sub`|`R3`|`rd, ra, rb, type4`|64-bit wrapping subtract by default; selector `type4=4` performs wrapping i32 subtraction and zero-extends.|
|`0x14`|`mul`|`R3`|`rd, ra, rb, type4`|Low 64 bits by default; selector `type4=4` returns the low 32 bits of the i32 product, zero-extended.|
|`0x15`|`mulh.s`|`R3`|`rd, ra, rb, type4`|High 64 bits of signed 64×64 by default; selector `type4=4` returns the high 32 bits of signed i32×i32.|
|`0x16`|`mulh.u`|`R3`|`rd, ra, rb, type4`|High 64 bits of unsigned 64×64 by default; selector `type4=4` returns the high 32 bits of unsigned u32×u32.|
|`0x17`|`div.s`|`R3`|`rd, ra, rb, type4`|Signed 64-bit divide by default. Selector `type4=4` performs signed i32 division; traps on zero or `INT32_MIN / -1`.|
|`0x18`|`div.u`|`R3`|`rd, ra, rb, type4`|Unsigned 64-bit divide by default; selector `type4=4` performs u32 division, trapping on zero.|
|`0x19`|`rem.s`|`R3`|`rd, ra, rb, type4`|Signed 64-bit remainder by default; selector `type4=4` performs i32 remainder, trapping on zero and returning zero for `INT32_MIN % -1`.|
|`0x1A`|`rem.u`|`R3`|`rd, ra, rb, type4`|Unsigned 64-bit remainder by default; selector `type4=4` performs u32 remainder, trapping on zero.|
|`0x1B`|`and`|`R3`|`rd, ra, rb, type4`|Bitwise AND; selector `type4=4` uses low 32 bits and zero-extends.|
|`0x1C`|`or`|`R3`|`rd, ra, rb, type4`|Bitwise OR; selector `type4=4` uses low 32 bits and zero-extends.|
|`0x1D`|`xor`|`R3`|`rd, ra, rb, type4`|Bitwise XOR; selector `type4=4` uses low 32 bits and zero-extends.|
|`0x1E`|`not`|`R3`|`rd, ra, type4`|Bitwise complement; selector `type4=4` complements only the low 32 bits and zero-extends.|
|`0x1F`|`shl`|`R3`|`rd, ra, rb, type4`|Left shift by `(rb & 63)` by default; selector `type4=4` masks by 31 and zero-extends the low 32-bit result.|
|`0x20`|`shr.u`|`R3`|`rd, ra, rb, type4`|Logical right shift by `(rb & 63)` by default; selector `type4=4` masks by 31 and zero-extends.|
|`0x21`|`shr.s`|`R3`|`rd, ra, rb, type4`|Arithmetic right shift by `(rb & 63)` by default; selector `type4=4` interprets low bits as i32, masks by 31, and zero-extends.|
|`0x22`|`shli`|`I12`|`rd, ra, imm12, selector`|Immediate left shift by `(imm12 & 63)` by default; low selector nibble `4` selects i32 and masks by 31.|
|`0x23`|`shri`|`I12`|`rd, ra, imm12, selector`|Low selector `0`/`1` selects 64-bit logical/arithmetic; `4`/`5` selects i32 logical/arithmetic, with count masked by 31.|
|`0x24`|`andi` / `ori` / `xori`|`I12`|`rd, ra, imm12, selector`|Low selector `0`/`1`/`2` selects 64-bit AND/OR/XOR; `4`/`5`/`6` selects i32 AND/OR/XOR. Immediate is sign-extended then truncated to the selected width.|
|`0x25`|`clz` / `ctz` / `popcnt`|`R3`|`rd, ra, type4, flags8`|Flags `0`/`1`/`2` select the operation. `type4=0` counts 64 bits; `type4=4` counts 32 bits (`clz.i32`/`ctz.i32` return 32 for zero).|
|`0x26`|`sext` / `zext`|`R3`|`rd, ra, type4, flags8`|Sign/zero-extend `ra` from `i8`/`i16`/`i32` to 64-bit (`flags8[0]`: `0`=`sext`, `1`=`zext`).|
|`0x27`|`bitcast.g2v` / `bitcast.v2g`|`R3`|`rd, ra, type4, flags8`|Raw bit-preserving move between GPR and low lane of `vr` (`flags8[0]`: `0`=`bitcast.g2v`, `1`=`bitcast.v2g`).|

Typed i32 forms are also available for the register rotates (`0x4A`/`0x4B`) and comparisons (`set.cond`, `0x0B`) using `type4=4`. All such results are zero-extended. Comparisons interpret signed conditions as i32 and unsigned conditions as u32. Existing unsuffixed mnemonics keep their 64-bit behavior.

### 4.3 `0x28`–`0x37` · Memory, Constants & C11 Atomics (16 active)

|**Op**|**Mnemonic**|**Fmt**|**Operands**|**Semantics**|
|---|---|---|---|---|
|`0x28`|`ld`|`I12`|`rd, [ra + imm12], type4`|**Unaligned-safe** scalar load (`i8`–`u64`, zero/sign-extended to 64-bit GPR).|
|`0x29`|`st`|`I12`|`rd, [ra + imm12], type4`|**Unaligned-safe** scalar store (low width of `rd` stored).|
|`0x2A`|`ld.const`|`K20`|`rd, imm20`|Load 64-bit scalar constant from `.rodata` at 8-byte-aligned byte offset `imm20` into GPR `rd`.|
|`0x2B`|`lea`|`I12`|`rd, ra, imm12`|Address computation: `rd = ra + sext(imm12)`.|
|`0x2C`|`vload`|`I12`|`vr[rd], [ra + imm12]`|Unaligned-safe 256-bit vector load.|
|`0x2D`|`vload.a`|`I12`|`vr[rd], [ra + imm12]`|**32-byte aligned** 256-bit vector load (misalignment traps or is illegal).|
|`0x2E`|`vstore`|`I12`|`vr[rd], [ra + imm12]`|Unaligned-safe 256-bit vector store.|
|`0x2F`|`vstore.a`|`I12`|`vr[rd], [ra + imm12]`|**32-byte aligned** 256-bit vector store (misalignment traps or is illegal).|
|`0x30`|`vload.const`|`K20`|`vr[rd], imm20`|Load 256-bit constant from `.rodata` at 32-byte-aligned byte offset `imm20` into `vr[rd]`.|
|`0x31`|`vload.masked`|`I12`|`vr[rd], [ra + imm12], type4`|**Fault-safe** masked vector load gated by implicit `vr14`; inactive lanes zeroed, never page-faults.|
|`0x32`|`vstore.masked`|`I12`|`vr[rd], [ra + imm12], type4`|**Fault-safe** masked vector store gated by implicit `vr14`; inactive lanes untouched, never page-faults.|
|`0x33`|`atomic.load`|`R3`|`rd, [ra], flags8`|Naturally aligned `i8`/`i16`/`i32`/`i64` atomic load (`ord` = `relaxed`/`acquire`/`seq_cst`).|
|`0x34`|`atomic.store`|`R3`|`[ra], rb, flags8`|Naturally aligned `i8`/`i16`/`i32`/`i64` atomic store (`ord` = `relaxed`/`release`/`seq_cst`).|
|`0x35`|`atomic.cas`|`R4`|`rd, [ra], rb, rc, flags8`|Naturally aligned atomic compare-and-swap: `old = *ra; if (old == rb) *ra = rc; rd = old`.|
|`0x36`|`atomic.rmw`|`R3`|`rd, [ra], rb, flags8`|Naturally aligned atomic read-modify-write (`xchg`, `add`, `sub`, `and`, `or`, `xor`); returns old value in `rd`.|
|`0x37`|`atomic.fence`|`R3`|`flags8`|Memory fence (`ord` = `acquire`, `release`, `acq_rel`, or `seq_cst`).|

### 4.4 `0x38`–`0x4B` · Scalar FP, Cache and Bit Operations (20 active)

|**Op**|**Mnemonic**|**Fmt**|**Operands**|**Semantics**|
|---|---|---|---|---|
|`0x38`|`fadd`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|Scalar FP add (`RNE`, subnormals preserved).|
|`0x39`|`fsub`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|Scalar FP subtract.|
|`0x3A`|`fmul`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|Scalar FP multiply (no implicit FMA contraction).|
|`0x3B`|`fdiv`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|Scalar FP divide (IEEE-754).|
|`0x3C`|`fma`|`R4`|`vr[rd], vr[ra], vr[rb], vr[rc], flags8`|**Non-destructive 4-operand** scalar FMA (`fmadd`/`fmsub`/`fnmadd`/`fnmsub`).|
|`0x3D`|`fsqrt`|`R3`|`vr[rd], vr[ra], type4`|IEEE-754 square root.|
|`0x3E`|`fabs` / `fneg`|`R3`|`vr[rd], vr[ra], type4, flags8`|Clear sign bit / negate sign bit (`flags8[0]`: `0`=`abs`, `1`=`neg`).|
|`0x3F`|`fcopysign`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|Magnitude of `ra` combined with sign bit of `rb`.|
|`0x40`|`fmin`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|IEEE-754 `minNum` (non-`NaN` operand wins).|
|`0x41`|`fmax`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|IEEE-754 `maxNum` (non-`NaN` operand wins).|
|`0x42`|`fround`|`R3`|`vr[rd], vr[ra], type4, flags8`|Explicit rounding (`floor`, `ceil`, `trunc`, `roundeven`).|
|`0x43`|`fset.cond`|`R3`|`rd, vr[ra], vr[rb], type4, flags8`|Quiet IEEE-754 scalar compare → `0` or `1` in GPR `rd`.|
|`0x44`|`fselect`|`R4`|`vr[rd], vr[ra], vr[rb], rc, flags8`|Scalar FP select: `vr[rd] = (gpr[rc] != 0) ? vr[ra] : vr[rb]`.|
|`0x45`|`cvt.i2f`|`R3`|`vr[rd], ra, type4, flags8`|Integer GPR `ra` → scalar FP `vr[rd]`.|
|`0x46`|`cvt.f2i.sat`|`R3`|`rd, vr[ra], type4, flags8`|Scalar FP → integer GPR (**saturating default**; `NaN` → `0`, out-of-range clamps to `MIN`/`MAX`).|
|`0x47`|`cvt.f2f`|`R3`|`vr[rd], vr[ra], type4`|Convert `f32` ↔ `f64` (`type4` specifies target type).|
|`0x48`|`prefetch`|`I12`|`[ra + imm12]`|Architecture-neutral cache prefetch hint. `rd` and `type4` must be `0`; no architectural state or memory behavior is defined.|
|`0x49`|`bswap`|`R3`|`rd, ra, type4`|Byte swap `i32`/`u32` or `i64`/`u64`; `rb` and `flags8` must be `0`.|
|`0x4A`|`rol`|`R3`|`rd, ra, rb`|Rotate `ra` left by `(rb & 63)` bits in a 64-bit result.|
|`0x4B`|`ror`|`R3`|`rd, ra, rb`|Rotate `ra` right by `(rb & 63)` bits in a 64-bit result.|

For scalar FP opcodes, the ordinary `f32` (`type4=0x8`) and `f64`
(`type4=0x9`) forms continue to read and write `vr`. The always-enabled
selector `type4=0xC` selects GPR-held f32 for `fadd`/`fsub`/`fmul`/`fdiv`,
`fmadd`/`fmsub`/`fnmadd`/`fnmsub`, `fsqrt`, `fabs`/`fneg`,
`fcopysign`/`fmin`/`fmax`, `fround`, `fset.cond`, `fselect`,
`cvt.i2f`, and `cvt.f2i.sat`. These operations perform actual binary32
arithmetic and produce a zero-extended f32 bit pattern in the destination
GPR. For `fma` and `fselect`, the selector is `flags8[7:4]`; otherwise it is
the instruction's `type4` field. `cvt.f2f.f32.gpr` converts VR f64 to GPR
f32 (`type4=0xC`, `flags8=0`), while `cvt.f2f.gpr.f64` converts GPR f32 to VR
f64 (`type4=0x9`, `flags8=1`).

### 4.5 `0x4C`–`0x6F` · 256-Bit Vector ALU, Masks (`vr14`), Shuffles & Reductions (36 active)

|**Op**|**Mnemonic**|**Fmt**|**Operands**|**Semantics**|
|---|---|---|---|---|
|`0x4C`|`vmov`|`R3`|`vr[rd], vr[ra]`|Copy full 256-bit register `vr[rd] = vr[ra]`.|
|`0x4D`|`vadd`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|Lane-wise add (`i8`–`i64` wraps, `f32`/`f64` IEEE-754).|
|`0x4E`|`vsub`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|Lane-wise subtract.|
|`0x4F`|`vmul`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|Lane-wise multiply _(emulated via `vr15` for `i64`/`i8` on AVX2 and `i64` on NEON)_.|
|`0x50`|`vfdiv`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|Lane-wise IEEE-754 FP divide (`f32`/`f64` only).|
|`0x51`|`vfma`|`R4`|`vr[rd], vr[ra], vr[rb], vr[rc], flags8`|**Non-destructive 4-operand** vector FMA (`f32`/`f64`).|
|`0x52`|`vfsqrt`|`R3`|`vr[rd], vr[ra], type4`|Lane-wise IEEE-754 FP square root (`f32`/`f64`).|
|`0x53`|`vabs` / `vneg`|`R3`|`vr[rd], vr[ra], type4, flags8`|Lane-wise abs / neg (`i8`–`i64`, `f32`, `f64`).|
|`0x54`|`vand` / `vor` / `vxor` / `vnot`|`R3`|`vr[rd], vr[ra], vr[rb], flags8`|256-bit bitwise ops.|
|`0x55`|`vmin`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|Lane-wise min (`i8`–`u64`, FP `minNum`).|
|`0x56`|`vmax`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|Lane-wise max (`i8`–`u64`, FP `maxNum`).|
|`0x57`|`vfround`|`R3`|`vr[rd], vr[ra], type4, flags8`|Lane-wise `floor`/`ceil`/`trunc`/`roundeven` (`f32`/`f64`).|
|`0x58`|`vshift.gpr`|`R3`|`vr[rd], vr[ra], rb, type4, flags8`|Uniform shift of all lanes by GPR `rb`, masked by `SEW - 1`.|
|`0x59`|`vshift.vr`|`R3`|`vr[rd], vr[ra], vr[rb], type4, flags8`|Per-lane variable shift by `vr[rb]` (`32`/`64`-bit lanes), masked by `SEW - 1`.|
|`0x5A`|`vcmp`|`R3`|`vr14, vr[ra], vr[rb], type4, flags8`|Lane-wise compare (`flags8[3:0]`) writing or combining (`flags8[5:4]`: `set`/`and`/`or`/`xor`) opaque canonical mask in **`vr14`** (`rd` must be `14`).|
|`0x5B`|`vtail.mask`|`R3`|`vr14, ra, type4`|Build active loop-tail mask in **`vr14`** for first `ra` remaining lanes (`rd` must be `14`).|
|`0x5C`|`vmask.op`|`R3`|`vr14, [vr14,] [rb,] [type4,] flags8`|Logical operation on opaque `vr14`: `not` (`3`), or `and`/`or`/`xor`/`from_gpr` (`0`/`1`/`2`/`4`) against packed lane bitmask in GPR `rb` for `type4`.|
|`0x5D`|`vmask.test`|`R3`|`rd, type4, flags8`|Test `vr14` → GPR `rd` (`0`=`any`, `1`=`all`, `2`=`to_gpr` with bit `0` = lane `0`).|
|`0x5E`|`vselect`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|Predicated select using implicit `vr14`: lane selected from `vr[ra]` if mask active, else `vr[rb]`.|
|`0x5F`|`vbroadcast`|`R3`|`vr[rd], ra/vr[ra], type4, flags8`|Splats scalar GPR `ra` or lane `flags8[4:0]` of `vr[ra]` into all lanes.|
|`0x60`|`vextract`|`R3`|`rd/vr[rd], vr[ra], type4, flags8`|Extracts lane `flags8[4:0]` into GPR `rd` or low lane of `vr[rd]`.|
|`0x61`|`vinsert`|`R3`|`vr[rd], vr[ra], rb/vr[rb], type4, flags8`|Copies `vr[ra]` to `vr[rd]`, replacing lane `flags8[4:0]` from GPR `rb` or low lane of `vr[rb]`.|
|`0x62`|`vzip`|`R3`|`vr[rd], vr[ra], vr[rb], type4, flags8`|Within each 128-bit half, interleaves the lower (`flags8[0]`=`0`) or upper (`1`) half of lanes from `vr[ra]` and `vr[rb]`.|
|`0x63`|`vunzip`|`R3`|`vr[rd], vr[ra], vr[rb], type4, flags8`|Within each 128-bit half, places even (`flags8[0]`=`0`) or odd (`1`) lanes from `vr[ra]` in the lower half and corresponding lanes from `vr[rb]` in the upper half.|
|`0x64`|`vreverse`|`R3`|`vr[rd], vr[ra], type4`|Reverses lane order across the 256-bit vector.|
|`0x65`|`vpermute`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|Full 256-bit index permute for **`32`-bit and `64`-bit lanes** using indices in `vr[rb]`; out-of-range indices produce zero lanes.|
|`0x66`|`vshuffle128.b`|`R3`|`vr[rd], vr[ra], vr[rb], type4, flags8`|128-bit in-lane byte shuffle. `type4` must be `0` (`i8/u8`). With `flags8[0] == 0`, indices `16..255` produce `0x00`; with `flags8[0] == 1`, relaxed mode allows implementation-defined results for `16..127` and requires `0x00` for `128..255`.|
|`0x67`|`vreduce`|`R3`|`vr[rd], vr[ra], type4, flags8`|Horizontal reduction (`add`, `min`, `max`, `and`, `or`, `xor`) → scalar in low lane of `vr[rd]`.|
|`0x68`|`vcvt.i2f`|`R3`|`vr[rd], vr[ra], type4, flags8`|Lane-wise int → FP conversion.|
|`0x69`|`vcvt.f2i.sat`|`R3`|`vr[rd], vr[ra], type4, flags8`|Lane-wise FP → int conversion (saturating).|
|`0x6A`|`vcvt.widen`|`R3`|`vr[rd], vr[ra], type4, flags8`|Widens low/high half (`i8→i16`, `i16→i32`, `i32→i64`, `f32→f64`, `f16→f32` (`0xA`), or `bf16→f32` (`0xB`).|
|`0x6B`|`vcvt.narrow`|`R3`|`vr[rd], vr[ra], vr[rb], type4, flags8`|Narrows pair (`vr[ra]`, `vr[rb]`) into `vr[rd]`, including `f32→f16` (`flags8=0`) and `f32→bf16` (`flags8=1`) with RNE.|
|`0x6C`|`vavg`|`R3`|`vr[rd], vr[ra], vr[rb], type4`|Lane-wise rounding average. For each lane, returns `floor((a + b + 1) / 2)` using the mathematical sum, with signed or unsigned lane interpretation from `type4`; `flags8` must be `0`.|
|`0x6D`|`vgather`|`R3`|`vr[rd], [ra + vr[rb] « scale], type4, flags8`|Always-enabled indexed vector load (`i32`/`u32`/`f32` or `i64`/`u64`/`f64`, matching index width). `flags8[1:0]`=scale (`1,2,4,8`), `flags8[2]`=masked by `vr14` (inactive lanes zeroed, fault-safe), `flags8[3]`=`0` signed / `1` unsigned index.|
|`0x6E`|`vdot4`|`R4`|`vr[rd], vr[ra], vr[rb], vr[rc], flags8`|Non-destructive 4-operand 8-bit 4-way dot-product accumulate into 8 × 32-bit lanes (`flags8[1:0]`: `0`=`i8×i8→i32`, `1`=`u8×u8→u32`, `2`=`u8×i8→i32`; `flags8[2]`: `0`=wrap / `1`=sat).|
|`0x6F`|`vpopcnt`|`R3`|`vr[rd], vr[ra], type4`|Lane-wise population count for integer types `i8`–`u64`; result is the set-bit count of each source lane. `rb` and `flags8` must be `0`.|

### 4.6 `0x70`–`0xFF` · C/Rust Additions, SIMD Opcodes & Reserved Space

|**Op / Range**|**Mnemonic**|**Fmt**|**Operands**|**Semantics**|
|---|---|---|---|---|
|`0x70`|`ld.idx`|`R3`|`rd, [ra + rb « scale], type4, flags8`|**Unaligned-safe** byte-indexed / scaled scalar load (`scale` = `flags8[1:0]`, factors `1, 2, 4, 8`).|
|`0x71`|`st.idx`|`R3`|`rd, [ra + rb « scale], type4, flags8`|**Unaligned-safe** byte-indexed / scaled scalar store (`rd` = value).|
|`0x72`|`lea.global`|`K20`|`rd, imm20`|Load address of mutable global at byte offset `imm20` within contiguous `.data` + `.bss` region.|
|`0x73`|`lea.func`|`K20`|`rd, imm20`|Load address of function `.funcs[imm20]` (for callbacks, function pointers, and vtables).|
|`0x74`|`tls.addr`|`K20`|`rd, imm20`|Always-enabled load of the thread's `.tdata`/`.tbss` instance address at byte offset `imm20`.|
|`0x75`|`alu.ovf`|`R4`|`rd, ra, rb, rc, flags8`|Wrapping integer arithmetic; writes `1` to GPR `rc` when the exact mathematical result overflows and `0` otherwise.|
|`0x76`|`trap.cond`|`B12`|`ra, rb, imm12, cond4`|When `ra cond4 rb` is true, traps with unsigned 12-bit trap code `imm12`.|
|`0x77`|`eh.throw`|`K20`|`imm20`|Creates and throws `.tags[imm20]` using fastcall payload registers; always enabled and an unconditional terminator.|
|`0x78`|`eh.throw.ref`|`R3`|`ra`|Rethrows the opaque `exnref` in GPR `ra`. A null handle traps; always enabled and an unconditional terminator.|
|`0x79`|`eh.drop`|`R3`|`ra`|Releases the opaque `exnref` in GPR `ra`; a null handle is a no-op. Always enabled.|
|`0x7A`|`pause`|`J24`|`off24=0`|Spin-loop pause/yield hint. It does not suspend or synchronize execution and must have no externally observable effect; `off24` must be `0`.|
|`0x7B`|`pext`|`R3`|`rd, ra, rb`|Parallel bit extract: collect bits of `ra` selected by `rb` into contiguous low bits of `rd`; unused fields must be zero.|
|`0x7C`|`pdep`|`R3`|`rd, ra, rb`|Parallel bit deposit: distribute low bits of `ra` to positions selected by `rb`; unused fields must be zero.|
|`0x7D`|`crc32c`|`R3`|`rd, ra, rb, type4`|Update raw CRC-32C accumulator `ra` with the low 8/16/32/64 bits of `rb` (least-significant byte first), selected by integer `type4`; return zero-extended 32-bit state. `flags8` must be zero.|
|`0x7E`–`0x7F`|_(reserved)_|—|—|Reserved core expansion slots; illegal until explicitly allocated.|
|`0x80`|`vextmul`|`R3`|`vr[rd], vr[ra], vr[rb], type4, flags8`|Widening multiply. `type4` selects `i8/u8`, `i16/u16`, or `i32/u32`; `flags8[0]` selects the low (`0`) or high (`1`) source half. Produces full-width products in `i16`, `i32`, or `i64` lanes.|
|`0x81`|`vextmul.v128` alias|`R3`|same fields as `0x80`|V128 form of `vextmul`; reads the low 16 bytes, widens half of those source lanes, writes the product to the low 16 bytes, and clears the upper half.|
|`0x82`|`vq15mulr.sat.i16`|`R3`|`vr[rd], vr[ra], vr[rb]`|Signed Q15 rounded multiply with i16 saturation.|
|`0x83`|`vq15mulr.sat.i16.v128` alias|`R3`|same fields as `0x82`|V128 Q15 form; clears the upper half of the destination.|
|`0x84`|`vdot2.i16.s`|`R3`|`vr[rd], vr[ra], vr[rb]`|Signed pairwise i16 dot product, producing i32 lanes with wrapping accumulation.|
|`0x85`|`vdot2.i16.s.v128` alias|`R3`|same fields as `0x84`|V128 dot form; consumes eight i16 lanes and produces four i32 lanes, clearing the upper half.|
|`0x86`|`vextadd.pair`|`R3`|`vr[rd], vr[ra], type4`|Pairwise extension/add. `type4=0/1` selects signed/unsigned i8 input; `type4=2/3` selects signed/unsigned i16. Adjacent source lanes are summed into i16/i32 lanes.|
|`0x87`|`vextadd.pair.v128` alias|`R3`|same fields as `0x86`|V128 form; reads 16 source bytes and clears the destination upper half.|
|`0x88`–`0xAB`|_(unallocated)_|—|—|Unallocated opcode range; illegal.|
|`0xAC`–`0xB2`|V128 vector-memory aliases|I12/K20|same fields as `0x2C`–`0x32`|Always-enabled V128 aliases; decode as `opcode & 0x7F`.|
|`0xB3`–`0xCB`|_(unallocated)_|—|—|Unallocated opcode range; illegal.|
|`0xCC`–`0xEF`|V128 vector-operation aliases|R3/R4|same fields as `0x4C`–`0x6F`|Always-enabled V128 aliases; decode as `opcode & 0x7F`.|
|`0xF0`–`0xFD`|_(unallocated)_|—|—|Unallocated opcode range; illegal.|
|`0xFE`|_(v2.0 escape)_|—|—|**Reserved (illegal in v1.0):** Next 32-bit word is inline `imm32` / `f32` constant payload.|
|`0xFF`|_(v2.0 escape)_|—|—|**Reserved (illegal in v1.0):** Next 32-bit word carries extended sub-opcode, flags, or extra parameters.|

### 4.7 Mandatory Tail Calls, Checked Overflow, and Conditional Traps

#### Tail Calls

`call.tail` targets an internal `fastcall` function only. `call.ind.tail` is legal only when `ra != r15` (`sp`). Both forms require every argument to the caller and target to fit in registers `r0`–`r7` and `vr0`–`vr7`; stack-overflow arguments are prohibited. The direct form additionally requires the caller and target return signatures to match.

Immediately before transferring control, the caller restores every register listed in its `.funcs.callee_saved_mask`, releases its active fixed frame, preserves 32-byte `sp` alignment, and jumps. The backend may therefore lower a tail call to a direct or indirect jump. `call.ind.tail` must stage a target in `r10`–`r13` or another volatile register before restoring callee-saved registers.

Exceptions in a tail-called function do not resume into the tail-calling function's exception regions. Unwinding continues at the earlier caller frame, because the tail-calling frame has been removed.

#### Checked Integer Overflow

`alu.ovf` uses `flags8[1:0]` for `add`, `sub`, or `mul`; bit `2` selects signed versus unsigned; and bit `3` selects 32-bit versus 64-bit operation. Bits `7:4` must be zero.

- 64-bit wrapping results use the low 64 bits of the mathematical result.
- 32-bit signed results are sign-extended to 64 bits; 32-bit unsigned results are zero-extended.
- Signed overflow is detected using the two's-complement result range. Unsigned overflow is detected using carry/borrow or high-bits for multiplication.
- Unsigned subtraction writes `rc = 1` exactly when `ra < rb`.

`rd != rc`, and neither may be `r15`; source aliasing with either destination is legal.

#### Conditional Traps

`trap.cond` reuses `B12` and its integer compare conditions. If the condition is true, it invokes the deterministic host trap handler with the unsigned 12-bit `imm12`. Trap codes `0`–`255` are reserved for standard runtime faults and `256`–`4095` are available to applications.

Traps from `trap`, `trap.cond`, division/remainder by zero, `INT64_MIN / -1`, misaligned aligned loads/stores or atomics, stack overflow, OOM, or a null `exnref` rethrow are not catchable by exception regions. They terminate to the host trap handler.

## 5. Memory Model, Alignment & Atomics

### 5.1 Endianness & Alignment Rules

- **Endianness:** Strictly **little-endian**.
    
- **Vector Alignment Standard:** V256 aligned forms require **32-byte alignment**; V128 aligned forms require **16-byte alignment**. Unaligned forms remain valid for either width.
    
- **Explicit `align(N)` Keyword:** Source/assembler level keyword for records, structs, static data (`.data`/`.bss`/`.rodata`), and stack slots. Valid powers of two: **`1`, `2`, `4`, `8`, `16`, `32`, `64`** (`64` is used to isolate hot atomics onto distinct cache lines to prevent false sharing).
    
- **Scalar Memory Accesses:** `ld`, `st`, `ld.idx`, and `st.idx` are guaranteed **unaligned-safe** across v1.0 targets.
    
- **Vector Memory Accesses:** `vload` / `vstore` are **unaligned-safe** (`vmovups` / `vmovdqu` on x86-64). `vload.a` / `vstore.a` require strict **32-byte alignment** (`vmovaps` / `vmovdqa` on x86-64) and trap or are illegal if misaligned.
    
- **Scaled Addressing Rationale:** `ld.idx` / `st.idx` lowers 1:1 to x86-64 SIB addressing and ARM64 shifted-register loads, avoiding 3-instruction address sequences and temporary registers in scalar loops (sorting, hashing, AoS/SoA indexing). On RISC-V it lowers to `sh*add` (`Zba`) + `ld`/`st` or shift+add+load.
    

### 5.2 Fault-Safe Tail Loads & Stores (`vload.masked` / `vstore.masked`)

Masked loads and stores are **strictly fault-safe**: inactive lanes according to `vr14` must never be read, written, or trigger a page fault. Inactive lanes on `vload.masked` are zero-filled; inactive lanes on `vstore.masked` remain unmodified in memory.

This guarantee applies only to inactive lanes. It does not validate the base pointer or active-lane addresses, provide general bounds checking, or prevent data races on active lanes. The caller remains responsible for valid active addresses and any required synchronization.

|**Target**|**Lowering Strategy**|
|---|---|
|**RISC-V RVV 1.0**|Native `vsetvli` + masked vector load/store (`v0.t`) — fault-safe for all element widths (8/16/32/64-bit).|
|**x86-64 AVX2**|Native `vpmaskmovd` / `vpmaskmovq` (or `vmaskmovps`/`vmaskmovpd`) for **32-bit and 64-bit** lanes. For **8-bit and 16-bit** lanes, lower to a compact scalar byte/halfword tail loop.|
|**ARM64 NEON**|No native fault-safe masked load/store; lower to a compact scalar tail loop conditioned on the remaining element count.|
|**AVX1**|Scalar tail loop (AVX1 can use `vmaskmovps`/`vmaskmovpd` for 32/64-bit floats).|

- **Trailing Overlap Optimization Idiom:** When a buffer is known to have length ≥ 32 bytes, frontends/optimizers may bypass `vload.masked` on the loop tail and perform one unaligned full-width `vload` at `base + len - 32` (remaining strictly in-bounds).
    

### 5.3 Minimal C11-Style Atomic Model

- **Supported Orderings:** `relaxed`, `acquire`, `release`, `acq_rel`, `seq_cst`. (`memory_order_consume` is intentionally dropped; compilers map it to `acquire`.)
    
- **Supported Widths:** **`i8` (1 B)**, **`i16` (2 B)**, **`i32` (4 B)**, and **`i64` (8 B)**.
    
- **Natural Alignment Required:** Atomics must be aligned to their exact byte width (`1`, `2`, `4`, or `8` bytes). Unaligned atomics are illegal and trap.
    
- **Supported RMW Ops:** `xchg`, `add`, `sub`, `and`, `or`, `xor`, plus `cas` (`compare-and-swap`) and `fence`.
    

|**Target**|**Native i8 / i16?**|**Hardware Lowering**|
|---|---|---|
|**x86-64 (TSO)**|**Yes**|`relaxed`/`acquire`/`release` loads and stores emit plain `mov`; `seq_cst` store emits `lock xchg` (or `mov` + `mfence`); RMW/CAS use `lock` prefix (`lock cmpxchg`, `lock xadd`, `lock xchg`).|
|**ARM64**|**Yes**|`ldar`/`ldarb`/`ldarh`, `stlr`/`stlrb`/`stlrh`, `ldaxr`/`stlxr` (byte/half/word/doubleword), or ARMv8.1 LSE `casal`/`ldaddal`, plus `dmb ish`.|
|**RISC-V (RV64GC)**|**No** _(without `Zabha`)_|Native `lr`/`sc`, `amo*`, and `fence` for `i32` (`.w`) and `i64` (`.d`). For `i8`/`i16`, lower via a 32-bit naturally aligned `atomic.load` + shift/mask (for loads) or 32-bit aligned CAS loop (for stores/RMW/CAS).|

## 6. Calling Conventions, Stack & Native FFI

### 6.1 Internal Calling Convention (`fastcall` — Default)

- **Register Args:** `r0`–`r7` (first 8 integer/pointer or `f32.gpr` arguments) and `vr0`–`vr7` (first 8 ordinary scalar FP, V128, or V256 arguments). V128 and V256 share the same vector-register argument sequence; V128 arguments have bytes 16–31 zero on entry.
    
- **Register Returns:** `r0`–`r1` (up to 2 integers/pointers or `f32.gpr` values) and `vr0`–`vr1` (up to 2 ordinary scalars or V128/V256 vectors). A V128 return has bytes 16–31 zero.
    
- **Caller-Saved (Volatile):** `r0`–`r9`, `vr0`–`vr9`, `vr14` (mask), `vr15` (scratch).
    
- **Callee-Saved (Preserved):** `r10`–`r13`, `vr10`–`vr13`, and `sp` (`r15`).
    
- **Overflow Stack Arguments:** Passed right-to-left on the stack, 8-byte aligned for GPR-class values (including `f32.gpr`), 16-byte aligned and 16 bytes in size for V128, and 32-byte aligned and 32 bytes in size for V256. `f32.gpr` consumes a GPR argument slot; ordinary `f32`, V128, and V256 consume vector slots.
    
- **No Shadow Space & No Red Zone:** Callers never allocate Windows-style 32-byte shadow space, and leaf functions do not rely on a red zone below `sp` (keeping them signal-safe).
    
- **Uniform Stack Alignment:** `sp` must be **32-byte aligned** at every `call`, `call.ind`, and `call.ffi` boundary so spilled `vr` registers can use aligned 32-byte loads/stores immediately without dynamic realignment prologues.

- **Fixed-Frame Stack Pointer Updates:** The only direct update to `sp` is `addi sp, sp, imm12`; `imm12` must be a multiple of 8. The stack grows toward lower addresses. `.funcs.frame_bytes` is the maximum downward displacement from the function's entry `sp`, rounded up to 32 bytes. A normal `ret` must restore the entry `sp`; a tail call releases the current frame as part of the transfer. Implementations must reject stack accesses outside the allocated guest stack and enforce 32-byte alignment at call boundaries.

Internal exception payloads use the same bank classification: `f32.gpr`
payload fields are captured/restored in the GPR payload sequence, while
ordinary `f32`, V128, and V256 payload fields remain in the vector-register
payload sequence. V128 payloads have their upper halves zeroed.
    

### 6.2 Boundary Calling Convention (`extern c`)

The `extern c` marker instructs the compiler/JIT to insert ABI adapters between internal `fastcall` and the host OS's native C ABI for the supported signature subset below. It does not imply compatibility with arbitrary C libraries or language-runtime APIs; argument classification and register/stack placement must follow the specific host ABI.

- **Outbound Calls (`VM → C`, via `call.ffi`):**
    
    - **Linux / macOS (x86-64 System V):** `r0`–`r5` → `RDI, RSI, RDX, RCX, R8, R9` (args 6+ on stack); `vr0`–`vr7` → `XMM0`–`XMM7`. (If variadic support is enabled, set `AL` to the number of vector registers used.)
        
    - **Windows (x86-64 Microsoft x64):** First 4 positional arguments (mixed int/float) → `RCX`/`XMM0`, `RDX`/`XMM1`, `R8`/`XMM2`, `R9`/`XMM3`; allocate mandatory **32-byte shadow space**; preserve lower 128 bits of `XMM6`–`XMM15` if clobbered.
        
    - **ARM64 (AAPCS64 — Linux / macOS / Windows):** `r0`–`r7` → `X0`–`X7`; `vr0`–`vr7` → `V0`–`V7`. _(Apple Silicon note: variadic arguments always pass on the stack, and scalar arguments narrower than 32-bit are widened by the caller.)_
        
    - **RISC-V (LP64D):** `r0`–`r7` → `a0`–`a7`; `vr0`–`vr7` → `fa0`–`fa7`.
        
- **Inbound Callbacks (`C → VM`):** Only functions explicitly tagged `extern c` may have their addresses exposed to native C code via `lea.func` or `.exports`. Backends emit a compact entry trampoline translating host C arguments into `r0`–`r7` / `vr0`–`vr7`, preserving all host callee-saved registers, invoking the internal body, and mapping `r0` / `vr0` back to the host return register.
    
- **v1.0 `extern c` Restrictions:**
    
    - **Supported by-value arguments and returns:** scalar integer types (`i8`–`u64`), ordinary `f32`, `f64`, and pointers. A signature may return at most one such value; a zero-result signature is `void`. Adapters must apply the host ABI's rules for scalar argument classification, extension, register assignment, stack placement, and return values.
    - `f32.gpr` is internal fastcall-only. It is illegal in `extern c` signatures until explicit host-ABI floating-point register marshalling is implemented; it must never be passed as an integer GPR merely because its internal representation uses a GPR.
    - **Aggregates and vectors:** no struct/union/array or `v128`/`v256` values by value, including aggregate returns. The `.sigs` `struct` descriptor does not define a v1.0 C aggregate layout or ABI classification and must not be used to imply such support. Pass aggregate or SIMD data through pointers instead; the caller and callee must agree on the pointed-to memory layout.
    - **Non-variadic by default** in v1.0 (any future variadic `extern c` import must carry an explicit signature flag).
        

## 7. Floating-Point Semantics

### 7.1 Quiet IEEE-754 Comparisons & Branches

Matches **C, Rust, and RISC-V**:

- `==`, `<`, `<=`, `>`, `>=` evaluate to **`false`** if either operand is `NaN` (`NaN == NaN` is `false`).
    
- `!=` evaluates to **`true`** if either operand is `NaN` (defined as `!(a == b)`).
    
- `-0.0 == +0.0` evaluates to **`true`**.
    
- Quiet: comparisons do not trap or raise exceptions on `NaN`.
    

### 7.2 `min` / `max` (`minNum`/`maxNum`) vs. Ternary (`a < b ? a : b`)

- **KBC `fmin`, `fmax`, `vmin`, `vmax` follow IEEE-754 `minNum` / `maxNum`** (matching Rust's `f32::min`/`max`, C `fmin`/`fmax`, ARM64 `fminnm`/`fmaxnm`, and RISC-V `fmin`/`fmax`): when one operand is `NaN`, the **non-`NaN` operand wins**.
    

|**Case (a, b)**|**a < b?**|**C & Rust Ternary (a < b ? a : b)**|**KBC fmin / vmin (minNum)**|
|---|---|---|---|
|`(2.0, 5.0)`|`true`|`2.0` (`a`)|`2.0` (`a`)|
|`(5.0, 2.0)`|`false`|`2.0` (`b`)|`2.0` (`b`)|
|`(NaN, 2.0)`|`false`|`2.0` (`b`)|`2.0` (`b`)|
|`(2.0, NaN)`|`false`|**`NaN` (`b`)**|**`2.0` (`a`)**|
|`(NaN, NaN)`|`false`|`NaN` (`b`)|`NaN`|
|`(-0.0, +0.0)`|`false`|`+0.0` (`b`)|`-0.0` _(IEEE-754-2008/2019)_|
|`(+0.0, -0.0)`|`false`|`-0.0` (`b`)|`-0.0`|

- **Why there is no dedicated ternary-min opcode in v1.0:** `a < b ? a : b` is **non-commutative** for `NaN` and signed zero (the second operand `b` wins whenever comparison is false). x86-64 `vminss`/`vminps` matches that ternary 1:1, whereas ARM64 and RISC-V require compare+select. Frontends emit `fset.cond` + `fselect` (or `br.fcond`), and x86-64 backends may peephole-match that pattern directly to `vminss`/`vminps`. A relaxed `fast` flag on `vmin`/`vmax` is deferred to v2.0 `0xFF`.
    

### 7.3 IEEE-754 `totalOrder` Comparison

- **No dedicated v1.0 opcode** because none of baseline x86-64 (SSE2/AVX2/AVX-512), ARM64 NEON, or RISC-V (RV64GC/RVV 1.0) provide a single native hardware `totalOrder` instruction.
    
- **Standard software lowering (matching Rust's `total_cmp`):** Use `bitcast.v2g` to reinterpret the IEEE-754 float bits as a signed integer, flip the lower 63 bits (`f64`) or 31 bits (`f32`) when the sign bit is `1` (branchless arithmetic right shift by 63/31, logical right shift by 1, then XOR with original bits), and compare as signed integers. This yields the strict ordering: `-NaN` (max payload) … `-Inf` … `-1.0` … `-0.0` … `+0.0` … `+1.0` … `+Inf` … `+NaN` (max payload).
    
- Under strict `totalOrder`, identical `NaN` bit patterns compare equal, while differing `NaN` signs or payloads remain distinct unless canonicalized first.
    

### 7.4 FMA Contraction, Rounding Mode, Subnormals & Transcendentals

- **No Implicit Contraction:** Separate `fmul`/`vmul` followed by `fadd`/`vadd` **must not** be implicitly fused into FMA; they remain two separately rounded operations.
    
- **Explicit Non-Destructive 4-Operand `fma` / `vfma`:**
    
    - Scalar ARM64 (`FMADD`) and RISC-V (`fmadd.s`/`.d`) lower 1:1 (both are natively 4-operand).
        
    - x86-64 FMA3 (destructive 3-operand) inspects `rd` at emit time: `rd == ra` → `vfmadd213`, `rd == rb` → `vfmadd132`, `rd == rc` → `vfmadd231` (all 0 extra moves). Only when `rd` differs from all three sources does the backend emit one copy (`vmovaps`) prior to `vfmadd`.
        
    - Vector ARM64 (`FMLA`) and RISC-V (`vfmacc`/`vfmadd`/`vfmsac`) are destructive 3-operand and copy the overwritten register only when `rd` does not alias the accumulator.
        
    - **Pre-FMA3 x86-64 (SSE2 / AVX1):** Must use an exact software or equivalent implementation; lowering to `mul` + `add` with two roundings is not permitted.
        
- **Fixed Rounding Mode:** Always **round-to-nearest-even (`RNE`)**. Dynamic hardware mode-register mutation (`MXCSR`, `FPCR`, `fcsr`) is prohibited in v1.0 to avoid pipeline stalls and cross-`extern c` state leaks. Explicit rounding uses `fround` / `vfround` (`floor`, `ceil`, `trunc`, `roundeven`).
    
- **Subnormals (Denormals) & FTZ/DAZ:** **Preserved** across all targets because RISC-V has no standard hardware FTZ/DAZ bit in base `fcsr`. Backends must preserve these semantics and never leave `MXCSR`/`FPCR` mutated across `extern c` boundaries.
    
- **Transcendentals & Approximate Reciprocals:** `sin`, `cos`, `tan`, `exp`, `exp2`, `log`, `log2`, `pow`, `rcp`, and `rsqrt` are **excluded from core v1.0** because hardware approximation precision diverges sharply (`x86-64` ~12-bit, `ARM64` ~8-bit, `RISC-V` ~7-bit). Core FP math is limited to `add`, `sub`, `mul`, `div`, `fma`, `sqrt`, `abs`, `neg`, `copysign`, `min`, `max`, and explicit rounding (`floor`/`ceil`/`trunc`/`roundeven`). Transcendentals may be added by a future instruction-bank extension or implemented as portable polynomial sequences.
    

## 8. Vector Element Types, Shuffles & Asymmetric Integer Ops

### 8.1 Core vs. Deferred Vector Element Types

The element-type lane counts in Section 3.4 are for the default V256 form.
The always-enabled V128 aliases use half as many lanes, always in the low
half of the same `vr` register.

- **Core:** `i8`, `u8`, `i16`, `u16`, `i32`, `u32`, `i64`, `u64`, `f32`, `f64` (32, 16, 8, or 4 lanes per 256-bit `vr`).
    
- **Core conversions:** `f16` (`0xA`) and `bf16` (`0xB`) via `vcvt.widen` / `vcvt.narrow`.
    
- **v2.0 Extension (`0xFF`):** `f8` (E4M3/E5M2), `i4` / `u4`, and native arithmetic on half-precision types.
    

### 8.2 Portable Shuffle & Permute Policy

- **No generic arbitrary 256-bit byte permute in v1.0 core** (expensive across AVX2's 128-bit lane boundary and across two 128-bit NEON halves).
    
- **Core structural primitives:** `vbroadcast`, `vextract`, `vinsert`, `vzip`, `vunzip`, `vreverse`, `vpermute` (full 256-bit for 32-bit and 64-bit lanes only), and `vshuffle128.b` (128-bit in-lane byte shuffle).
    
- **AVX2 128-bit lane rule on `vzip` / `vunzip`:** These instructions operate independently within each 128-bit half, matching AVX2 `vpunpck*` and the two NEON halves used to represent one 256-bit vector.
    

### 8.3 Asymmetric Integer Vector Ops & Reductions

|**Operation**|**x86-64 (AVX2)**|**ARM64 (NEON)**|**RISC-V (RVV 1.0)**|**v1.0 Policy**|
|---|---|---|---|---|
|**`vmul` (`i64`)**|Missing (`vpmullq` is AVX-512DQ); emulate via 3 × `vpmuludq` + shifts + adds using `vr15` (~6–8 insns)|Missing (`MUL .2D` absent); extract to GPRs, scalar `MUL`, re-insert (~4–6 insns)|Native (`vmul.vv`, `SEW=64`)|**In core**; documented as emulated/slow on AVX2 & NEON|
|**`vshift` `sra` (`i64`)**|Missing (`vpsraq` is AVX-512F); branchless emulation via sign mask + `vpsrlq` + `vpxor`/`vpsubq` using `vr15` (~3–5 insns)|Native (`SSHR .2D` / `SSHL .2D`)|Native (`vsra.vv`/`vx`, `SEW=64`)|**In core**; short branchless emulation on AVX2|
|**`vmul` (`i8`)**|Missing 8-bit lane multiply; widen to `i16`, `vpmullw`, repack|Native (`MUL .16B`)|Native (`vmul.vv`, `SEW=8`)|**In core** (emulated on AVX2)|
|**`vshift.gpr` (uniform)**|Native (for 16/32/64-bit; `i8` emulated via mask/shift)|Native|Native|**In core** (all widths, masked by `SEW - 1`)|
|**`vshift.vr` (variable)**|Native for 32/64-bit (`vpsllvd`/`vpsrlvd`/`vpsravd`/`vpsllvq`/`vpsrlvq`)|Native (`USHL`/`SSHL`)|Native|**In core for `32`/`64`-bit lanes**|
|**`vavg`**|Selected integer averages have native AVX2 support or short widening sequences|Native for selected NEON integer widths|Native or software lowering by lane width|**Core v1.0** for integer lane types; exact mathematical rounding is required|
|**`vreduce`**|`vextractf128`/`vperm2i128` + `vphadd`/log-tree via `vr15`|`ADDV`/`SMAXV`/`UMAXV`|`vredsum`/`vredmax`/`vfredusum.vs`|**In core**; scalar result in low lane of `vr[rd]`|

## 9. Runtime Traps, Edge Cases & Static Verifier

### 9.1 Runtime Trap & Edge-Case Semantics

|**Operation / Event**|**x86-64 Hardware**|**ARM64 Hardware**|**RISC-V Hardware**|**KBC v1.0 Rule**|
|---|---|---|---|---|
|**Integer Overflow** (`add`, `sub`, `mul`, `neg`)|Wraps (`OF`/`CF`)|Wraps|Wraps|**Two's-complement wrap (no trap).**|
|**Scalar Shift Count ≥ width**|Masks by `width - 1`|Masks by `width - 1`|Masks by `width - 1`|**Mask by `width - 1`** (`& 63` for 64-bit).|
|**Vector Shift Count ≥ `SEW`**|Zeroes lane (AVX2)|Wraps / saturates by op|Masks by `SEW - 1`|**Mask by `SEW - 1`** (1 cheap `vpand` on AVX2).|
|**Integer Div/Rem by `0`**|Traps (`#DE`)|Returns `0`|Returns `-1`|**Deterministic Trap.** (1 predicted branch on ARM64/RISC-V.)|
|**Signed `INT64_MIN / -1` (and `% -1`)**|Traps (`#DE`)|Returns `INT_MIN` / `0`|Returns `INT_MIN` / `0`|**Deterministic Trap.** (Matches Wasm & Rust.)|
|**Float → Int (`NaN` / Out-of-Range)**|Returns `INT_MIN`|Saturates (`NaN` → `0`)|Saturates (`NaN` → `MAX`)|**Saturating default** (`cvt.f2i.sat` / `vcvt.f2i.sat`; `NaN` → `0`, clamps to `MIN`/`MAX`).|
|**Unaligned Atomic / `vload.a` / `vstore.a`**|`#GP` / `#AC`|Alignment fault|Alignment fault|**Trap / Illegal.**|
|**Explicit `trap` (`0x01`)**|`ud2`|`brk #0`|`ebreak` / `unimp`|**Deterministic Trap** passing `imm20` code to host handler.|
|**Conditional `trap.cond` (`0x76`)**|Compare + cold trap stub|Compare + cold trap stub|Compare + cold trap stub|**Deterministic Trap** passing unsigned 12-bit code; never caught by `.eh`.|
|**Null `exnref` / uncaught exception**|Host trap or registered unwind status|Host trap or registered unwind status|Host trap or registered unwind status|Null `exnref` traps. Uncaught exceptions use host policy; no trap matches `.eh`.|

### 9.2 Single-Pass O(N) Load-Time Static Verifier Rules

Because v1.0 instructions are fixed 32-bit, the verifier validates an entire module in one linear pass before JIT/AOT compilation or interpretation. Reject any module violating any of the following:

1. **Header Check (Pre-Pass):**
    
    - Verify `magic == 0x0043424B` (`"KBC\0"`), `version_major == 1`, `version_minor == 0`, `file_size` equals actual buffer length, reserved header bytes are zero, and CRC32C checksum matches if non-zero.
        
2. **Opcode & Encoding Validity:**
    
    - Every 32-bit word must decode to an allocated opcode (`0x00`–`0x4B`, `0x4C`–`0x6F`, `0x70`–`0x87`) or an allocated V128 alias.
        
    - Reject unallocated opcodes (`0x7E`–`0x7F`, `0x88`–`0xFD`) and v2.0 escapes (`0xFE`, `0xFF`). `0xAC`–`0xB2` and `0xCC`–`0xEF` are the V128 aliases defined in Section 3.1.
        
    - Reject unknown `type4`, `cond4`, `flags8` bits, or non-zero unused fields/operands.
        
    - Typed GPR selectors and `.sigs` type `0x14` are always enabled; reject type `0x14` in any `extern c` signature.
    - V128 aliases and `.sigs` type `0x15` are always enabled; reject type `0x15` in any `extern c` signature.

3. **Register & Mask Discipline:**
    
    - Reject any direct read or write to `vr15` (backend scratch).
        
    - Enforce opaque `vr14`: only `vcmp`, `vtail.mask`, and `vmask.op` may specify `vr14` as destination; `vselect`, `vload.masked`, `vstore.masked`, `vgather` (when masked), `vmask.op`, and `vmask.test` are the only instructions permitted to read `vr14`.
        
    - Reject `sp` (`r15`) as a general arithmetic/ALU destination except controlled frame prologue/epilogue adjustments (keeping `sp` 32-byte aligned at every `call`, `call.ind`, and `call.ffi` boundary).
        
    - Validate `vextract`/`vinsert` lane index strictly less than the element count for `type4`.
        
    - Validate `vpermute` uses only 32-bit or 64-bit `type4`, and `vfdiv`/`vfsqrt`/`vfma`/`vfround` use only `f32` or `f64`.

    - Validate `prefetch.rd == 0` and `prefetch.type4 == 0`; `bswap` uses only `i32`/`u32`/`i64`/`u64`, with `rb == 0` and `flags8 == 0`; `rol`/`ror` require `rb`, `rd`, and `ra` != `r15`, with `type4` equal to `0` or `4`, and `flags8 == 0`.

    - Validate `vavg.type4` is an integer type and `flags8 == 0`.

    - Validate `pause.off24 == 0`.
        
4. **Control-Flow Integrity:**
    
    - Every `jmp`, `br.cond`, `br.fcond`, `br.z`, and `br.nz` target must land strictly within `[0, func.insn_count - 1]` of the enclosing function.
        
    - Every `br.table` descriptor index (`imm20`) must be in bounds and 4-byte aligned in `.rodata`; **every target entry and the default entry** in the descriptor must land strictly inside the enclosing function's bounds.
        
    - The final instruction of every function must be an unconditional terminator (`ret`, `jmp`, `trap`, `call.tail`, `call.ind.tail`, `eh.throw`, or `eh.throw.ref`).
        
5. **Constant Pool, Globals, Calls & FFI Bounds:**
    
    - Every `ld.const`, `vload.const`, and `br.table` byte offset must fall inside `.rodata` with sufficient remaining bytes and natural alignment (8B, 32B, and 4B respectively).
        
    - Every `lea.global` offset must fall inside `[0, data_size + bss_size)`.
        
    - Every `call` / `lea.func` index must be less than `.funcs` entry count; every `call.ffi` index must be less than `.imports` entry count.
        
    - Every `extern c` signature in `.sigs` (used by `.imports` or exported/address-taken callbacks) must obey the v1.0 signature subset in Section 6.2: scalar/pointer arguments, zero or one scalar/pointer return, no by-value aggregates or vectors, and no variadic signatures.
        
    - Validate `.funcs.frame_bytes` is a multiple of 32.

    - Validate all `.reloc` entries reference in-bounds, 8-byte-aligned locations inside `.data`, `.rodata`, or `.tdata` and valid target indices/offsets. A relocation targeting `.tdata` is applied once to the initialized template before thread-local copies are made; `.tbss` is not a relocation target.

7. **Tail Call, Overflow, and Conditional Trap Rules:**

    - For `call.tail`, the target index must be in bounds, the target signature must use `fastcall`, neither caller nor callee may have stack-overflow arguments, and caller/callee return signatures must match. Treat it as an unconditional terminator.

    - For `call.ind`, require `ra != r15` and `rd` in `{0, 1}`. When `rd == 0` (untyped), bits `15:0` must be zero. When `rd == 1` (typed), `sig16 = bits[15:0]` must be a valid internal `fastcall` index in `.sigs`.

    - For `call.ind.tail`, require `ra != r15`, `rd` in `{0, 1}`, and zero stack-overflow arguments in the caller. When `rd == 0`, bits `15:0` must be zero; when `rd == 1`, `sig16 = bits[15:0]` must be a valid internal `fastcall` signature in `.sigs` with zero stack-overflow arguments and return types matching the caller. Treat it as an unconditional terminator.

    - For `alu.ovf`, require `flags8[1:0]` in `{0, 1, 2}`, `flags8[7:4] == 0`, `rd != rc`, and neither destination equal to `r15`.

    - For `trap.cond`, require `cond4` in `0x0..0x9`; every `imm12` in `0..4095` is valid.

    - For `vshuffle128.b`, require `type4 == 0` and `flags8[7:1] == 0`.

8. **SIMD Instruction Rules:**

    - Validate `vcvt.widen` and `vcvt.narrow` encodings, including `f16`/`bf16` conversions.

    - Validate `vgather` (`0x6D`): require `type4` in `0x4..0x9`, `flags8[7:4] == 0`, `rd`/`rb` in `vr0`–`vr13`.

    - Validate `vdot4` (`0x6E`): require `flags8[1:0]` in `{0, 1, 2}`, `flags8[7:3] == 0`, and `rd`/`ra`/`rb`/`rc` in `vr0`–`vr13`.
    - Validate `vextmul` (`0x80`/`0x81`): require `type4` in `0..=5`, `flags8` in `{0,1}`, and `rd`/`ra`/`rb` in `vr0`–`vr13`.
    - Validate `vq15mulr.sat.i16` (`0x82`/`0x83`) and `vdot2.i16.s` (`0x84`/`0x85`): require `type4 == 0`, `flags8 == 0`, and `rd`/`ra`/`rb` in `vr0`–`vr13`.
    - Validate `vextadd.pair` (`0x86`/`0x87`): require `type4` in `0..=3`, `rb == 0`, `flags8 == 0`, and `rd`/`ra` in `vr0`–`vr13`.

    - `vpopcnt` (`0x6F`) requires `type4` in `0..=7`, `rb == 0`, `flags8 == 0`, and `rd`/`ra` in `vr0`–`vr13`.

    - `pext`/`pdep` (`0x7B`/`0x7C`) require `type4 == 0`, `flags8 == 0`, a non-`r15` destination, and valid GPR sources. `crc32c` (`0x7D`) requires `type4` in `0..=7`, `flags8 == 0`, a non-`r15` destination, and valid GPR sources.

    - Validate always-enabled `tls.addr`, `.tdata`, and `.tbss`. `tls.addr.rd != r15`, and `imm20` must be less than `tdata_size + tbss_size`.

    - Validate always-enabled `eh.throw`, `eh.throw.ref`, `eh.drop`, `.tags`, `.eh`, and `.sigs` type `0x13`.

    - Reject `0x13` (`exnref`) in any `extern c` signature, imported/exported callback signature, or `.tags` payload signature.

    - Validate every `.tags` record: `sig_idx` is in bounds, `cc == 0`, `ret_count == 0`, payload arguments fit in registers, no `exnref` payload exists, `attr` has no high bits set, and imported tags have a valid string name offset.

    - Validate `.eh` byte size exactly. Every region must have a valid `func_idx`, `start_word < end_word <= func.insn_count`, and a valid parent in the same function or `0xFFFFFFFF`; its clause range must fit within the clause array. Regions must be sorted by `(func_idx, start_word)`, children must lie fully inside their parent, and regions may not partially overlap or overlap as siblings.

    - Validate catch kinds in `0x00..0x03`, valid tag indices for `catch`/`catch.ref`, `0xFFFFFFFF` for `catch.all`/`catch.all.ref`, catch-all-last ordering, and handler targets within the function and outside their protected region.

    - Validate `eh.throw.imm20 < tag_count` and `eh.throw.rd == 0`; validate `eh.throw.ref` and `eh.drop` use `ra != r15` and all unused fields equal to zero.
        
9. **Memory Ordering & Alignment Rules:**
    
    - Reject any `align(N)` value not in `{1, 2, 4, 8, 16, 32, 64}`.
        
    - Reject invalid C11 atomic ordering combinations:
        
        - `atomic.load`: allow only `relaxed`, `acquire`, `seq_cst` (reject `release`, `acq_rel`).
            
        - `atomic.store`: allow only `relaxed`, `release`, `seq_cst` (reject `acquire`, `acq_rel`).
            
        - `atomic.fence`: allow only `acquire`, `release`, `acq_rel`, `seq_cst` (reject `relaxed`).
            
        - `atomic.cas` / `atomic.rmw`: allow all five orderings.
            

## 10. Binary Container Format (`.kbc`) & Host Boundary

### 10.1 File Header (64 Bytes, Little-Endian)

|**Offset**|**Size (B)**|**Field**|**Type**|**Description**|
|---|---|---|---|---|
|`0x00`|4|`magic`|`u32`|`"KBC\0"` (`0x0043424B` little-endian)|
|`0x04`|2|`version_major`|`u16`|`1` (breaking revisions)|
|`0x06`|2|`version_minor`|`u16`|`0`; other minor versions are unsupported|
|`0x08`|8|`reserved`|`u64`|Must be zero|
|`0x10`|8|`reserved`|`u64`|Must be zero|
|`0x18`|4|`section_count`|`u32`|Number of 16-byte section directory entries immediately following header at `0x40`|
|`0x1C`|4|`entry_func`|`u32`|Default `.funcs` index, or `0xFFFFFFFF` for library modules|
|`0x20`|4|`file_size`|`u32`|Total `.kbc` size in bytes|
|`0x24`|4|`checksum`|`u32`|Optional CRC32C covering `[0x28 .. EOF)` (`0` = unchecked)|
|`0x28`|24|`reserved`|`[u8; 24]`|Must be all zero in v1.0|

### 10.2 Section Directory Entry (16 Bytes Each, starting at `0x40`)

|**Offset**|**Size (B)**|**Field**|**Type**|**Description**|
|---|---|---|---|---|
|`0x00`|4|`type`|`u32`|Section kind ID (`1`=.rodata, `2`=.data, `3`=.bss, `4`=.reloc, `5`=.sigs, `6`=.imports, `7`=.exports, `8`=.funcs, `9`=.code, `10`=.strings, `11`=.debug, `12`=.tdata, `13`=.tbss, `14`=.tags, `15`=.eh)|
|`0x04`|4|`flags`|`u32`|Section flags (`0` in v1.0; bit 0 = cold/optional section)|
|`0x08`|4|`offset`|`u32`|Byte offset from start of file (must satisfy section alignment; ignored/`0` for `.bss`)|
|`0x0C`|4|`size`|`u32`|Size in bytes (for `.bss`, reserved runtime zero-initialized byte count; 0 bytes stored on disk)|

### 10.3 Hot / Cold Section Layout

Order hot runtime sections first and cold metadata last so release loaders can avoid paging in `.debug`.

|**Order**|**Section**|**File Alignment**|**Contents & Canonical Wire Record Layout**|
|---|---|---|---|
|1|**`.rodata`**|**32-byte**|Constant pool (`i32`, `f32`, `i64`, `f64`, V128/V256 vectors, lookup tables) and `br.table` descriptors. Each `br.table` descriptor: `entry_count: u32`, `default_target_word: u32`, followed by `entry_count` entries of `target_word: u32` (function-relative instruction indices). The section alignment is 32 bytes; V128 constants within it require only 16-byte alignment.|
|2|**`.data`**|**32-byte**|Initialized mutable globals (`static` / `static mut`). Treated at runtime as the lower portion of the contiguous mutable global region (`[0 .. data_size)`).|
|3|**`.bss`**|**32-byte** _(runtime)_|Zero-initialized mutable globals. Occupies `0` bytes on disk; runtime allocates zeroed memory immediately following `.data` (`[data_size .. data_size + bss_size)`).|
|**12**|**`.tdata`**|**32-byte**|Always-enabled v1.0 TLS. Initialized TLS template bytes copied into each thread's private TLS block.|
|**13**|**`.tbss`**|**32-byte** _(runtime)_|Always-implemented v1.0 TLS. Zero-initialized TLS byte count immediately following `.tdata`; 0 bytes are stored on disk.|
|4|**`.reloc`**|4-byte|Load-time pointer fixups for `.data`, `.rodata`, and `.tdata` (vtables, function pointer arrays, global pointers). Canonical 16-byte record: `target_section: u32`, `target_offset: u32`, `kind: u32` (`0`=`addr_data`, `1`=`addr_bss`, `2`=`addr_rodata`, `3`=`addr_func`), `source_ref: u32` (byte offset or `.funcs` index).|
|5|**`.sigs`**|4-byte|Deduplicated function signatures: `cc: u8` (`0`=`fastcall`, `1`=`extern c`), `flags: u8` (`0` in v1.x), `arg_count: u8`, `ret_count: u8`, followed by `arg_count` + `ret_count` 1-byte type descriptors (`0x0`–`0x9`, `0x10`=`ptr`, `0x11`=`v256`, `0x12`=`struct`, `0x13`=`exnref`, `0x14`=`f32.gpr`, `0x15`=`v128`), padded to 4-byte alignment. Types `0x13`–`0x15` are internal fastcall-only and invalid with `cc=1`.|
|6|**`.imports`**|4-byte|External `extern c` functions resolved by host at load time. 8-byte record: `name_offset: u32` (into `.strings`), `sig_idx: u32` (into `.sigs`).|
|7|**`.exports`**|4-byte|Functions callable by host. 8-byte record: `name_offset: u32` (into `.strings`), `func_idx: u32` (into `.funcs`).|
|8|**`.funcs`**|8-byte|One 24-byte record per internal function: `code_word_offset: u32`, `insn_count: u32`, `sig_idx: u32`, `frame_bytes: u32` (multiple of 32), `callee_saved_mask: u32` (bits `10`–`13` = `r10`–`r13`, bits `26`–`29` = `vr10`–`vr13`), `flags: u32` (bit `0` = `extern c` callback/export trampoline required).|
|9|**`.code`**|4-byte|Flat array of fixed 32-bit little-endian v1.0 instructions.|
|**14**|**`.tags`**|**4-byte**|Always-enabled v1.0 exception handling. Flat array of 12-byte exception-tag descriptors: `sig_idx: u32`, `attr: u32`, `name_offset: u32`.|
|**15**|**`.eh`**|**4-byte**|Always-implemented v1.0 exception handling. Cold/until-throw side table containing 8-byte header, 24-byte region descriptors, and 12-byte catch clauses.|
|10|**`.strings`**|1-byte|Null-terminated UTF-8 strings for import/export names.|
|11|**`.debug`** _(cold)_|4-byte|Optional line table, source filenames, and register/label names. Safe to strip or skip completely in release builds.|

_(Section IDs and wire layouts for `.reloc`, `.sigs`, `.imports`, `.exports`, `.funcs`, and `br.table` descriptors are explicitly normalized above so independent assemblers, verifiers, and runtimes produce byte-identical `.kbc` files.)_

### 10.4 x86-64 Runtime Feature Dispatch

Host CPU features are independent of KBC modules. Backends must detect every
instruction family through CPUID and OS support before dispatching a
specialized lowering. If a feature is absent or its generated sequence is not
faster for the operation, the backend must use the portable lowering;
feature detection must never alter KBC semantics.

|**Feature flag**|**CPUID family**|**Use when useful**|**Fallback**|
|---|---|---|---|
|`SSE4A`|AMD extended feature flag|Vendor-specific 128-bit insert/extract and non-temporal scalar/vector sequences may replace a measured slow lowering.|Portable XMM/scalar lowering; do not treat SSE4A as SSE4.1 or require SSE4.1 instructions.|
|`POPCNT`|Standard feature flag|Use `popcnt` for the scalar `popcnt` sub-operation in `clz`/`ctz`/`popcnt` lowering.|Portable bit-count sequence.|
|`BMI2`|Structured extended feature flag|Use `PEXT`/`PDEP` on Intel CPUs with BMI2 and AMD Zen 3-or-newer family 19h CPUs with BMI2.|Nibble-table software extraction/deposition; avoid slow PEXT/PDEP implementations on pre-Zen-3 AMD CPUs.|
|`SSE4.2`|Standard feature flag|Use `CRC32` for CRC-32C when present.|Reflected polynomial `0x82F63B78` software update with identical accumulator semantics.|
|`LZCNT`|Extended feature flag|Use `lzcnt` for scalar `clz`; verify input-zero behavior explicitly and preserve KBC's 64 result.|`bsr` plus 63-minus-result and a zero branch/selected result.|
|`MOVBE`|Standard feature flag|Use `movbe` for direct big-endian scalar loads/stores or byte-swapping when the host ABI exposes such data.|Portable `bswap` plus load/store sequence.|
|`CX16`|Standard feature flag|Use `lock cmpxchg16b` for 128-bit compare-and-swap when the host OS and data address permit it.|128-bit host lock emulation or a portable host-provided implementation.|
|`LAHF_LM`|AMD64 standard-state feature|May assist 64-bit host ABI/status lowering only where it is functionally equivalent; it is not an optimization for core vector or integer opcodes.|Portable scalar branches and comparisons.|
|`RDTSCP`|Extended feature flag|May implement an explicitly added host timing/performance interface outside observable bytecode semantics.|Host timer or a fixed no-op hint; never expose nondeterministic timing as KBC data semantics.|
|`XSTORE`|Vendor PadLock-style extended feature|May accelerate a host-supported cryptographic random-byte or vendor extension hook.|Host random-byte service or portable software implementation.|
|`XCRYPT`|Vendor PadLock-style extended feature|May accelerate externally specified AES-class host/extension operations only if the exact cipher, key schedule, and mode are defined.|Portable software or host-provided crypto API; no implicit KBC opcode lowering.|
|`XSH`|Vendor PadLock-style extended feature|May accelerate externally specified SHA-family host/extension operations only if the exact hash variant is defined.|Portable software or host-provided hash API; no implicit KBC opcode lowering.|

Runtime dispatch must key code caches by every feature and OS state used by the emitted sequence. CPUID alone is insufficient for YMM/XMM state, and XSAVE/XGETBV support must be checked before emitting AVX-family instructions.

### 10.5 Host Runtime Boundary

- **Zero Built-in Runtime:** No built-in `malloc`, no garbage collector, no thread scheduler, and no OS syscalls.
    
- **Caller-Owned Memory:** Host passes buffers, arenas, or tensor pointers into exported functions as regular pointer + length arguments (zero-copy friendly).
    
- **Host Services via `extern c`:** Allocation, I/O, logging, timers, and threading enter exclusively through `.imports`.
    
- **Per-Instance Mutable State:** Static globals declared in `.data`/`.bss` live in host-instantiated memory (per module instance, allowing re-entrancy when instantiated per instance or thread-safe synchronization via `atomic.*`). Modules without `.data`/`.bss` are completely stateless and re-entrant by default.
    
- **Deterministic Trap Handoff:** On div-by-zero, `INT64_MIN / -1`, explicit `trap`, or alignment fault, execution transfers cleanly to a host-registered trap handler (or returns a documented error status via a safe call wrapper).

## 10.6 v1.0 Feature Details

### 10.6.1 Thread-Local Storage (Always Enabled)

`tls.addr` (`0x74`) loads the address of the current thread's instance of `.tdata`/`.tbss` at an unsigned byte offset. `.tdata` stores the initialized TLS template and `.tbss` stores the runtime zero-initialized TLS size. Each thread receives a 32-byte-aligned TLS block, copied and zeroed from the module template. Load-time `.reloc` entries may patch `.tdata` once at module instantiation, before per-thread cloning. Relocations may not target `.tbss` as a thread-independent address.

TLS is part of KBC v1.0.

The verifier accepts `tls.addr`, `.tdata`, and `.tbss`. `tls.addr` must not write to `r15`, and its `imm20` offset must be less than `tdata_size + tbss_size`. Each thread's TLS allocation is initialized by copying `.tdata` and zeroing `.tbss`, either lazily on first use or eagerly at thread creation, and is released when the thread exits or the module is unloaded. AOT backends may use native TLS models (ELF `fs:`, ARM64 `TPIDR_EL0` or RISC-V `tp`, Mach-O TLV, or PE `.tls`); JITs and interpreters may use an inline thread-local slot or host TLS getter. TLS accesses are compatible with `call.tail` and `call.ind.tail`.

### 10.6.2 Structured Exception Handling (Always Enabled)

Exception handling follows the control-flow model of the WebAssembly exception-handling proposal: exception tags identify thrown exception types; a throw unwinds to the nearest applicable protected region; and handlers are selected in clause order. Exceptions are not implemented as architectural stack unwinding metadata native to a CPU, avoiding DWARF `.eh_frame`, Windows SEH, and platform personality routines.

The published proposal distinguishes a thrown exception (tag plus payload) from an exception reference (`exnref`) used to rethrow a caught exception. The normative concept list is:

1. `.tags` declares tags and associates each tag with a fastcall signature whose result list is empty.
2. `.eh` declares protected ranges as side-table regions and lists ordered catch clauses for each region.
3. `eh.throw` creates an exception with tag and payload values and begins unwinding.
4. `eh.throw.ref` rethrows a caught exception by opaque reference.
5. `catch`, `catch.ref`, `catch.all`, and `catch.all.ref` select handlers, copy payloads, and optionally pass an exception reference.
6. Traps are deliberately separate and are never catchable by exception regions.

`exnref` is type descriptor `0x13`, an opaque 64-bit handle stored in a GPR; zero is null. Bytecode may move, store, pass internally, rethrow, or drop it, but must not dereference it or pass it across an `extern c` boundary. Exception storage is managed by the host runtime: `eh.throw` transfers a newly created exception to the unwinder; ordinary catches release it automatically; ref catches transfer ownership to `r8`, and the handler must rethrow it or release it with `eh.drop`. Well-formed code releases every owned reference, though a host may clean up leaked handles when an instance is torn down.

Reference: WebAssembly exception-handling proposal, “Exception handling,” WebAssembly CG (October 2023), https://github.com/WebAssembly/exception-handling/blob/main/proposals/exception-handling/Exceptions.md

### 10.6.3 Exception Tags

`.tags` is an array of 12-byte records:

|**Offset**|**Size**|**Field**|**Meaning**|
|---|---|---|---|
|0|4|`sig_idx`|Index in `.sigs`; must be `fastcall`, with no results and all payload arguments in registers.|
|4|4|`attr`|Bit `0`: `0` = local module tag, `1` = imported tag. Bits `31:1` must be `0`.|
|8|4|`name_offset`|Offset into `.strings` for an imported/named tag, or `0xFFFFFFFF` for an unnamed local tag.|

Tags declared in a module are freshly created for each module instance. Imported tags alias the host/module tag identity used at import time. An `exnref` payload is illegal in v1.0.

### 10.6.4 Protected Regions and Catch Clauses

`.eh` begins with an 8-byte header (`region_count: u32`, `clause_count: u32`), followed by 24-byte region records, then 12-byte catch-clause records. The full section length must equal `8 + region_count * 24 + clause_count * 12`.

Each region record contains:

|**Offset**|**Size**|**Field**|**Meaning**|
|---|---|---|---|
|0|4|`func_idx`|Function containing the protected region.|
|4|4|`start_word`|Inclusive function-relative instruction index.|
|8|4|`end_word`|Exclusive function-relative instruction index.|
|12|4|`parent_idx`|Immediately enclosing region in the same function, or `0xFFFFFFFF`.|
|16|4|`clause_start`|Starting catch-clause index.|
|20|4|`clause_count`|Number of consecutive catch clauses.|

Each catch-clause record contains `kind: u32`, `tag_idx: u32`, and `target_word: u32`:

- `0x00` `catch`: match `tag_idx`, copy payload values into `r0`–`r7`/`vr0`–`vr7`, and release the exception object.
- `0x01` `catch.ref`: match `tag_idx`, copy payload values, transfer the live exception reference to `r8`, and enter the handler.
- `0x02` `catch.all`: match any exception, release the exception object, and enter the handler.
- `0x03` `catch.all.ref`: match any exception and transfer the live exception reference to `r8`.

For `catch`/`catch.ref`, `tag_idx` must name a valid `.tags` entry. For `catch.all`/`catch.all.ref` forms it must be `0xFFFFFFFF`. A catch-all clause must be the final catch clause applicable in that region.

### 10.6.5 Unwinding and Handler Entry

For `eh.throw` or `eh.throw.ref` at call-site `pc`, the runtime searches the innermost region covering `pc` in the active function. Clauses are tested in their declared order. A match enters the clause target without resuming at the throw instruction.

If no clause in a region matches, search its parent region. If no parent remains, unwind the current frame: restore its callee-saved GPR/vector registers and `sp`, free `frame_bytes`, and search for the region covering the caller's call-site `pc`. Continue until a catch is found or the call stack is exhausted.

When a handler is entered:

- `r10`–`r13`, `vr10`–`vr13`, and `sp` are restored from the catching frame.
- Caller-saved GPRs, vectors, `vr14`, and `vr15` are undefined except for payload registers and `r8` where a catch-ref clause populates it.
- `catch` and `catch.all` release the exception object before handler entry.
- `catch.ref` and `catch.all.ref` transfer ownership of `exnref` to the handler in `r8`. The handler must rethrow it, drop it with `eh.drop`, or otherwise release it through host-supported lifetime management before function teardown.

This matches the proposal's `try_table` behavior: protected ranges are structural metadata; the nearest enclosing region catches by ordered clauses; unmatched exceptions continue toward outer regions and callers.

### 10.6.6 Exception Lifetime, Traps, Tail Calls, and FFI

- `exnref` is an opaque 64-bit handle and is not a dereferenceable pointer.
- `exnref` is valid only in internal `fastcall` signatures. It is prohibited in `extern c` signatures and `.tags` payload signatures.
- `eh.throw.ref` with a null `exnref` traps and is not catchable.
- Traps, integer division/remainder faults, OOM, stack overflow, misaligned aligned memory/atomics, and host traps never match `.eh` clauses.
- A tail call removes the tail-calling frame; exceptions in the tail-called callee unwind to the earlier caller.
- Inbound uncaught exceptions at an `extern c` entry trampoline must be delivered to the host exception-status channel or converted to an uncaught-exception trap.
- Outbound host functions may signal a registered KBC tag exception on return from `call.ffi`; otherwise native C calls do not throw KBC exceptions.

Interpreter and baseline JIT implementations may maintain an explicit frame chain containing the function, call-site PC, saved registers, and stack pointer, then search the `.eh` side table and restore each unwound frame. Optimizing JITs and AOT compilers may use compact PC-to-region tables; backends without custom unwind support may instead check a per-thread pending-exception slot on return from calls inside protected regions, restoring frame state before propagating.

### 10.6.7 Indexed Vector Loads (Always Enabled)

`vgather` (`0x6D`) loads one element per active lane from `base + index × scale_factor`, with the `type4` element and index widths matching: `i32`/`u32`/`f32` use eight 32-bit lanes, and `i64`/`u64`/`f64` use four 64-bit lanes. `flags8[1:0]` encodes scale factors `1`, `2`, `4`, or `8` as values `0`, `1`, `2`, or `3`; `flags8[2]` selects unmasked or `vr14`-masked operation; `flags8[3]` selects signed or unsigned index extension; `flags8[7:4]` must be zero.

Masked-off lanes are zeroed and must not access memory or fault. Active loads follow the host's normal bounds and alignment policy, with page faults handled like scalar or contiguous vector loads. A masked gather reads but does not modify `vr14`; `rd` may alias `rb`, so implementations must capture indices before writing the destination. Hosts without native gather support lower the instruction to a scalar lane loop or equivalent sequence. Native or portable lowerings may use AVX2/AVX-512 on x86-64, scalar/table sequences or SVE/SVE2 indexed loads on ARM64, and RVV indexed loads on RISC-V.

### 10.6.8 Quantized Dot-Product

`vdot4` (`0x6E`) is part of the core instruction set. Each of its eight output lanes accumulates the exact sum of four 8-bit products into the corresponding 32-bit lane of `vr[rc]`. `flags8[1:0]` selects `i8×i8→i32`, `u8×u8→u32`, or `u8×i8→i32` (value `3` is illegal); `flags8[2]` selects wrapping or saturating overflow, and `flags8[7:3]` must be zero. Products are summed exactly without intermediate 16-bit saturation. Saturation clamps to the signed or unsigned 32-bit range selected by the mode. `rd` may alias any source, including `rc`.

Backends may use AVX-VNNI or AVX-VNNI-INT8 on x86-64, NEON DOTPROD/I8MM on ARM64, or `Zvqdotq` on RISC-V. Other implementations must use exact widening multiply-add sequences; saturating mode must clamp explicitly when the native instruction does not provide the required semantics.

### 10.6.9 `f16` and `bf16` Conversions

The `f16` (`type4 = 0xA`) and `bf16` (`type4 = 0xB`) conversion forms are part of the core instruction set. For `vcvt.widen` (`0x6A`), `flags8[0]` selects the low or high eight half-precision lanes, `rb` must be zero, and those lanes widen to eight `f32` lanes. For `vcvt.narrow` (`0x6B`), `type4` is `f32`; the eight lanes of `vr[ra]` form the low half and the eight lanes of `vr[rb]` form the high half of the packed result, while `flags8[0]` selects `f16` (`0`) or `bf16` (`1`) output. Narrowing uses IEEE round-to-nearest, ties-to-even (RNE).

Lowering may use F16C on x86-64, NEON conversions on ARM64, `Zvfhmin` on RISC-V, or an exact IEEE-754 RNE software implementation.

### 10.6.10 Widening Vector Multiply

`vextmul` (`0x80` V256, `0x81` V128) is a core instruction. It takes two
source vectors and produces
the full product of each selected source lane in a lane twice as wide:

| `type4` | Source lanes | Product lanes |
|---|---|---|
| `0` / `1` | signed / unsigned i8 | i16 |
| `2` / `3` | signed / unsigned i16 | i32 |
| `4` / `5` | signed / unsigned i32 | i64 |

`flags8[0]` selects the low (`0`) or high (`1`) half of each active-width
source vector; `flags8[7:1]` must be zero. The selected source half contains
exactly enough lanes to fill the active result width. Products are exact and
do not accumulate or saturate. `rd` may alias either input, so implementations
must read both sources before writing the result. The V128 form reads only the
low 16 bytes and clears bytes `16..31` of the destination.

The reference interpreter may implement the operation with a lane loop. The
AVX2 AOT backend uses signed/unsigned widening conversions and packed
multiplication; the i32-to-i64 case uses the corresponding dword-to-qword
multiply sequence. ARM64 may use NEON widening multiplies, and RVV may use
`vwmul`.

### 10.6.11 Q15 Multiply and i16 Pairwise Dot

The core instruction set includes three fixed signed-integer SIMD operations:

- `vq15mulr.sat.i16` (`0x82` V256, `0x83` V128) computes each lane as
  `sat_i16((i32(a) * i32(b) + 0x4000) >> 15)`, using arithmetic right shift.
  The multiply is rounded before shifting and saturates to the signed i16
  range; in particular, `-32768 * -32768` produces `32767`.
- `vdot2.i16.s` (`0x84` V256, `0x85` V128) computes each output lane from two
  adjacent signed i16 products:
  `result[k] = i32(a[2k]) * i32(b[2k]) + i32(a[2k+1]) * i32(b[2k+1])`.
  The sum wraps modulo 2^32. V128 consumes eight i16 lanes and writes four
  i32 lanes; V256 consumes sixteen i16 lanes and writes eight i32 lanes.
- `vextadd.pair` (`0x86` V256, `0x87` V128) sums adjacent signed or unsigned
  i8 lanes into i16 lanes (`type4=0/1`) or i16 lanes into i32 lanes
  (`type4=2/3`). The widened result cannot overflow its destination lane.

All use R3 operands with `rd` as destination and `ra` as the source. Q15 and
dot use `rb` as their second source and require `type4 == 0`; pairwise extended
add requires `rb == 0` and uses `type4` to select signedness and lane width.
All require `flags8 == 0`. Inputs are read before the destination is written,
so the destination may alias a source. V128 forms read only the low 16 bytes
and clear the upper half.

The reference interpreter uses lane-wise scalar arithmetic. The AVX2 AOT
backend maps Q15 multiply to `VPMULHRSW` plus a compare/blend fixup for
`-32768 * -32768`, pairwise i16 dot to `VPMADDWD`, and pairwise extended add to
`VPMADDUBSW`/`VPMADDWD` sequences. ARM64 NEON provides rounded saturating
doubling-high multiply for Q15 and pairwise widening add instructions.

### 10.6.12 Fixed 128-Bit Vector Operations

The V128 opcode aliases listed in Section 3.1 and signature descriptor `0x15`
(`v128`) are always enabled. Every `vr` register remains 256 bits.
A V128 instruction reads its vector operands only from bytes `0..15` and uses
`16 / lane_width` lanes. A vector destination result has bytes `16..31` set to
zero. Instructions with partial-result semantics retain their existing
low-half behavior: `vreduce` writes only its low result lane, and
`vextract`-to-`vr` writes only its low result lane; these forms still zero
bytes `16..31`. GPR destinations and stores do not modify vector-register
contents.

The rule applies to every alias family:

- `vmov`, arithmetic, bitwise, sign, min/max, shifts, FMA, rounding, and
  population count operate lane-wise over the low 128 bits.
- `vcmp`, `vtail.mask`, `vmask.op`, `vmask.test`, and `vselect` use only the
  low-half lane count. A vector mask result in `vr14` has its upper half
  cleared; a mask test ignores mask bits above the V128 lane count.
- `vbroadcast` fills the low 128 bits. `vextract`/`vinsert` lane indexes are
  checked against the V128 lane count. `vzip`/`vunzip` operate on the one
  selected 128-bit block; `vreverse` reverses lanes within that block;
  `vshuffle128.b` is the low block's byte shuffle; and `vpermute` treats an
  index greater than or equal to the V128 lane count as out of range and
  produces a zero lane.
- `vreduce` reduces only low-half lanes. `vcvt.i2f` and `vcvt.f2i.sat`
  convert only those lanes. `vcvt.widen` chooses its low/high source half
  within the low 128 bits and writes a 128-bit result. `vcvt.narrow` reads
  only the low 128 bits of each source and concatenates their narrowed lanes
  into a 128-bit result.
- `vdot4` uses the low 16 input bytes and produces four 32-bit result lanes.
  `vgather` uses only low-half index/mask lanes; inactive lanes are zero and
  must not access memory. If `rd` aliases the index register, indices are
  captured before any destination write.
- `vload` and `vload.const` read 16 bytes and zero the destination upper
  half. `vstore` writes 16 bytes. `vload.a`/`vstore.a` require 16-byte
  alignment. Masked memory operations consider only V128 lanes:
  `vload.masked` zeroes inactive low-half lanes and the full upper half;
  `vstore.masked` leaves inactive memory untouched. Inactive masked lanes
  must not access memory or fault.

When an internal fastcall signature contains `v128`, it uses the same vector
argument and return bank as `v256`; no second register bank is introduced.
The upper half of a V128 argument is zero on callee entry, and the upper half
of a V128 return is zero. Overflow stack values occupy 16 bytes with 16-byte
alignment; V256 values occupy 32 bytes with 32-byte alignment. `sp` remains
32-byte aligned at call boundaries. Tail calls remain register-only, so a
tail-call signature may have at most eight vector-bank arguments (including
V128/V256 values) and may not spill any arguments. V128 exception payloads
use the vector payload sequence and have their upper half zeroed.

Descriptor `0x15` and V128 opcode aliases are fastcall-only. Vector-by-value
`extern c` arguments or returns, including both `v128` and `v256`, remain
rejected until explicit host-ABI marshalling is implemented. V128 aliases of
`vdot4`, `f16`/`bf16` conversions, and gather are all core instructions.

## 11. Backend Lowering Reference Matrix (x86-64 / ARM64 / RISC-V)

|**KBC v1.0 Construct**|**x86-64 (AVX2 + FMA3)**|**ARM64 (NEON 2×128-bit Split)**|**RISC-V (RV64GC + RVV 1.0)**|
|---|---|---|---|
|**`br.cond` (flagless)**|`cmp` + `jcc`|`cmp` + `b.cc`|Native `beq`/`bne`/`blt`/`bge`/`bltu`/`bgeu`|
|**`call.tail` / `call.ind.tail`**|Restore epilogue, direct/indirect `jmp`|Restore epilogue, direct/indirect `b/br`|Restore epilogue, direct/indirect `j/jr`|
|**`alu.ovf`**|`add`/`sub`/`mul` + `seto`/`setc`|`adds`/`subs`/`mul` + `cset`|Architecture-native 64/32-bit overflow sequences|
|**`prefetch` (`0x48`)**|Native `PREFETCH*` hint|Native `PRFM` hint|Cache-hint implementation, or a no-op|
|**`bswap` (`0x49`)**|Native `BSWAP`|Native `REV*` instruction sequence|`rev8` for 64-bit and/or scalar lowering|
|**`rol` / `ror` (`0x4A`/`0x4B`)**|Native `ROL`/`ROR`|Native shifted-register `ROR`; left rotate uses right shift/OR|Native Zbb `rol`/`ror`, or shift/OR lowering for base RV64I|
|**`pause` (`0x7A`)**|`PAUSE`|`YIELD`|`pause` HINT/Zihintpause, or a no-op|
|**`vavg` (`0x6C`)**|Widening/vector averaging sequences or native selected AVX2 averaging instructions|NEON widening, shifts, and adds|RVV/native lane lowering or portable widening sequence|
|**`vpopcnt` (`0x6F`)**|AVX2 byte-nibble lookup (`vpshufb`) plus widening pairwise sums|NEON `CNT` plus lane grouping|Scalar popcount per lane or RVV `vcpop.v`|
|**`pext` / `pdep` (`0x7B`/`0x7C`)**|BMI2 on Intel or AMD Zen 3+; otherwise 4-bit lookup-table emulation|Portable bit-extract/deposit sequence|Portable bit-extract/deposit sequence|
|**`crc32c` (`0x7D`)**|SSE4.2 `CRC32` when supported; otherwise reflected software update|Portable reflected polynomial update|Portable reflected polynomial update|
|**`tls.addr`**|ELF `fs:`, Mach-O TLV, or PE `.tls`|`TPIDR_EL0` or TLV lowering|Thread-pointer `tp` or host TLS getter|
|**`eh.throw` / `eh.throw.ref`**|Compact side-table unwinder or host pending slot|Compact side-table unwinder or host pending slot|Compact side-table unwinder or host pending slot|
|**`ld.idx` / `st.idx`**|Native SIB (`[ra + rb*scale]`)|Native shifted-register (`[ra, rb, lsl #s]`)|`sh*add` (`Zba`) + `ld`/`st`, or `slli` + `add` + `ld`/`st`|
|**`vload` / `vstore`**|`vmovups` / `vmovdqu`|Pair of `ldp` / `stp` (`q` registers)|`vsetivli` + `vle*` / `vse*`|
|**`vload.a` / `vstore.a`**|`vmovaps` / `vmovdqa`|Pair of `ldp` / `stp`|`vsetivli` + `vle*` / `vse*`|
|**V128 aliases**|Use the low XMM-width result and clear bytes 16–31; AOT is AVX2-targeted|One NEON register; V256 remains a pair|Set `vl`/`LMUL` for the active width and explicitly handle tail state|
|**`vtail.mask` + `vload.masked`**|LUT MSB mask → `vmaskmovps`/`vpmaskmovd`/`q` (scalar loop for `i8`/`i16`)|Compact scalar loop over remaining `1..lanes-1` elements|`vsetvli zero, ra, ..., tu, ma` + hardware-predicated `vle*.v`|
|**`vfma` (4-op)**|`vfmadd213`/`132`/`231` (0 copies if `rd` matches source; 1 `vmovaps` otherwise)|2 × `fmla` (copy if `rd != rc`)|`vfmacc.vv` / `vfmadd.vv` (copy if `rd != rc`)|
|**`fma` (scalar 4-op)**|`vfmadd213`/`132`/`231ss`/`sd`|Native 4-op `fmadd`|Native 4-op `fmadd.s`/`.d`|
|**`vreduce.add` (`f32`)**|`vextractf128` (via `vr15`) + `vaddps` + 2 × `vhaddps`|`fadd` halves + 2 × `faddp`|`vmv.s.x` (via `vr15`) + `vfredusum.vs`|
|**`div.s` / `div.u` / `rem.*`**|Native `idiv`/`div` (traps `#DE` naturally)|Predicted `cbz` (+ `INT_MIN / -1` check for signed) → `sdiv`/`udiv` + `msub`|Predicted `beqz` (+ `INT_MIN / -1` check for signed) → `div`/`rem`|
|**`trap` (`0x01`)**|`ud2`|`brk #0`|`ebreak` / `unimp`|
|**`vpermute` (`32`/`64`-bit)**|`vpermd` / `vpermps` / `vpermq`|Two `TBL` lookups + cross-half combine|`vrgather.vv`|
|**`vshuffle128.b`**|`vpshufb`|Two `TBL` lookups (one per 128-bit half)|`vrgather.vv` (within 128-bit segments)|

## 12. Implementation Checklist for Downstream Tooling (No Code)

When generating tooling from this specification, enforce these exact boundaries:

1. **Assembler:** Emit little-endian 64-byte header, 16-byte section directory, aligned hot sections first, cold `.debug` last, zero all unused instruction bits and reserved header bytes, emit `.funcs.frame_bytes` as multiples of 32, and record `callee_saved_mask` bits (`10`–`13` for GPRs, `26`–`29` for `vr`s).
    
2. **Static Verifier:** Execute the validation categories in Section 9.2 in a single linear pass over `.code` after validating the header and directory bounds. Do not allow execution of unverified `.kbc` buffers.
    
3. **Reference Interpreter:** Allocate contiguous zero-initialized `.bss` directly after `.data`, apply all `.reloc` entries prior to execution, maintain strict quiet IEEE-754 comparisons, `minNum`/`maxNum`, `RNE` rounding, saturating `f2i`, wrapped integer overflow, masked shifts, deterministic traps on div/rem by zero and `INT64_MIN / -1`, and opaque `vr14` storage (e.g., canonical 32-byte boolean/bitmask struct inaccessible to direct arithmetic). Implement TLS, exceptions, gather, atomics, strict FMA, GPR types, and all SIMD operations as part of the v1.0 instruction set.

   Implement `prefetch` and `pause` as performance hints that do not alter observable state, `bswap` as an exact width-preserving bit reversal, `rol`/`ror` with rotate counts masked to 63 bits, and `vavg` as the specified mathematical lane average.
    
4. **JIT / AOT Backend:** Support internal `fastcall` directly with 32-byte aligned call boundaries, generate `extern c` outbound adapters and inbound entry trampolines strictly for flagged functions, lower `vr14`/`vr15` strictly internally (using `vr15` for `vmul.i64`/`i8`, `vsra.i64`, and reductions), apply destination-matching `213`/`132`/`231` selection for FMA3 on x86-64, and preserve `MXCSR`/`FPCR`/`fcsr` across `extern c`.
    
5. **v2.0 Forward Compatibility:** If a future v2.0 spec enables `0xFE` or `0xFF`, upgrade the decoder fast-path to inspect those opcodes and add an **instruction-boundary bitmap** inside the static verifier so no branch or `br.table` target can land on the second 32-bit word of a 64-bit extended instruction.