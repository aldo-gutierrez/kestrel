use std::fmt::Write as _;

use crate::KbcError;
use crate::aot::{sign_extend, unsupported, vector_width};

pub(crate) fn emit_header(output: &mut String, cpu: crate::aot::AotCpu) {
    if cpu == crate::aot::AotCpu::Arm64 {
        output.push_str(include_str!("aot_arm64.h"));
        crate::aot_x86_avx::emit_compatibility_layer(output);
        crate::aot_x86_sse41::emit_compatibility_layer(output);
        crate::aot_x86_sse2::emit_compatibility_layer(output);
        return;
    }
    output.push_str(
        r#"#include <immintrin.h>
#if defined(__GNUC__) || defined(__clang__)
#include <cpuid.h>
#define KBC_TARGET_BMI2 __attribute__((target("bmi2")))
#define KBC_TARGET_SSE42 __attribute__((target("sse4.2")))
#if defined(__x86_64__) || defined(_M_X64)
#define KBC_HAVE_TARGET_INTRINSICS 1
#else
#define KBC_HAVE_TARGET_INTRINSICS 0
#endif
#else
#define KBC_TARGET_BMI2
#define KBC_TARGET_SSE42
#define KBC_HAVE_TARGET_INTRINSICS 0
#endif
#if defined(__i386__) || defined(_M_IX86)
#define kbc_cvtsi64_si128(value) _mm_cvtsi32_si128((int)(uint32_t)(value))
#define kbc_cvtsi128_si64(value) ((uint64_t)(uint32_t)_mm_cvtsi128_si32(value))
#else
#define kbc_cvtsi64_si128(value) _mm_cvtsi64_si128(value)
#define kbc_cvtsi128_si64(value) _mm_cvtsi128_si64(value)
#endif
"#,
    );
    if cpu != crate::aot::AotCpu::Sse2_32 {
        output.push_str(
            r#"#if !defined(__x86_64__) && !defined(_M_X64)
#error "this x86 AOT target requires x86-64"
#endif
"#,
        );
    } else {
        output.push_str(
            r#"#if !defined(__i386__) && !defined(_M_IX86)
#error "the SSE2-32 AOT target requires 32-bit x86"
#endif
"#,
        );
    }
    match cpu {
        crate::aot::AotCpu::Sse2 => {
            output.push_str(
                r#"#if !defined(__SSE2__)
#error "compile generated C with SSE2 enabled (for example, -msse2)"
#endif
#if defined(__SSE3__) || defined(__SSSE3__) || defined(__SSE4_1__) \
        || defined(__SSE4_2__) || defined(__AVX__) || defined(__AVX2__) \
        || defined(__FMA__) || defined(__F16C__) || defined(__POPCNT__) \
        || defined(__LZCNT__) || defined(__SSE4A__) || defined(__BMI__) \
        || defined(__BMI2__)
#error "the SSE2 AOT target must not assume extensions beyond SSE2"
#endif

"#,
            );
            crate::aot_x86_avx::emit_compatibility_layer(output);
            crate::aot_x86_sse41::emit_compatibility_layer(output);
            crate::aot_x86_sse2::emit_compatibility_layer(output);
        }
        crate::aot::AotCpu::Sse2_32 => {
            output.push_str(
                r#"#if !defined(__SSE2__) && (!defined(_M_IX86_FP) || _M_IX86_FP < 2)
#error "compile generated C with 32-bit SSE2 enabled (for example, -m32 -msse2)"
#endif
#if defined(__SSE3__) || defined(__SSSE3__) || defined(__SSE4_1__) \
        || defined(__SSE4_2__) || defined(__AVX__) || defined(__AVX2__) \
        || defined(__FMA__) || defined(__F16C__) || defined(__POPCNT__) \
        || defined(__LZCNT__) || defined(__SSE4A__) || defined(__BMI__) \
        || defined(__BMI2__)
#error "the SSE2-32 AOT target must not assume extensions beyond SSE2"
#endif

"#,
            );
            crate::aot_x86_avx::emit_compatibility_layer(output);
            crate::aot_x86_sse41::emit_compatibility_layer(output);
            crate::aot_x86_sse2::emit_compatibility_layer(output);
        }
        crate::aot::AotCpu::Sse41 => {
            output.push_str(
                r#"#if !defined(__SSE4_1__)
#error "compile generated C with SSE4.1 enabled (for example, -msse4.1)"
#endif
#if defined(__SSE4_2__) || defined(__AVX__) || defined(__AVX2__) || defined(__FMA__) \
        || defined(__F16C__) || defined(__POPCNT__) || defined(__LZCNT__) \
        || defined(__SSE4A__) || defined(__BMI__) || defined(__BMI2__)
#error "the SSE4.1 AOT target must not assume SSE4.2, AVX, POPCNT, LZCNT, SSE4a, BMI, FMA3, or F16C"
#endif

"#,
            );
            crate::aot_x86_avx::emit_compatibility_layer(output);
            crate::aot_x86_sse41::emit_compatibility_layer(output);
        }
        crate::aot::AotCpu::Avx => {
            output.push_str(
                r#"#if !defined(__AVX__)
#error "compile generated C with AVX enabled (for example, -mavx -mno-avx2)"
#endif
#if defined(__AVX2__) || defined(__FMA__) || defined(__F16C__) \
        || defined(__POPCNT__) || defined(__LZCNT__) || defined(__SSE4A__) \
        || defined(__BMI__) || defined(__BMI2__)
#error "the AVX AOT target must not assume AVX2, POPCNT, LZCNT, SSE4a, BMI, FMA3, or F16C"
#endif

"#,
            );
            output.push_str("#define KBC_AVX_TARGET 1\n");
            crate::aot_x86_avx::emit_compatibility_layer(output);
        }
        crate::aot::AotCpu::Avx2 => {
            output.push_str(
                r#"#if !defined(__AVX2__)
#error "compile generated C with AVX2 enabled (for example, -mavx2)"
#endif

"#,
            );
        }
        crate::aot::AotCpu::Auto | crate::aot::AotCpu::Arm64 => unreachable!(),
    }
}

pub(crate) fn emit_runtime_helpers(output: &mut String) {
    output.push_str(
        r#"static inline uint32_t kbc_mask_bits(const uint8_t *vector, unsigned width) {
    const uint32_t bytes = (uint32_t)_mm256_movemask_epi8(
        _mm256_loadu_si256((const __m256i *)(const void *)vector));
    uint32_t lanes = 0;
    for (unsigned lane = 0; lane < 32u / width; ++lane) {
        lanes |= ((bytes >> (lane * width)) & 1u) << lane;
    }
    return lanes;
}

"#,
    );
    output.push_str(
        r#"static uint8_t kbc_pext4[256];
static uint8_t kbc_pdep4[256];
        #if KBC_HAVE_TARGET_INTRINSICS
static bool kbc_use_bmi2;
static bool kbc_use_sse42;
        #endif

static inline void kbc_runtime_init(void) {
    for (unsigned mask = 0; mask < 16u; ++mask) {
        for (unsigned value = 0; value < 16u; ++value) {
            unsigned extracted = 0;
            unsigned deposited = 0;
            unsigned rank = 0;
            for (unsigned bit = 0; bit < 4u; ++bit) {
                if ((mask & (1u << bit)) != 0) {
                    extracted |= ((value >> bit) & 1u) << rank;
                    deposited |= ((value >> rank) & 1u) << bit;
                    ++rank;
                }
            }
            const unsigned index = (mask << 4) | value;
            kbc_pext4[index] = (uint8_t)((rank << 4) | extracted);
            kbc_pdep4[index] = (uint8_t)((rank << 4) | deposited);
        }
    }

#if KBC_HAVE_TARGET_INTRINSICS && !defined(KBC_DISABLE_OPTIONAL_CPU_DISPATCH)
    unsigned int max_leaf = __get_cpuid_max(0, NULL);
    bool intel = false;
    bool amd = false;
    unsigned int family = 0;
    unsigned int eax, ebx, ecx, edx;
    if (__get_cpuid(0, &eax, &ebx, &ecx, &edx)) {
        intel = ebx == 0x756e6547u && edx == 0x49656e69u && ecx == 0x6c65746eu;
        amd = ebx == 0x68747541u && edx == 0x69746e65u && ecx == 0x444d4163u;
    }
    if (max_leaf >= 1u && __get_cpuid(1, &eax, &ebx, &ecx, &edx)) {
        family = (eax >> 8) & 0xFu;
        if (family == 0xFu) {
            family += (eax >> 20) & 0xFFu;
        }
        kbc_use_sse42 = (ecx & (1u << 20)) != 0;
    }
    if (max_leaf >= 7u) {
        __cpuid_count(7, 0, eax, ebx, ecx, edx);
        const bool bmi2 = (ebx & (1u << 8)) != 0;
        kbc_use_bmi2 = bmi2 && (intel || (amd && family >= 0x19u));
    }
#endif
}

static inline uint64_t kbc_pext_soft(uint64_t value, uint64_t mask) {
    uint64_t result = 0;
    unsigned output_bit = 0;
    for (unsigned nibble = 0; nibble < 16u; ++nibble) {
        const unsigned shift = nibble * 4u;
        const unsigned mask_part = (unsigned)((mask >> shift) & 0xFu);
        const unsigned value_part = (unsigned)((value >> shift) & 0xFu);
        const uint8_t packed = kbc_pext4[(mask_part << 4) | value_part];
        result |= (uint64_t)(packed & 0xFu) << output_bit;
        output_bit += packed >> 4;
    }
    return result;
}

static inline uint64_t kbc_pdep_soft(uint64_t value, uint64_t mask) {
    uint64_t result = 0;
    unsigned source_bit = 0;
    for (unsigned nibble = 0; nibble < 16u; ++nibble) {
        const unsigned shift = nibble * 4u;
        const unsigned mask_part = (unsigned)((mask >> shift) & 0xFu);
        const unsigned value_part = (unsigned)((value >> source_bit) & 0xFu);
        const uint8_t packed = kbc_pdep4[(mask_part << 4) | value_part];
        result |= (uint64_t)(packed & 0xFu) << shift;
        source_bit += packed >> 4;
    }
    return result;
}

#if KBC_HAVE_TARGET_INTRINSICS
KBC_TARGET_BMI2 static inline uint64_t kbc_pext_hw(uint64_t value, uint64_t mask) {
    return _pext_u64(value, mask);
}

KBC_TARGET_BMI2 static inline uint64_t kbc_pdep_hw(uint64_t value, uint64_t mask) {
    return _pdep_u64(value, mask);
}

KBC_TARGET_SSE42 static inline uint32_t kbc_crc32c_hw(uint32_t crc, uint64_t data, unsigned width) {
    switch (width) {
        case 1u: return _mm_crc32_u8(crc, (uint8_t)data);
        case 2u: return _mm_crc32_u16(crc, (uint16_t)data);
        case 4u: return _mm_crc32_u32(crc, (uint32_t)data);
        default: return (uint32_t)_mm_crc32_u64(crc, data);
    }
}
#endif

static inline uint64_t kbc_pext(uint64_t value, uint64_t mask) {
#if KBC_HAVE_TARGET_INTRINSICS
    if (kbc_use_bmi2) return kbc_pext_hw(value, mask);
#endif
    return kbc_pext_soft(value, mask);
}

static inline uint64_t kbc_pdep(uint64_t value, uint64_t mask) {
#if KBC_HAVE_TARGET_INTRINSICS
    if (kbc_use_bmi2) return kbc_pdep_hw(value, mask);
#endif
    return kbc_pdep_soft(value, mask);
}

static inline uint32_t kbc_crc32c(uint32_t crc, uint64_t data, unsigned width) {
#if KBC_HAVE_TARGET_INTRINSICS
    if (kbc_use_sse42) return kbc_crc32c_hw(crc, data, width);
#endif
    for (unsigned byte = 0; byte < width; ++byte) {
        crc ^= (uint8_t)data;
        data >>= 8;
        for (unsigned bit = 0; bit < 8u; ++bit) {
            crc = (crc >> 1) ^ (0x82F63B78u & (0u - (crc & 1u)));
        }
    }
    return crc;
}

"#,
    );
}

pub(crate) fn emit_pause(output: &mut String) {
    writeln!(output, "    _mm_pause();").unwrap();
}

