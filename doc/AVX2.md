# KBC to AVX2 Mapping

The mapping table describes x86-64-v3-capable implementations (AVX2, FMA3, F16C, BMI1/2, LZCNT, MOVBE, POPCNT, SSE4.1/SSE4.2, and OS-enabled YMM state). The generated AOT program's baseline compilation flags are AVX2/FMA3/F16C; specialized BMI2 and SSE4.2 instructions are guarded by runtime CPUID dispatch. BMI2 PEXT/PDEP are used only on Intel CPUs and AMD family 19h or newer (Zen 3+); older AMD CPUs use the software fallback. AVX-512 is optional and is not required by any mapping in this table.

The table is a lowering specification, not a claim that every row is implemented.
The initial `kbc aot` C backend lowers scalar integer control flow, arithmetic,
division/remainder, bit counts, extensions, loads/stores, bitcasts, rotates,
byte swaps, overflow operations, and address calculations, including the
always-enabled i32 selectors. Its scalar
floating-point lowering covers `f32`/`f64` arithmetic, explicit FMA, square
root, sign operations, min/max, comparisons, rounding, and integer/float
conversions, including GPR-held f32 forms implemented by bit-moving between
64-bit GPRs and host `float` values. GPR f32 results are emitted as
zero-extended 32-bit bit patterns. It also emits direct C for direct calls, branch tables, traps,
prefetch hints, and pause; indirect and tail calls are not yet lowered. The
vector backend lowers all allocated vector opcodes, using AVX2 intrinsics for
native operations and scalar C fallbacks where the mapping requires more
complex lane handling. The `cpu_instruction_conformance` program compiles and
runs a representative encoding of each scalar/FP/vector opcode; it does not
exhaust all types, flags, or edge cases. Other unsupported opcodes are rejected
during generation rather than interpreted or silently approximated.
V128 aliases use the low 128 bits of the same `vr` register and clear the
upper half of vector results. The generated AOT path uses AVX2 intrinsics over
the full vector where lane-independent behavior permits it, and scalar
width-limited paths for operations such as reverse, reduction, and narrowing.
It currently requires an entry function with no arguments and one GPR-class
result (an integer or `f32.gpr` bit pattern). It lowers TLS and local-tag exception handling, but rejects imports,
relocations, and imported exception tags.
The generated program must be compiled for AVX2, FMA3, and F16C (for example,
with GCC's `-mavx2 -mfma -mf16c`) and run on an x86-64 machine supporting them.
AVX-512 dispatch is not implemented yet. Floating-point AOT output uses C
math-library functions and must be linked accordingly (for GCC, add `-lm`).

| KBC instruction | AVX2 mapping | Count | Cycles (est.) | Notes |
|---|---|---|---|---|
| `nop` | Remove or emit `nop` | 0 | 0 | No architectural effect. |
| `trap` | `ud2` | 1 | 1-3 | Pass the KBC trap code to the host trap handler. |
| `jmp` | `jmp rel32` | 1 | 1-5 | PC-relative x86 branch. |
| `br.cond` | `cmp` + `jcc` | 2 | 1-5 | Use signed/unsigned `jcc` according to `cond4`; AVX2 is not used. |
| `br.z` | `test` + `je` | 2 | 2-6 | Zero check in a GPR. |
| `br.nz` | `test` + `jne` | 2 | 2-6 | Non-zero check in a GPR. |
| `br.fcond` | `ucomiss`/`ucomisd` + `jcc` | 2 | 1-5 | Quiet compare semantics require the full NaN/condition mapping. |
| `call` | Direct `call rel32` | 1 | 5-30 | Internal fastcall; establish 32-byte stack alignment. |
| `call.ind` | `call r/m64` | 1 | 5-30 | Load or retain the typed function pointer in a GPR. |
| `call.ffi` | ABI adapter + `call r/m64` | 2-4 | 5-30 | Translate fastcall registers and shadow space according to the host C ABI. |
| `ret` | `ret` | 1-4 | 2-12 | Restore callee-saved GPR/YMM state and the stack frame. |
| `set.cond` | `cmp` + `setcc r/m8` + zero extension | 2 | 2-6 | AVX2-independent; unsigned predicates use unsigned conditions. |
| `select` | `test` + `cmovcc r64,r64` | 2 | 2-6 | Alternative: two GPR loads plus `cmovcc`. |
| `br.table` | Bounds check + scaled jump-table load/branch | 3-5 | 3-15 | Check bounds before the indirect branch. |
| `call.tail` | Restore frame + `jmp rel32` | 2-4 | 2-8 | Preserve or remap arguments before the jump. |
| `call.ind.tail` | Restore frame + `jmp r/m64` | 2-4 | 2-8 | Preserve or remap arguments before the jump. |
| `mov` | `mov r64,r64` | 1 | 1-3 | GPR move; remove if destination aliases source. |
| `addi` | `add r64, imm32` or `lea r64,[r64+imm]` | 1 | 1-3 | Use a sign-extended 32-bit immediate; for a zero immediate emit no instruction. |
| `add` | `add r64,r64` | 1 | 1-3 | Two's-complement wrapping. |
| `sub` | `sub r64,r64` | 1 | 1-3 | Two's-complement wrapping. |
| `mul` | `imul r64,r64` | 1 | 3-8 | Low 64 bits only. |
| `mulh.s` | `imul r64` + `rdx` | 2 | 3-8 | Signed high 64 bits; `imul r/m64` writes the 128-bit product to `rdx:rax`. |
| `mulh.u` | `mul r64` + `rdx` | 2 | 3-8 | Unsigned high 64 bits; `mul r/m64` writes `rdx:rax`. BMI2 `mulx` is an optional faster mapping. |
| `div.s` | Signed division setup + `idiv r64` | 3-5 | 15-40 | Test divisor zero and `INT64_MIN/-1`; emit `ud2` or the host trap path on fault. |
| `div.u` | Zero `rdx` + `div r64` | 3-4 | 15-40 | Test divisor zero; emit `ud2` or the host trap path on fault. |
| `rem.s` | Signed division setup + `idiv r64` | 3-5 | 15-40 | Remainder is returned in `rdx`; preserve special-case traps. |
| `rem.u` | Zero `rdx` + `div r64` | 3-4 | 15-40 | Remainder is returned in `rdx`; reject divisor zero. |
| `and` | `and r64,r64` | 1 | 1-3 | Bitwise AND. |
| `or` | `or r64,r64` | 1 | 1-3 | Bitwise OR. |
| `xor` | `xor r64,r64` | 1 | 1-3 | Bitwise XOR. |
| `not` | `not r64` | 1 | 1-3 | Bitwise complement. |
| `shl` | `shl r64,cl` or immediate form | 1 | 1-3 | Mask counts with 63 in the emitter. |
| `shr.u` | `shr r64,cl` or immediate form | 1 | 1-3 | Logical right shift. |
| `shr.s` | `sar r64,cl` or immediate form | 1 | 1-3 | Arithmetic right shift. |
| `shli` | `shl r64,imm5` | 1 | 1-3 | Immediate must be encoded as `(imm12 & 63)`. |
| `shri` | `shr`/`sar r64,imm5` | 1-2 | 2-6 | Logical or arithmetic according to `type4`. |
| `andi` / `ori` / `xori` | `and`/`or`/`xor r64,imm32` | 1 | 1-3 | Materialize a wider constant in a GPR if sign extension of `imm12` does not fit an encoding. |
| `clz` | `lzcnt r64,r64` | 1 | 1-3 | LZCNT is guaranteed by the assumed x86-64-v3 baseline. |
| `ctz` | `tzcnt r64,r64` | 1 | 1-3 | TZCNT is part of BMI1 and is guaranteed by the assumed baseline. |
| `popcnt` | `popcnt r64,r64` | 1 | 1-3 | POPCNT is guaranteed by the assumed x86-64-v3 baseline. |
| `pext` / `pdep` (`0x7B`/`0x7C`) | BMI2 `pext`/`pdep` on Intel or AMD Zen 3+; otherwise 4-bit table emulation | 1-16 | 1-64 | Runtime dispatch checks BMI2 and the CPU vendor/family because pre-Zen-3 AMD implementations are slow. |
| `crc32c` (`0x7D`) | SSE4.2 `crc32` intrinsic; reflected software fallback otherwise | 1-8 | 1-64 | Runtime dispatch preserves the same raw accumulator semantics on CPUs without SSE4.2. |
| `sext` | `movsxb`/`movsxw`/`movsxd r64,r/m` | 1 | 1-3 | Source width is selected by `type4`. |
| `zext` | `movzxb`/`movzxw`/`mov r32,r32` | 1 | 1-3 | The 32-bit `mov` zeroes the upper 64 bits. |
| `bitcast.g2v` | `vmovq xmm/ymm, r64` | 1-2 | 2-6 | `vmovq` plus lane replication according to `type4`; zero/clear untouched lanes if required. |
| `bitcast.v2g` | `vmovq r64,xmm/ymm` | 1 | 1-3 | Read only the low 64-bit lane. |
| `ld` | Scalar width-specific `mov`/sign-zero extension | 1 | 1-3 | i8/i16 sign or zero extend to r64; i32 zero extends; i64 loads 64 bits. |
| `st` | `mov r/m8/r/m16/r/m32/r/m64,r64` | 1 | 1-3 | Store the low source width only. |
| `ld.const` | `mov r64,[rip+offset]` or `movabs r64,imm64` | 1-2 | 2-6 | Prefer a literal pool entry for multi-register or repeated constants. |
| `lea` | `lea r64,[ra+imm32]` | 1 | 1-3 | Address result, with wrapping integer semantics if used as arithmetic. |
| `vload` / `vload.v128` | `vmovdqu ymm/xmm,[mem]` | 1 | 3-8 | V256 reads 32 bytes; V128 reads 16 and zeroes the upper half. |
| `vload.a` / `vload.a.v128` | `vmovdqa ymm/xmm,[mem]` | 1 | 3-8 | Requires 32-byte alignment for V256, 16-byte alignment for V128. |
| `vstore` / `vstore.v128` | `vmovdqu [mem],ymm/xmm` | 1 | 3-8 | V256 writes 32 bytes; V128 writes 16. |
| `vstore.a` / `vstore.a.v128` | `vmovdqa [mem],ymm/xmm` | 1 | 3-8 | Requires 32-byte alignment for V256, 16-byte alignment for V128. |
| `vload.const` / `vload.const.v128` | `vmovdqa/vmovdqu ymm/xmm,[rip+pool]` | 1 | 3-8 | V256 constants use 32-byte alignment; V128 constants use 16-byte alignment. |
| `vload.masked` / `.v128` | `vpmaskmovd`/`q` or `vmaskmovps`/`pd` | 1-32 | 3-128 | AOT uses a checked scalar loop; it visits only the selected width's lanes and never reads inactive lanes. |
| `vstore.masked` / `.v128` | `vpmaskmovd`/`q` or `vmaskmovps`/`pd` | 1-32 | 3-128 | AOT uses a checked scalar loop; inactive lanes are skipped. See `doc/x86/vstore-masked.md`. |
| `atomic.load` | Plain `mov` or `lock` form as ordered | 1-2 | 2-6 | Relaxed/acquire use plain aligned `mov`; seq-cst load may use plain load plus ordering barriers. |
| `atomic.store` | Plain `mov`, `xchg`, or `mov+mfence` | 1-3 | 10-40 | Preserve C11 ordering: seq-cst store use `lock xchg` or an approved barrier sequence. |
| `atomic.cas` | `lock cmpxchg r/m,w` | 1-2 | 2-20 | Width and failure ordering are encoded in flags; natural alignment is required. |
| `atomic.rmw` | `lock xadd`/`lock xchg`/`lock and/or/xor` | 1-4 | 10-40 | Use direct locked instructions; `lock cmpxchg` can be a portable CAS implementation where a direct form is not convenient. |
| `atomic.fence` | `lfence`/`sfence`/`mfence` or barrier-free acquire/release lowering | 0-1 | 2-20 | Emit only the barrier required by the selected C11 ordering. |
| `fadd` | `vaddss`/`vaddsd xmm,xmm,xmm` | 1 | 1-3 | Scalar FP, RNE, with subnormals preserved unless FTZ is explicitly permitted. |
| `fsub` | `vsubss`/`vsubsd xmm,xmm,xmm` | 1 | 1-3 | Scalar FP. |
| `fmul` | `vmulss`/`vmulsd xmm,xmm,xmm` | 1 | 1-3 | No implicit contraction. |
| `fdiv` | `vdivss`/`vdivsd xmm,xmm,xmm` | 1 | 1-3 | IEEE-754 scalar divide. |
| `fma` | `vfmadd213/132/231ss/sd` | 1-2 | 2-6 | FMA3 is guaranteed by the assumed baseline; choose the alias form matching `rd`. |
| `fsqrt` | `vsqrtss`/`vsqrtsd xmm,xmm,xmm` | 1 | 4-12 | Native scalar square root. |
| `fabs` / `fneg` | `vandps`/`vandpd` + sign mask or `vxorps`/`vxorpd` | 1 | 1-3 | fabs clears the sign bit; fneg toggles it. |
| `fcopysign` | Sign-mask and `vand/or` sequence | 2-4 | 3-12 | Combine magnitude of `ra` with sign of `rb`. |
| `fmin` | AVX128 compare + blend or AVX2 bit sequence | 3-6 | 3-18 | x86 `minss/minps` is ternary, not IEEE `minNum`; implement NaN and signed-zero semantics explicitly. |
| `fmax` | AVX128 compare + blend or AVX2 bit sequence | 3-6 | 3-18 | Implement IEEE `maxNum`, including NaN and signed-zero semantics. |
| `fround` | `roundss`/`roundsd` | 1 | 1-3 | SSE4.1 provides the native scalar rounding instructions. |
| `fset.cond` | `vucomiss`/`vucomisd` + `setcc` | 2 | 2-6 | Implement quiet NaN behavior exactly, especially `ne`. |
| `fselect` | GPR test + `vblend`/GPR `cmov` approach | 2-3 | 2-8 | Scalar result may use `test`+`cmov` after bit moving, or 128-bit `vblend` with a broadcast mask. |
| `cvt.i2f` | `vcvtsi2ss/sd` or `vcvtdq2ps` for vector widths | 1-3 | 2-9 | Use signed/unsigned GPR handling as required. |
| `cvt.f2i.sat` | Conversion + clamp/NaN fixup | 2-6 | 2-18 | AVX conversion does not necessarily saturate or map NaN to zero; emit explicit range and NaN handling. |
| `cvt.f2f` | `vcvtss2sd`/`vcvtsd2ss` or `vcvtps2pd`/`vcvtpd2ps` | 1 | 1-3 | Preserve RNE and subnormal behavior. |
| `prefetch` | `prefetcht0`/`prefetcht1`/`prefetcht2`/`prefetchnta` | 0-1 | 1-3 | Hint only; no result or fault semantics is required. |
| `bswap` | `bswap r32/r64` | 1 | 1-3 | Width and sign are irrelevant to the reversed bit pattern. |
| `rol` | `rol r64,cl` or immediate form | 1-2 | 2-6 | Count is masked by 63. |
| `ror` | `ror r64,cl` or immediate form | 1-2 | 2-6 | Count is masked by 63. |
| `vmov` | `vmovdqa` or `vmovaps`/`vmovups` | 1-2 | 3-8 | Register copy; integer or FP representation is irrelevant. |
| `vadd` | Integer: `vpaddb/w/d/q`; FP: `vaddps/pd` | 1-4 | 2-12 | Select lane width and signedness-independent integer instruction. |
| `vsub` | Integer: `vpsubb/w/d/q`; FP: `vsubps/pd` | 1-4 | 2-12 | Select lane width. |
| `vmul` | i16 `vpmullw`; i32 `vpmulld`; f32 `vmulps`; f64 `vmulpd`; i8/i64 sequences | 2-16 | 2-48 | i8 widens to i16 and repacks; i64 uses unsigned 32x32 products plus shifts/adds through `vr15`. |
| `vextmul` | `vpmovsxbw`/`vpmovzxbw`, `vpmovsxwd`/`vpmovzxwd`, or `vpmovsxdq`/`vpmovzxdq`, followed by `vpmullw`, `vpmulld`, or `vpmuldq`/`vpmuludq` | 3 | 3-9 | Signed/unsigned low/high input half. AVX2 widens both operands then multiplies; V128 uses XMM operations and clears the KBC upper half. |
| `vq15mulr.sat.i16` | `vpmulhrsw` (`pmulhrsw` for V128) plus compare/blend fixup | 5 | 5-15 | The multiply rounds correctly; explicitly replace `-32768 * -32768` with `32767` for Q15 saturation. |
| `vdot2.i16.s` | `vpmaddwd` (`pmaddwd` for V128) | 1 | 1-3 | Pairwise signed i16 products sum into wrapping i32 lanes, including the `INT32_MIN` overflow case. |
| `vextadd.pair` | i8: `vpmaddubsw` (+ signed bias fixup); i16: `vpmaddwd` (+ unsigned bias fixup) | 1-4 | 1-12 | Signed/unsigned pairwise widening add. Adjust biases after the packed dot to recover exact unsigned sums. |
| `vfdiv` | `vdivps`/`vdivpd` | 1 | 1-3 | Four or eight lanes according to type. |
| `vfma` | `vfmadd213/132/231ps/pd` | 1-6 | 1-18 | FMA3 is required; alias-aware 213/132/231 avoids copies. |
| `vfsqrt` | `vsqrtps`/`vsqrtpd` | 1 | 4-12 | Native lane-wise square root. |
| `vabs` / `vneg` | Integer sign masks or FP sign-mask/XOR sequences | 1 | 1-3 | Integer abs may require sign mask and `vpadd`/`vpsub`; f32/f64 toggle or clear sign bits. |
| `vand` / `vor` / `vxor` / `vnot` | `vpand`/`vpandn`/`vpor`/`vpxor` | 1 | 1-3 | `vnot` can be `vpandn` with an all-ones operand or `vpxor` with `-1`. |
| `vmin` | Integer: `vpmin[b/w/d]` signed/unsigned forms; i64 `vpcmpgtq` + `vpblendvb`; FP `vminps/pd` + fixups | 2-12 | 2-36 | AVX2 pmin/d variants require SSE4.1 for integer signed/unsigned widths; unsigned i64 compares bias both operands by the sign bit. FP fixups preserve `minNum` NaN and signed-zero behavior. |
| `vmax` | Integer: `vpmax[b/w/d]` signed/unsigned forms; i64 `vpcmpgtq` + `vpblendvb`; FP `vmaxps/pd` + fixups | 2-12 | 2-36 | AVX2 pmax/d variants require SSE4.1 for integer signed/unsigned widths; unsigned i64 compares bias both operands by the sign bit. FP fixups preserve `maxNum` NaN and signed-zero behavior. |
| `vfround` | `roundps/pd` | 1 | 1-3 | SSE4.1 provides the native vector rounding instructions. |
| `vshift.gpr` | i8 mask+shift/sequence; i16 native; i32/i64 native | 2-12 | 2-36 | Mask uniform count by `SEW-1`; i64 arithmetic right uses sign emulation. |
| `vshift.vr` | i32 `vpsllvd/vpsrlvd/vpsravd`; i64 logical `vpsllvq/vpsrlvq`, arithmetic `vpsrlvq` + sign-fill | 2-8 | 2-24 | Per-lane variable shifts are valid only for i32/i64; i64 arithmetic right uses an AVX2 logical shift plus a sign mask. |
| `vcmp` | Integer signed/unsigned compare -> mask YMM; FP `vcmpps/pd` (+ `vpand/vpor/vpxor` via `vr15` if combining) | 2-9 | 2-27 | AVX2 mask representation has lane sign MSBs set/clear; `flags8[5:4]` combines into `vr14` without GPR spills. |
| `vtail.mask` | Bit-mask YMM construction or LUT | 2-32 | 2-96 | Construct lane-width sign MSBs for 32/64-bit lanes; i8/i16 use a scalar tail loop or a 128-bit mask sequence. |
| `vmask.op` | `not`: `vpcmpeqd`+`vpxor`; GPR `and/or/xor/from_gpr`: expand `rb` via LUT/shift+`vpand/vpor/vpxor` | 2-8 | 2-24 | Expands packed GPR bitmask `rb` to canonical YMM MSB mask before combining with `vr14`. |
| `vmask.test` | Extract/pack YMM sign MSBs into GPR | 3-8 | 3-24 | `any/all` use YMM test instructions; `to_gpr` requires canonical lane-index bit assembly. |
| `vselect` | `vblendvps/pd` or `vpblendvb`/integer blend | 1-4 | 2-12 | Use MSBs of `vr14` as lane masks. |
| `vbroadcast` | GPR: `vpbroadcastb/w/d/q`, `vbroadcastss/sd`; VR lane: `vpbroadcast*` plus permutation | 2-8 | 2-24 | GPR broadcast variants require AVX2 scalar-broadcast instructions. Lane extraction may use `vpshuf*`/`vperm*`. |
| `vextract` | GPR: `vextracti/f128`, `pextr*`, or `vmovq`; VR: insert low lane | 1-4 | 2-12 | Use AVX2 extraction plus lane-specific shifts or scalar `vmov`. |
| `vinsert` | `vpinsrb/w/d/q`/broadcast + insert or `vinserti128` split | 2-6 | 2-18 | SSE4.1 `pinsr*` may be required for byte/word/dword; fall back to mask + lane blend. |
| `vzip` | 128-bit `vpunpck*` within halves | 2-8 | 2-24 | AVX2 performs the operation independently in each 128-bit lane. Emit `vperm2i128`/`vpermq` only for full-256-bit interleaving. |
| `vunzip` | `vpshufb` + `vpor` per 128-bit half | 2 | 2-6 | Masks select even/odd lanes from each source into the two output segments. |
| `vreverse` | i8/i16 `vpshufb` + `vperm2i128`; i32/i64 `vperm*` | 1-2 | 1-6 | Byte/word reversal is local to each 128-bit half, followed by a half swap. |
| `vpermute` | i32 `vpermd`/`vpermps`; i64 `vpermq` | 4-16 | 4-48 | Both need AVX2; validate indices and out-of-range behavior in the lowering. |
| `vshuffle128.b` | `vpshufb` within 128-bit halves | 2-4 | 3-12 | AVX2 128-bit lane behavior; explicit zero fill for indices outside the strict range. |
| `vreduce` | Integer: AVX2 permute/shuffle tree + packed op; FP: scalar fold | 2-10 | 3-30 | Integer reductions preserve lane-width wrapping and signedness; FP keeps the scalar fold for exact rounding order and `minNum`/`maxNum` semantics. |
| `vcvt.i2f` | i32: `vcvtdq2ps`; u32: split16 + convert/scale/add; i64/u64→f64: split32 + convert/scale/add | 2-14 | 2-42 | Split conversions preserve single-rounding behavior; exact unsigned conversions need sign corrections. |
| `vcvt.f2i.sat` | f32→i32/u32: `vcvttps2dq` + clamps; f64→i64/u64: split32 + convert/reassemble | 2-24 | 2-72 | Clamp signed/unsigned boundaries and map NaNs to zero after conversion. |
| `vcvt.widen` | i8→i16: `vpmovsxbw/vpmovzxbw`; i16→i32; i32→i64; f32→f64; `f16→f32` (`vcvtph2ps` F16C); `bf16→f32` (`vpmovzxwd`+`vpslld 16`) | 1-8 | 2-24 | Low/high half. |
| `vcvt.narrow` | `vpackss*/vpackus*` for integers; `vcvtpd2ps`/pair packing for FP; `f32→f16` (`vcvtps2ph` F16C); `f32→bf16` (AVX2 RNE) | 2-10 | 2-30 | Integer saturation is selected by signedness; FP uses RNE. |
| `vavg` | u8 `vpavgb`; u16 `vpavgw`; i32/i64 bitwise average sequences | 2-16 | 2-48 | Signed i8/i16 retain scalar handling; wide integer averages avoid overflow using xor/and, shifts, and a rounding correction. |
| `vpopcnt` (`0x6F`) | `vpshufb` nibble lookup, byte counts, then pairwise widening sums | 4-10 | 4-30 | AVX2 has no packed population-count instruction; implementation preserves per-lane counts for 8/16/32/64-bit integer lanes. |
| `ld.idx` | `lea r, [base+index*scale]` + `mov` | 2 | 2-6 | Scale is exactly 1/2/4/8; load is unaligned-safe. |
| `st.idx` | `lea r, [base+index*scale]` + `mov [mem],source` | 2 | 2-6 | Scale is exactly 1/2/4/8; store is unaligned-safe. |
| `lea.global` | Address pool/TLS or `mov r64,rip-relative` | 1-2 | 2-6 | Load-time relocation patches the global address. |
| `lea.func` | Relocation-backed function-pointer materialization | 1-2 | 2-6 | Emit or load the trampoline/address selected by the host linker. |
| `tls.addr` | Thread-local model-specific TLS load | 1-4 | 2-12 | ELF `gs:`, Mach-O TLV, or PE TLS callback; a backend-specific relocation is required. |
| `alu.ovf` | `add/sub/mul` + `seto`/`setc` | 2-5 | 2-15 | Add/sub/signed-multiply overflow flag maps to GPR `rc`; `rd != rc` is required. |
| `trap.cond` | `cmp` + `jcc` + `ud2` cold stub | 2-3 | 1-3 | The trap code remains imm12; trap branch is cold in hot loops. |
| `eh.throw` | Side-table unwinder or pending-exception slot | 2-8 | 5-30 | Always-enabled KBC exception handling; no native exception instruction is implied. |
| `eh.throw.ref` | Side-table unwind plus opaque `exnref` check | 2-8 | 5-30 | Null reference traps and is not catchable. |
| `eh.drop` | Host/runtime reference release | 1-4 | 2-12 | Null handle is a no-op. |
| `pause` | `pause` | 1 | 1-3 | Spin-loop hint only; no observable synchronization. |
| `vgather` (`0x6D`) | `vpgatherdd/qq`, `vgatherdps/qpd` (copy `vr14`→`vr15` if masked) | 2-8 | 6-32 | Always-enabled KBC operation; AOT retains a checked scalar loop because signed-i32 AVX2 gather was 29/30 paired wins and was reverted. |
| `vdot4` (`0x6E`) | AVX-VNNI/INT8 `vpdpb{ss,uu,us}d[s]`; AVX2 fallback: widening `vpmovsxbw`/`vpmovzxbw` + `vpmaddwd` + `vpaddd` | 1-14 | 3-42 | Exact 32-bit sum; do not use raw `vpmaddubsw` when `-128 × -128` saturation can occur. |
| `0x7E-0x7F` | Illegal | 0 | 0 | These are the remaining reserved core opcode slots and must be rejected by the verifier. |
| `0xAC-0xB2`, `0xCC-0xEF` | V128 aliases | 1-16 | 1-48 | These reserved-bank aliases select 16 logical bytes without changing base opcode meanings. |
| Unallocated opcode ranges | Illegal | 0 | 0 | Reject unassigned encodings; host CPU feature detection only selects lowerings for allocated instructions. |
| `0xFE` / `0xFF` | Illegal in v1.0 | 0 | 0 | Reserved escape encodings; do not emit in v1.0. |
| **AVX-512 optional: `vload.masked` / `vstore.masked`** | AVX-512BW/F/D/Q masked loads and stores | 1-8 | 1-24 | Accelerates 8/16/32/64-bit masked memory operations; not required for the AVX2 lowering. |
| **AVX-512 optional: `vload` / `vstore`** | 256-bit EVEX `vmovdqa32/64`/`vmovdqu*` | 1-8 | 3-32 | Retains KBC 256-bit width; wider ZMM registers are not used unless a separate optimization pass elects to combine KBC vectors. |
| **AVX-512 optional: `vmul` (`i64`)** | `vpmullq` | 1-8 | 1-24 | Removes the AVX2 unsigned-32x32 plus shifts/add emulation sequence. |
| **AVX-512 optional: `vshift.gpr` / `vshift.vr` (`i64`, arithmetic)** | `vpsraq` or EVEX variable shifts | 1-8 | 1-24 | Removes AVX2 sign-extension/emulation sequences. |
| **AVX-512 optional: `vmask.test` / `vselect`** | Native mask (`k`) registers plus masked/merge instructions | 1-8 | 1-24 | One-bit lane masks may replace YMM sign-MSB masks, but must be converted back to the opaque `vr14` contract. |
| **AVX-512 gather acceleration** | `vgatherdps/pd/qps/qd` / masked gather variants | 1-8 | 3-32 | Used only when the required gather subset is detected; scalar lowering remains valid. |
| **Fusion: `vload` + lane arithmetic** | Memory operand on `vaddps/pd`/`vpadd*`/`vmul*` | 1-6 | 1-18 | Fuse only when no alias, trap, or load-order dependency intervenes. |
| **Fusion: `vbroadcast` + lane arithmetic** | `vbroadcast*` memory-to-YMM plus memory/register arithmetic | 1-6 | 1-18 | Use when KBC source is a broadcasted constant or scalar loaded at a stable address. |
| **Fusion: `vcmp` + `vselect`** | Compare mask directly to `vblendv*`/`vpblendvb` | 1-6 | 1-18 | Eliminate mask materialization by keeping AVX2 MSB-mask semantics in YMM. |
| **Fusion: `vcmp` + `vmask.test`** | `vtestps/pd`/integer sign test path | 1-6 | 1-18 | Avoid producing a GPR mask unless `to_gpr` is required. |
| **Fusion: `vtail.mask` + `vload.masked`** | Build mask then masked load | 1-6 | 1-18 | Keep as one logical sequence; for i8/i16 use a scalar tail loop. |
| **Fusion: `lea` + `ld`/`st`** | Address SIB in `mov`/`vmov*` memory operand | 1-6 | 1-18 | Fuse when the effective address has base+index*scale+displacement and no separate address result is observed. |
| **Fusion: `fma` candidates** | `vfmadd213/132/231*` | 1-6 | 1-18 | FMA3 is guaranteed; choose the form by aliasing `rd` with `ra`, `rb`, or `rc`, copying once only when no alias exists. |
| **Fusion: `vmul` + `vadd`/`vsub`** | Do not fuse across separate KBC instructions | 1-6 | 1-18 | The spec forbids implicit contraction; fuse only when the bytecode contains an explicit `vfma`/`fma`. |
| **Fusion: `br.cond` + integer/trap sequence** | `cmp/test` + `jcc`/`setcc`/`cmovcc` | 1-6 | 2-8 | The branch itself is the natural AVX2 scalar fuse point; tail and cold-trap stubs remain separate. |

## Measured AOT speedups

The measured column reports the median scalar-to-vector speedup from 15
alternating paired runs of the same generated workload on the local
Zen-2-class host. Case-by-case medians, test details, and scalar-only outcomes
are recorded in [`doc/x86`](x86/README.md).
These measurements use different kernels and a different scalar baseline than
the newer cross-target matrix in [AOT_TARGETS.md](x86/AOT_TARGETS.md), so the
ratios should not be compared directly.

| KBC instruction / case | Measured speedup |
|---|---:|
| `vdot4.s8s8.wrap` | 9.26× |
| `vfma` (f32 + f64 kernel) | 1.13× |
| `vmul.i8` | 2.80× |
| `vmul.i64` | 1.34× |
| `vmin.i64` | 1.73× |
| `vmax.i64` | 1.70× |
| `vmax.u64` | 1.71× |
| `vabs.i64` | 2.47× |
| `vmin.f32` | 2.24× |
| `vmin.f64` | 3.06× |
| `vmax.f32` | 1.66× |
| `vmax.f64` | 2.32× |
| `vshift.vr.sra.i64` | 2.97× |
| `vshift.gpr.sra.i64` | 1.55× |
| `vunzip.i8` | 3.14× |
| `vunzip.i16` | 4.66× |
| `vunzip.i32` | 2.92× |
| `vunzip.i64` | 2.78× |
| `vreverse.i8` | 1.51× |
| `vreverse.i16` | 4.05× |
| `vavg.i32` | 5.36× |
| `vavg.u32` | 4.78× |
| `vavg.i64` | 3.56× |
| `vavg.u64` | 1.63× |
| `vreduce.add.i8` | 2.18× |
| `vreduce.add.i16` | 1.53× |
| `vreduce.add.i32` | 1.07× |
| `vreduce.add.i64` | 1.25× |
| `vreduce.min.i64` | 1.23× |
| `vreduce.xor.i32` | 1.07× |
| `vcvt.i2f.u.f32` | 3.04× |
| `vcvt.i2f.s.f64` | 2.29× |
| `vcvt.i2f.u.f64` | 2.11× |
| `vcvt.f2i.sat.s.f32` | 5.03× |
| `vcvt.f2i.sat.u.f32` | 5.48× |
| `vcvt.f2i.sat.s.f64` | 2.97× |
| `vcvt.f2i.sat.u.f64` | 3.39× |
| `vcvt.widen.bf16` | 2.87× |
| `vcvt.widen.f16` | 5.33× |
| `vcvt.narrow.f16` | 8.21× |
| `vcvt.narrow.bf16` | 5.15× |
| `vcvt.narrow.wrap.i16` | 7.99× |
| `vcvt.narrow.sat.u16` | 7.91× |
| `vcvt.narrow.wrap.i32` | 4.10× |
| `vcvt.narrow.sat.u32` | 4.23× |
| `vcvt.narrow.wrap.i64` | 2.17× |
| `vcvt.narrow.sat.i64` | 2.77× |
| `vcvt.narrow.sat.u64` | 2.15× |
| **Fusion: `and/or/xor` chains** | Schedule as a logical YMM chain | 1-6 | 1-18 | Fuse register allocation and zeroing, but do not combine semantics across `vr14` without proof of mask preservation. |
| **Fusion: `vload.const zero` + arithmetic** | `vpxor`/`vxorpd` zeroing followed by `vp...` | 1-6 | 1-18 | Prefer native YMM zero idioms where the result is permitted; reset exact state where FP signed-zero semantics matter. |
