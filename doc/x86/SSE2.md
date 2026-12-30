# KBC to SSE2 Mapping

The mappings below assume 64-bit x86-64-v1 with SSE and SSE2, XMM0-XMM15, FXSAVE/FXRSTOR, and the existing OS-managed 128-bit XMM state. SSE2 does not provide AVX, AVX2, SSSE3, SSE3, SSE4.1, SSE4.2, POPCNT, FMA, BMI, or AVX-512. The AOT backend does not assume optional SSE3, SSSE3, SSE4a, POPCNT, or LZCNT features.

SSE2 represents a V256 operation as two 128-bit XMM halves; a V128
alias uses the low XMM half and clears the upper result half. Integer vector
operations frequently require scalar lane loops or wider-width emulation. The
baseline has no variable blend, byte shuffle, packed min/max for every integer
width, packed 32-bit multiply, packed 64-bit arithmetic, or fault-safe masked
load/store instruction.

The AOT backend implements this target with `kbc aot <input.kasm> --cpu sse2`.
It preserves the 256-bit KBC vector representation with software lane helpers
and uses SSE2 for XMM operations. Compile with the SSE2-only flags in
[AOT_TARGETS.md](AOT_TARGETS.md); optional SSE4.2 CRC32 and BMI2 fast paths
are separately CPUID-dispatched and have portable fallbacks.

For a 32-bit x86 ABI, use `--cpu sse2-32` and compile with `-m32 -msse2` as
documented in [AOT_TARGETS.md](AOT_TARGETS.md). That target uses the same
vector lowering but relies on portable scalar helpers for operations whose
64-bit x86 instructions or compiler extensions are unavailable in 32-bit mode.