pub(crate) fn emit_vector_instruction(
    output: &mut String,
    function_index: usize,
    pc: usize,
    word: u32,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let opcode = (word >> 24) as u8;
    let rd = ((word >> 20) & 0xF) as usize;
    let ra = ((word >> 16) & 0xF) as usize;
    let rb = ((word >> 12) & 0xF) as usize;

    match opcode {
        0x2C..=0x2F => {
            let displacement = sign_extend((word >> 4) & 0xFFF, 12);
            let address = format!("kbc_addr_{pc}");
            writeln!(
                output,
                "    uint64_t {address} = kbc_addr_add(r[{ra}], ({displacement}LL));"
            )
            .unwrap();
            if vector_bytes == 16 {
                let is_load = matches!(opcode, 0x2C | 0x2D);
                if opcode == 0x2D || opcode == 0x2F {
                    writeln!(
                        output,
                        "    if (((uintptr_t){address} & 15u) != 0) kbc_fail(\"aligned v128 access address is not 16-byte aligned\");"
                    )
                    .unwrap();
                }
                writeln!(
                    output,
                    "    {} *kbc_ptr_{pc} = kbc_{}_ptr({address}, 16u);",
                    if is_load { "const uint8_t" } else { "uint8_t" },
                    if is_load { "read" } else { "write" }
                )
                .unwrap();
                if is_load {
                    writeln!(
                        output,
                        "    memcpy(vr[{rd}], kbc_ptr_{pc}, 16u);\n\
                         \x20   memset(vr[{rd}] + 16u, 0, 16u);"
                    )
                    .unwrap();
                } else {
                    writeln!(output, "    memcpy(kbc_ptr_{pc}, vr[{rd}], 16u);").unwrap();
                }
                return Ok(());
            }
            if opcode == 0x2C || opcode == 0x2D {
                if opcode == 0x2D {
                    writeln!(
                        output,
                        "    if (((uintptr_t){address} & 31u) != 0) kbc_fail(\"aligned vector load address is not 32-byte aligned\");"
                    )
                    .unwrap();
                }
                writeln!(
                    output,
                    "    const uint8_t *kbc_ptr_{pc} = kbc_read_ptr({address}, 32);"
                )
                .unwrap();
                let load_intrinsic = if opcode == 0x2D {
                    "_mm256_load_si256"
                } else {
                    "_mm256_loadu_si256"
                };
                writeln!(
                    output,
                    "    _mm256_storeu_si256((__m256i *)(void *)vr[{rd}], {load_intrinsic}((const __m256i *)(const void *)kbc_ptr_{pc}));"
                )
                .unwrap();
            } else {
                if opcode == 0x2F {
                    writeln!(
                        output,
                        "    if (((uintptr_t){address} & 31u) != 0) kbc_fail(\"aligned vector store address is not 32-byte aligned\");"
                    )
                    .unwrap();
                }
                writeln!(
                    output,
                    "    uint8_t *kbc_ptr_{pc} = kbc_write_ptr({address}, 32);"
                )
                .unwrap();
                let store_intrinsic = if opcode == 0x2F {
                    "_mm256_store_si256"
                } else {
                    "_mm256_storeu_si256"
                };
                writeln!(
                    output,
                    "    {store_intrinsic}((__m256i *)(void *)kbc_ptr_{pc}, _mm256_loadu_si256((const __m256i *)(const void *)vr[{rd}]));"
                )
                .unwrap();
            }
        }
        0x4C => emit_vector_copy(output, rd, ra),
        0x4D..=0x50 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            emit_vector_binary(output, pc, opcode, rd, ra, rb, type4)?;
        }
        0x51 => {
            let rc = ((word >> 8) & 0xF) as usize;
            let type4 = ((word >> 4) & 0xF) as u8;
            let flags = (word & 0xF) as u8;
            if !matches!(type4, 8 | 9) || flags & !3 != 0 {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid vector FMA encoding",
                ));
            }
            emit_vector_fma(output, pc, rd, ra, rb, rc, type4, flags)?;
        }
        0x52 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let (load, store, sqrt) = match type4 {
                8 => (
                    format!("_mm256_loadu_ps((const float *)(const void *)vr[{ra}])"),
                    format!("_mm256_storeu_ps((float *)(void *)vr[{rd}], {{}});"),
                    "_mm256_sqrt_ps",
                ),
                9 => (
                    format!("_mm256_loadu_pd((const double *)(const void *)vr[{ra}])"),
                    format!("_mm256_storeu_pd((double *)(void *)vr[{rd}], {{}});"),
                    "_mm256_sqrt_pd",
                ),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid vector sqrt type",
                    ));
                }
            };
            let intrinsic = format!("{sqrt}({load})");
            writeln!(output, "    {}", store.replace("{}", &intrinsic)).unwrap();
        }
        0x53 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let negate = word & 1 != 0;
            emit_vector_sign(output, pc, rd, ra, type4, negate)?;
        }
        0x54 => {
            let expression = match word & 0x3 {
                0 => format!(
                    "_mm256_and_si256(_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]), _mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}]))"
                ),
                1 => format!(
                    "_mm256_or_si256(_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]), _mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}]))"
                ),
                2 => format!(
                    "_mm256_xor_si256(_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]), _mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}]))"
                ),
                3 => format!(
                    "_mm256_xor_si256(_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]), _mm256_set1_epi32(-1))"
                ),
                _ => unreachable!(),
            };
            emit_vector_store(output, rd, expression);
        }
        0x55 | 0x56 => {
            emit_vector_minmax(output, pc, opcode, rd, ra, rb, ((word >> 8) & 0xF) as u8)?;
        }
        0x57 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let mode = (word & 0x3) as u8;
            let (load, store, round) = match type4 {
                8 => (
                    format!("_mm256_loadu_ps((const float *)(const void *)vr[{ra}])"),
                    format!("_mm256_storeu_ps((float *)(void *)vr[{rd}], {{}});"),
                    [
                        "_MM_FROUND_TO_NEG_INF",
                        "_MM_FROUND_TO_POS_INF",
                        "_MM_FROUND_TO_ZERO",
                        "_MM_FROUND_TO_NEAREST_INT",
                    ][mode as usize],
                ),
                9 => (
                    format!("_mm256_loadu_pd((const double *)(const void *)vr[{ra}])"),
                    format!("_mm256_storeu_pd((double *)(void *)vr[{rd}], {{}});"),
                    [
                        "_MM_FROUND_TO_NEG_INF",
                        "_MM_FROUND_TO_POS_INF",
                        "_MM_FROUND_TO_ZERO",
                        "_MM_FROUND_TO_NEAREST_INT",
                    ][mode as usize],
                ),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid vector rounding type",
                    ));
                }
            };
            let intrinsic = if type4 == 8 {
                format!("_mm256_round_ps({load}, {round} | _MM_FROUND_NO_EXC)")
            } else {
                format!("_mm256_round_pd({load}, {round} | _MM_FROUND_NO_EXC)")
            };
            writeln!(output, "    {}", store.replace("{}", &intrinsic)).unwrap();
        }
        0x58 | 0x59 => {
            emit_vector_shift(
                output,
                pc,
                opcode,
                rd,
                ra,
                rb,
                ((word >> 8) & 0xF) as u8,
                (word & 0xFF) as u8,
            )?;
        }
        0x5A => {
            emit_vector_compare(
                output,
                pc,
                ra,
                rb,
                ((word >> 8) & 0xF) as u8,
                (word & 0xFF) as u8,
            )?;
        }
        0x5B => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let width = vector_width(type4)
                .ok_or_else(|| unsupported(function_index, pc, opcode, "invalid tail-mask type"))?;
            let lanes = 32 / width;
            let active_lanes = vector_bytes / width;
            let lanes_expression = format!("{active_lanes}u");
            let (setr, set1) = match width {
                1 => ("_mm256_setr_epi8", "_mm256_set1_epi8"),
                2 => ("_mm256_setr_epi16", "_mm256_set1_epi16"),
                4 => ("_mm256_setr_epi32", "_mm256_set1_epi32"),
                8 => ("_mm256_setr_epi64x", "_mm256_set1_epi64x"),
                _ => unreachable!(),
            };
            let lane_args = (0..lanes)
                .map(|lane| format!("{lane}"))
                .collect::<Vec<_>>()
                .join(", ");
            let index_set = format!("{setr}({lane_args})");
            let count = format!("((r[{ra}] < {lanes_expression}) ? r[{ra}] : {lanes_expression})");
            let count_set = format!("{set1}((long long){count})");
            let compare = match width {
                1 => "_mm256_cmpgt_epi8",
                2 => "_mm256_cmpgt_epi16",
                4 => "_mm256_cmpgt_epi32",
                8 => "_mm256_cmpgt_epi64",
                _ => unreachable!(),
            };
            emit_vector_store(output, 14, format!("{compare}({count_set}, {index_set})"));
        }
        0x5C => emit_vector_mask_operation(
            output,
            pc,
            rb,
            ((word >> 8) & 0xF) as u8,
            (word & 0xFF) as u8,
        )?,
        0x5D => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let width = vector_width(type4)
                .ok_or_else(|| unsupported(function_index, pc, opcode, "invalid mask-test type"))?;
            let mode = (word & 0x3) as u8;
            let lanes = vector_bytes / width;
            let lane_mask = if lanes == 32 {
                u32::MAX
            } else {
                (1u32 << lanes) - 1
            };
            writeln!(
                output,
                "    uint32_t kbc_maskbits_{pc} = kbc_mask_bits(vr[14], {width}u) & 0x{lane_mask:X}u;\n\
                     \x20   r[{rd}] = {};\n",
                match mode {
                    0 => format!("(uint64_t)(kbc_maskbits_{pc} != 0)"),
                    1 => format!(
                        "(uint64_t)(kbc_maskbits_{pc} == 0x{:08X}u)",
                        lane_mask
                    ),
                    2 => format!("(uint64_t)kbc_maskbits_{pc}"),
                    _ => unreachable!(),
                }
            )
            .unwrap();
        }
        0x5E => {
            let mask = "_mm256_loadu_si256((const __m256i *)(const void *)vr[14])";
            let lhs = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}])");
            let rhs = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}])");
            emit_vector_store(
                output,
                rd,
                format!("_mm256_blendv_epi8({rhs}, {lhs}, {mask})"),
            );
        }
        0x5F => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid vector broadcast type")
            })?;
            let lane = (word & 0x1F) as usize;
            if word & 0x80 == 0 {
                emit_broadcast_gpr(output, rd, ra, type4, width);
            } else {
                let lanes = vector_bytes / width;
                if lane >= lanes {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "broadcast lane is out of range",
                    ));
                }
                let value = format!("kbc_vread(vr[{ra}], {lane}u, {width}u)");
                emit_broadcast_value(output, rd, type4, width, value);
            }
        }
        0x60 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid vector extract type")
            })?;
            let lane = (word & 0x1F) as usize;
            if lane >= vector_bytes / width {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "extract lane is out of range",
                ));
            }
            if word & 0x80 == 0 {
                writeln!(
                    output,
                    "    r[{rd}] = kbc_vread(vr[{ra}], {lane}u, {width}u);"
                )
                .unwrap();
            } else {
                let value = format!("kbc_vread(vr[{ra}], {lane}u, {width}u)");
                writeln!(output, "    kbc_vwrite(vr[{rd}], 0u, {width}u, {value});").unwrap();
            }
        }
        0x61 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid vector insert type")
            })?;
            let lane = (word & 0x1F) as usize;
            if lane >= vector_bytes / width {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "insert lane is out of range",
                ));
            }
            let value = if word & 0x80 == 0 {
                format!("r[{rb}]")
            } else {
                format!("kbc_vread(vr[{rb}], 0u, {width}u)")
            };
            writeln!(
                output,
                "    uint64_t kbc_insert_{pc} = {value};\n\
                     \x20   memcpy(vr[{rd}], vr[{ra}], 32u);\n\
                     \x20   kbc_vwrite(vr[{rd}], {lane}u, {width}u, kbc_insert_{pc});"
            )
            .unwrap();
        }
        0x62 | 0x63 => {
            emit_vector_zip(
                output,
                pc,
                opcode,
                rd,
                ra,
                rb,
                ((word >> 8) & 0xF) as u8,
                (word & 0xFF) as u8,
            )?;
        }
        0x64 => emit_vector_reverse(output, pc, rd, ra, ((word >> 8) & 0xF) as u8, vector_bytes)?,
        0x65 => emit_vector_permute(
            output,
            pc,
            rd,
            ra,
            rb,
            ((word >> 8) & 0xF) as u8,
            vector_bytes,
        )?,
        0x66 => {
            let controls = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}])");
            let too_large = format!(
                "_mm256_cmpeq_epi8(_mm256_min_epu8({controls}, _mm256_set1_epi8(16)), _mm256_set1_epi8(16))"
            );
            let safe_controls = format!(
                "_mm256_or_si256({controls}, _mm256_and_si256({too_large}, _mm256_set1_epi8((char)0x80)))"
            );
            let source = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}])");
            emit_vector_store(
                output,
                rd,
                format!("_mm256_shuffle_epi8({source}, {safe_controls})"),
            );
        }
        0x67 => {
            emit_vector_reduce(
                output,
                pc,
                rd,
                ra,
                ((word >> 8) & 0xF) as u8,
                (word & 0xFF) as u8,
                vector_bytes,
            )?;
        }
        0x68 | 0x69 => {
            emit_vector_conversion(
                output,
                pc,
                opcode,
                rd,
                ra,
                ((word >> 8) & 0xF) as u8,
                (word & 0xFF) as u8,
            )?;
        }
        0x6A | 0x6B => {
            emit_vector_widen_narrow(
                output,
                pc,
                opcode,
                rd,
                ra,
                rb,
                ((word >> 8) & 0xF) as u8,
                (word & 0xFF) as u8,
                vector_bytes,
            )?;
        }
        0x80 => {
            emit_vector_extmul(
                output,
                function_index,
                pc,
                rd,
                ra,
                rb,
                ((word >> 8) & 0xF) as u8,
                (word & 0xFF) as u8,
                vector_bytes,
            )?;
        }
        0x82 => {
            emit_vector_q15(output, pc, rd, ra, rb, vector_bytes);
        }
        0x84 => {
            let lhs = emit_vector_load(ra);
            let rhs = emit_vector_load(rb);
            let expression = if vector_bytes == 32 {
                format!("_mm256_madd_epi16({lhs}, {rhs})")
            } else {
                let dot = format!("kbc_dot2_product_{pc}");
                writeln!(
                    output,
                    "    const __m128i {dot} = _mm_madd_epi16(\
                         _mm_loadu_si128((const __m128i *)(const void *)vr[{ra}]),\
                         _mm_loadu_si128((const __m128i *)(const void *)vr[{rb}]));"
                )
                .unwrap();
                format!("_mm256_inserti128_si256(_mm256_setzero_si256(), {dot}, 0)")
            };
            emit_vector_store(output, rd, expression);
        }
        0x86 => {
            emit_vector_extadd_pair(
                output,
                function_index,
                pc,
                rd,
                ra,
                ((word >> 8) & 0xF) as u8,
                vector_bytes,
            )?;
        }
        0x6C => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid vector average type")
            })?;
            if matches!(type4, 1 | 3) {
                let avg = if width == 1 {
                    "_mm256_avg_epu8"
                } else {
                    "_mm256_avg_epu16"
                };
                let lhs = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}])");
                let rhs = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}])");
                emit_vector_store(output, rd, format!("{avg}({lhs}, {rhs})"));
            } else if type4 >= 4 {
                emit_vector_average_avx2(output, pc, rd, ra, rb, type4, width);
            } else {
                emit_vector_average_fallback(output, pc, rd, ra, rb, type4, width);
            }
        }
        0x6D => emit_vector_gather(
            output,
            pc,
            rd,
            ra,
            rb,
            ((word >> 8) & 0xF) as u8,
            (word & 0xFF) as u8,
            vector_bytes,
        )?,
        0x6E => emit_vector_dot4(
            output,
            pc,
            rd,
            ra,
            rb,
            ((word >> 8) & 0xF) as usize,
            (word & 0xFF) as u8,
        )?,
        0x6F => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid vector population-count type",
                )
            })?;
            if type4 > 7 {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid vector population-count type",
                ));
            }
            writeln!(
                output,
                "    const __m256i kbc_popcnt_input_{pc} = {} ;\n\
                 \x20   const __m256i kbc_popcnt_lookup_{pc} = _mm256_setr_epi8(\
                     0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4,\
                     0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4);\n\
                 \x20   const __m256i kbc_popcnt_nibble_mask_{pc} = _mm256_set1_epi8(0x0f);\n\
                 \x20   const __m256i kbc_popcnt_bytes_{pc} = _mm256_add_epi8(\
                     _mm256_shuffle_epi8(kbc_popcnt_lookup_{pc}, _mm256_and_si256(kbc_popcnt_input_{pc}, kbc_popcnt_nibble_mask_{pc})),\
                     _mm256_shuffle_epi8(kbc_popcnt_lookup_{pc}, _mm256_and_si256(_mm256_srli_epi16(kbc_popcnt_input_{pc}, 4), kbc_popcnt_nibble_mask_{pc})));",
                emit_vector_load(ra)
            )
            .unwrap();
            let result = match width {
                1 => format!("kbc_popcnt_bytes_{pc}"),
                2 => format!("_mm256_maddubs_epi16(kbc_popcnt_bytes_{pc}, _mm256_set1_epi8(1))"),
                4 => format!(
                    "_mm256_madd_epi16(_mm256_maddubs_epi16(kbc_popcnt_bytes_{pc}, _mm256_set1_epi8(1)), _mm256_set1_epi16(1))"
                ),
                8 => format!(
                    "_mm256_and_si256(_mm256_add_epi64(kbc_popcnt_dwords_{pc}, _mm256_srli_epi64(kbc_popcnt_dwords_{pc}, 32)), _mm256_set1_epi64x(0xffffffffLL))"
                ),
                _ => unreachable!(),
            };
            if width == 8 {
                writeln!(
                    output,
                    "    const __m256i kbc_popcnt_dwords_{pc} = _mm256_madd_epi16(\
                         _mm256_maddubs_epi16(kbc_popcnt_bytes_{pc}, _mm256_set1_epi8(1)),\
                         _mm256_set1_epi16(1));"
                )
                .unwrap();
            }
            emit_vector_store(output, rd, result);
        }
        _ => unreachable!("non-vector opcode routed to the x86 backend"),
    }
    if vector_bytes == 16 {
        let result_register = match opcode {
            0x2C | 0x2D => Some(rd),
            0x2E | 0x2F | 0x5D => None,
            0x5A..=0x5C => Some(14),
            0x60 if word & 0x80 == 0 => None,
            _ => Some(rd),
        };
        if let Some(register) = result_register {
            writeln!(output, "    memset(vr[{register}] + 16u, 0, 16u);").unwrap();
        }
    }
    Ok(())
}

fn emit_vector_load(reg: usize) -> String {
    format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{reg}])")
}

fn emit_vector_store(output: &mut String, reg: usize, expression: String) {
    writeln!(
        output,
        "    _mm256_storeu_si256((__m256i *)(void *)vr[{reg}], {expression});"
    )
    .unwrap();
}

fn emit_vector_copy(output: &mut String, rd: usize, ra: usize) {
    emit_vector_store(output, rd, emit_vector_load(ra));
}

fn emit_vector_binary(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector binary element type".into()))?;
    if opcode == 0x50 && type4 < 8 {
        return Err(KbcError("invalid vector divide element type".into()));
    }
    if type4 >= 8 {
        let suffix = if type4 == 8 { "ps" } else { "pd" };
        let cast = if type4 == 8 {
            "_mm256_castps_si256"
        } else {
            "_mm256_castpd_si256"
        };
        let operation = match opcode {
            0x4D => "add",
            0x4E => "sub",
            0x4F => "mul",
            0x50 => "div",
            _ => unreachable!(),
        };
        emit_vector_store(
            output,
            rd,
            format!(
                "{cast}(_mm256_{operation}_{suffix}(_mm256_loadu_{suffix}((const {} *)(const void *)vr[{ra}]), _mm256_loadu_{suffix}((const {} *)(const void *)vr[{rb}])))",
                if type4 == 8 { "float" } else { "double" },
                if type4 == 8 { "float" } else { "double" },
            ),
        );
    } else if opcode == 0x4F && width == 1 {
        emit_vector_mul_i8(output, pc, rd, ra, rb, width);
    } else if opcode == 0x4F && width == 8 {
        emit_vector_mul_i64(output, pc, rd, ra, rb, width);
    } else {
        let suffix = match width {
            1 => "epi8",
            2 => "epi16",
            4 => "epi32",
            8 => "epi64",
            _ => unreachable!(),
        };
        let operation = match opcode {
            0x4D => "add",
            0x4E => "sub",
            0x4F => "mullo",
            _ => unreachable!(),
        };
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_{operation}_{suffix}({}, {})",
                emit_vector_load(ra),
                emit_vector_load(rb)
            ),
        );
    }
    Ok(())
}

fn emit_vector_binary_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    width: usize,
    opcode: u8,
) {
    let operation = match opcode {
        0x4D => format!("kbc_a_{pc} + kbc_b_{pc}"),
        0x4E => format!("kbc_a_{pc} - kbc_b_{pc}"),
        0x4F => format!("kbc_a_{pc} * kbc_b_{pc}"),
        _ => unreachable!(),
    };
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_a_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);\n\
             \x20       const uint64_t kbc_b_{pc} = kbc_vread(vr[{rb}], kbc_lane_{pc}, {width}u);\n\
             \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, ({operation}) & kbc_vmask({width}u));\n\
             \x20   }}",
        32 / width
    )
    .unwrap();
}

fn emit_commented_scalar(output: &mut String, scalar: &str) {
    output.push_str("    /* Scalar fallback retained for reference:\n");
    for line in scalar.lines() {
        writeln!(output, "     * {line}").unwrap();
    }
    output.push_str("     */\n");
}

fn emit_vector_mul_i8(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    width: usize,
) {
    let mut scalar = String::new();
    emit_vector_binary_scalar(&mut scalar, pc, rd, ra, rb, width, 0x4F);
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m256i kbc_mul_a_{pc} = {};\n\
         \x20   const __m256i kbc_mul_b_{pc} = {};\n\
         \x20   const __m256i kbc_mul_a_lo16_{pc} = _mm256_cvtepu8_epi16(_mm256_castsi256_si128(kbc_mul_a_{pc}));\n\
         \x20   const __m256i kbc_mul_a_hi16_{pc} = _mm256_cvtepu8_epi16(_mm256_extracti128_si256(kbc_mul_a_{pc}, 1));\n\
         \x20   const __m256i kbc_mul_b_lo16_{pc} = _mm256_cvtepu8_epi16(_mm256_castsi256_si128(kbc_mul_b_{pc}));\n\
         \x20   const __m256i kbc_mul_b_hi16_{pc} = _mm256_cvtepu8_epi16(_mm256_extracti128_si256(kbc_mul_b_{pc}, 1));\n\
         \x20   const __m256i kbc_mul_lo_{pc} = _mm256_and_si256(_mm256_mullo_epi16(kbc_mul_a_lo16_{pc}, kbc_mul_b_lo16_{pc}), _mm256_set1_epi16(0x00ff));\n\
         \x20   const __m256i kbc_mul_hi_{pc} = _mm256_and_si256(_mm256_mullo_epi16(kbc_mul_a_hi16_{pc}, kbc_mul_b_hi16_{pc}), _mm256_set1_epi16(0x00ff));\n\
         \x20   const __m256i kbc_mul_packed_{pc} = _mm256_packus_epi16(kbc_mul_lo_{pc}, kbc_mul_hi_{pc});",
        emit_vector_load(ra),
        emit_vector_load(rb)
    )
    .unwrap();
    emit_vector_store(
        output,
        rd,
        format!("_mm256_permute4x64_epi64(kbc_mul_packed_{pc}, _MM_SHUFFLE(3, 1, 2, 0))"),
    );
}

