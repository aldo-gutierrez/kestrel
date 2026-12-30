# KBC to SSE4.1 Mapping

The mappings below assume 64-bit x86 with SSE4.1, XMM0-XMM15, SSE2, SSE3, and SSSE3 available. SSE4.1 uses the existing XMM register state; XSAVE, OSXSAVE, XCR0, YMM, AVX, AVX2, FMA3, and AVX-512 are not required and must not be assumed. V128 aliases use one XMM half; V256 operations represent a KBC vector as two 128-bit XMM halves.

The AOT backend implements this target with `kbc aot <input.kasm> --cpu sse4.1`.
Its generated C keeps the KBC 256-bit vector representation while using XMM
operations and software lane helpers; it does not require AVX or YMM state.
Compile it with `-msse4.1 -mno-sse4.2 -mno-avx` and the additional optional
feature exclusions listed in [AOT_TARGETS.md](x86/AOT_TARGETS.md).

SSE4.2 and POPCNT are not guaranteed by SSE4.1. LZCNT/ABM, BMI1/BMI2, MOVBE, AES-NI, PCLMULQDQ, RDTSCP, and CX16 should be checked separately or avoided. Real-world SSE4.1 CPUs normally include SSE3, SSSE3, and CMPXCHG16B, but strict VM dispatch may verify CPUID flags individually.