| KBC instruction | SSE2 mapping | Count | Cycles (est.) | Notes |
|---|---|---|---|---|
| `nop` | Remove or emit `nop` | 0 | 0 | No architectural effect. |
| `trap` | `ud2` | 1 | 1-3 | Pass the KBC trap code to the host trap handler. |
| `jmp` | `jmp rel32` | 1 | 1-5 | PC-relative x86 branch. |
| `br.cond` | `cmp` + `jcc` | 2 | 1-5 | Use signed/unsigned `jcc` according to `cond4`. |
| `br.z` | `test` + `je` | 2 | 2-6 | Zero check in a GPR. |
| `br.nz` | `test` + `jne` | 2 | 2-6 | Non-zero check in a GPR. |
| `br.fcond` | `comiss/comisd` + `jcc` | 2-3 | 2-8 | Implement exact quiet NaN behavior; SSE2 scalar ordered/unordered comparisons need explicit NaN handling. |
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
| `clz` | Zero check + `bsr r64,r64` + 63 minus result | 3-4 | 4-12 | SSE2 has no `lzcnt` baseline; return 64 for input zero. |
| `ctz` | Zero check + `bsf r64,r64` | 3-4 | 4-12 | Return 64 for input zero. BMI1/TZCNT is optional. |
| `popcnt` | Software popcount | 4-12 | 4-36 | POPCNT is not in SSE2/x86-64-v1. |
| `sext` | `movsxb`/`movsxw`/`movsxd r64,r/m` | 1 | 1-3 | Source width is selected by `type4`. |
| `zext` | `movzxb`/`movzxw`/`mov r32,r32` | 1 | 1-3 | 32-bit `mov` zeroes the upper 64 bits. |
| `bitcast.g2v` | `movd/movq xmm,r64` | 1-2 | 2-6 | Write one scalar lane to the low XMM. |
| `bitcast.v2g` | `movd/movq r64,xmm` | 1 | 1-3 | Read the low 32/64-bit lane. |
| `ld` | Scalar width-specific `mov`/sign-zero extension | 1 | 1-3 | i8/i16 sign or zero extend; i32 zero extends; i64 loads 64 bits. |
| `st` | `mov r/m8/r/m16/r/m32/r/m64,r64` | 1 | 1-3 | Store the low source width only. |
| `ld.const` | `mov r64,[rip+offset]` or `movabs r64,imm64` | 1-2 | 2-6 | Prefer a literal pool entry for repeated constants. |
| `lea` | `lea r64,[ra+imm32]` | 1 | 1-3 | Address result with wrapping semantics. |
| `vload` | `movdqu xmm,[mem]` in low/high halves | 2 | 2-6 | Each half loads 16 bytes. |
| `vload.a` | `movdqa xmm,[mem]` in low/high halves | 2 | 2-6 | Both halves require 16-byte alignment. |
| `vstore` | `movdqu [mem],xmm` in low/high halves | 2 | 2-6 | Store each 128-bit half. |
| `vstore.a` | `movdqa [mem],xmm` in low/high halves | 2 | 2-6 | Both halves require 16-byte alignment. |
| `vload.const` | `movdqa/movdqu xmm,[rip+16-byte pool]` twice | 2 | 2-6 | Low/high halves come from 16-byte-aligned pool entries. |
| `vload.masked` | Scalar lane loop or packed mask emulation | 4-64 | 4-192 | SSE2 has no generic packed masked load. |
| `vstore.masked` | Scalar lane loop or packed mask emulation | 4-64 | 4-192 | Inactive lanes must not fault or write. |
| `atomic.load` | Plain or ordering-correct aligned `mov` | 1-2 | 2-6 | Naturally aligned i8/i16/i32/i64 load. |
| `atomic.store` | Plain `mov`, `xchg`, or `mov+mfence` | 1-3 | 10-40 | Preserve C11 ordering. |
| `atomic.cas` | `lock cmpxchg r/m,w` | 1-2 | 2-20 | Natural alignment is required. |
| `atomic.rmw` | `lock xadd`/`lock xchg`/`lock and/or/xor` | 1-4 | 10-40 | CAS fallback is possible for and/or/sub/xor. |
| `atomic.fence` | `lfence`/`sfence`/`mfence` or barrier-free ordering | 0-1 | 2-20 | Emit only the required barrier. |
| `fadd` | `addss`/`addsd xmm,xmm,xmm` | 1 | 1-3 | Scalar FP add; RNE. |
| `fsub` | `subss`/`subsd xmm,xmm,xmm` | 1 | 1-3 | Scalar FP subtract. |
| `fmul` | `mulss`/`mulsd xmm,xmm,xmm` | 1 | 1-3 | No implicit contraction. |
| `fdiv` | `divss`/`divsd xmm,xmm,xmm` | 1 | 1-3 | IEEE-754 scalar divide. |
| `fma` | `mulss/sd` + `add/subss/sd` | 2 | 2-6 | Preserve separate rounding; no FMA baseline. |
| `fsqrt` | `sqrtss`/`sqrtsd xmm,xmm,xmm` | 1 | 4-12 | Native scalar square root. |
| `fabs` / `fneg` | Sign-mask `andps/pd` or `xorps/pd` | 1-2 | 2-6 | fabs clears sign; fneg toggles it. |
| `fcopysign` | Sign-mask and `and/or` sequence | 2-4 | 3-12 | Combine magnitude of `ra` with sign of `rb`. |
| `fmin` | SSE compare + blend sequence | 3-6 | 3-18 | Native `minss/minps` is ternary, not IEEE `minNum`. |
| `fmax` | SSE compare + blend sequence | 3-6 | 3-18 | Implement IEEE `maxNum`, including NaN and signed-zero semantics. |
| `fround` | Convert/clamp/software rounding sequence | 2-8 | 2-24 | SSE2 lacks native `roundss/roundsd`. |
| `fset.cond` | `comiss/comisd/ucomiss/ucomisd` + `setcc` | 2-3 | 3-9 | Implement quiet NaN behavior, especially `ne`. |
| `fselect` | GPR test + scalar SSE blend or `cmov` | 2-4 | 2-8 | Scalar FP select may use `cmov` after bit transfer. |
| `cvt.i2f` | `cvtsi2ss/sd` or SSE conversion sequence | 1-3 | 2-9 | Use signed/unsigned GPR handling. |
| `cvt.f2i.sat` | Convert + clamp/NaN fixup | 3-8 | 3-24 | SSE2 conversion does not provide KBC saturation and NaN-to-zero directly. |
| `cvt.f2f` | `cvtss2sd`/`cvtsd2ss` or `cvtps2pd`/`cvtpd2ps` | 1 | 1-3 | Preserve RNE and subnormal behavior. |
| `prefetch` | `prefetcht0`/`prefetcht1`/`prefetcht2`/`prefetchnta` | 0-1 | 1-3 | Hint only; no result or fault semantics. |
| `bswap` | `bswap r32/r64` | 1 | 1-3 | Reverse the low width bit pattern. |
| `rol` | `rol r64,cl` or immediate form | 1-2 | 2-6 | Count is masked by 63. |
| `ror` | `ror r64,cl` or immediate form | 1-2 | 2-6 | Count is masked by 63. |
| `vmov` | `movdqa/movaps/movups xmm` twice | 2 | 2-6 | Copy low and high 128-bit halves. |
| `vadd` | FP: `addps/pd` twice; integer: `padd*` twice | 2-4 | 3-12 | One XMM instruction per half. |
| `vsub` | FP: `subps/pd` twice; integer: `psub*` twice | 2-4 | 3-12 | One XMM instruction per half. |
| `vmul` | FP: `mulps/pd` twice; i16 `pmullw` twice; i32/i64/i8 widen or scalar | 8-32 | 8-96 | i32/i64 use widening and lane emulation. |
| `vfdiv` | `divps/pd` low/high halves | 2 | 2-6 | Two XMM instructions. |
| `vfma` | FP `mulps/pd` + `add/subps/pd` in each half | 4-8 | 4-24 | Preserve two separate rounding operations. |
| `vfsqrt` | `sqrtps/sqrtpd` low/high halves | 2 | 4-12 | Two XMM instructions. |
| `vabs` / `vneg` | Integer sign mask + split XMM operations; FP sign-mask/XOR | 4-12 | 4-36 | Preserve lane width and signedness. |
| `vand` / `vor` / `vxor` / `vnot` | `andps/pd/orps/pxor` or integer split XMM | 2-4 | 3-12 | One/two XMM operations per half. |
| `vmin` | FP compare+blend; integer split XMM emulation or scalar lanes | 8-32 | 8-96 | SSE2 has no general packed i8/i16/i32/i64 signed/unsigned pmin/pmax family. |
| `vmax` | FP compare+blend; integer split XMM emulation or scalar lanes | 8-32 | 8-96 | SSE2 has no general packed i8/i16/i32/i64 signed/unsigned pmin/pmax family. |
| `vfround` | Software/convert rounding sequence in both halves | 8-32 | 8-96 | SSE2 lacks native floor/ceil/trunc/round-even vector instructions. |
| `vshift.gpr` | Split XMM shifts or scalar emulation | 6-32 | 6-96 | Uniform GPR count is masked by `SEW-1`; i8/i64 often require per-lane loops. |
| `vshift.vr` | Scalar per-lane lowering | 16-64 | 16-192 | SSE2 has no variable packed shifts. |
| `vcmp` | FP `cmpps/pd`; integer split XMM comparisons or scalar lanes (+ combine via `vr15`) | 4-18 | 4-54 | Build lane sign-MSB XMM masks for low/high halves; `flags8[5:4]` combines into `vr14`. |
| `vtail.mask` | Scalar tail or split XMM mask generation | 8-64 | 8-192 | SSE2 has no fault-safe packed tail mask/load/store. |
| `vmask.op` | `not`: split XMM invert; GPR `and/or/xor/from_gpr`: expand `rb` + `pand/por/pxor` | 2-16 | 2-48 | Expand packed GPR bitmask `rb` into canonical low/high XMM masks. |
| `vmask.test` | Extract/pack XMM sign MSBs or scalar lane test | 8-16 | 8-48 | Test low/high halves and assemble a canonical little-endian bitmask. |
| `vselect` | Packed FP/byte mask emulation or scalar lane selection | 4-24 | 4-72 | SSE2 has no variable 32/64-bit blend primitive. |
| `vbroadcast` | `movd/ss/sd/movq` + XMM shuffle/unpack | 4-16 | 4-48 | i16/i8 use split-width XMM shuffles and copies. |
| `vextract` | `movd/movq/pextr` emulation or scalar lane loop | 4-32 | 4-96 | SSE2 has no `pextr` byte/word/dword family. |
| `vinsert` | `movd/movq`/XMM shuffle + combine halves | 4-16 | 4-48 | SSE2 has no packed dynamic lane insert. |
| `vzip` | 128-bit `punpck*` within low/high halves | 2-8 | 2-24 | No cross-half permute; strict per-half semantics or scalar assembly. |
| `vunzip` | `shuf*`/`punpck*` within low/high halves | 2-8 | 2-24 | De-interleave independently in each 128-bit half. |
| `vreverse` | Split XMM `pshuf*`/`pshufd` sequences or scalar lanes | 8-32 | 8-96 | Reversal is implemented per half and within lanes. |
| `vpermute` | Split XMM shuffle sequences or scalar lane extraction/insertion | 8-32 | 8-96 | No arbitrary 32/64-bit vector permute primitive. |
| `vshuffle128.b` | Split XMM byte-shuffle emulation or scalar lane loop | 8-32 | 8-96 | SSE2 lacks `pshufb`; use `pshufd`/`pshuflw/pshufhw` plus masks or scalar code. |
| `vreduce` | Split XMM halves + horizontal/min/max/log-tree | 8-32 | 8-96 | Scalar or XMM horizontal sequences; no native add/sub horizontal cross-half family for integers. |
| `vcvt.i2f` | i32 `cvtdq2ps` twice; i64â†’f64 split or scalar | 8-32 | 8-96 | i64 conversion may require software or scalar lanes. |
| `vcvt.f2i.sat` | `cvtps2dq/cvtpd2dq` split + clamp/NaN fixups | 8-32 | 8-96 | Native conversion behavior differs. |
| `vcvt.widen` | Split XMM widening emulation or scalar/software (`f16`/`bf16`→`f32`) | 8-32 | 8-96 | i8→i16, i16→i32, i32→i64, f32→f64. |
| `vcvt.narrow` | Split `packss*/packus*` or FP pair conversion (`f32`→`f16`/`bf16` RNE) | 8-32 | 8-96 | Integer saturation by signedness; FP uses RNE. |
| `vavg` | i8/i16 widened emulation; i32/i64 scalar lanes | 8-32 | 8-96 | SSE2 has no native packing for all integer widths. |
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
| `vgather` (`0x6D`) | Extract indices + scalar `mov` + repack 2×XMM | 16-36 | 16-108 | SSE2 has no hardware gather; lower via scalar lane loop while keeping inactive lanes fault-safe. |
| `vdot4` (`0x6E`) | Split XMM unpack/sign-extend + `pmaddwd` + `paddd` | 18-36 | 18-108 | Exact 32-bit accumulation across both 128-bit halves. |
| `vpopcnt` / `pext` / `pdep` / `crc32c` | Portable scalar or split-XMM software lowering | — | — | Allocated core opcodes; a backend without specialized lowerings must retain exact portable semantics. |
| `0x7E-0x7F` | Illegal | 0 | 0 | Remaining reserved core opcode slots must be rejected. |
| Unallocated opcode ranges | Illegal | 0 | 0 | Reject unassigned encodings; host CPU feature detection only selects lowerings for allocated instructions. |
| `0xFE` / `0xFF` | Illegal in v1.0 | 0 | 0 | Reserved escape encodings. |
| **Optional SSE3: horizontal FP/DAZ operations** | `haddps/haddpd`, `movddup`, `lddqu` | 1-8 | 1-24 | Use only if SSE3 CPUID is present. |
| **Optional SSSE3: packed shuffle and average support** | `pshufb`, `palignr`, `pabs*`, `pmaddubsw` | 1-12 | 1-36 | Not present in the SSE2 baseline. |
| **Optional POPCNT: scalar popcount** | `popcnt r64,r64` | 1-12 | 1-36 | Dispatch with CPUID POPCNT; otherwise software popcount. |
| **Optional LZCNT/ABM: scalar clz** | `lzcnt r64,r64` | 1-4 | 2-12 | Use `bsr` fallback when absent. |
| **Optional BMI1/2: scalar shifts, rotates, constants** | `tzcnt`, `shlx/shrx/sarx`, `rorx`, `bextr`, `bzhi`, `mulx` | 1-8 | 1-24 | Verify individual CPUID flags. |
| **Optional CMPXCHG16B: wide atomic CAS** | `lock cmpxchg16b [mem]` | 1-2 | 2-20 | Verify CX16/64-bit support; otherwise use 128-bit host/lock emulation if allowed. |
| **Fusion: `vload` + FP lane arithmetic** | Memory operand on `addps/pd`, `mulps/pd`, `divps/pd` | 2-4 | 3-12 | Fuse only when no alias/load-order issue intervenes. |
| **Fusion: `lea` + `ld`/`st`** | Address SIB in scalar or XMM memory operand | 1-2 | 2-6 | Fuse only when no separate address result is observed. |
| **Fusion: `vcmp` + `vselect`** | SSE compare followed by packed mask emulation | 4-16 | 4-48 | SSE2 has no native variable blend primitive. |
| **Fusion: `vtail.mask` + scalar/SSE tail** | Generate mask and execute masked lane loop | 8-64 | 8-192 | No native fault-safe SSE2 packed tail load/store. |
| **Fusion: `vmul` + `vadd`/`vsub`** | Do not fuse across separate KBC instructions | 0 | 0 | The spec forbids implicit contraction; fuse only explicit `vfma`/`fma`. |
| **Fusion: `br.cond` + scalar trap/select** | `cmp/test` + `jcc`/`setcc`/`cmovcc` | 2-3 | 2-8 | Keep cold trap stubs separate. |