fn emit_vector_mul_i64(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    width: usize,
) {
    let mut scalar = String::new();
    emit_vector_binary_scalar(&mut scalar, pc, rd, ra, rb, width, 0x4F);
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m256i kbc_mul_a_{pc} = {};\n\
         \x20   const __m256i kbc_mul_b_{pc} = {};\n\
         \x20   const __m256i kbc_mul_a_hi_{pc} = _mm256_srli_epi64(kbc_mul_a_{pc}, 32);\n\
         \x20   const __m256i kbc_mul_b_hi_{pc} = _mm256_srli_epi64(kbc_mul_b_{pc}, 32);\n\
         \x20   const __m256i kbc_mul_low_{pc} = _mm256_mul_epu32(kbc_mul_a_{pc}, kbc_mul_b_{pc});\n\
         \x20   const __m256i kbc_mul_cross_{pc} = _mm256_add_epi64(\n\
         \x20       _mm256_mul_epu32(kbc_mul_a_{pc}, kbc_mul_b_hi_{pc}),\n\
         \x20       _mm256_mul_epu32(kbc_mul_a_hi_{pc}, kbc_mul_b_{pc}));",
        emit_vector_load(ra),
        emit_vector_load(rb)
    )
    .unwrap();
    emit_vector_store(
        output,
        rd,
        format!("_mm256_add_epi64(kbc_mul_low_{pc}, _mm256_slli_epi64(kbc_mul_cross_{pc}, 32))"),
    );
}

fn emit_vector_fma(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    rc: usize,
    type4: u8,
    flags: u8,
) -> Result<(), KbcError> {
    let mut scalar = String::new();
    emit_vector_fma_scalar(&mut scalar, pc, rd, ra, rb, rc, type4, flags);
    output.push_str("    /* Scalar fallback retained for reference:\n");
    for line in scalar.lines() {
        writeln!(output, "     * {line}").unwrap();
    }
    output.push_str("     */\n");

    let (suffix, cast) = if type4 == 8 {
        ("ps", "_mm256_castps_si256")
    } else {
        ("pd", "_mm256_castpd_si256")
    };
    let operation = match flags {
        0 => "fmadd",
        1 => "fmsub",
        2 => "fnmadd",
        3 => "fnmsub",
        _ => return Err(KbcError("invalid vector FMA flags".into())),
    };
    let element_type = if type4 == 8 { "float" } else { "double" };
    emit_vector_store(
        output,
        rd,
        format!(
            "{cast}(_mm256_{operation}_{suffix}(_mm256_loadu_{suffix}((const {element_type} *)(const void *)vr[{ra}]), _mm256_loadu_{suffix}((const {element_type} *)(const void *)vr[{rb}]), _mm256_loadu_{suffix}((const {element_type} *)(const void *)vr[{rc}])))"
        ),
    );
    Ok(())
}

fn emit_vector_fma_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    rc: usize,
    type4: u8,
    flags: u8,
) {
    let width = if type4 == 8 { 4 } else { 8 };
    let (neg_a, neg_c) = match flags {
        0 => ("", ""),
        1 => ("", "-"),
        2 => ("-", ""),
        _ => ("-", "-"),
    };
    let float_type = if type4 == 8 { "float" } else { "double" };
    let bits_type = if type4 == 8 { "uint32_t" } else { "uint64_t" };
    let bits_f = if type4 == 8 {
        "kbc_bits_f32"
    } else {
        "kbc_bits_f64"
    };
    let fma = if type4 == 8 { "fmaf" } else { "fma" };
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
         \x20       const uint64_t kbc_abits_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);\n\
         \x20       const uint64_t kbc_bbits_{pc} = kbc_vread(vr[{rb}], kbc_lane_{pc}, {width}u);\n\
         \x20       const uint64_t kbc_cbits_{pc} = kbc_vread(vr[{rc}], kbc_lane_{pc}, {width}u);\n\
         \x20       const {float_type} kbc_fa_{pc} = {bits_f}(({bits_type})kbc_abits_{pc});\n\
         \x20       const {float_type} kbc_fb_{pc} = {bits_f}(({bits_type})kbc_bbits_{pc});\n\
         \x20       const {float_type} kbc_fc_{pc} = {bits_f}(({bits_type})kbc_cbits_{pc});\n\
         \x20       const {float_type} kbc_fr_{pc} = {fma}({neg_a}kbc_fa_{pc}, kbc_fb_{pc}, {neg_c}kbc_fc_{pc});\n\
         \x20       {bits_type} kbc_fbits_{pc}; memcpy(&kbc_fbits_{pc}, &kbc_fr_{pc}, sizeof(kbc_fbits_{pc}));\n\
         \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_fbits_{pc});\n\
         \x20   }}",
        32 / width
    )
    .unwrap();
}

fn emit_vector_sign(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    negate: bool,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector sign-operation type".into()))?;
    if type4 >= 8 {
        let value = emit_vector_load(ra);
        let sign = if type4 == 8 {
            "_mm256_set1_epi32((int)0x80000000u)"
        } else {
            "_mm256_set1_epi64x((long long)UINT64_C(0x8000000000000000))"
        };
        let expression = if negate {
            format!("_mm256_xor_si256({value}, {sign})")
        } else {
            format!("_mm256_andnot_si256({sign}, {value})")
        };
        emit_vector_store(output, rd, expression);
    } else if negate {
        let suffix = match width {
            1 => "epi8",
            2 => "epi16",
            4 => "epi32",
            8 => "epi64",
            _ => unreachable!(),
        };
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_sub_{suffix}(_mm256_setzero_si256(), {})",
                emit_vector_load(ra)
            ),
        );
    } else if type4 % 2 == 1 {
        emit_vector_copy(output, rd, ra);
    } else if width < 8 {
        let suffix = match width {
            1 => "epi8",
            2 => "epi16",
            4 => "epi32",
            _ => unreachable!(),
        };
        emit_vector_store(
            output,
            rd,
            format!("_mm256_abs_{suffix}({})", emit_vector_load(ra)),
        );
    } else {
        let mut scalar = String::new();
        writeln!(
            &mut scalar,
            "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
                 \x20       const uint64_t kbc_value_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, 8u);\n\
                 \x20       const int64_t kbc_signed_{pc} = kbc_vsign(kbc_value_{pc}, 64u);\n\
                 \x20       const uint64_t kbc_abs_{pc} = kbc_signed_{pc} < 0 ? 0u - kbc_value_{pc} : kbc_value_{pc};\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, 8u, kbc_abs_{pc});\n\
                 \x20   }}",
            32 / width
        )
        .unwrap();
        emit_commented_scalar(output, &scalar);
        let value = emit_vector_load(ra);
        writeln!(
            output,
            "    const __m256i kbc_abs_sign_{pc} = _mm256_cmpgt_epi64(_mm256_setzero_si256(), {value});"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_sub_epi64(_mm256_xor_si256({value}, kbc_abs_sign_{pc}), kbc_abs_sign_{pc})"
            ),
        );
    }
    Ok(())
}

fn emit_vector_minmax(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
) -> Result<(), KbcError> {
    let width = vector_width(type4)
        .ok_or_else(|| KbcError("invalid vector min/max element type".into()))?;
    if type4 < 8 && width < 8 {
        let signed = type4 % 2 == 0;
        let suffix = match (width, signed) {
            (1, true) => "epi8",
            (1, false) => "epu8",
            (2, true) => "epi16",
            (2, false) => "epu16",
            (4, true) => "epi32",
            (4, false) => "epu32",
            _ => unreachable!(),
        };
        let operation = if opcode == 0x55 { "min" } else { "max" };
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_{operation}_{suffix}({}, {})",
                emit_vector_load(ra),
                emit_vector_load(rb)
            ),
        );
    } else if type4 < 8 && width == 8 {
        let signed = type4 % 2 == 0;
        let condition = if signed {
            format!(
                "kbc_vsign(kbc_a_{pc}, 64u) {} kbc_vsign(kbc_b_{pc}, 64u)",
                if opcode == 0x55 { "<=" } else { ">=" }
            )
        } else {
            format!(
                "kbc_a_{pc} {} kbc_b_{pc}",
                if opcode == 0x55 { "<=" } else { ">=" }
            )
        };
        writeln!(
            output,
            "    /* Scalar fallback retained for reference:\n\
             \x20    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < 4u; ++kbc_lane_{pc}) {{\n\
             \x20        const uint64_t kbc_a_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, 8u);\n\
             \x20        const uint64_t kbc_b_{pc} = kbc_vread(vr[{rb}], kbc_lane_{pc}, 8u);\n\
             \x20        kbc_vwrite(vr[{rd}], kbc_lane_{pc}, 8u, ({condition}) ? kbc_a_{pc} : kbc_b_{pc});\n\
             \x20    }}\n\
             \x20    */"
        )
        .unwrap();
        let lhs = format!("kbc_minmax_a_{pc}");
        let rhs = format!("kbc_minmax_b_{pc}");
        writeln!(
            output,
            "    const __m256i {lhs} = {};\n\
             \x20   const __m256i {rhs} = {};",
            emit_vector_load(ra),
            emit_vector_load(rb)
        )
        .unwrap();
        let (compare_lhs, compare_rhs) = if signed {
            (lhs.clone(), rhs.clone())
        } else {
            let sign = "_mm256_set1_epi64x((long long)UINT64_C(0x8000000000000000))";
            (
                format!("_mm256_xor_si256({lhs}, {sign})"),
                format!("_mm256_xor_si256({rhs}, {sign})"),
            )
        };
        let (compare_left, compare_right) = if opcode == 0x55 {
            (compare_lhs, compare_rhs)
        } else {
            (compare_rhs, compare_lhs)
        };
        let comparison = format!("_mm256_cmpgt_epi64({compare_left}, {compare_right})");
        emit_vector_store(
            output,
            rd,
            format!("_mm256_blendv_epi8({lhs}, {rhs}, {comparison})"),
        );
    } else {
        let mut scalar = String::new();
        emit_vector_minmax_scalar(&mut scalar, pc, rd, ra, rb, opcode, type4, width);
        emit_commented_scalar(output, &scalar);
        emit_vector_fp_minmax(output, pc, rd, ra, rb, opcode, type4);
    }
    Ok(())
}

fn emit_vector_minmax_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    opcode: u8,
    type4: u8,
    width: usize,
) {
    let operation = if opcode == 0x55 { "min" } else { "max" };
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_a_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);\n\
             \x20       const uint64_t kbc_b_{pc} = kbc_vread(vr[{rb}], kbc_lane_{pc}, {width}u);",
        32 / width
    )
    .unwrap();
    if type4 == 8 {
        writeln!(
            output,
            "        const float kbc_result_{pc} = kbc_{operation}_f32(kbc_bits_f32((uint32_t)kbc_a_{pc}), kbc_bits_f32((uint32_t)kbc_b_{pc}));\n\
                 \x20       uint32_t kbc_bits_{pc}; memcpy(&kbc_bits_{pc}, &kbc_result_{pc}, sizeof(kbc_bits_{pc}));\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_bits_{pc});"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "        const double kbc_result_{pc} = kbc_{operation}_f64(kbc_bits_f64(kbc_a_{pc}), kbc_bits_f64(kbc_b_{pc}));\n\
                 \x20       uint64_t kbc_bits_{pc}; memcpy(&kbc_bits_{pc}, &kbc_result_{pc}, sizeof(kbc_bits_{pc}));\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_bits_{pc});"
        )
        .unwrap();
    }
    output.push_str("    }\n");
}

fn emit_vector_fp_minmax(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    opcode: u8,
    type4: u8,
) {
    let (suffix, vector_type, scalar_type, cast, zero, predicate) = if type4 == 8 {
        (
            "ps",
            "__m256",
            "float",
            "_mm256_castps_si256",
            "_mm256_setzero_ps()",
            "_CMP_EQ_OQ",
        )
    } else {
        (
            "pd",
            "__m256d",
            "double",
            "_mm256_castpd_si256",
            "_mm256_setzero_pd()",
            "_CMP_EQ_OQ",
        )
    };
    let intrinsic = if opcode == 0x55 { "min" } else { "max" };
    let zero_operation = if opcode == 0x55 { "or" } else { "and" };
    writeln!(
        output,
        "    const {vector_type} kbc_fp_a_{pc} = _mm256_loadu_{suffix}((const {scalar_type} *)(const void *)vr[{ra}]);\n\
         \x20   const {vector_type} kbc_fp_b_{pc} = _mm256_loadu_{suffix}((const {scalar_type} *)(const void *)vr[{rb}]);\n\
         \x20   const {vector_type} kbc_fp_nan_a_{pc} = _mm256_cmp_{suffix}(kbc_fp_a_{pc}, kbc_fp_a_{pc}, _CMP_UNORD_Q);\n\
         \x20   const {vector_type} kbc_fp_nan_b_{pc} = _mm256_cmp_{suffix}(kbc_fp_b_{pc}, kbc_fp_b_{pc}, _CMP_UNORD_Q);\n\
         \x20   const {vector_type} kbc_fp_base_{pc} = _mm256_{intrinsic}_{suffix}(kbc_fp_a_{pc}, kbc_fp_b_{pc});\n\
         \x20   const {vector_type} kbc_fp_one_nan_{pc} = _mm256_blendv_{suffix}(kbc_fp_base_{pc}, kbc_fp_a_{pc}, kbc_fp_nan_b_{pc});\n\
         \x20   const {vector_type} kbc_fp_nan_fixed_{pc} = _mm256_blendv_{suffix}(kbc_fp_one_nan_{pc}, kbc_fp_b_{pc}, kbc_fp_nan_a_{pc});\n\
         \x20   const {vector_type} kbc_fp_zero_mask_{pc} = _mm256_and_{suffix}(\n\
         \x20       _mm256_cmp_{suffix}(kbc_fp_a_{pc}, kbc_fp_b_{pc}, {predicate}),\n\
         \x20       _mm256_cmp_{suffix}(kbc_fp_a_{pc}, {zero}, {predicate}));\n\
         \x20   const __m256i kbc_fp_zero_bits_{pc} = _mm256_{zero_operation}_si256(\n\
         \x20       {cast}(kbc_fp_a_{pc}), {cast}(kbc_fp_b_{pc}));\n\
         \x20   const {vector_type} kbc_fp_zero_result_{pc} = _mm256_castsi256_{suffix}(kbc_fp_zero_bits_{pc});\n\
         \x20   const {vector_type} kbc_fp_result_{pc} = _mm256_blendv_{suffix}(kbc_fp_nan_fixed_{pc}, kbc_fp_zero_result_{pc}, kbc_fp_zero_mask_{pc});",
    )
    .unwrap();
    emit_vector_store(output, rd, format!("{cast}(kbc_fp_result_{pc})"));
}

fn emit_vector_shift(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    operation: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector shift element type".into()))?;
    let arithmetic = operation == 2;
    let left = operation == 0;
    if opcode == 0x58 && width == 8 && arithmetic {
        let mut scalar = String::new();
        emit_vector_shift_scalar(&mut scalar, pc, opcode, rd, ra, rb, width, left, arithmetic);
        emit_commented_scalar(output, &scalar);
        writeln!(
            output,
            "    const __m256i kbc_shift_value_{pc} = {};\n\
             \x20   const __m128i kbc_shift_count_{pc} = kbc_cvtsi64_si128((long long)(r[{rb}] & 63u));\n\
             \x20   const __m256i kbc_shift_sign_{pc} = _mm256_cmpgt_epi64(_mm256_setzero_si256(), kbc_shift_value_{pc});\n\
             \x20   const __m256i kbc_shift_logical_{pc} = _mm256_srl_epi64(kbc_shift_value_{pc}, kbc_shift_count_{pc});\n\
             \x20   const __m256i kbc_shift_fill_{pc} = _mm256_andnot_si256(_mm256_srl_epi64(kbc_shift_sign_{pc}, kbc_shift_count_{pc}), kbc_shift_sign_{pc});",
            emit_vector_load(ra)
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_or_si256(kbc_shift_logical_{pc}, kbc_shift_fill_{pc})"),
        );
    } else if opcode == 0x58 && width > 1 {
        let suffix = match width {
            2 => "epi16",
            4 => "epi32",
            8 => "epi64",
            _ => unreachable!(),
        };
        let intrinsic = if left {
            format!("_mm256_sll_{suffix}")
        } else if arithmetic {
            format!("_mm256_sra_{suffix}")
        } else {
            format!("_mm256_srl_{suffix}")
        };
        let bits = (width * 8 - 1) as u64;
        let count = format!("kbc_cvtsi64_si128((long long)(r[{rb}] & {bits}u))");
        emit_vector_store(
            output,
            rd,
            format!("{intrinsic}({}, {count})", emit_vector_load(ra)),
        );
    } else if opcode == 0x59 && width == 4 {
        let suffix = if left {
            "sllv"
        } else if arithmetic {
            "srav"
        } else {
            "srlv"
        };
        let counts = format!(
            "_mm256_and_si256({}, _mm256_set1_epi32({}))",
            emit_vector_load(rb),
            width * 8 - 1
        );
        emit_vector_store(
            output,
            rd,
            format!("_mm256_{suffix}_epi32({}, {counts})", emit_vector_load(ra)),
        );
    } else if opcode == 0x59 && width == 8 && !arithmetic {
        let suffix = if left { "sllv" } else { "srlv" };
        let counts = format!(
            "_mm256_and_si256({}, _mm256_set1_epi64x({}))",
            emit_vector_load(rb),
            width * 8 - 1
        );
        emit_vector_store(
            output,
            rd,
            format!("_mm256_{suffix}_epi64({}, {counts})", emit_vector_load(ra)),
        );
    } else if opcode == 0x59 && width == 8 && arithmetic {
        let mut scalar = String::new();
        emit_vector_shift_scalar(&mut scalar, pc, opcode, rd, ra, rb, width, left, arithmetic);
        emit_commented_scalar(output, &scalar);
        writeln!(
            output,
            "    const __m256i kbc_shift_value_{pc} = {};\n\
             \x20   const __m256i kbc_shift_counts_{pc} = _mm256_and_si256({}, _mm256_set1_epi64x(63));\n\
             \x20   const __m256i kbc_shift_sign_{pc} = _mm256_cmpgt_epi64(_mm256_setzero_si256(), kbc_shift_value_{pc});\n\
             \x20   const __m256i kbc_shift_logical_{pc} = _mm256_srlv_epi64(kbc_shift_value_{pc}, kbc_shift_counts_{pc});\n\
             \x20   const __m256i kbc_shift_fill_{pc} = _mm256_andnot_si256(_mm256_srlv_epi64(kbc_shift_sign_{pc}, kbc_shift_counts_{pc}), kbc_shift_sign_{pc});",
            emit_vector_load(ra),
            emit_vector_load(rb)
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_or_si256(kbc_shift_logical_{pc}, kbc_shift_fill_{pc})"),
        );
    } else {
        emit_vector_shift_scalar(output, pc, opcode, rd, ra, rb, width, left, arithmetic);
    }
    Ok(())
}

