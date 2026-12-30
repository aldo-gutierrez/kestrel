# KBC to AVX1 Mapping

The mappings below assume AVX1-capable x86-64 with 256-bit YMM state enabled by the OS. AVX1 has no AVX2 256-bit integer instructions; implement integer vectors as independent 128-bit halves or with scalar/SSE fallbacks. Every real-world AVX1 CPU has the x86-64-v2 baseline, including SSE3/SSSE3/SSE4.1/SSE4.2 and POPCNT, but strict runtime dispatch should still verify every CPUID flag actually used.

V128 aliases use the low 128-bit XMM view and clear bytes 16–31 of
vector results. V256 operations continue to use the existing full-width
semantics.

FMA3 is not guaranteed by AVX1. Sandy Bridge and Ivy Bridge have AVX1 but not FMA3 or AVX2. BMI1/BMI2, MOVBE, LZCNT, F16C, AES-NI, PCLMULQDQ, RDRAND, AVX2-only integer instructions, and AVX-512 must not be assumed. OS support for AVX state must be verified with XSAVE/XGETBV before emitting VEX/YMM instructions.

| KBC instruction | AVX1 mapping | Count | Cycles (est.) | Notes |
|---|---|---|---|---|
| `nop` | Remove or emit `nop` | 0 | 0 | No architectural effect. |
| `trap` | `ud2` | 1 | 1-3 | Pass the KBC trap code to the host trap handler. |
| `jmp` | `jmp rel32` | 1 | 1-5 | PC-relative x86 branch. |
| `br.cond` | `cmp` + `jcc` | 2 | 1-5 | Use signed/unsigned `jcc` according to `cond4`; AVX1 is not used. |
| `br.z` | `test` + `je` | 2 | 2-6 | Zero check in a GPR. |
| `br.nz` | `test` + `jne` | 2 | 2-6 | Non-zero check in a GPR. |
| `br.fcond` | `ucomiss`/`ucomisd` + `jcc` | 2 | 1-5 | Quiet compare semantics require the full NaN/condition mapping. |
| `call` | Direct `call rel32` | 1 | 5-30 | Internal fastcall; establish 32-byte stack alignment. |
| `call.ind` | `call r/m64` | 1 | 5-30 | Load or retain the typed function pointer in a GPR. |
| `call.ffi` | ABI adapter + `call r/m64` | 2-4 | 5-30 | Translate fastcall registers and shadow space according to the host C ABI. |
| `ret` | `ret` | 1-4 | 2-12 | Restore callee-saved GPR/YMM state and the stack frame. |
| `set.cond` | `cmp` + `setcc r/m8` + zero extension | 2 | 2-6 | AVX1-independent; unsigned predicates use unsigned conditions. |
| `select` | `test` + `cmovcc r64,r64` | 2 | 2-6 | `cmovcc` is in the x86-64 baseline. |
| `br.table` | Bounds check + scaled jump-table load/branch | 3-5 | 3-15 | Check bounds before the indirect branch. |
| `call.tail` | Restore frame + `jmp rel32` | 2-4 | 2-8 | Preserve or remap arguments before the jump. |
| `call.ind.tail` | Restore frame + `jmp r/m64` | 2-4 | 2-8 | Preserve or remap arguments before the jump. |
| `mov` | `mov r64,r64` | 1 | 1-3 | GPR move; remove if destination aliases source. |
| `addi` | `add r64, imm32` or `lea r64,[r64+imm]` | 1 | 1-3 | Use sign-extended 32-bit immediates. |
| `add` | `add r64,r64` | 1 | 1-3 | Two's-complement wrapping. |
| `sub` | `sub r64,r64` | 1 | 1-3 | Two's-complement wrapping. |
| `mul` | `imul r64,r64` | 1 | 3-8 | Low 64 bits only. |
| `mulh.s` | `imul r64` + `rdx` | 2 | 3-8 | Signed high 64 bits; `imul r/m64` writes `rdx:rax`. |
| `mulh.u` | `mul r64` + `rdx` | 2 | 3-8 | Unsigned high 64 bits; `mul r/m64` writes `rdx:rax`. |
| `div.s` | Signed division setup + `idiv r64` | 3-5 | 15-40 | Test divisor zero and `INT64_MIN/-1`; emit the host trap path on fault. |
| `div.u` | Zero `rdx` + `div r64` | 3-4 | 15-40 | Test divisor zero; emit the host trap path on fault. |
| `rem.s` | Signed division setup + `idiv r64` | 3-5 | 15-40 | Remainder is returned in `rdx`; preserve special-case traps. |
| `rem.u` | Zero `rdx` + `div r64` | 3-4 | 15-40 | Remainder is returned in `rdx`; reject divisor zero. |
| `and` | `and r64,r64` | 1 | 1-3 | Bitwise AND. |
| `or` | `or r64,r64` | 1 | 1-3 | Bitwise OR. |
| `xor` | `xor r64,r64` | 1 | 1-3 | Bitwise XOR. |
| `not` | `not r64` | 1 | 1-3 | Bitwise complement. |
| `shl` | `shl r64,cl` or immediate form | 1 | 1-3 | Mask counts with 63 in the emitter. |
| `shr.u` | `shr r64,cl` or immediate form | 1 | 1-3 | Logical right shift. |
| `shr.s` | `sar r64,cl` or immediate form | 1 | 1-3 | Arithmetic right shift. |
| `shli` | `shl r64,imm8` | 1 | 1-3 | Immediate is `(imm12 & 63)`. |
| `shri` | `shr`/`sar r64,imm8` | 1-2 | 2-6 | Logical or arithmetic according to `type4`. |
| `andi / ori / xori` | `and`/`or`/`xor r64,imm32` | 1-4 | 2-12 | Materialize wider constants in a GPR where necessary. |
| `clz` | Zero check + `bsr r64,r64` + 63 minus result | 3-4 | 4-12 | AVX1 does not guarantee LZCNT. Return 64 for input zero, then use `bsr` plus a branchless 63-minus-result conversion. |
| `ctz` | Zero check + `bsf r64,r64` | 3-4 | 4-12 | AVX1 does not guarantee BMI1/TZCNT. Return 64 for input zero; otherwise `bsf` directly returns the least-significant set-bit index. |
| `popcnt` | `popcnt r64,r64` | 1-3 | 2-9 | POPCNT is present on real-world AVX1 CPUs, but verify CPUID for strict VM portability. |
| `sext` | `movsxb`/`movsxw`/`movsxd r64,r/m` | 1 | 1-3 | Source width is selected by `type4`. |
| `zext` | `movzxb`/`movzxw`/`mov r32,r32` | 1 | 1-3 | The 32-bit `mov` zeroes the upper 64 bits. |
| `bitcast.g2v` | `vmovq xmm/ymm,r64` | 1-2 | 2-6 | AVX1 can move to the low lane; broadcast or clear other lanes as required. |
| `bitcast.v2g` | `vmovq r64,xmm/ymm` | 1 | 1-3 | Read only the low 64-bit lane. |
| `ld` | Scalar width-specific `mov`/sign-zero extension | 1 | 1-3 | i8/i16 sign or zero extend; i32 zero extends; i64 loads 64 bits. |
| `st` | `mov r/m8/r/m16/r/m32/r/m64,r64` | 1 | 1-3 | Store the low source width only. |
| `ld.const` | `mov r64,[rip+offset]` or `movabs r64,imm64` | 1-2 | 2-6 | Prefer a literal pool entry for repeated constants. |
| `lea` | `lea r64,[ra+imm32]` | 1 | 1-3 | Address result, with wrapping integer semantics if used as arithmetic. |
| `vload` | `vmovdqu ymm,[mem]` | 1 | 3-8 | Unaligned 32-byte load. |
| `vload.a` | `vmovdqa ymm,[mem]` | 1 | 3-8 | 32-byte aligned load; trap or reject misalignment. |
| `vstore` | `vmovdqu [mem],ymm` | 1 | 3-8 | Unaligned 32-byte store. |
| `vstore.a` | `vmovdqa [mem],ymm` | 1 | 3-8 | 32-byte aligned store; trap or reject misalignment. |
| `vload.const` | `vmovdqa/vmovdqu ymm,[rip+32-byte pool]` | 1 | 3-8 | Constants are in 32-byte-aligned `.rodata`; a zero can use `vxorps/pd`. |
| `vload.masked` | `vmaskmovps/pd` for float 32/64 lanes; scalar or SSE2 tail loop otherwise | 1-32 | 3-128 | AVX1 provides floating-point masked loads; integer and i8/i16 masking require lane-safe scalar/SSE lowering. |
| `vstore.masked` | `vmaskmovps/pd` for float 32/64 lanes; scalar or SSE2 tail loop otherwise | 1-32 | 3-128 | AVX1 floating-point masks use sign MSBs. Integer masked stores must avoid inactive faults and writes. |
| `atomic.load` | Plain `mov` or ordering-correct load | 1-2 | 2-6 | Naturally aligned scalar load; seq-cst may require a suitable fence depending on the lowering. |
| `atomic.store` | Plain `mov`, `xchg`, or `mov+mfence` | 1-3 | 10-40 | Preserve C11 ordering: seq-cst store use `xchg` or an approved barrier sequence. |
| `atomic.cas` | `lock cmpxchg r/m,w` | 1-2 | 2-20 | Natural alignment is required. |
| `atomic.rmw` | `lock xadd`/`lock xchg`/`lock and/or/xor` | 1-4 | 10-40 | Use `lock cmpxchg` for and/or/sub/xor where convenient. |
| `atomic.fence` | `lfence`/`sfence`/`mfence` or barrier-free ordering | 0-1 | 2-20 | Emit only the barrier required by the selected C11 ordering. |
| `fadd` | `vaddss`/`vaddsd xmm,xmm,xmm` | 1 | 1-3 | Scalar FP, RNE, with subnormals preserved unless FTZ is permitted. |
| `fsub` | `vsubss`/`vsubsd xmm,xmm,xmm` | 1 | 1-3 | Scalar FP. |
| `fmul` | `vmulss`/`vmulsd xmm,xmm,xmm` | 1 | 1-3 | No implicit contraction. |
| `fdiv` | `vdivss`/`vdivsd xmm,xmm,xmm` | 1 | 1-3 | IEEE-754 scalar divide. |
| `fma` | `vmulss/sd` + `vadd/subss/sd` | 1-2 | 2-6 | FMA3 is optional on AVX1; if FMA3 is detected, emit `vfmadd213/132/231ss/sd`; otherwise use two separately rounded operations unless strict fusion is required. |
| `fsqrt` | `vsqrtss`/`vsqrtsd xmm,xmm,xmm` | 1 | 4-12 | Native scalar square root. |
| `fabs / fneg` | `vandps/pd` sign mask or `vxorps/pd` | 1-4 | 2-12 | fabs clears the sign bit; fneg toggles it. |
| `fcopysign` | Sign-mask and `vand/or` sequence | 2-4 | 3-12 | Combine magnitude of `ra` with sign of `rb`. |
| `fmin` | AVX/SSE compare + blend sequence | 3-6 | 3-18 | Native `minss/minps` is ternary, not IEEE `minNum`; implement NaN and signed-zero semantics explicitly. |
| `fmax` | AVX/SSE compare + blend sequence | 3-6 | 3-18 | Implement IEEE `maxNum`, including NaN and signed-zero semantics. |
| `fround` | `roundss`/`roundsd` | 1 | 1-3 | SSE4.1 supplies scalar rounding. |
| `fset.cond` | `vucomiss`/`vucomisd` + `setcc` | 2 | 2-6 | Implement quiet NaN behavior exactly, especially `ne`. |
| `fselect` | GPR test + scalar AVX blend or `cmov` | 2-3 | 2-8 | SSE/AVX comparison plus blend, or move the scalar low lane through a GPR. |
| `cvt.i2f` | `vcvtsi2ss/sd` or SSE/AVX conversion sequences | 1-3 | 2-9 | Use signed/unsigned GPR handling as required. |
| `cvt.f2i.sat` | Conversion + clamp/NaN fixup | 2-6 | 2-18 | AVX conversion does not necessarily saturate or map NaN to zero. |
| `cvt.f2f` | `vcvtss2sd`/`vcvtsd2ss` or `vcvtps2pd`/`vcvtpd2ps` | 1 | 1-3 | Preserve RNE and subnormal behavior. |
| `prefetch` | `prefetcht0`/`prefetcht1`/`prefetcht2`/`prefetchnta` | 0-1 | 1-3 | Hint only; no result or fault semantics is required. |
| `bswap` | `bswap r32/r64` | 1 | 1-3 | Width and sign are irrelevant to the reversed bit pattern. |
| `rol` | `rol r64,cl` or immediate form | 1-2 | 2-6 | Count is masked by 63. |
| `ror` | `ror r64,cl` or immediate form | 1-2 | 2-6 | Count is masked by 63. |
| `vmov` | `vmovdqa`/`vmovaps`/`vmovups` | 1-2 | 3-8 | Split 128-bit moves are also valid; 256-bit register copy is native. |
| `vadd` | FP: `vaddps/pd`; integer: low/high 128-bit SSE2 `padd*` | 1-4 | 2-12 | Integer uses two independent XMM halves. |
| `vsub` | FP: `vsubps/pd`; integer: low/high 128-bit SSE2 `psub*` | 1-4 | 2-12 | Integer uses two independent XMM halves. |
| `vmul` | FP: `vmulps/pd`; integer: split XMM `pmullw`/`pmulld`/widening sequences | 2-16 | 2-48 | i16 uses low/high XMM `pmullw`; i32 uses low/high XMM `pmulld`; i8 widens to i16 in each half and repacks; i64 uses 32x32 products plus shifts/adds through scalar lanes or `rdx:rax`; f64 uses `vmulpd`. |
| `vfdiv` | `vdivps`/`vdivpd` | 1 | 1-3 | Native 256-bit FP divide. |
| `vfma` | `vmulps/pd` + `vadd/subps/pd` | 1-6 | 1-18 | If FMA3 is detected, emit four-operand alias-aware `vfmadd213/132/231ps/pd`; otherwise separate rounded operations. |
| `vfsqrt` | `vsqrtps`/`vsqrtpd` | 1 | 4-12 | Native lane-wise square root. |
| `vabs / vneg` | Integer sign mask + split XMM operations; FP sign-mask/XOR | 1-4 | 2-12 | Preserve lane width and signedness. |
| `vand / vor / vxor / vnot` | 256-bit `vandps/pd/vpor/vpxor` or split integer XMM operations | 1-4 | 2-12 | Integer values use XMM/SSE bitwise instructions. |
| `vmin` | FP: compare+blend `minNum` sequence; integer: low/high XMM `pmin*` or scalar lanes | 2-12 | 2-36 | i8/i16/i32 use the SSE4.1 signed/unsigned XMM `pminsb/pminub/pminsw/pminuw/pminsd/pminud` forms in both halves. i64 uses sign-aware compare plus XMM/SSE or scalar lane selection. |
| `vmax` | FP: compare+blend `maxNum` sequence; integer: low/high XMM `pmax*` or scalar lanes | 2-12 | 2-36 | i8/i16/i32 use the SSE4.1 signed/unsigned XMM `pmaxsb/pmaxub/pmaxsw/pmaxuw/pmaxsd/pmaxud` forms in both halves. i64 uses sign-aware compare plus XMM/SSE or scalar lane selection. |
| `vfround` | `roundps/pd` | 1 | 1-3 | Native SSE4.1 vector rounding instructions remain available. |
| `vshift.gpr` | Integer split XMM shifts or scalar emulation | 2-12 | 2-36 | Split i16/i32/i64 into low/high XMM and use `psllw/psrlw/psraw`, `pslld/psrld/psrad`, or `psllq/psrlq`; i64 arithmetic right and i8 shifts use lane emulation. The uniform GPR count is masked by `SEW-1`. |
| `vshift.vr` | Scalar per-lane lowering or split XMM emulation | 8-32 | 8-96 | There is no AVX1 variable-shift primitive for YMM or XMM. Extract and shift i32/i64 lanes scalar-wise, or implement i32/i64 lane masks and split shifts explicitly. |
| `vcmp` | FP `vcmpps/pd`; integer split SSE compares to XMM mask (+ combine via `vr15`) | 2-10 | 2-30 | Produce canonical MSB/sign YMM mask in `vr14` using low/high XMM masks; `flags8[5:4]` combines directly into `vr14`. |
| `vtail.mask` | i32/i64 `vmaskmov` mask or scalar tail; i8/i16 scalar tail | 2-32 | 4-128 | For integer 8/16-bit lanes, generate lane mask/safe loop rather than relying on AVX2. |
| `vmask.op` | `not`: invert YMM/XMM mask; GPR `and/or/xor/from_gpr`: expand `rb` + XMM/YMM bitwise ops | 2-10 | 2-30 | Preserve the AVX1 canonical sign-MSB mask representation when expanding GPR `rb`. |
| `vmask.test` | Extract/pack XMM/YMM sign MSBs into GPR | 3-8 | 3-24 | `any/all` test both halves; `to_gpr` packs lane-zero-indexed bits. |
| `vselect` | FP `vblendvps/pd` or `vpblendvb` in split halves; integer split XMM blend | 1-4 | 2-12 | AVX1 can use variable per-lane FP blend and SSE4.1 byte blend. |
| `vbroadcast` | `vmovd/ss/sd` plus XMM `punpck`/`pshuf` sequences, then copy both halves | 2-8 | 2-24 | i32/i64 use `vmovd`/`vmovq` plus `pshufd`/`punpcklqdq`; i16/i8 widen and byte-shuffle in both XMM halves. |
| `vextract` | `vextractf128` plus SSE lane extraction | 1-4 | 2-12 | i32/i64 extract with XMM `pextrd/q` or `vmovq`; i8/i16 use `pextrb/w`. |
| `vinsert` | Split XMM `pinsrb/w/d/q` plus `vinsertf128` | 2-6 | 2-18 | SSE4.1 lane insert instructions remain available. |
| `vzip` | 128-bit `vpunpck*` within each low/high half | 2-8 | 2-24 | AVX1 cannot permute across the 128-bit halves. Use strictly per-half lane semantics or scalar lane assembly for full 256-bit interleaving. |
| `vunzip` | 128-bit `vshuf*`/`vpunpck*` within halves | 2-8 | 2-24 | De-interleave independently in low/high halves. |
| `vreverse` | i8: split `pshufb` halves plus reversal; i16/i32/i64: split XMM permutations | 2-16 | 2-48 | No AVX2 full-width integer permute. |
| `vpermute` | i32/i64 split XMM/SSE permute/shuffle sequences | 4-16 | 4-48 | AVX1 has no full-width YMM lane-permutation instruction. Implement low/high halves with XMM shuffles or scalar lanes. |
| `vshuffle128.b` | `vpshufb` split across low/high 128-bit halves | 2-4 | 3-12 | AVX1/SSE4.1 supplies `pshufb` on XMM. |
| `vreduce` | Extract XMM halves + split/min/max/log-tree | 3-12 | 3-36 | Scalar or XMM horizontal sequences are required for integer and FP. |
| `vcvt.i2f` | i32 `vcvtdq2ps`; i64â†’f64 split or scalar sequence | 2-8 | 2-24 | Exact i64 signed/unsigned to f64 conversion may require software. |
| `vcvt.f2i.sat` | `vcvtps2dq`/`vcvtpd2dq` split + clamp/NaN fixups | 2-8 | 2-24 | Native conversion behavior differs; add saturating and NaN-to-zero handling. |
| `vcvt.widen` | i8→i16 split `pmovsxbw/pmovzxbw`; i16→i32; i32→i64; f32→f64; `f16`/`bf16`→`f32` (`vcvtph2ps` F16C or software) | 2-12 | 2-36 | SSE4.1 widening on XMM halves; `f16`/`bf16` require `CAP_AI_TYPES`. |
| `vcvt.narrow` | `packss*/packus*` split; `vcvtpd2ps` pair packing; `f32`→`f16`/`bf16` (`vcvtps2ph` F16C or RNE software) | 2-14 | 2-42 | Integer saturation by signedness; FP uses RNE (`f32→f16`/`bf16` require `CAP_AI_TYPES`). |
| `vavg` | i8 `pavgb` split halves; i16 `pavgw` split halves; i32/i64 widening or scalar sequences | 2-16 | 2-48 | i8 and i16 use SSE2 XMM `pavgb/pavgw` in each 128-bit half. i32 uses widening/add-1/right-shift emulation; i64 uses scalar-lane add-1/widening/right-shift emulation. |
| `ld.idx` | `lea r,[base+index*scale]` + `mov` | 2 | 2-6 | Scale is exactly 1/2/4/8; load is unaligned-safe. |
| `st.idx` | `lea r,[base+index*scale]` + `mov [mem],source` | 2 | 2-6 | Scale is exactly 1/2/4/8; store is unaligned-safe. |
| `lea.global` | `mov r64,rip-relative` with load-time relocation | 1-2 | 2-6 | Load-time relocation patches the global address. |
| `lea.func` | Relocation-backed function-pointer materialization | 1-2 | 2-6 | Emit or load the trampoline/address selected by the host linker. |
| `tls.addr` | Thread-local model-specific TLS load | 1-4 | 2-12 | ELF `fs/gs:`, Mach-O TLV, or PE TLS callback; backend-specific relocation is required. |
| `alu.ovf` | `add/sub/mul` + `seto`/`setc` | 2-5 | 2-15 | Add/sub/signed-multiply overflow flag maps to GPR `rc`; `rd != rc` is required. |
| `trap.cond` | `cmp` + `jcc` + `ud2` cold stub | 2-3 | 1-3 | The trap code remains imm12; trap branch is cold in hot loops. |
| `eh.throw` | Side-table unwinder or pending-exception slot | 2-8 | 5-30 | Always-enabled KBC exception handling; no native exception instruction is implied. |
| `eh.throw.ref` | Side-table unwind plus opaque `exnref` check | 2-8 | 5-30 | Null reference traps and is not catchable. |
| `eh.drop` | Host/runtime reference release | 1-4 | 2-12 | Null handle is a no-op. |
| `pause` | `pause` | 1 | 1-3 | Spin-loop hint only; no observable synchronization. |
| `vgather` (`0x6D`) | Extract indices + scalar `mov` + pack low/high XMM | 12-28 | 12-84 | AVX1 has no hardware gather; lower via scalar lane loop while keeping inactive lanes fault-safe. |
| `vdot4` (`0x6E`, `CAP_AI_ML`) | Split XMM widening `vpmov*xbw` + `vpmaddwd` + `vpaddd` | 12-24 | 12-72 | Exact 32-bit accumulation across both 128-bit halves. |
| `vpopcnt` / `pext` / `pdep` / `crc32c` | Portable scalar or split-XMM software lowering | — | — | Allocated core opcodes; a backend without specialized lowerings must retain exact portable semantics. |
| `0x7E-0x7F` | Illegal | 0 | 0 | Remaining reserved core opcode slots must be rejected by the verifier. |
| 0x80-0xFD | Dispatch only when the matching capability is supported | 1-16 | 1-48 | Use host feature checks and the later extension specification. |
| `0xFE` / `0xFF` | Illegal in v1.0 | 0 | 0 | Reserved escape encodings; do not emit in v1.0. |
| **Optional FMA3: `fma` / `vfma`** | `vfmadd213/132/231ss/sd/ps/pd` | 1-8 | 1-24 | Dispatch only if FMA3 is advertised; otherwise use separately rounded multiply/add/sub lowering. |
| **Optional FMA4: `fma` / `vfma`** | AMD-specific FMA4 instructions | 1-8 | 1-24 | Do not use unless explicitly detected and supported; FMA4 does not belong in the portable AVX1 baseline. |
| **Optional BMI1/2: scalar shifts, rotates, constants** | `lzcnt`/`tzcnt`/`shlx/shrx/sarx`/`rorx`/`bextr`/`bzhi`/`mulx` | 1-8 | 1-24 | Verify each CPUID flag. Do not assume BMI1/BMI2 merely because AVX1 is present. |
| **Fusion: `vload` + FP lane arithmetic** | Memory operand on `vaddps/pd`, `vmulps/pd`, `vdivps/pd` | 1-6 | 1-18 | AVX1 supports memory operands for FP arithmetic; validate alias and load-order safety. |
| **Fusion: `lea` + `ld`/`st`** | Address SIB in scalar or FP memory operand | 1-6 | 1-18 | Fuse only when no separate address result is observed. |
| **Fusion: `vcmp` + `vselect`** | `vcmpps/pd` followed by `vblendvps/pd` | 1-6 | 1-18 | Keep the sign-MSB mask in XMM/YMM rather than materializing a GPR mask. |
| **Fusion: `vtail.mask` + masked FP load/store** | Mask construction plus `vmaskmovps/pd` | 1-6 | 3-24 | Integer tails remain scalar or split-XMM sequences. |
| **Fusion: `fma` candidates** | `vfmadd213/132/231*` only with CPUID FMA3 | 1-6 | 1-18 | Alias-aware fused lowering; otherwise preserve two separately rounded operations. |
| **Fusion: `vmul` + `vadd`/`vsub`** | Do not fuse across separate KBC instructions | 1-6 | 1-18 | The spec forbids implicit contraction; fuse only an explicit `vfma`/`fma`. |
| **Fusion: `br.cond` + scalar trap/select** | `cmp/test` + `jcc`/`setcc`/`cmovcc` | 1-6 | 2-8 | Fuse scalar control flow but keep cold trap stubs separate. |