| KBC instruction | SSE4.1 mapping | Count | Cycles (est.) | Notes |
|---|---|---|---|---|
| `nop` | Remove or emit `nop` | 0 | 0 | No architectural effect. |
| `trap` | `ud2` | 1 | 1-3 | Pass the KBC trap code to the host trap handler. |
| `jmp` | `jmp rel32` | 1 | 1-5 | PC-relative x86 branch. |
| `br.cond` | `cmp` + `jcc` | 2 | 1-5 | Use signed/unsigned `jcc` according to `cond4`. |
| `br.z` | `test` + `je` | 2 | 2-6 | Zero check in a GPR. |
| `br.nz` | `test` + `jne` | 2 | 2-6 | Non-zero check in a GPR. |
| `br.fcond` | `ucomiss`/`ucomisd` + `jcc` | 2 | 1-5 | Implement quiet NaN behavior exactly, especially `ne`. |
| `call` | Direct `call rel32` | 1 | 5-30 | Internal fastcall; establish 32-byte stack alignment. |
| `call.ind` | `call r/m64` | 1 | 5-30 | Load or retain the typed function pointer in a GPR. |
| `call.ffi` | ABI adapter + `call r/m64` | 2-4 | 5-30 | Translate fastcall registers and host C ABI details. |
| `ret` | `ret` | 1-4 | 2-12 | Restore callee-saved GPR/XMM state and the stack frame. |
| `set.cond` | `cmp` + `setcc r/m8` + zero extension | 2 | 2-6 | Integer comparison only. |
| `select` | `test` + `cmovcc r64,r64` | 2 | 2-6 | GPR select; `cmovcc` is in x86-64-v1. |
| `br.table` | Bounds check + scaled jump-table load/branch | 3-5 | 3-15 | Verify bounds before an indirect branch. |
| `call.tail` | Restore frame + `jmp rel32` | 2-4 | 2-8 | Preserve or remap arguments before the jump. |
| `call.ind.tail` | Restore frame + `jmp r/m64` | 2-4 | 2-8 | Preserve or remap arguments before the jump. |
| `mov` | `mov r64,r64` | 1 | 1-3 | GPR move; remove if destination aliases source. |
| `addi` | `add r64,imm32` or `lea r64,[r64+imm]` | 1 | 1-3 | Use sign-extended 32-bit immediates. |
| `add` | `add r64,r64` | 1 | 1-3 | Two's-complement wrapping. |
| `sub` | `sub r64,r64` | 1 | 1-3 | Two's-complement wrapping. |
| `mul` | `imul r64,r64` | 1 | 3-8 | Low 64 bits only. |
| `mulh.s` | `imul r64` + `rdx` | 2 | 3-8 | Signed high 64 bits through `rdx:rax`. |
| `mulh.u` | `mul r64` + `rdx` | 2 | 3-8 | Unsigned high 64 bits through `rdx:rax`. |
| `div.s` | Division setup + `idiv r64` | 3-5 | 15-40 | Test zero and `INT64_MIN/-1`; trap deterministically. |
| `div.u` | Zero `rdx` + `div r64` | 3-4 | 15-40 | Test divisor zero; trap deterministically. |
| `rem.s` | Division setup + `idiv r64` | 3-5 | 15-40 | Remainder is in `rdx`; preserve special-case traps. |
| `rem.u` | Zero `rdx` + `div r64` | 3-4 | 15-40 | Remainder is in `rdx`; reject divisor zero. |
| `and` | `and r64,r64` | 1 | 1-3 | Bitwise AND. |
| `or` | `or r64,r64` | 1 | 1-3 | Bitwise OR. |
| `xor` | `xor r64,r64` | 1 | 1-3 | Bitwise XOR. |
| `not` | `not r64` | 1 | 1-3 | Bitwise complement. |
| `shl` | `shl r64,cl` or immediate form | 1 | 1-3 | Mask count by 63. |
| `shr.u` | `shr r64,cl` or immediate form | 1 | 1-3 | Logical right shift. |
| `shr.s` | `sar r64,cl` or immediate form | 1 | 1-3 | Arithmetic right shift. |
| `shli` | `shl r64,imm8` | 1 | 1-3 | Immediate is `(imm12 & 63)`. |
| `shri` | `shr`/`sar r64,imm8` | 1-2 | 2-6 | Logical or arithmetic according to `type4`. |
| `andi` / `ori` / `xori` | `and`/`or`/`xor r64,imm32` | 1-2 | 2-6 | Materialize a wider constant in a GPR when necessary. |
| `clz` | Zero check + `bsr r64,r64` + 63 minus result | 3-4 | 4-12 | LZCNT is not guaranteed. |
| `ctz` | Zero check + `bsf r64,r64` | 3-4 | 4-12 | TZCNT/BMI1 is not guaranteed; return 64 for input zero. |
| `popcnt` | `popcnt r64,r64` or software popcount | 1-8 | 1-24 | POPCNT is not guaranteed by SSE4.1. |
| `sext` | `movsxb`/`movsxw`/`movsxd r64,r/m` | 1 | 1-3 | Source width is selected by `type4`. |
| `zext` | `movzxb`/`movzxw`/`mov r32,r32` | 1 | 1-3 | 32-bit `mov` zeroes the upper 64 bits. |
| `bitcast.g2v` | `movd/movq xmm,r64` | 1-2 | 2-6 | Write one scalar lane to the low 128-bit XMM. |
| `bitcast.v2g` | `movd/movq r64,xmm` | 1 | 1-3 | Read the low 32/64-bit lane. |
| `ld` | Scalar width-specific `mov`/sign-zero extension | 1 | 1-3 | i8/i16 sign or zero extend; i32 zero extends; i64 loads 64 bits. |
| `st` | `mov r/m8/r/m16/r/m32/r/m64,r64` | 1 | 1-3 | Store the low source width only. |
| `ld.const` | `mov r64,[rip+offset]` or `movabs r64,imm64` | 1-2 | 2-6 | Prefer a literal pool entry for repeated constants. |
| `lea` | `lea r64,[ra+imm32]` | 1 | 1-3 | Address result with wrapping semantics. |
| `vload` | `movdqu xmm,[mem]` in low/high halves | 2 | 2-6 | Each half loads 16 bytes. |
| `vload.a` | `movdqa xmm,[mem]` in low/high halves | 2 | 2-6 | Both halves require 16-byte alignment. |
| `vstore` | `movdqu [mem],xmm` in low/high halves | 2 | 2-6 | Store each 128-bit half. |
| `vstore.a` | `movdqa [mem],xmm` in low/high halves | 2 | 2-6 | Both halves require 16-byte alignment. |
| `vload.const` | `movdqa/movdqu xmm,[rip+16-byte pool]` twice | 2 | 2-6 | Low/high halves come from 16-byte-aligned constant pool entries. |
| `vload.masked` | SSE mask load or scalar/SSE lane loop | 2-32 | 2-96 | No native packed fault-safe masked load for all KBC widths. |
| `vstore.masked` | Scalar/SSE masked stores or lane loop | 2-32 | 2-96 | Inactive lanes must not fault or write. |
| `atomic.load` | Plain or ordering-correct aligned `mov` | 1-2 | 2-6 | Naturally aligned i8/i16/i32/i64 load. |
| `atomic.store` | Plain `mov`, `xchg`, or `mov+mfence` | 1-3 | 10-40 | Preserve C11 ordering. |
| `atomic.cas` | `lock cmpxchg r/m,w` | 1-2 | 2-20 | Natural alignment is required. |
| `atomic.rmw` | `lock xadd`/`lock xchg`/`lock and/or/xor` | 1-4 | 10-40 | CAS fallback is possible for and/or/sub/xor. |
| `atomic.fence` | `lfence`/`sfence`/`mfence` or barrier-free ordering | 0-1 | 2-20 | Emit only the required barrier. |
| `fadd` | `addss`/`addsd xmm,xmm,xmm` | 1 | 1-3 | Scalar FP add; RNE. |
| `fsub` | `subss`/`subsd xmm,xmm,xmm` | 1 | 1-3 | Scalar FP subtract. |
| `fmul` | `mulss`/`mulsd xmm,xmm,xmm` | 1 | 1-3 | No implicit contraction. |
| `fdiv` | `divss`/`divsd xmm,xmm,xmm` | 1 | 1-3 | IEEE-754 scalar divide. |
| `fma` | `mulss/sd` + `add/subss/sd` | 2 | 2-6 | FMA3 is not guaranteed; preserve separate rounding. |
| `fsqrt` | `sqrtss`/`sqrtsd xmm,xmm,xmm` | 1 | 4-12 | Native scalar square root. |
| `fabs` / `fneg` | Sign-mask `andps/pd` or `xorps/pd` | 1-2 | 2-6 | fabs clears sign; fneg toggles it. |
| `fcopysign` | Sign-mask and `and/or` sequence | 2-4 | 3-12 | Combine magnitude of `ra` with sign of `rb`. |
| `fmin` | SSE compare + blend sequence | 3-6 | 3-18 | Native `minss/minps` is ternary, not IEEE `minNum`. |
| `fmax` | SSE compare + blend sequence | 3-6 | 3-18 | Implement IEEE `maxNum`, including NaN and signed-zero semantics. |
| `fround` | `roundss`/`roundsd` | 1 | 1-3 | Native SSE4.1 rounding. |
| `fset.cond` | `ucomiss`/`ucomisd` + `setcc` | 2 | 2-6 | Implement quiet NaN behavior. |
| `fselect` | GPR test + scalar SSE blend or `cmov` | 2-3 | 2-8 | Scalar FP select may use `cmov` after bit transfer. |
| `cvt.i2f` | `cvtsi2ss/sd` or SSE conversion sequence | 1-3 | 2-9 | Use signed/unsigned GPR handling. |
| `cvt.f2i.sat` | Conversion + clamp/NaN fixup | 2-6 | 2-18 | SSE conversion does not necessarily provide KBC saturation and NaN-to-zero. |
| `cvt.f2f` | `cvtss2sd`/`cvtsd2ss` or `cvtps2pd`/`cvtpd2ps` | 1 | 1-3 | Preserve RNE and subnormal behavior. |
| `prefetch` | `prefetcht0`/`prefetcht1`/`prefetcht2`/`prefetchnta` | 0-1 | 1-3 | Hint only; no result or fault semantics. |
| `bswap` | `bswap r32/r64` | 1 | 1-3 | Reverse the low width bit pattern. |
| `rol` | `rol r64,cl` or immediate form | 1-2 | 2-6 | Count is masked by 63. |
| `ror` | `ror r64,cl` or immediate form | 1-2 | 2-6 | Count is masked by 63. |
| `vmov` | `movdqa/movaps/movups xmm` twice | 2 | 2-6 | Copy low and high 128-bit halves. |
| `vadd` | FP: `addps/pd` twice; integer: `padd*` twice | 2-4 | 3-12 | One XMM instruction per half. |
| `vsub` | FP: `subps/pd` twice; integer: `psub*` twice | 2-4 | 3-12 | One XMM instruction per half. |
| `vmul` | FP: `mulps/pd` twice; i16 `pmullw` twice; i32/i64/i8 widened or scalar | 4-32 | 4-96 | i32 can use `pmulld`; i8/i64 widen or scalar lanes. |
| `vfdiv` | `divps/pd` low/high halves | 2 | 2-6 | Two XMM instructions. |
| `vfma` | FP `mulps/pd` + `add/subps/pd` in each half | 4-8 | 4-24 | FMA3 is not guaranteed; preserve two separate rounding operations. |
| `vfsqrt` | `sqrtps/sqrtpd` low/high halves | 2 | 4-12 | Two XMM instructions. |
| `vabs` / `vneg` | Integer sign mask + split XMM operations; FP sign-mask/XOR | 2-6 | 2-18 | Preserve lane width and signedness. |
| `vand` / `vor` / `vxor` / `vnot` | `andps/pd/orps/pxor` or integer split XMM | 2-4 | 3-12 | One/two XMM operations per half. |
| `vmin` | FP compare+blend; integer split SSE4.1 `pmin*` or scalar lanes | 4-16 | 4-48 | i64 uses sign-aware compare and lane selection. |
| `vmax` | FP compare+blend; integer split SSE4.1 `pmax*` or scalar lanes | 4-16 | 4-48 | i64 uses sign-aware compare and lane selection. |
| `vfround` | `roundps/pd` low/high halves | 2 | 2-6 | Native SSE4.1 vector rounding. |
| `vshift.gpr` | Split XMM shifts or scalar emulation | 4-24 | 4-72 | Uniform GPR count is masked by `SEW-1`; i8/i64 may require emulation. |
| `vshift.vr` | Scalar per-lane lowering | 16-32 | 16-96 | SSE4.1 has no variable XMM shifts. |
| `vcmp` | FP `cmpps/pd`; integer split XMM comparisons (+ combine via `vr15`) | 2-10 | 2-30 | Build lane sign-MSB XMM masks for low/high halves; `flags8[5:4]` combines into `vr14`. |
| `vtail.mask` | Scalar tail or split XMM/SSE mask generation | 4-32 | 4-96 | No native fault-safe packed tail load/store for all widths. |
| `vmask.op` | `not`: split XMM invert; GPR `and/or/xor/from_gpr`: expand `rb` + `pand/por/pxor` | 2-12 | 2-36 | Expand packed GPR bitmask `rb` into canonical low/high XMM masks. |
| `vmask.test` | Extract/pack XMM sign MSBs into GPR | 4-12 | 4-36 | Test low/high halves and assemble a canonical little-endian bitmask. |
| `vselect` | `blendvps/pd` split; integer `pblendvb` twice | 2-6 | 2-18 | SSE4.1 variable blend instructions operate on XMM halves. |
| `vbroadcast` | `movd/ss/sd/movq` + XMM shuffle/unpack | 2-8 | 2-24 | i16/i8 widen and use `punpck`/`pshufb`; copy each half. |
| `vextract` | `pextrb/w/d/q` or `movd/movq` | 1-8 | 1-24 | Each lane may require one extraction. |
| `vinsert` | `pinsrb/w/d/q` plus two-half combine | 2-8 | 2-24 | SSE4.1 lane insert instructions operate on XMM. |
| `vzip` | 128-bit `punpck*` within low/high halves | 2-8 | 2-24 | No cross-half SSE4.1 integer permute. |
| `vunzip` | `shuf*`/`punpck*` within low/high halves | 2-8 | 2-24 | De-interleave in each 128-bit half only. |
| `vreverse` | Split XMM `pshuf*`/`pshufb` sequences | 4-16 | 4-48 | Reversal is implemented per half and within lanes. |
| `vpermute` | Split XMM `pshuf*`/`pshufd`/scalar lanes | 4-24 | 4-72 | No arbitrary full-width 32/64-bit permute primitive. |
| `vshuffle128.b` | `pshufb` low/high XMM halves | 2-4 | 3-12 | Explicitly zero strict-mode out-of-range indices. |
| `vreduce` | Split XMM halves + horizontal/min/max/log-tree | 4-16 | 4-48 | Scalar or XMM horizontal sequences. |
| `vcvt.i2f` | i32 `cvtdq2ps` twice; i64â†’f64 split or scalar | 4-16 | 4-48 | i64 conversion may require software or scalar lanes. |
| `vcvt.f2i.sat` | `cvtps2dq/cvtpd2dq` split + clamp/NaN fixups | 4-16 | 4-48 | Native conversion behavior differs. |
| `vcvt.widen` | Split XMM widening instructions or scalar/software (`f16`/`bf16`→`f32`) | 4-16 | 4-48 | i8→i16, i16→i32, i32→i64, f32→f64. |
| `vcvt.narrow` | Split `packss*/packus*` or FP pair conversion (`f32`→`f16`/`bf16` RNE) | 4-18 | 4-54 | Integer saturation by signedness; FP uses RNE. |
| `vavg` | i8 `pavgb` twice; i16 `pavgw` twice; i32/i64 widening or scalar | 4-16 | 4-48 | Use exact add-1 division semantics. |
| `ld.idx` | `lea r,[base+index*scale]` + `mov` | 2 | 2-6 | Scale 1/2/4/8. |
| `st.idx` | `lea r,[base+index*scale]` + `mov [mem],source` | 2 | 2-6 | Scale 1/2/4/8. |
| `lea.global` | `mov r64,rip-relative` with relocation | 1-2 | 2-6 | Load-time relocation patches the global address. |
| `lea.func` | Relocation-backed function-pointer materialization | 1-2 | 2-6 | Emit or load the selected function address. |
| `tls.addr` | Thread-local model-specific TLS load | 1-4 | 2-12 | ELF/Mach-O/PE-specific lowering. |
| `alu.ovf` | `add/sub/mul` + `seto`/`setc` | 2-5 | 2-15 | Overflow flag maps to GPR `rc`; `rd != rc`. |
| `trap.cond` | `cmp` + `jcc` + `ud2` cold stub | 2-3 | 1-3 | Trap code remains imm12. |
| `eh.throw` | Side-table unwinder or pending-exception slot | 2-8 | 5-30 | Always-enabled KBC exception handling; no native exception instruction. |
| `eh.throw.ref` | Side-table unwind plus opaque `exnref` check | 2-8 | 5-30 | Null reference traps and is not catchable. |
| `eh.drop` | Host/runtime reference release | 1-4 | 2-12 | Null handle is a no-op. |
| `pause` | `pause` | 1 | 1-3 | Spin-loop hint only. |
| `vgather` (`0x6D`) | `pextrd`/`movq` + scalar `mov` + `pinsrd/q` into 2×XMM | 12-28 | 12-84 | SSE4.1 has no hardware gather; lower via scalar lane loop while keeping inactive lanes fault-safe. |
| `vdot4` (`0x6E`) | Split XMM `pmovsxbw`/`pmovzxbw` + `pmaddwd` + `paddd` | 14-28 | 14-84 | Exact 32-bit accumulation across both 128-bit halves. |
| `vpopcnt` / `pext` / `pdep` / `crc32c` | Portable scalar or split-XMM software lowering | — | — | Allocated core opcodes; a backend without specialized lowerings must retain exact portable semantics. |
| `0x7E-0x7F` | Illegal | 0 | 0 | Remaining reserved core opcode slots must be rejected. |
| Unallocated opcode ranges | Illegal | 0 | 0 | Reject unassigned encodings; host CPU feature detection only selects lowerings for allocated instructions. |
| `0xFE` / `0xFF` | Illegal in v1.0 | 0 | 0 | Reserved escape encodings. |
| **Optional SSE4.2: extra string/CRC support** | `pcmpistri/pcmpistrm` or CRC32 when detected | 1-4 | 2-12 | SSE4.2 is not guaranteed by SSE4.1 and is not required for core KBC lowering. |
| **Optional POPCNT: scalar popcount** | `popcnt r64,r64` | 1-8 | 1-24 | Dispatch with CPUID POPCNT; otherwise software popcount. |
| **Optional LZCNT/ABM: scalar clz** | `lzcnt r64,r64` | 1-4 | 2-12 | Use `bsr` fallback when LZCNT is absent. |
| **Optional BMI1/2: scalar shifts, rotates, constants** | `tzcnt`, `shlx/shrx/sarx`, `rorx`, `bextr`, `bzhi`, `mulx` | 1-8 | 1-24 | Verify individual CPUID flags. |
| **Fusion: `vload` + FP lane arithmetic** | Memory operand on `addps/pd`, `mulps/pd`, `divps/pd` | 2-4 | 3-12 | Fuse only when no alias/load-order issue intervenes. |
| **Fusion: `lea` + `ld`/`st`** | Address SIB in scalar or XMM memory operand | 1-2 | 2-6 | Fuse only when no separate address result is observed. |
| **Fusion: `vcmp` + `vselect`** | SSE compare followed by `blendvps/pd` or `pblendvb` | 2-6 | 2-18 | Preserve lane mask across the low/high halves. |
| **Fusion: `vtail.mask` + scalar/SSE tail** | Generate mask and execute masked lane loop | 2-32 | 2-96 | No native fault-safe SSE4.1 packed tail load/store. |
| **Fusion: `vmul` + `vadd`/`vsub`** | Do not fuse across separate KBC instructions | 0 | 0 | The spec forbids implicit contraction; fuse only explicit `vfma`/`fma`. |
| **Fusion: `br.cond` + scalar trap/select** | `cmp/test` + `jcc`/`setcc`/`cmovcc` | 2-3 | 2-8 | Keep cold trap stubs separate. |