fn emit_vector_shift_scalar(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    width: usize,
    left: bool,
    arithmetic: bool,
) {
    let count = if opcode == 0x58 {
        format!("(r[{rb}] & {}u)", width * 8 - 1)
    } else {
        format!(
            "(kbc_vread(vr[{rb}], kbc_lane_{pc}, {width}u) & {}u)",
            width * 8 - 1
        )
    };
    let operation = if left {
        format!("kbc_a_{pc} << kbc_count_{pc}")
    } else if arithmetic {
        format!(
            "(uint64_t)(kbc_vsign(kbc_a_{pc}, {}u) >> kbc_count_{pc})",
            width * 8
        )
    } else {
        format!("kbc_a_{pc} >> kbc_count_{pc}")
    };
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_a_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);\n\
             \x20       const unsigned kbc_count_{pc} = (unsigned){count};\n\
             \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, ({operation}) & kbc_vmask({width}u));\n\
             \x20   }}",
        32 / width
    )
    .unwrap();
}

fn emit_vector_compare(
    output: &mut String,
    pc: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector compare type".into()))?;
    let condition = flags & 0xF;
    let combine = (flags >> 4) & 3;
    if type4 >= 8 {
        let predicate = match condition {
            0 => "_CMP_EQ_OQ",
            1 => "_CMP_NEQ_UQ",
            2 => "_CMP_LT_OQ",
            3 => "_CMP_GE_OQ",
            4 => "_CMP_LE_OQ",
            5 => "_CMP_GT_OQ",
            _ => return Err(KbcError("invalid floating vector comparison".into())),
        };
        let suffix = if type4 == 8 { "ps" } else { "pd" };
        let scalar = if type4 == 8 { "float" } else { "double" };
        let cast = if type4 == 8 {
            "_mm256_castps_si256"
        } else {
            "_mm256_castpd_si256"
        };
        let cmp = format!(
            "{cast}(_mm256_cmp_{suffix}(_mm256_loadu_{suffix}((const {scalar} *)(const void *)vr[{ra}]), _mm256_loadu_{suffix}((const {scalar} *)(const void *)vr[{rb}]), {predicate}))"
        );
        let comparison = format!("({cmp})");
        let result = combine_mask_expression(combine, &comparison);
        emit_vector_store(output, 14, result);
    } else {
        let suffix = match width {
            1 => "epi8",
            2 => "epi16",
            4 => "epi32",
            8 => "epi64",
            _ => unreachable!(),
        };
        let mut lhs = emit_vector_load(ra);
        let mut rhs = emit_vector_load(rb);
        if condition >= 6 {
            let sign = match width {
                1 => "_mm256_set1_epi8((char)0x80)",
                2 => "_mm256_set1_epi16((short)0x8000)",
                4 => "_mm256_set1_epi32((int)0x80000000u)",
                8 => "_mm256_set1_epi64x((long long)UINT64_C(0x8000000000000000))",
                _ => unreachable!(),
            };
            lhs = format!("_mm256_xor_si256({lhs}, {sign})");
            rhs = format!("_mm256_xor_si256({rhs}, {sign})");
        }
        let compare = match condition {
            0 => format!("_mm256_cmpeq_{suffix}({lhs}, {rhs})"),
            1 => format!(
                "_mm256_xor_si256(_mm256_cmpeq_{suffix}({lhs}, {rhs}), _mm256_set1_epi32(-1))"
            ),
            2 => format!("_mm256_cmpgt_{suffix}({rhs}, {lhs})"),
            3 => format!(
                "_mm256_xor_si256(_mm256_cmpgt_{suffix}({rhs}, {lhs}), _mm256_set1_epi32(-1))"
            ),
            4 => format!(
                "_mm256_xor_si256(_mm256_cmpgt_{suffix}({lhs}, {rhs}), _mm256_set1_epi32(-1))"
            ),
            5 => format!("_mm256_cmpgt_{suffix}({lhs}, {rhs})"),
            6 => format!("_mm256_cmpgt_{suffix}({rhs}, {lhs})"),
            7 => format!(
                "_mm256_xor_si256(_mm256_cmpgt_{suffix}({rhs}, {lhs}), _mm256_set1_epi32(-1))"
            ),
            8 => format!(
                "_mm256_xor_si256(_mm256_cmpgt_{suffix}({lhs}, {rhs}), _mm256_set1_epi32(-1))"
            ),
            9 => format!("_mm256_cmpgt_{suffix}({lhs}, {rhs})"),
            _ => return Err(KbcError("invalid integer vector comparison".into())),
        };
        let result = combine_mask_expression(combine, &compare);
        emit_vector_store(output, 14, result);
    }
    let _ = pc;
    Ok(())
}

fn combine_mask_expression(combine: u8, comparison: &str) -> String {
    match combine {
        0 => comparison.to_owned(),
        1 => format!("_mm256_and_si256({}, {comparison})", emit_vector_load(14)),
        2 => format!("_mm256_or_si256({}, {comparison})", emit_vector_load(14)),
        3 => format!("_mm256_xor_si256({}, {comparison})", emit_vector_load(14)),
        _ => unreachable!(),
    }
}

fn emit_vector_mask_operation(
    output: &mut String,
    _pc: usize,
    rb: usize,
    type4: u8,
    operation: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector mask operation type".into()))?;
    if operation == 3 {
        emit_vector_store(
            output,
            14,
            format!(
                "_mm256_xor_si256({}, _mm256_set1_epi32(-1))",
                emit_vector_load(14)
            ),
        );
        return Ok(());
    }
    let lanes = 32 / width;
    let setr = match width {
        1 => "_mm256_setr_epi8",
        2 => "_mm256_setr_epi16",
        4 => "_mm256_setr_epi32",
        8 => "_mm256_setr_epi64x",
        _ => unreachable!(),
    };
    let lane_args = (0..lanes)
        .map(|lane| format!("((r[{rb}] >> {lane}u) & 1u) ? -1 : 0"))
        .collect::<Vec<_>>()
        .join(", ");
    let rhs = format!("{setr}({lane_args})");
    let lhs = emit_vector_load(14);
    let expression = match operation {
        0 => format!("_mm256_and_si256({lhs}, {rhs})"),
        1 => format!("_mm256_or_si256({lhs}, {rhs})"),
        2 => format!("_mm256_xor_si256({lhs}, {rhs})"),
        4 => rhs,
        _ => return Err(KbcError("invalid vector mask operation".into())),
    };
    emit_vector_store(output, 14, expression);
    Ok(())
}

fn emit_broadcast_gpr(output: &mut String, rd: usize, ra: usize, type4: u8, width: usize) {
    let (intrinsic, cast) = match width {
        1 => ("_mm256_set1_epi8", "(char)"),
        2 => ("_mm256_set1_epi16", "(short)"),
        4 => ("_mm256_set1_epi32", "(int)"),
        8 => ("_mm256_set1_epi64x", "(long long)"),
        _ => unreachable!(),
    };
    let _ = type4;
    emit_vector_store(output, rd, format!("{intrinsic}({cast}r[{ra}])"));
}

fn emit_broadcast_value(output: &mut String, rd: usize, _type4: u8, width: usize, value: String) {
    let (intrinsic, cast) = match width {
        1 => ("_mm256_set1_epi8", "(char)"),
        2 => ("_mm256_set1_epi16", "(short)"),
        4 => ("_mm256_set1_epi32", "(int)"),
        8 => ("_mm256_set1_epi64x", "(long long)"),
        _ => unreachable!(),
    };
    emit_vector_store(output, rd, format!("{intrinsic}({cast}{value})"));
}

fn emit_vector_zip(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    half: u8,
) -> Result<(), KbcError> {
    let width = vector_width(type4).ok_or_else(|| KbcError("invalid vector zip type".into()))?;
    if opcode == 0x62 {
        let suffix = match width {
            1 => "epi8",
            2 => "epi16",
            4 => "epi32",
            8 => "epi64",
            _ => unreachable!(),
        };
        let operation = if half == 0 { "unpacklo" } else { "unpackhi" };
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_{operation}_{suffix}({}, {})",
                emit_vector_load(ra),
                emit_vector_load(rb)
            ),
        );
    } else {
        let mut scalar = String::new();
        emit_vector_zip_scalar(&mut scalar, pc, rd, ra, rb, width, half);
        emit_commented_scalar(output, &scalar);
        let mask_a = vector_unzip_shuffle_mask(width, half, false);
        let mask_b = vector_unzip_shuffle_mask(width, half, true);
        writeln!(
            output,
            "    const __m256i kbc_unzip_a_{pc} = _mm256_shuffle_epi8({}, {mask_a});\n\
             \x20   const __m256i kbc_unzip_b_{pc} = _mm256_shuffle_epi8({}, {mask_b});",
            emit_vector_load(ra),
            emit_vector_load(rb),
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_or_si256(kbc_unzip_a_{pc}, kbc_unzip_b_{pc})"),
        );
    }
    Ok(())
}

fn emit_vector_zip_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    width: usize,
    half: u8,
) {
    let lanes_per_half = 16 / width;
    let output_half_base = lanes_per_half / 2;
    writeln!(
        output,
        "    uint8_t kbc_zip_a_{pc}[32], kbc_zip_b_{pc}[32], kbc_zip_out_{pc}[32] = {{0}};\n\
             \x20   memcpy(kbc_zip_a_{pc}, vr[{ra}], 32u);\n\
             \x20   memcpy(kbc_zip_b_{pc}, vr[{rb}], 32u);\n\
             \x20   for (unsigned kbc_half_{pc} = 0; kbc_half_{pc} < 2u; ++kbc_half_{pc}) {{\n\
             \x20       for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20           const unsigned kbc_source_lane_{pc} = kbc_half_{pc} * {lanes_per_half}u + kbc_lane_{pc} * 2u + {half}u;\n\
             \x20           const unsigned kbc_out_a_{pc} = kbc_half_{pc} * {lanes_per_half}u + kbc_lane_{pc};\n\
             \x20           const unsigned kbc_out_b_{pc} = kbc_out_a_{pc} + {output_half_base}u;\n\
             \x20           memcpy(kbc_zip_out_{pc} + kbc_out_a_{pc} * {width}u, kbc_zip_a_{pc} + kbc_source_lane_{pc} * {width}u, {width}u);\n\
             \x20           memcpy(kbc_zip_out_{pc} + kbc_out_b_{pc} * {width}u, kbc_zip_b_{pc} + kbc_source_lane_{pc} * {width}u, {width}u);\n\
             \x20       }}\n\
             \x20   }}\n\
             \x20   memcpy(vr[{rd}], kbc_zip_out_{pc}, 32u);",
        lanes_per_half / 2,
    )
    .unwrap();
}

fn vector_unzip_shuffle_mask(width: usize, half: u8, source_b: bool) -> String {
    let controls = (0..32)
        .map(|byte| {
            let byte_in_half = byte % 16;
            let source_byte = if source_b {
                if byte_in_half < 8 {
                    return "-128".to_owned();
                }
                let output_lane = (byte_in_half - 8) / width;
                (output_lane * 2 + usize::from(half)) * width + (byte_in_half - 8) % width
            } else {
                if byte_in_half >= 8 {
                    return "-128".to_owned();
                }
                let output_lane = byte_in_half / width;
                (output_lane * 2 + usize::from(half)) * width + byte_in_half % width
            };
            source_byte.to_string()
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("_mm256_setr_epi8({controls})")
}

fn emit_vector_reverse(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector reverse type".into()))?;
    if vector_bytes == 16 {
        emit_vector_reverse_scalar(output, pc, rd, ra, width, vector_bytes);
        return Ok(());
    }
    match width {
        4 => {
            emit_vector_store(
                output,
                rd,
                format!(
                    "_mm256_permutevar8x32_epi32({}, _mm256_setr_epi32(7, 6, 5, 4, 3, 2, 1, 0))",
                    emit_vector_load(ra)
                ),
            );
        }
        8 => emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_permute4x64_epi64({}, _MM_SHUFFLE(0, 1, 2, 3))",
                emit_vector_load(ra)
            ),
        ),
        1 | 2 => {
            let mut scalar = String::new();
            emit_vector_reverse_scalar(&mut scalar, pc, rd, ra, width, vector_bytes);
            emit_commented_scalar(output, &scalar);
            let mask = vector_reverse_shuffle_mask(width);
            writeln!(
                output,
                "    const __m256i kbc_reverse_shuffled_{pc} = _mm256_shuffle_epi8({}, {mask});",
                emit_vector_load(ra)
            )
            .unwrap();
            emit_vector_store(
                output,
                rd,
                format!(
                    "_mm256_permute2x128_si256(kbc_reverse_shuffled_{pc}, kbc_reverse_shuffled_{pc}, 0x01)"
                ),
            );
        }
        _ => {
            emit_vector_reverse_scalar(output, pc, rd, ra, width, vector_bytes);
        }
    }
    Ok(())
}

fn emit_vector_reverse_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    width: usize,
    vector_bytes: usize,
) {
    writeln!(
        output,
        "    uint8_t kbc_reverse_{pc}[32]; memcpy(kbc_reverse_{pc}, vr[{ra}], 32u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       memcpy(vr[{rd}] + kbc_lane_{pc} * {width}u, kbc_reverse_{pc} + ({}u - 1u - kbc_lane_{pc}) * {width}u, {width}u);\n\
             \x20   }}",
        vector_bytes / width,
        vector_bytes / width,
    )
    .unwrap();
}

