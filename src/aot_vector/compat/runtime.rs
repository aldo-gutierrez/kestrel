use std::fmt::Write as _;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RuntimeRequirements {
    pub(crate) mask_bits: bool,
    pub(crate) bit_helpers: bool,
}

pub(crate) fn emit_runtime_helpers(output: &mut String, requirements: RuntimeRequirements) {
    if requirements.mask_bits {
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
    }
    if requirements.bit_helpers {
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
}

pub(crate) fn emit_pause(output: &mut String) {
    writeln!(output, "    _mm_pause();").unwrap();
}