fn vector_reverse_shuffle_mask(width: usize) -> String {
    let controls = (0..32)
        .map(|byte| {
            let byte_in_half = byte % 16;
            let lane = byte_in_half / width;
            let lane_byte = byte_in_half % width;
            ((16 / width - 1 - lane) * width + lane_byte).to_string()
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("_mm256_setr_epi8({controls})")
}

fn emit_vector_permute(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector permute type".into()))?;
    let lane_count = vector_bytes / width;
    if width == 4 {
        let indices = emit_vector_load(rb);
        let valid = format!(
            "_mm256_cmpeq_epi32(_mm256_and_si256({indices}, _mm256_set1_epi32((int)~{}u)), _mm256_setzero_si256())",
            lane_count - 1
        );
        let permuted = format!(
            "_mm256_permutevar8x32_epi32({}, {indices})",
            emit_vector_load(ra)
        );
        emit_vector_store(output, rd, format!("_mm256_and_si256({permuted}, {valid})"));
    } else {
        writeln!(
            output,
            "    const uint64_t kbc_index0_{pc} = kbc_vread(vr[{rb}], 0u, 8u);\n\
                 \x20   const uint64_t kbc_index1_{pc} = kbc_vread(vr[{rb}], 1u, 8u);\n\
                 \x20   const uint64_t kbc_index2_{pc} = kbc_vread(vr[{rb}], 2u, 8u);\n\
                 \x20   const uint64_t kbc_index3_{pc} = kbc_vread(vr[{rb}], 3u, 8u);\n\
                 \x20   const __m256i kbc_perm_control_{pc} = _mm256_setr_epi32(\n\
                 \x20       (int)((kbc_index0_{pc} & {}u) * 2u), (int)((kbc_index0_{pc} & {}u) * 2u + 1u),\n\
                 \x20       (int)((kbc_index1_{pc} & {}u) * 2u), (int)((kbc_index1_{pc} & {}u) * 2u + 1u),\n\
                 \x20       (int)((kbc_index2_{pc} & {}u) * 2u), (int)((kbc_index2_{pc} & {}u) * 2u + 1u),\n\
                 \x20       (int)((kbc_index3_{pc} & {}u) * 2u), (int)((kbc_index3_{pc} & {}u) * 2u + 1u));\n\
                 \x20   const __m256i kbc_perm_valid_{pc} = _mm256_setr_epi64x(\n\
                 \x20       kbc_index0_{pc} < {lane_count}u ? -1LL : 0LL, kbc_index1_{pc} < {lane_count}u ? -1LL : 0LL,\n\
                 \x20       kbc_index2_{pc} < {lane_count}u ? -1LL : 0LL, kbc_index3_{pc} < {lane_count}u ? -1LL : 0LL);\n\
                 \x20   const __m256i kbc_permuted_{pc} = _mm256_permutevar8x32_epi32({}, kbc_perm_control_{pc});\n\
                 \x20   _mm256_storeu_si256((__m256i *)(void *)vr[{rd}], _mm256_and_si256(kbc_permuted_{pc}, kbc_perm_valid_{pc}));",
            lane_count - 1,
            lane_count - 1,
            lane_count - 1,
            lane_count - 1,
            lane_count - 1,
            lane_count - 1,
            lane_count - 1,
            lane_count - 1,
            emit_vector_load(ra)
        )
        .unwrap();
    }
    Ok(())
}

fn emit_vector_reduce(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    operation: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector reduction type".into()))?;
    if operation > 5 || (operation >= 3 && type4 >= 8) {
        return Err(KbcError("invalid vector reduction operation".into()));
    }
    if vector_bytes == 16 {
        emit_vector_reduce_scalar(output, pc, rd, ra, type4, operation, vector_bytes)?;
    } else if type4 < 8 {
        let mut scalar = String::new();
        emit_vector_reduce_scalar(&mut scalar, pc, rd, ra, type4, operation, vector_bytes)?;
        emit_commented_scalar(output, &scalar);
        emit_vector_reduce_avx2(output, pc, rd, ra, type4, operation, width);
    } else {
        emit_vector_reduce_scalar(output, pc, rd, ra, type4, operation, vector_bytes)?;
    }
    Ok(())
}

fn emit_vector_reduce_avx2(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    operation: u8,
    width: usize,
) {
    let mut stage = 0usize;
    let mut current = format!("kbc_reduce_vec_{pc}_{stage}");
    writeln!(
        output,
        "    const __m256i {current} = {};",
        emit_vector_load(ra)
    )
    .unwrap();
    stage += 1;

    let cross = format!("kbc_reduce_vec_{pc}_{stage}");
    writeln!(
        output,
        "    const __m256i {cross} = _mm256_permute2x128_si256({current}, {current}, 0x01);"
    )
    .unwrap();
    stage += 1;
    let next = format!("kbc_reduce_vec_{pc}_{stage}");
    writeln!(
        output,
        "    const __m256i {next} = {};",
        vector_reduce_combine(&current, &cross, type4, operation, width)
    )
    .unwrap();
    current = next;
    stage += 1;

    let mut shuffle_step = (16 / width) / 2;
    while shuffle_step != 0 {
        let shuffled = format!("kbc_reduce_vec_{pc}_{stage}");
        writeln!(
            output,
            "    const __m256i {shuffled} = _mm256_shuffle_epi8({current}, {});",
            vector_reduce_shuffle_mask(width, shuffle_step)
        )
        .unwrap();
        stage += 1;
        let next = format!("kbc_reduce_vec_{pc}_{stage}");
        writeln!(
            output,
            "    const __m256i {next} = {};",
            vector_reduce_combine(&current, &shuffled, type4, operation, width)
        )
        .unwrap();
        current = next;
        stage += 1;
        shuffle_step /= 2;
    }

    writeln!(
        output,
        "    uint64_t kbc_reduce_result_{pc} = 0;\n\
         \x20   memcpy(&kbc_reduce_result_{pc}, &{current}, {width}u);\n\
         \x20   kbc_vwrite(vr[{rd}], 0u, {width}u, kbc_reduce_result_{pc});"
    )
    .unwrap();
}

fn vector_reduce_combine(lhs: &str, rhs: &str, type4: u8, operation: u8, width: usize) -> String {
    match operation {
        0 => {
            let suffix = match width {
                1 => "epi8",
                2 => "epi16",
                4 => "epi32",
                8 => "epi64",
                _ => unreachable!(),
            };
            format!("_mm256_add_{suffix}({lhs}, {rhs})")
        }
        1 | 2 if width < 8 => {
            let signed = type4 % 2 == 0;
            let suffix = match (width, signed) {
                (1, true) => "epi8",
                (1, false) => "epu8",
                (2, true) => "epi16",
                (2, false) => "epu16",
                (4, true) => "epi32",
                (4, false) => "epu32",
                _ => unreachable!(),
            };
            format!(
                "_mm256_{}_{}({lhs}, {rhs})",
                if operation == 1 { "min" } else { "max" },
                suffix
            )
        }
        1 | 2 => {
            let signed = type4 % 2 == 0;
            let (compare_lhs, compare_rhs) = if signed {
                (lhs.to_owned(), rhs.to_owned())
            } else {
                let sign = "_mm256_set1_epi64x((long long)UINT64_C(0x8000000000000000))";
                (
                    format!("_mm256_xor_si256({lhs}, {sign})"),
                    format!("_mm256_xor_si256({rhs}, {sign})"),
                )
            };
            let (compare_left, compare_right) = if operation == 1 {
                (compare_lhs, compare_rhs)
            } else {
                (compare_rhs, compare_lhs)
            };
            let comparison = format!("_mm256_cmpgt_epi64({compare_left}, {compare_right})");
            format!("_mm256_blendv_epi8({lhs}, {rhs}, {comparison})")
        }
        3 => format!("_mm256_and_si256({lhs}, {rhs})"),
        4 => format!("_mm256_or_si256({lhs}, {rhs})"),
        5 => format!("_mm256_xor_si256({lhs}, {rhs})"),
        _ => unreachable!(),
    }
}

fn vector_reduce_shuffle_mask(width: usize, step: usize) -> String {
    let controls = (0..32)
        .map(|byte| {
            let half_byte = byte % 16;
            let lane = half_byte / width;
            let lane_byte = half_byte % width;
            (lane ^ step) * width + lane_byte
        })
        .map(|control| control.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    format!("_mm256_setr_epi8({controls})")
}

fn emit_vector_reduce_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    operation: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector reduction type".into()))?;
    if operation > 5 || (operation >= 3 && type4 >= 8) {
        return Err(KbcError("invalid vector reduction operation".into()));
    }
    writeln!(
        output,
        "    uint64_t kbc_reduce_{pc} = kbc_vread(vr[{ra}], 0u, {width}u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 1u; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_value_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);",
        vector_bytes / width
    )
    .unwrap();
    let expression = match operation {
        0 if type4 == 8 => format!(
            "kbc_bits_f32((uint32_t)kbc_reduce_{pc}) + kbc_bits_f32((uint32_t)kbc_value_{pc})"
        ),
        0 if type4 == 9 => format!("kbc_bits_f64(kbc_reduce_{pc}) + kbc_bits_f64(kbc_value_{pc})"),
        0 => format!("(kbc_reduce_{pc} + kbc_value_{pc}) & kbc_vmask({width}u)"),
        1 | 2 if type4 == 8 => format!(
            "kbc_{}_f32(kbc_bits_f32((uint32_t)kbc_reduce_{pc}), kbc_bits_f32((uint32_t)kbc_value_{pc}))",
            if operation == 1 { "min" } else { "max" }
        ),
        1 | 2 if type4 == 9 => format!(
            "kbc_{}_f64(kbc_bits_f64(kbc_reduce_{pc}), kbc_bits_f64(kbc_value_{pc}))",
            if operation == 1 { "min" } else { "max" }
        ),
        1 | 2 if type4 % 2 == 0 => format!(
            "(kbc_vsign(kbc_reduce_{pc}, {}u) {} kbc_vsign(kbc_value_{pc}, {}u)) ? kbc_reduce_{pc} : kbc_value_{pc}",
            width * 8,
            if operation == 1 { "<=" } else { ">=" },
            width * 8
        ),
        1 | 2 => format!(
            "(kbc_reduce_{pc} {} kbc_value_{pc}) ? kbc_reduce_{pc} : kbc_value_{pc}",
            if operation == 1 { "<=" } else { ">=" }
        ),
        3 => format!("kbc_reduce_{pc} & kbc_value_{pc}"),
        4 => format!("kbc_reduce_{pc} | kbc_value_{pc}"),
        5 => format!("kbc_reduce_{pc} ^ kbc_value_{pc}"),
        _ => unreachable!(),
    };
    if operation == 0 && type4 >= 8 {
        writeln!(
            output,
            "        const {} kbc_fp_reduce_{pc} = {expression};\n\
                 \x20       memcpy(&kbc_reduce_{pc}, &kbc_fp_reduce_{pc}, {width}u);",
            if type4 == 8 { "float" } else { "double" }
        )
        .unwrap();
    } else if matches!(operation, 1 | 2) && type4 >= 8 {
        writeln!(
            output,
            "        const {} kbc_fp_reduce_{pc} = {expression};\n\
                 \x20       memcpy(&kbc_reduce_{pc}, &kbc_fp_reduce_{pc}, {width}u);",
            if type4 == 8 { "float" } else { "double" }
        )
        .unwrap();
    } else {
        writeln!(output, "        kbc_reduce_{pc} = {expression};").unwrap();
    }
    output.push_str("    }\n");
    writeln!(
        output,
        "    kbc_vwrite(vr[{rd}], 0u, {width}u, kbc_reduce_{pc});"
    )
    .unwrap();
    Ok(())
}
fn emit_vector_conversion(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    type4: u8,
    flags: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector conversion type".into()))?;
    if !matches!(type4, 8 | 9) || flags > 1 {
        return Err(KbcError(
            "invalid vector conversion type or signedness".into(),
        ));
    }
    let signed = flags == 0;
    if opcode == 0x68 && type4 == 8 && signed {
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_castps_si256(_mm256_cvtepi32_ps(_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}])))"
            ),
        );
        return Ok(());
    }
    if opcode == 0x68 && type4 == 8 && !signed {
        let mut scalar = String::new();
        emit_vector_conversion_scalar(&mut scalar, pc, opcode, rd, ra, type4, flags, width);
        emit_commented_scalar(output, &scalar);
        writeln!(
            output,
            "    const __m256i kbc_i2f_u32_{pc} = {};\n\
             \x20   const __m256i kbc_i2f_u32_low_{pc} = _mm256_and_si256(kbc_i2f_u32_{pc}, _mm256_set1_epi32(0xffff));\n\
             \x20   const __m256i kbc_i2f_u32_high_{pc} = _mm256_srli_epi32(kbc_i2f_u32_{pc}, 16);\n\
             \x20   const __m256 kbc_i2f_u32_low_float_{pc} = _mm256_cvtepi32_ps(kbc_i2f_u32_low_{pc});\n\
             \x20   const __m256 kbc_i2f_u32_high_float_{pc} = _mm256_cvtepi32_ps(kbc_i2f_u32_high_{pc});\n\
             \x20   const __m256 kbc_i2f_u32_scaled_{pc} = _mm256_mul_ps(kbc_i2f_u32_high_float_{pc}, _mm256_set1_ps(65536.0f));",
            emit_vector_load(ra)
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_castps_si256(_mm256_add_ps(kbc_i2f_u32_scaled_{pc}, kbc_i2f_u32_low_float_{pc}))"
            ),
        );
        return Ok(());
    }
    if opcode == 0x68 && type4 == 9 {
        let mut scalar = String::new();
        emit_vector_conversion_scalar(&mut scalar, pc, opcode, rd, ra, type4, flags, width);
        emit_commented_scalar(output, &scalar);
        emit_vector_i64_to_f64(output, pc, rd, ra, signed);
        return Ok(());
    }
    if opcode == 0x69 && type4 == 8 {
        let mut scalar = String::new();
        emit_vector_conversion_scalar(&mut scalar, pc, opcode, rd, ra, type4, flags, width);
        emit_commented_scalar(output, &scalar);
        emit_vector_f32_to_i32(output, pc, rd, ra, signed);
        return Ok(());
    }
    if opcode == 0x69 && type4 == 9 {
        let mut scalar = String::new();
        emit_vector_conversion_scalar(&mut scalar, pc, opcode, rd, ra, type4, flags, width);
        emit_commented_scalar(output, &scalar);
        emit_vector_f64_to_i64(output, pc, rd, ra, signed);
        return Ok(());
    }
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_value_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);",
        32 / width
    )
    .unwrap();
    if opcode == 0x68 {
        let expression = match (type4, signed) {
            (8, true) => format!("(float)(int32_t)(uint32_t)kbc_value_{pc}"),
            (8, false) => format!("(float)(uint32_t)kbc_value_{pc}"),
            (9, true) => format!("(double)(int64_t)kbc_value_{pc}"),
            (9, false) => format!("(double)kbc_value_{pc}"),
            _ => unreachable!(),
        };
        let float_type = if type4 == 8 { "float" } else { "double" };
        writeln!(
            output,
            "        const {float_type} kbc_converted_{pc} = {expression};\n\
                 \x20       uint64_t kbc_bits_{pc} = 0; memcpy(&kbc_bits_{pc}, &kbc_converted_{pc}, {width}u);\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_bits_{pc});"
        )
        .unwrap();
    } else {
        let float_expr = if type4 == 8 {
            format!("kbc_bits_f32((uint32_t)kbc_value_{pc})")
        } else {
            format!("kbc_bits_f64(kbc_value_{pc})")
        };
        writeln!(
            output,
            "        const uint64_t kbc_converted_{pc} = kbc_f2i_sat((double)({float_expr}), {}u, {signed});\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_converted_{pc});",
            if type4 == 8 { 32 } else { 64 }
        )
        .unwrap();
    }
    output.push_str("    }\n");
    Ok(())
}

fn emit_vector_conversion_scalar(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    type4: u8,
    flags: u8,
    width: usize,
) {
    let signed = flags == 0;
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_value_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);",
        32 / width
    )
    .unwrap();
    if opcode == 0x68 {
        let expression = match (type4, signed) {
            (8, true) => format!("(float)(int32_t)(uint32_t)kbc_value_{pc}"),
            (8, false) => format!("(float)(uint32_t)kbc_value_{pc}"),
            (9, true) => format!("(double)(int64_t)kbc_value_{pc}"),
            (9, false) => format!("(double)kbc_value_{pc}"),
            _ => unreachable!(),
        };
        let float_type = if type4 == 8 { "float" } else { "double" };
        writeln!(
            output,
            "        const {float_type} kbc_converted_{pc} = {expression};\n\
                 \x20       uint64_t kbc_bits_{pc} = 0; memcpy(&kbc_bits_{pc}, &kbc_converted_{pc}, {width}u);\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_bits_{pc});"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "        const uint64_t kbc_converted_{pc} = kbc_f2i_sat((double)kbc_bits_f32((uint32_t)kbc_value_{pc}), 32u, {signed});\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_converted_{pc});"
        )
        .unwrap();
    }
    output.push_str("    }\n");
}

fn emit_vector_f32_to_i32(output: &mut String, pc: usize, rd: usize, ra: usize, signed: bool) {
    writeln!(
        output,
        "    const __m256 kbc_f2i_f32_{pc} = _mm256_loadu_ps((const float *)(const void *)vr[{ra}]);\n\
         \x20   const __m256 kbc_f2i_nan_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, kbc_f2i_f32_{pc}, _CMP_UNORD_Q);"
    )
    .unwrap();
    if signed {
        writeln!(
            output,
            "    const __m256i kbc_f2i_truncated_{pc} = _mm256_cvttps_epi32(kbc_f2i_f32_{pc});\n\
             \x20   const __m256 kbc_f2i_high_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, _mm256_set1_ps(2147483648.0f), _CMP_GE_OQ);\n\
             \x20   const __m256 kbc_f2i_low_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, _mm256_set1_ps(-2147483648.0f), _CMP_LE_OQ);\n\
             \x20   const __m256i kbc_f2i_high_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_truncated_{pc}, _mm256_set1_epi32(INT32_MAX), _mm256_castps_si256(kbc_f2i_high_{pc}));\n\
             \x20   const __m256i kbc_f2i_low_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_high_clamped_{pc}, _mm256_set1_epi32(INT32_MIN), _mm256_castps_si256(kbc_f2i_low_{pc}));"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_blendv_epi8(kbc_f2i_low_clamped_{pc}, _mm256_setzero_si256(), _mm256_castps_si256(kbc_f2i_nan_{pc}))"
            ),
        );
    } else {
        writeln!(
            output,
            "    const __m256 kbc_f2i_half_range_{pc} = _mm256_set1_ps(2147483648.0f);\n\
             \x20   const __m256 kbc_f2i_high_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, kbc_f2i_half_range_{pc}, _CMP_GE_OQ);\n\
             \x20   const __m256i kbc_f2i_low_conversion_{pc} = _mm256_cvttps_epi32(kbc_f2i_f32_{pc});\n\
             \x20   const __m256i kbc_f2i_high_conversion_{pc} = _mm256_xor_si256(\n\
             \x20       _mm256_cvttps_epi32(_mm256_sub_ps(kbc_f2i_f32_{pc}, kbc_f2i_half_range_{pc})),\n\
             \x20       _mm256_set1_epi32((int)0x80000000u));\n\
             \x20   const __m256i kbc_f2i_range_value_{pc} = _mm256_blendv_epi8(\n\
             \x20       kbc_f2i_low_conversion_{pc}, kbc_f2i_high_conversion_{pc}, _mm256_castps_si256(kbc_f2i_high_{pc}));\n\
             \x20   const __m256 kbc_f2i_nonpositive_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, _mm256_setzero_ps(), _CMP_LE_OQ);\n\
             \x20   const __m256 kbc_f2i_overflow_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, _mm256_set1_ps(4294967296.0f), _CMP_GE_OQ);\n\
             \x20   const __m256i kbc_f2i_nonnegative_value_{pc} = _mm256_blendv_epi8(kbc_f2i_range_value_{pc}, _mm256_setzero_si256(), _mm256_castps_si256(kbc_f2i_nonpositive_{pc}));\n\
             \x20   const __m256i kbc_f2i_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_nonnegative_value_{pc}, _mm256_set1_epi32(-1), _mm256_castps_si256(kbc_f2i_overflow_{pc}));"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_blendv_epi8(kbc_f2i_clamped_{pc}, _mm256_setzero_si256(), _mm256_castps_si256(kbc_f2i_nan_{pc}))"
            ),
        );
    }
}

fn emit_vector_i64_to_f64(output: &mut String, pc: usize, rd: usize, ra: usize, signed: bool) {
    writeln!(
        output,
        "    const __m256i kbc_i2f_i64_{pc} = {};\n\
         \x20   const __m256i kbc_i2f_low_vec_{pc} = _mm256_permutevar8x32_epi32(kbc_i2f_i64_{pc}, _mm256_setr_epi32(0, 2, 4, 6, 0, 2, 4, 6));\n\
         \x20   const __m256i kbc_i2f_high_vec_{pc} = _mm256_permutevar8x32_epi32(kbc_i2f_i64_{pc}, _mm256_setr_epi32(1, 3, 5, 7, 1, 3, 5, 7));\n\
         \x20   const __m128i kbc_i2f_low32_{pc} = _mm256_castsi256_si128(kbc_i2f_low_vec_{pc});\n\
         \x20   const __m128i kbc_i2f_high32_{pc} = _mm256_castsi256_si128(kbc_i2f_high_vec_{pc});",
        emit_vector_load(ra)
    )
    .unwrap();
    if signed {
        writeln!(
            output,
            "    const __m256d kbc_i2f_high_double_{pc} = _mm256_cvtepi32_pd(kbc_i2f_high32_{pc});"
        )
        .unwrap();
    } else {
        emit_u32_to_f64(output, pc, "high", "kbc_i2f_high32");
    }
    emit_u32_to_f64(output, pc, "low", "kbc_i2f_low32");
    writeln!(
        output,
        "    const __m256d kbc_i2f_high_scaled_{pc} = _mm256_mul_pd(kbc_i2f_high_double_{pc}, _mm256_set1_pd(4294967296.0));\n\
         \x20   const __m256d kbc_i2f_result_{pc} = _mm256_add_pd(kbc_i2f_high_scaled_{pc}, kbc_i2f_low_double_{pc});"
    )
    .unwrap();
    emit_vector_store(
        output,
        rd,
        format!("_mm256_castpd_si256(kbc_i2f_result_{pc})"),
    );
}

fn emit_u32_to_f64(output: &mut String, pc: usize, name: &str, source: &str) {
    writeln!(
        output,
        "    const __m128i kbc_i2f_{name}_sign32_{pc} = _mm_cmplt_epi32({source}_{pc}, _mm_setzero_si128());\n\
         \x20   const __m256d kbc_i2f_{name}_signed_double_{pc} = _mm256_cvtepi32_pd({source}_{pc});\n\
         \x20   const __m256i kbc_i2f_{name}_sign64_{pc} = _mm256_cvtepi32_epi64(kbc_i2f_{name}_sign32_{pc});\n\
         \x20   const __m256d kbc_i2f_{name}_correction_{pc} = _mm256_and_pd(_mm256_castsi256_pd(kbc_i2f_{name}_sign64_{pc}), _mm256_set1_pd(4294967296.0));\n\
         \x20   const __m256d kbc_i2f_{name}_double_{pc} = _mm256_add_pd(kbc_i2f_{name}_signed_double_{pc}, kbc_i2f_{name}_correction_{pc});"
    )
    .unwrap();
}

fn emit_f64_to_u32_bits(output: &mut String, pc: usize, name: &str, input: &str) {
    writeln!(
        output,
        "    const __m256d kbc_f2i_{name}_high_mask_{pc} = _mm256_cmp_pd({input}, _mm256_set1_pd(2147483648.0), _CMP_GE_OQ);\n\
         \x20   const __m128i kbc_f2i_{name}_low_{pc} = _mm256_cvttpd_epi32({input});\n\
         \x20   const __m128i kbc_f2i_{name}_upper_{pc} = _mm256_cvttpd_epi32(_mm256_sub_pd({input}, _mm256_set1_pd(2147483648.0)));\n\
         \x20   const __m128i kbc_f2i_{name}_upper_bits_{pc} = _mm_xor_si128(kbc_f2i_{name}_upper_{pc}, _mm_set1_epi32((int)0x80000000u));\n\
         \x20   const __m128i kbc_f2i_{name}_mask32_{pc} = _mm_srai_epi32(_mm256_cvttpd_epi32(kbc_f2i_{name}_high_mask_{pc}), 31);\n\
         \x20   const __m128i kbc_f2i_{name}_bits_{pc} = _mm_blendv_epi8(kbc_f2i_{name}_low_{pc}, kbc_f2i_{name}_upper_bits_{pc}, kbc_f2i_{name}_mask32_{pc});"
    )
    .unwrap();
}

fn emit_vector_f64_to_i64(output: &mut String, pc: usize, rd: usize, ra: usize, signed: bool) {
    writeln!(
        output,
        "    const __m256d kbc_f2i_input_{pc} = _mm256_loadu_pd((const double *)(const void *)vr[{ra}]);\n\
         \x20   const __m256d kbc_f2i_truncated_{pc} = _mm256_round_pd(kbc_f2i_input_{pc}, _MM_FROUND_TO_ZERO | _MM_FROUND_NO_EXC);"
    )
    .unwrap();
    if signed {
        writeln!(
            output,
            "    const __m256d kbc_f2i_magnitude_{pc} = _mm256_andnot_pd(_mm256_set1_pd(-0.0), kbc_f2i_truncated_{pc});"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "    const __m256d kbc_f2i_magnitude_{pc} = kbc_f2i_truncated_{pc};"
        )
        .unwrap();
    }
    writeln!(
        output,
        "    const __m256d kbc_f2i_high_double_{pc} = _mm256_round_pd(_mm256_mul_pd(kbc_f2i_magnitude_{pc}, _mm256_set1_pd(0.00000000023283064365386962890625)), _MM_FROUND_TO_ZERO | _MM_FROUND_NO_EXC);\n\
         \x20   const __m256d kbc_f2i_high_scaled_{pc} = _mm256_mul_pd(kbc_f2i_high_double_{pc}, _mm256_set1_pd(4294967296.0));\n\
         \x20   const __m256d kbc_f2i_low_double_{pc} = _mm256_sub_pd(kbc_f2i_magnitude_{pc}, kbc_f2i_high_scaled_{pc});"
    )
    .unwrap();
    emit_f64_to_u32_bits(output, pc, "high", &format!("kbc_f2i_high_double_{pc}"));
    emit_f64_to_u32_bits(output, pc, "low", &format!("kbc_f2i_low_double_{pc}"));
    writeln!(
        output,
        "    const __m256i kbc_f2i_high_qword_{pc} = _mm256_cvtepu32_epi64(kbc_f2i_high_bits_{pc});\n\
         \x20   const __m256i kbc_f2i_low_qword_{pc} = _mm256_cvtepu32_epi64(kbc_f2i_low_bits_{pc});\n\
         \x20   const __m256i kbc_f2i_magnitude_bits_{pc} = _mm256_or_si256(_mm256_slli_epi64(kbc_f2i_high_qword_{pc}, 32), kbc_f2i_low_qword_{pc});"
    )
    .unwrap();
    if signed {
        writeln!(
            output,
            "    const __m256d kbc_f2i_negative_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, _mm256_setzero_pd(), _CMP_LT_OQ);\n\
             \x20   const __m256i kbc_f2i_negated_{pc} = _mm256_sub_epi64(_mm256_setzero_si256(), kbc_f2i_magnitude_bits_{pc});\n\
             \x20   const __m256i kbc_f2i_signed_{pc} = _mm256_blendv_epi8(kbc_f2i_magnitude_bits_{pc}, kbc_f2i_negated_{pc}, _mm256_castpd_si256(kbc_f2i_negative_{pc}));\n\
             \x20   const __m256d kbc_f2i_too_high_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, _mm256_set1_pd(9223372036854775808.0), _CMP_GE_OQ);\n\
             \x20   const __m256d kbc_f2i_too_low_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, _mm256_set1_pd(-9223372036854775808.0), _CMP_LE_OQ);\n\
             \x20   const __m256i kbc_f2i_high_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_signed_{pc}, _mm256_set1_epi64x(INT64_MAX), _mm256_castpd_si256(kbc_f2i_too_high_{pc}));\n\
             \x20   const __m256i kbc_f2i_low_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_high_clamped_{pc}, _mm256_set1_epi64x(INT64_MIN), _mm256_castpd_si256(kbc_f2i_too_low_{pc}));\n\
             \x20   const __m256d kbc_f2i_nan_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, kbc_f2i_input_{pc}, _CMP_UNORD_Q);"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_blendv_epi8(kbc_f2i_low_clamped_{pc}, _mm256_setzero_si256(), _mm256_castpd_si256(kbc_f2i_nan_{pc}))"
            ),
        );
    } else {
        writeln!(
            output,
            "    const __m256d kbc_f2i_nonpositive_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, _mm256_setzero_pd(), _CMP_LE_OQ);\n\
             \x20   const __m256d kbc_f2i_too_high_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, _mm256_set1_pd(18446744073709551616.0), _CMP_GE_OQ);\n\
             \x20   const __m256i kbc_f2i_zero_clamped_{pc} = _mm256_andnot_si256(_mm256_castpd_si256(kbc_f2i_nonpositive_{pc}), kbc_f2i_magnitude_bits_{pc});\n\
             \x20   const __m256i kbc_f2i_high_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_zero_clamped_{pc}, _mm256_set1_epi64x(-1LL), _mm256_castpd_si256(kbc_f2i_too_high_{pc}));\n\
             \x20   const __m256d kbc_f2i_nan_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, kbc_f2i_input_{pc}, _CMP_UNORD_Q);"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_blendv_epi8(kbc_f2i_high_clamped_{pc}, _mm256_setzero_si256(), _mm256_castpd_si256(kbc_f2i_nan_{pc}))"
            ),
        );
    }
}

fn emit_vector_widen_narrow(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    if opcode == 0x6A {
        if matches!(type4, 0..=5) {
            let source_width = if type4 <= 1 {
                1
            } else if type4 <= 3 {
                2
            } else {
                4
            };
            let intrinsic = match type4 {
                0 => "_mm256_cvtepi8_epi16",
                1 => "_mm256_cvtepu8_epi16",
                2 => "_mm256_cvtepi16_epi32",
                3 => "_mm256_cvtepu16_epi32",
                4 => "_mm256_cvtepi32_epi64",
                5 => "_mm256_cvtepu32_epi64",
                _ => unreachable!(),
            };
            let source = format!(
                "_mm_loadu_si128((const __m128i *)(const void *)(vr[{ra}] + {}u))",
                flags as usize * (vector_bytes / 2)
            );
            emit_vector_store(output, rd, format!("{intrinsic}({source})"));
            let _ = source_width;
        } else if type4 == 8 {
            let source = format!(
                "_mm_loadu_ps((const float *)(const void *)(vr[{ra}] + {}u))",
                flags as usize * (vector_bytes / 2)
            );
            writeln!(
                output,
                "    _mm256_storeu_pd((double *)(void *)vr[{rd}], _mm256_cvtps_pd({source}));"
            )
            .unwrap();
        } else {
            let mut scalar = String::new();
            emit_vector_widen_fp16_scalar(&mut scalar, pc, rd, ra, type4, flags, vector_bytes);
            if matches!(type4, 0xA | 0xB) {
                emit_commented_scalar(output, &scalar);
                let source = format!(
                    "_mm_loadu_si128((const __m128i *)(const void *)(vr[{ra}] + {}u))",
                    flags as usize * (vector_bytes / 2)
                );
                let widened = if type4 == 0xA {
                    format!("_mm256_castps_si256(_mm256_cvtph_ps({source}))")
                } else {
                    format!("_mm256_slli_epi32(_mm256_cvtepu16_epi32({source}), 16)")
                };
                emit_vector_store(output, rd, widened);
            } else {
                output.push_str(&scalar);
            }
        }
    } else {
        let width =
            vector_width(type4).ok_or_else(|| KbcError("invalid vector narrowing type".into()))?;
        if vector_bytes == 16 {
            emit_vector_narrow_scalar(output, pc, rd, ra, rb, type4, flags, width, vector_bytes);
        } else if type4 == 9 {
            writeln!(
                output,
                "    const __m128 kbc_narrow_a_{pc} = _mm256_cvtpd_ps(_mm256_loadu_pd((const double *)(const void *)vr[{ra}]));\n\
                     \x20   const __m128 kbc_narrow_b_{pc} = _mm256_cvtpd_ps(_mm256_loadu_pd((const double *)(const void *)vr[{rb}]));\n\
                     \x20   __m256 kbc_narrow_out_{pc} = _mm256_castps128_ps256(kbc_narrow_a_{pc});\n\
                     \x20   kbc_narrow_out_{pc} = _mm256_insertf128_ps(kbc_narrow_out_{pc}, kbc_narrow_b_{pc}, 1);\n\
                     \x20   _mm256_storeu_ps((float *)(void *)vr[{rd}], kbc_narrow_out_{pc});"
            )
            .unwrap();
        } else if flags == 1 && type4 % 2 == 0 && matches!(type4, 2 | 4) {
            let pack = if type4 == 2 {
                "_mm256_packs_epi16"
            } else {
                "_mm256_packs_epi32"
            };
            let packed = format!("{pack}({}, {})", emit_vector_load(ra), emit_vector_load(rb));
            emit_vector_store(
                output,
                rd,
                format!("_mm256_permute4x64_epi64({packed}, _MM_SHUFFLE(3, 1, 2, 0))"),
            );
        } else if (2..=7).contains(&type4) {
            emit_vector_narrow_integer_avx2(output, pc, rd, ra, rb, type4, flags, width);
        } else if type4 == 8 && flags == 0 {
            emit_vector_narrow_f16(output, pc, rd, ra, rb);
        } else if type4 == 8 && flags == 1 {
            emit_vector_narrow_bf16(output, pc, rd, ra, rb);
        } else {
            emit_vector_narrow_scalar(output, pc, rd, ra, rb, type4, flags, width, vector_bytes);
        }
    }
    Ok(())
}

fn emit_vector_extmul(
    output: &mut String,
    function_index: usize,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let (widen_256, widen_128, multiply_256, multiply_128) = match type4 {
        0 => (
            "_mm256_cvtepi8_epi16",
            "_mm_cvtepi8_epi16",
            "_mm256_mullo_epi16",
            "_mm_mullo_epi16",
        ),
        1 => (
            "_mm256_cvtepu8_epi16",
            "_mm_cvtepu8_epi16",
            "_mm256_mullo_epi16",
            "_mm_mullo_epi16",
        ),
        2 => (
            "_mm256_cvtepi16_epi32",
            "_mm_cvtepi16_epi32",
            "_mm256_mullo_epi32",
            "_mm_mullo_epi32",
        ),
        3 => (
            "_mm256_cvtepu16_epi32",
            "_mm_cvtepu16_epi32",
            "_mm256_mullo_epi32",
            "_mm_mullo_epi32",
        ),
        4 => (
            "_mm256_cvtepi32_epi64",
            "_mm_cvtepi32_epi64",
            "_mm256_mul_epi32",
            "_mm_mul_epi32",
        ),
        5 => (
            "_mm256_cvtepu32_epi64",
            "_mm_cvtepu32_epi64",
            "_mm256_mul_epu32",
            "_mm_mul_epu32",
        ),
        _ => {
            return Err(unsupported(
                function_index,
                pc,
                0x80,
                "invalid vector extended-multiply type",
            ));
        }
    };
    if flags > 1 {
        return Err(unsupported(
            function_index,
            pc,
            0x80,
            "invalid vector extended-multiply half",
        ));
    }

    let source_offset = flags as usize * (vector_bytes / 2);
    let load_source = if vector_bytes == 16 {
        "_mm_loadl_epi64"
    } else {
        "_mm_loadu_si128"
    };
    let source_a =
        format!("{load_source}((const __m128i *)(const void *)(vr[{ra}] + {source_offset}u))");
    let source_b =
        format!("{load_source}((const __m128i *)(const void *)(vr[{rb}] + {source_offset}u))");

    if vector_bytes == 32 {
        let wide_a = format!("kbc_extmul_a_{pc}");
        let wide_b = format!("kbc_extmul_b_{pc}");
        writeln!(
            output,
            "    const __m256i {wide_a} = {widen_256}({source_a});\n\
             \x20   const __m256i {wide_b} = {widen_256}({source_b});"
        )
        .unwrap();
        emit_vector_store(output, rd, format!("{multiply_256}({wide_a}, {wide_b})"));
    } else {
        let wide_a = format!("kbc_extmul_a_{pc}");
        let wide_b = format!("kbc_extmul_b_{pc}");
        let product = format!("kbc_extmul_product_{pc}");
        writeln!(
            output,
            "    const __m128i {wide_a} = {widen_128}({source_a});\n\
             \x20   const __m128i {wide_b} = {widen_128}({source_b});\n\
             \x20   const __m128i {product} = {multiply_128}({wide_a}, {wide_b});"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_inserti128_si256(_mm256_setzero_si256(), {product}, 0)"),
        );
    }
    Ok(())
}

fn emit_vector_q15(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    vector_bytes: usize,
) {
    if vector_bytes == 32 {
        let lhs = format!("kbc_q15_a_{pc}");
        let rhs = format!("kbc_q15_b_{pc}");
        let product = format!("kbc_q15_product_{pc}");
        let overflow = format!("kbc_q15_overflow_{pc}");
        writeln!(
            output,
            "    const __m256i {lhs} = _mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]);\n\
             \x20   const __m256i {rhs} = _mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}]);\n\
             \x20   const __m256i {product} = _mm256_mulhrs_epi16({lhs}, {rhs});\n\
             \x20   const __m256i {overflow} = _mm256_and_si256(\
                 _mm256_cmpeq_epi16({lhs}, _mm256_set1_epi16((short)-32768)),\
                 _mm256_cmpeq_epi16({rhs}, _mm256_set1_epi16((short)-32768)));"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_blendv_epi8({product}, _mm256_set1_epi16((short)32767), {overflow})"),
        );
    } else {
        let lhs = format!("kbc_q15_a_{pc}");
        let rhs = format!("kbc_q15_b_{pc}");
        let product = format!("kbc_q15_product_{pc}");
        let overflow = format!("kbc_q15_overflow_{pc}");
        writeln!(
            output,
            "    const __m128i {lhs} = _mm_loadu_si128((const __m128i *)(const void *)vr[{ra}]);\n\
             \x20   const __m128i {rhs} = _mm_loadu_si128((const __m128i *)(const void *)vr[{rb}]);\n\
             \x20   const __m128i {product} = _mm_mulhrs_epi16({lhs}, {rhs});\n\
             \x20   const __m128i {overflow} = _mm_and_si128(\
                 _mm_cmpeq_epi16({lhs}, _mm_set1_epi16((short)-32768)),\
                 _mm_cmpeq_epi16({rhs}, _mm_set1_epi16((short)-32768)));"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_inserti128_si256(_mm256_setzero_si256(), _mm_blendv_epi8({product}, _mm_set1_epi16((short)32767), {overflow}), 0)"
            ),
        );
    }
}

fn emit_vector_extadd_pair(
    output: &mut String,
    function_index: usize,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    if type4 > 3 {
        return Err(unsupported(
            function_index,
            pc,
            0x86,
            "invalid pairwise extended-add type",
        ));
    }

    let signed = type4 & 1 == 0;
    if type4 < 2 {
        if vector_bytes == 32 {
            let input = format!("kbc_extadd_input_{pc}");
            let widened = if signed {
                format!("_mm256_xor_si256({input}, _mm256_set1_epi8((char)0x80))")
            } else {
                input.clone()
            };
            let sum = format!("_mm256_maddubs_epi16({widened}, _mm256_set1_epi8(1))");
            let result = if signed {
                format!("_mm256_sub_epi16({sum}, _mm256_set1_epi16(256))")
            } else {
                sum
            };
            writeln!(
                output,
                "    const __m256i {input} = _mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]);"
            )
            .unwrap();
            emit_vector_store(output, rd, result);
        } else {
            let input = format!("kbc_extadd_input_{pc}");
            let widened = if signed {
                format!("_mm_xor_si128({input}, _mm_set1_epi8((char)0x80))")
            } else {
                input.clone()
            };
            let sum = format!("_mm_maddubs_epi16({widened}, _mm_set1_epi8(1))");
            let result = if signed {
                format!("_mm_sub_epi16({sum}, _mm_set1_epi16(256))")
            } else {
                sum
            };
            writeln!(
                output,
                "    const __m128i {input} = _mm_loadu_si128((const __m128i *)(const void *)vr[{ra}]);"
            )
            .unwrap();
            emit_vector_store(
                output,
                rd,
                format!("_mm256_inserti128_si256(_mm256_setzero_si256(), {result}, 0)"),
            );
        }
    } else if vector_bytes == 32 {
        let input = format!("kbc_extadd_input_{pc}");
        let widened = if signed {
            input.clone()
        } else {
            format!("_mm256_xor_si256({input}, _mm256_set1_epi16((short)0x8000))")
        };
        let sum = format!("_mm256_madd_epi16({widened}, _mm256_set1_epi16(1))");
        let result = if signed {
            sum
        } else {
            format!("_mm256_add_epi32({sum}, _mm256_set1_epi32(65536))")
        };
        writeln!(
            output,
            "    const __m256i {input} = _mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]);"
        )
        .unwrap();
        emit_vector_store(output, rd, result);
    } else {
        let input = format!("kbc_extadd_input_{pc}");
        let widened = if signed {
            input.clone()
        } else {
            format!("_mm_xor_si128({input}, _mm_set1_epi16((short)0x8000))")
        };
        let sum = format!("_mm_madd_epi16({widened}, _mm_set1_epi16(1))");
        let result = if signed {
            sum
        } else {
            format!("_mm_add_epi32({sum}, _mm_set1_epi32(65536))")
        };
        writeln!(
            output,
            "    const __m128i {input} = _mm_loadu_si128((const __m128i *)(const void *)vr[{ra}]);"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_inserti128_si256(_mm256_setzero_si256(), {result}, 0)"),
        );
    }
    Ok(())
}

fn emit_vector_narrow_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
    width: usize,
    vector_bytes: usize,
) {
    let source_lanes = vector_bytes / width;
    let dest_width = width / 2;
    let type_signed = type4 % 2 == 0;
    writeln!(
        output,
        "    uint8_t kbc_narrow_a_{pc}[32], kbc_narrow_b_{pc}[32], kbc_narrow_out_{pc}[32] = {{0}};\n\
             \x20   memcpy(kbc_narrow_a_{pc}, vr[{ra}], 32u);\n\
             \x20   memcpy(kbc_narrow_b_{pc}, vr[{rb}], 32u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {source_lanes}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_src_a_{pc} = kbc_vread(kbc_narrow_a_{pc}, kbc_lane_{pc}, {width}u);\n\
             \x20       const uint64_t kbc_src_b_{pc} = kbc_vread(kbc_narrow_b_{pc}, kbc_lane_{pc}, {width}u);\n\
             \x20       uint64_t kbc_dst_a_{pc}, kbc_dst_b_{pc};"
    )
    .unwrap();
    if type4 == 8 {
        let convert = if flags == 0 {
            "kbc_f32_to_f16"
        } else {
            "kbc_f32_to_bf16"
        };
        writeln!(
            output,
            "        kbc_dst_a_{pc} = {convert}(kbc_bits_f32((uint32_t)kbc_src_a_{pc}));\n\
                 \x20       kbc_dst_b_{pc} = {convert}(kbc_bits_f32((uint32_t)kbc_src_b_{pc}));"
        )
        .unwrap();
    } else if type4 == 9 {
        writeln!(
            output,
            "        const float kbc_fa_{pc} = (float)kbc_bits_f64(kbc_src_a_{pc});\n\
                 \x20       const float kbc_fb_{pc} = (float)kbc_bits_f64(kbc_src_b_{pc});\n\
                 \x20       uint32_t kbc_fabits_{pc}, kbc_fbbits_{pc};\n\
                 \x20       memcpy(&kbc_fabits_{pc}, &kbc_fa_{pc}, sizeof(kbc_fabits_{pc}));\n\
                 \x20       memcpy(&kbc_fbbits_{pc}, &kbc_fb_{pc}, sizeof(kbc_fbbits_{pc}));\n\
                 \x20       kbc_dst_a_{pc} = kbc_fabits_{pc}; kbc_dst_b_{pc} = kbc_fbbits_{pc};"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "        kbc_dst_a_{pc} = kbc_narrow_integer(kbc_src_a_{pc}, {}u, {}u, {type_signed}, {});\n\
                 \x20       kbc_dst_b_{pc} = kbc_narrow_integer(kbc_src_b_{pc}, {}u, {}u, {type_signed}, {});",
            width * 8,
            dest_width * 8,
            flags == 1,
            width * 8,
            dest_width * 8,
            flags == 1,
        )
        .unwrap();
    }
    writeln!(
        output,
        "        kbc_vwrite(kbc_narrow_out_{pc}, kbc_lane_{pc}, {dest_width}u, kbc_dst_a_{pc});\n\
             \x20       kbc_vwrite(kbc_narrow_out_{pc}, {source_lanes}u + kbc_lane_{pc}, {dest_width}u, kbc_dst_b_{pc});\n\
             \x20   }}\n\
             \x20   memcpy(vr[{rd}], kbc_narrow_out_{pc}, 32u);"
    )
    .unwrap();
}

fn emit_vector_narrow_integer_avx2(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
    width: usize,
) {
    let mut scalar = String::new();
    emit_vector_narrow_scalar(&mut scalar, pc, rd, ra, rb, type4, flags, width, 32);
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m256i kbc_narrow_a_{pc} = {};\n\
         \x20   const __m256i kbc_narrow_b_{pc} = {};",
        emit_vector_load(ra),
        emit_vector_load(rb)
    )
    .unwrap();

    if width == 2 {
        let (a, b) = if flags == 0 {
            (
                format!("_mm256_and_si256(kbc_narrow_a_{pc}, _mm256_set1_epi16(0x00ff))"),
                format!("_mm256_and_si256(kbc_narrow_b_{pc}, _mm256_set1_epi16(0x00ff))"),
            )
        } else {
            (
                format!("_mm256_min_epu16(kbc_narrow_a_{pc}, _mm256_set1_epi16(255))"),
                format!("_mm256_min_epu16(kbc_narrow_b_{pc}, _mm256_set1_epi16(255))"),
            )
        };
        writeln!(
            output,
            "    const __m256i kbc_narrow_a16_{pc} = {a};\n\
             \x20   const __m256i kbc_narrow_b16_{pc} = {b};\n\
             \x20   const __m256i kbc_narrow_packed_{pc} = _mm256_packus_epi16(kbc_narrow_a16_{pc}, kbc_narrow_b16_{pc});"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_permute4x64_epi64(kbc_narrow_packed_{pc}, _MM_SHUFFLE(3, 1, 2, 0))"),
        );
    } else if width == 4 {
        let (a, b) = if flags == 0 {
            (
                format!("_mm256_and_si256(kbc_narrow_a_{pc}, _mm256_set1_epi32(0xffff))"),
                format!("_mm256_and_si256(kbc_narrow_b_{pc}, _mm256_set1_epi32(0xffff))"),
            )
        } else {
            (
                format!("_mm256_min_epu32(kbc_narrow_a_{pc}, _mm256_set1_epi32(65535))"),
                format!("_mm256_min_epu32(kbc_narrow_b_{pc}, _mm256_set1_epi32(65535))"),
            )
        };
        writeln!(
            output,
            "    const __m256i kbc_narrow_a32_{pc} = {a};\n\
             \x20   const __m256i kbc_narrow_b32_{pc} = {b};\n\
             \x20   const __m256i kbc_narrow_packed_{pc} = _mm256_packus_epi32(kbc_narrow_a32_{pc}, kbc_narrow_b32_{pc});"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_permute4x64_epi64(kbc_narrow_packed_{pc}, _MM_SHUFFLE(3, 1, 2, 0))"),
        );
    } else {
        let signed = type4 % 2 == 0;
        if flags == 1 && signed {
            writeln!(
                output,
                "    const __m256i kbc_narrow_a_low_{pc} = _mm256_cmpgt_epi64(_mm256_set1_epi64x(INT32_MIN), kbc_narrow_a_{pc});\n\
                 \x20   const __m256i kbc_narrow_a_high_{pc} = _mm256_cmpgt_epi64(kbc_narrow_a_{pc}, _mm256_set1_epi64x(INT32_MAX));\n\
                 \x20   const __m256i kbc_narrow_b_low_{pc} = _mm256_cmpgt_epi64(_mm256_set1_epi64x(INT32_MIN), kbc_narrow_b_{pc});\n\
                 \x20   const __m256i kbc_narrow_b_high_{pc} = _mm256_cmpgt_epi64(kbc_narrow_b_{pc}, _mm256_set1_epi64x(INT32_MAX));\n\
                 \x20   const __m256i kbc_narrow_a_clamped_{pc} = _mm256_blendv_epi8(_mm256_blendv_epi8(kbc_narrow_a_{pc}, _mm256_set1_epi64x(INT32_MIN), kbc_narrow_a_low_{pc}), _mm256_set1_epi64x(INT32_MAX), kbc_narrow_a_high_{pc});\n\
                 \x20   const __m256i kbc_narrow_b_clamped_{pc} = _mm256_blendv_epi8(_mm256_blendv_epi8(kbc_narrow_b_{pc}, _mm256_set1_epi64x(INT32_MIN), kbc_narrow_b_low_{pc}), _mm256_set1_epi64x(INT32_MAX), kbc_narrow_b_high_{pc});"
            )
            .unwrap();
        } else if flags == 1 {
            let sign = "_mm256_set1_epi64x((long long)UINT64_C(0x8000000000000000))";
            writeln!(
                output,
                "    const __m256i kbc_narrow_sign_{pc} = {sign};\n\
                 \x20   const __m256i kbc_narrow_limit_{pc} = _mm256_set1_epi64x(4294967295LL);\n\
                 \x20   const __m256i kbc_narrow_over_a_{pc} = _mm256_cmpgt_epi64(_mm256_xor_si256(kbc_narrow_a_{pc}, kbc_narrow_sign_{pc}), _mm256_xor_si256(kbc_narrow_limit_{pc}, kbc_narrow_sign_{pc}));\n\
                 \x20   const __m256i kbc_narrow_over_b_{pc} = _mm256_cmpgt_epi64(_mm256_xor_si256(kbc_narrow_b_{pc}, kbc_narrow_sign_{pc}), _mm256_xor_si256(kbc_narrow_limit_{pc}, kbc_narrow_sign_{pc}));\n\
                 \x20   const __m256i kbc_narrow_a_clamped_{pc} = _mm256_blendv_epi8(kbc_narrow_a_{pc}, kbc_narrow_limit_{pc}, kbc_narrow_over_a_{pc});\n\
                 \x20   const __m256i kbc_narrow_b_clamped_{pc} = _mm256_blendv_epi8(kbc_narrow_b_{pc}, kbc_narrow_limit_{pc}, kbc_narrow_over_b_{pc});"
            )
            .unwrap();
        } else {
            writeln!(
                output,
                "    const __m256i kbc_narrow_a_clamped_{pc} = kbc_narrow_a_{pc};\n\
                 \x20   const __m256i kbc_narrow_b_clamped_{pc} = kbc_narrow_b_{pc};"
            )
            .unwrap();
        }
        writeln!(
            output,
            "    const __m256i kbc_narrow_a_words_{pc} = _mm256_permutevar8x32_epi32(kbc_narrow_a_clamped_{pc}, _mm256_setr_epi32(0, 2, 4, 6, 0, 2, 4, 6));\n\
             \x20   const __m256i kbc_narrow_b_words_{pc} = _mm256_permutevar8x32_epi32(kbc_narrow_b_clamped_{pc}, _mm256_setr_epi32(0, 2, 4, 6, 0, 2, 4, 6));\n\
             \x20   __m256i kbc_narrow_out_{pc} = _mm256_castsi128_si256(_mm256_castsi256_si128(kbc_narrow_a_words_{pc}));\n\
             \x20   kbc_narrow_out_{pc} = _mm256_inserti128_si256(kbc_narrow_out_{pc}, _mm256_castsi256_si128(kbc_narrow_b_words_{pc}), 1);"
        )
        .unwrap();
        emit_vector_store(output, rd, format!("kbc_narrow_out_{pc}"));
    }
}

fn emit_vector_narrow_fp_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    convert: &str,
) {
    writeln!(
        output,
        "    uint8_t kbc_narrow_a_{pc}[32], kbc_narrow_b_{pc}[32], kbc_narrow_out_{pc}[32] = {{0}};\n\
         \x20   memcpy(kbc_narrow_a_{pc}, vr[{ra}], 32u);\n\
         \x20   memcpy(kbc_narrow_b_{pc}, vr[{rb}], 32u);\n\
         \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < 8u; ++kbc_lane_{pc}) {{\n\
         \x20       const uint32_t kbc_bits_a_{pc} = (uint32_t)kbc_vread(kbc_narrow_a_{pc}, kbc_lane_{pc}, 4u);\n\
         \x20       const uint32_t kbc_bits_b_{pc} = (uint32_t)kbc_vread(kbc_narrow_b_{pc}, kbc_lane_{pc}, 4u);\n\
         \x20       const uint16_t kbc_narrow_a_value_{pc} = {convert}(kbc_bits_f32(kbc_bits_a_{pc}));\n\
         \x20       const uint16_t kbc_narrow_b_value_{pc} = {convert}(kbc_bits_f32(kbc_bits_b_{pc}));\n\
         \x20       kbc_vwrite(kbc_narrow_out_{pc}, kbc_lane_{pc}, 2u, kbc_narrow_a_value_{pc});\n\
         \x20       kbc_vwrite(kbc_narrow_out_{pc}, 8u + kbc_lane_{pc}, 2u, kbc_narrow_b_value_{pc});\n\
         \x20   }}\n\
         \x20   memcpy(vr[{rd}], kbc_narrow_out_{pc}, 32u);"
    )
    .unwrap();
}

fn emit_vector_narrow_f16(output: &mut String, pc: usize, rd: usize, ra: usize, rb: usize) {
    let mut scalar = String::new();
    emit_vector_narrow_fp_scalar(&mut scalar, pc, rd, ra, rb, "kbc_f32_to_f16");
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m128i kbc_narrow_f16_a_{pc} = _mm256_cvtps_ph(\n\
         \x20       _mm256_loadu_ps((const float *)(const void *)vr[{ra}]),\n\
         \x20       _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC);\n\
         \x20   const __m128i kbc_narrow_f16_b_{pc} = _mm256_cvtps_ph(\n\
         \x20       _mm256_loadu_ps((const float *)(const void *)vr[{rb}]),\n\
         \x20       _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC);\n\
         \x20   __m256i kbc_narrow_f16_out_{pc} = _mm256_castsi128_si256(kbc_narrow_f16_a_{pc});\n\
         \x20   kbc_narrow_f16_out_{pc} = _mm256_inserti128_si256(kbc_narrow_f16_out_{pc}, kbc_narrow_f16_b_{pc}, 1);"
    )
    .unwrap();
    emit_vector_store(output, rd, format!("kbc_narrow_f16_out_{pc}"));
}

fn emit_vector_narrow_bf16(output: &mut String, pc: usize, rd: usize, ra: usize, rb: usize) {
    let mut scalar = String::new();
    emit_vector_narrow_fp_scalar(&mut scalar, pc, rd, ra, rb, "kbc_f32_to_bf16");
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m256i kbc_bf16_a_bits_{pc} = {};\n\
         \x20   const __m256i kbc_bf16_b_bits_{pc} = {};",
        emit_vector_load(ra),
        emit_vector_load(rb)
    )
    .unwrap();
    for side in ["a", "b"] {
        writeln!(
            output,
            "    const __m256i kbc_bf16_{side}_abs_{pc} = _mm256_and_si256(kbc_bf16_{side}_bits_{pc}, _mm256_set1_epi32(0x7fffffff));\n\
             \x20   const __m256i kbc_bf16_{side}_nan_{pc} = _mm256_cmpgt_epi32(kbc_bf16_{side}_abs_{pc}, _mm256_set1_epi32(0x7f800000));\n\
             \x20   const __m256i kbc_bf16_{side}_bias_{pc} = _mm256_add_epi32(_mm256_set1_epi32(0x7fff), _mm256_and_si256(_mm256_srli_epi32(kbc_bf16_{side}_bits_{pc}, 16), _mm256_set1_epi32(1)));\n\
             \x20   const __m256i kbc_bf16_{side}_rounded_{pc} = _mm256_srli_epi32(_mm256_add_epi32(kbc_bf16_{side}_bits_{pc}, kbc_bf16_{side}_bias_{pc}), 16);\n\
             \x20   const __m256i kbc_bf16_{side}_nan_value_{pc} = _mm256_or_si256(_mm256_srli_epi32(kbc_bf16_{side}_bits_{pc}, 16), _mm256_set1_epi32(0x40));\n\
             \x20   const __m256i kbc_bf16_{side}_value_{pc} = _mm256_blendv_epi8(kbc_bf16_{side}_rounded_{pc}, kbc_bf16_{side}_nan_value_{pc}, kbc_bf16_{side}_nan_{pc});\n\
             \x20   const __m256i kbc_bf16_{side}_centered_{pc} = _mm256_sub_epi32(kbc_bf16_{side}_value_{pc}, _mm256_set1_epi32(32768));"
        )
        .unwrap();
    }
    writeln!(
        output,
        "    const __m256i kbc_bf16_packed_{pc} = _mm256_packs_epi32(kbc_bf16_a_centered_{pc}, kbc_bf16_b_centered_{pc});\n\
         \x20   const __m256i kbc_bf16_ordered_{pc} = _mm256_permute4x64_epi64(kbc_bf16_packed_{pc}, _MM_SHUFFLE(3, 1, 2, 0));"
    )
    .unwrap();
    emit_vector_store(
        output,
        rd,
        format!("_mm256_xor_si256(kbc_bf16_ordered_{pc}, _mm256_set1_epi16(INT16_MIN))"),
    );
}

fn emit_vector_widen_fp16_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    flags: u8,
    vector_bytes: usize,
) {
    writeln!(
        output,
        "    uint8_t kbc_widen_source_{pc}[32]; memcpy(kbc_widen_source_{pc}, vr[{ra}], 32u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const unsigned kbc_source_lane_{pc} = {}u * {}u + kbc_lane_{pc};\n\
             \x20       const uint16_t kbc_half_{pc} = (uint16_t)kbc_vread(kbc_widen_source_{pc}, kbc_source_lane_{pc}, 2u);\n\
             \x20       const float kbc_float_{pc} = {};\n\
             \x20       uint32_t kbc_bits_{pc}; memcpy(&kbc_bits_{pc}, &kbc_float_{pc}, sizeof(kbc_bits_{pc}));\n\
             \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, 4u, kbc_bits_{pc});\n\
             \x20   }}",
        vector_bytes / 4,
        flags,
        vector_bytes / 4,
        if type4 == 0xA {
            format!("kbc_f16_to_f32(kbc_half_{pc})")
        } else {
            format!("kbc_bf16_to_f32(kbc_half_{pc})")
        }
    )
    .unwrap();
}

fn emit_vector_average_fallback(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    width: usize,
) {
    let signed = type4 % 2 == 0;
    let expression = if signed {
        format!(
            "(uint64_t)kbc_avg_s64(kbc_vsign(kbc_a_{pc}, {}u), kbc_vsign(kbc_b_{pc}, {}u))",
            width * 8,
            width * 8
        )
    } else {
        format!("kbc_avg_u64(kbc_a_{pc}, kbc_b_{pc})")
    };
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_a_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);\n\
             \x20       const uint64_t kbc_b_{pc} = kbc_vread(vr[{rb}], kbc_lane_{pc}, {width}u);\n\
             \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, {expression} & kbc_vmask({width}u));\n\
             \x20   }}",
        32 / width
    )
    .unwrap();
}

fn emit_vector_average_avx2(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    width: usize,
) {
    let signed = type4 % 2 == 0;
    let suffix = if width == 4 { "epi32" } else { "epi64" };
    let one = if width == 4 {
        "_mm256_set1_epi32(1)"
    } else {
        "_mm256_set1_epi64x(1)"
    };
    let shift = if signed && width == 4 {
        format!("_mm256_srai_epi32(kbc_average_xor_{pc}, 1)")
    } else if signed {
        format!(
            "_mm256_or_si256(_mm256_srli_epi64(kbc_average_xor_{pc}, 1), _mm256_and_si256(_mm256_cmpgt_epi64(_mm256_setzero_si256(), kbc_average_xor_{pc}), _mm256_set1_epi64x(INT64_MIN)))"
        )
    } else if width == 4 {
        format!("_mm256_srli_epi32(kbc_average_xor_{pc}, 1)")
    } else {
        format!("_mm256_srli_epi64(kbc_average_xor_{pc}, 1)")
    };
    let mut scalar = String::new();
    emit_vector_average_fallback(&mut scalar, pc, rd, ra, rb, type4, width);
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m256i kbc_average_a_{pc} = {};\n\
         \x20   const __m256i kbc_average_b_{pc} = {};\n\
         \x20   const __m256i kbc_average_xor_{pc} = _mm256_xor_si256(kbc_average_a_{pc}, kbc_average_b_{pc});\n\
         \x20   const __m256i kbc_average_floor_{pc} = _mm256_add_{suffix}(\n\
         \x20       _mm256_and_si256(kbc_average_a_{pc}, kbc_average_b_{pc}), {shift});\n\
         \x20   const __m256i kbc_average_odd_{pc} = _mm256_and_si256(kbc_average_xor_{pc}, {one});",
        emit_vector_load(ra),
        emit_vector_load(rb),
    )
    .unwrap();
    emit_vector_store(
        output,
        rd,
        format!("_mm256_add_{suffix}(kbc_average_floor_{pc}, kbc_average_odd_{pc})"),
    );
}

fn emit_vector_gather(
    output: &mut String,
    pc: usize,
    rd: usize,
    base_reg: usize,
    index_reg: usize,
    type4: u8,
    flags: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width = vector_width(type4).ok_or_else(|| KbcError("invalid vector gather type".into()))?;
    let lanes = vector_bytes / width;
    let scale = flags & 3;
    let masked = flags & 4 != 0;
    let unsigned_index = flags & 8 != 0;
    emit_vector_gather_scalar(
        output,
        pc,
        rd,
        base_reg,
        index_reg,
        width,
        lanes,
        scale,
        masked,
        unsigned_index,
    );
    Ok(())
}

fn emit_vector_gather_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    base_reg: usize,
    index_reg: usize,
    width: usize,
    lanes: usize,
    scale: u8,
    masked: bool,
    unsigned_index: bool,
) {
    writeln!(
        output,
        "    uint8_t kbc_gather_indices_{pc}[32], kbc_gather_result_{pc}[32] = {{0}};\n\
             \x20   memcpy(kbc_gather_indices_{pc}, vr[{index_reg}], 32u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {lanes}u; ++kbc_lane_{pc}) {{\n\
             \x20       const unsigned kbc_offset_{pc} = kbc_lane_{pc} * {width}u;\n\
             \x20       if ({}) {{\n\
             \x20           const uint64_t kbc_index_{pc} = kbc_vread(kbc_gather_indices_{pc}, kbc_lane_{pc}, {width}u);\n\
             \x20           const uint64_t kbc_addr_{pc} = kbc_vgather_address(r[{base_reg}], kbc_index_{pc}, {width}u, {scale}u, {unsigned_index});\n\
             \x20           memcpy(kbc_gather_result_{pc} + kbc_offset_{pc}, kbc_read_ptr(kbc_addr_{pc}, {width}u), {width}u);\n\
             \x20       }}\n\
             \x20   }}\n\
             \x20   memcpy(vr[{rd}], kbc_gather_result_{pc}, 32u);",
        if masked {
            format!("vr[14][kbc_offset_{pc}] != 0")
        } else {
            "true".to_owned()
        }
    )
    .unwrap();
}

fn emit_vector_dot4(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    rc: usize,
    flags: u8,
) -> Result<(), KbcError> {
    let mode = flags & 3;
    let mut scalar = String::new();
    emit_vector_dot4_scalar(&mut scalar, pc, rd, ra, rb, rc, flags)?;
    output.push_str("    /* Scalar fallback retained for reference:\n");
    for line in scalar.lines() {
        writeln!(output, "     * {line}").unwrap();
    }
    output.push_str("     */\n");

    let extend_a = if mode == 0 {
        "_mm256_cvtepi8_epi16"
    } else {
        "_mm256_cvtepu8_epi16"
    };
    let extend_b = if mode == 1 {
        "_mm256_cvtepu8_epi16"
    } else {
        "_mm256_cvtepi8_epi16"
    };
    writeln!(
        output,
        "    const __m256i kbc_dot_a_{pc} = {};\n\
         \x20   const __m256i kbc_dot_b_{pc} = {};\n\
         \x20   const __m256i kbc_dot_c_{pc} = {};\n\
         \x20   const __m128i kbc_dot_a_lo_{pc} = _mm256_castsi256_si128(kbc_dot_a_{pc});\n\
         \x20   const __m128i kbc_dot_a_hi_{pc} = _mm256_extracti128_si256(kbc_dot_a_{pc}, 1);\n\
         \x20   const __m128i kbc_dot_b_lo_{pc} = _mm256_castsi256_si128(kbc_dot_b_{pc});\n\
         \x20   const __m128i kbc_dot_b_hi_{pc} = _mm256_extracti128_si256(kbc_dot_b_{pc}, 1);\n\
         \x20   const __m256i kbc_dot_a_lo16_{pc} = {extend_a}(kbc_dot_a_lo_{pc});\n\
         \x20   const __m256i kbc_dot_a_hi16_{pc} = {extend_a}(kbc_dot_a_hi_{pc});\n\
         \x20   const __m256i kbc_dot_b_lo16_{pc} = {extend_b}(kbc_dot_b_lo_{pc});\n\
         \x20   const __m256i kbc_dot_b_hi16_{pc} = {extend_b}(kbc_dot_b_hi_{pc});\n\
         \x20   const __m256i kbc_dot_raw_lo_{pc} = _mm256_mullo_epi16(kbc_dot_a_lo16_{pc}, kbc_dot_b_lo16_{pc});\n\
         \x20   const __m256i kbc_dot_raw_hi_{pc} = _mm256_mullo_epi16(kbc_dot_a_hi16_{pc}, kbc_dot_b_hi16_{pc});",
        emit_vector_load(ra),
        emit_vector_load(rb),
        emit_vector_load(rc),
    )
    .unwrap();
    if mode == 1 {
        writeln!(
            output,
            "    const __m256i kbc_dot_products_lo_{pc} = _mm256_xor_si256(kbc_dot_raw_lo_{pc}, _mm256_set1_epi16(INT16_MIN));\n\
             \x20   const __m256i kbc_dot_products_hi_{pc} = _mm256_xor_si256(kbc_dot_raw_hi_{pc}, _mm256_set1_epi16(INT16_MIN));"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "    const __m256i kbc_dot_products_lo_{pc} = kbc_dot_raw_lo_{pc};\n\
             \x20   const __m256i kbc_dot_products_hi_{pc} = kbc_dot_raw_hi_{pc};"
        )
        .unwrap();
    }
    writeln!(
        output,
        "    const __m256i kbc_dot_pairs_lo_{pc} = _mm256_madd_epi16(kbc_dot_products_lo_{pc}, _mm256_set1_epi16(1));\n\
         \x20   const __m256i kbc_dot_pairs_hi_{pc} = _mm256_madd_epi16(kbc_dot_products_hi_{pc}, _mm256_set1_epi16(1));\n\
         \x20   const __m256i kbc_dot_sums_lo_{pc} = _mm256_hadd_epi32(kbc_dot_pairs_lo_{pc}, kbc_dot_pairs_lo_{pc});\n\
         \x20   const __m256i kbc_dot_sums_hi_{pc} = _mm256_hadd_epi32(kbc_dot_pairs_hi_{pc}, kbc_dot_pairs_hi_{pc});\n\
         \x20   const __m256i kbc_dot_lanes_lo_{pc} = _mm256_permutevar8x32_epi32(kbc_dot_sums_lo_{pc}, _mm256_setr_epi32(0, 1, 4, 5, 0, 1, 4, 5));\n\
         \x20   const __m256i kbc_dot_lanes_hi_{pc} = _mm256_permutevar8x32_epi32(kbc_dot_sums_hi_{pc}, _mm256_setr_epi32(0, 1, 4, 5, 0, 1, 4, 5));\n\
         \x20   const __m256i kbc_dot_vector_{pc} = _mm256_permute2x128_si256(kbc_dot_lanes_lo_{pc}, kbc_dot_lanes_hi_{pc}, 0x20);"
    )
    .unwrap();
    if mode == 1 {
        output.push_str("    const __m256i kbc_dot_corrected_");
        write!(
            output,
            "{pc} = _mm256_add_epi32(kbc_dot_vector_{pc}, _mm256_set1_epi32(131072));\n"
        )
        .unwrap();
    }
    let dot = if mode == 1 {
        format!("kbc_dot_corrected_{pc}")
    } else {
        format!("kbc_dot_vector_{pc}")
    };
    writeln!(
        output,
        "    const __m256i kbc_dot_acc_{pc} = _mm256_add_epi32(kbc_dot_c_{pc}, {dot});"
    )
    .unwrap();
    if flags & 4 != 0 {
        if mode == 1 {
            writeln!(
                output,
                "    const __m256i kbc_dot_unsigned_sign_{pc} = _mm256_set1_epi32((int)0x80000000u);\n\
                 \x20   const __m256i kbc_dot_overflow_{pc} = _mm256_cmpgt_epi32(\n\
                 \x20       _mm256_xor_si256(kbc_dot_c_{pc}, kbc_dot_unsigned_sign_{pc}),\n\
                 \x20       _mm256_xor_si256(kbc_dot_acc_{pc}, kbc_dot_unsigned_sign_{pc}));\n\
                 \x20   const __m256i kbc_dot_result_{pc} = _mm256_blendv_epi8(kbc_dot_acc_{pc}, _mm256_set1_epi32(-1), kbc_dot_overflow_{pc});"
            )
            .unwrap();
        } else {
            writeln!(
                output,
                "    const __m256i kbc_dot_overflow_bits_{pc} = _mm256_and_si256(\n\
                 \x20       _mm256_xor_si256(kbc_dot_c_{pc}, kbc_dot_acc_{pc}),\n\
                 \x20       _mm256_xor_si256({dot}, kbc_dot_acc_{pc}));\n\
                 \x20   const __m256i kbc_dot_overflow_{pc} = _mm256_cmpgt_epi32(_mm256_setzero_si256(), kbc_dot_overflow_bits_{pc});\n\
                 \x20   const __m256i kbc_dot_limit_{pc} = _mm256_blendv_epi8(_mm256_set1_epi32(INT32_MAX), _mm256_set1_epi32(INT32_MIN), _mm256_srai_epi32(kbc_dot_c_{pc}, 31));\n\
                 \x20   const __m256i kbc_dot_result_{pc} = _mm256_blendv_epi8(kbc_dot_acc_{pc}, kbc_dot_limit_{pc}, kbc_dot_overflow_{pc});"
            )
            .unwrap();
        }
        emit_vector_store(output, rd, format!("kbc_dot_result_{pc}"));
    } else {
        emit_vector_store(output, rd, format!("kbc_dot_acc_{pc}"));
    }
    Ok(())
}

fn emit_vector_dot4_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    rc: usize,
    flags: u8,
) -> Result<(), KbcError> {
    let mode = flags & 3;
    if mode > 2 || flags & !7 != 0 {
        return Err(KbcError("invalid vdot4 flags".into()));
    }
    writeln!(
        output,
        "    uint8_t kbc_dot_a_{pc}[32], kbc_dot_b_{pc}[32], kbc_dot_c_{pc}[32], kbc_dot_out_{pc}[32] = {{0}};\n\
             \x20   memcpy(kbc_dot_a_{pc}, vr[{ra}], 32u); memcpy(kbc_dot_b_{pc}, vr[{rb}], 32u); memcpy(kbc_dot_c_{pc}, vr[{rc}], 32u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < 8u; ++kbc_lane_{pc}) {{\n\
             \x20       const unsigned kbc_offset_{pc} = kbc_lane_{pc} * 4u;\n\
             \x20       uint32_t kbc_acc_{pc}; memcpy(&kbc_acc_{pc}, kbc_dot_c_{pc} + kbc_offset_{pc}, 4u);"
    )
    .unwrap();
    if mode == 1 {
        writeln!(
            output,
            "        uint64_t kbc_sum_{pc} = kbc_acc_{pc};\n\
                 \x20       for (unsigned kbc_byte_{pc} = 0; kbc_byte_{pc} < 4u; ++kbc_byte_{pc}) {{\n\
                 \x20           kbc_sum_{pc} += (uint64_t)kbc_dot_a_{pc}[kbc_offset_{pc} + kbc_byte_{pc}] * (uint64_t)kbc_dot_b_{pc}[kbc_offset_{pc} + kbc_byte_{pc}];\n\
                 \x20       }}\n\
                 \x20       uint32_t kbc_result_{pc} = (uint32_t)kbc_sum_{pc};"
        )
        .unwrap();
        if flags & 4 != 0 {
            output.push_str("        if (kbc_sum_");
            write!(output, "{pc} > UINT32_MAX) kbc_result_{pc} = UINT32_MAX;\n").unwrap();
        }
    } else {
        writeln!(
            output,
            "        int64_t kbc_sum_{pc} = (int32_t)kbc_acc_{pc};\n\
                 \x20       for (unsigned kbc_byte_{pc} = 0; kbc_byte_{pc} < 4u; ++kbc_byte_{pc}) {{\n\
                 \x20           const int64_t kbc_a_{pc} = {};\n\
                 \x20           const int64_t kbc_b_{pc} = (int8_t)kbc_dot_b_{pc}[kbc_offset_{pc} + kbc_byte_{pc}];\n\
                 \x20           kbc_sum_{pc} += kbc_a_{pc} * kbc_b_{pc};\n\
                 \x20       }}",
            if mode == 0 {
                format!("(int8_t)kbc_dot_a_{pc}[kbc_offset_{pc} + kbc_byte_{pc}]")
            } else {
                format!("(int64_t)kbc_dot_a_{pc}[kbc_offset_{pc} + kbc_byte_{pc}]")
            }
        )
        .unwrap();
        if flags & 4 != 0 {
            writeln!(
                output,
                "        if (kbc_sum_{pc} < INT32_MIN) kbc_sum_{pc} = INT32_MIN;\n\
                     \x20       if (kbc_sum_{pc} > INT32_MAX) kbc_sum_{pc} = INT32_MAX;"
            )
            .unwrap();
        }
        writeln!(
            output,
            "        const uint32_t kbc_result_{pc} = (uint32_t)kbc_sum_{pc};"
        )
        .unwrap();
    }
    writeln!(
        output,
        "        memcpy(kbc_dot_out_{pc} + kbc_offset_{pc}, &kbc_result_{pc}, 4u);\n\
             \x20   }}\n\
             \x20   memcpy(vr[{rd}], kbc_dot_out_{pc}, 32u);"
    )
    .unwrap();
    Ok(())
}
