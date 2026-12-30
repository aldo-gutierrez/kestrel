pub(crate) fn emit_compatibility_layer(output: &mut String) {
    output.push_str(
        r#"static inline __m128i kbc_sse2_extend128(
        __m128i input, unsigned source_width, unsigned destination_width, bool signed_lanes) {
    uint8_t source[16], destination[16] = {0};
    memcpy(source, &input, sizeof(source));
    const unsigned lanes = 16u / destination_width;
    for (unsigned lane = 0; lane < lanes; ++lane) {
        uint64_t value = 0;
        memcpy(&value, source + lane * source_width, source_width);
        if (signed_lanes) value = (uint64_t)kbc_avx1_signed(value, source_width);
        memcpy(destination + lane * destination_width, &value, destination_width);
    }
    return _mm_loadu_si128((const __m128i *)(const void *)destination);
}

static inline __m128i kbc_sse2_blendv_epi8(__m128i a, __m128i b, __m128i mask) {
    uint8_t av[16], bv[16], mv[16], result[16];
    _mm_storeu_si128((__m128i *)(void *)av, a);
    _mm_storeu_si128((__m128i *)(void *)bv, b);
    _mm_storeu_si128((__m128i *)(void *)mv, mask);
    for (unsigned lane = 0; lane < 16u; ++lane) {
        result[lane] = (mv[lane] & 0x80u) != 0 ? bv[lane] : av[lane];
    }
    return _mm_loadu_si128((const __m128i *)(const void *)result);
}

static inline __m128i kbc_sse2_mullo_epi32(__m128i a, __m128i b) {
    uint32_t av[4], bv[4], result[4];
    _mm_storeu_si128((__m128i *)(void *)av, a);
    _mm_storeu_si128((__m128i *)(void *)bv, b);
    for (unsigned lane = 0; lane < 4u; ++lane) result[lane] = av[lane] * bv[lane];
    return _mm_loadu_si128((const __m128i *)(const void *)result);
}

static inline __m128i kbc_sse2_mul_epi32(__m128i a, __m128i b) {
    uint32_t av[4], bv[4];
    int64_t result[2];
    _mm_storeu_si128((__m128i *)(void *)av, a);
    _mm_storeu_si128((__m128i *)(void *)bv, b);
    for (unsigned lane = 0; lane < 2u; ++lane) {
        result[lane] = kbc_avx1_signed(av[lane * 2u], 4u)
            * kbc_avx1_signed(bv[lane * 2u], 4u);
    }
    return _mm_loadu_si128((const __m128i *)(const void *)result);
}

static inline __m128i kbc_sse2_maddubs_epi16(__m128i a, __m128i b) {
    uint8_t av[16], bv[16];
    int16_t result[8];
    _mm_storeu_si128((__m128i *)(void *)av, a);
    _mm_storeu_si128((__m128i *)(void *)bv, b);
    for (unsigned lane = 0; lane < 8u; ++lane) {
        const int64_t sum =
            (int64_t)av[lane * 2u] * kbc_avx1_signed(bv[lane * 2u], 1u)
            + (int64_t)av[lane * 2u + 1u] * kbc_avx1_signed(bv[lane * 2u + 1u], 1u);
        const int64_t clamped = sum < INT16_MIN ? INT16_MIN
            : sum > INT16_MAX ? INT16_MAX : sum;
        result[lane] = (int16_t)clamped;
    }
    return _mm_loadu_si128((const __m128i *)(const void *)result);
}

static inline __m128i kbc_sse2_mulhrs_epi16(__m128i a, __m128i b) {
    int16_t av[8], bv[8], result[8];
    _mm_storeu_si128((__m128i *)(void *)av, a);
    _mm_storeu_si128((__m128i *)(void *)bv, b);
    for (unsigned lane = 0; lane < 8u; ++lane) {
        const int64_t product = (int64_t)av[lane] * bv[lane];
        const int64_t numerator = product + 0x4000;
        const int64_t rounded = numerator >= 0
            ? numerator / 0x8000
            : -((-numerator + 0x7FFF) / 0x8000);
        result[lane] = (int16_t)(rounded < INT16_MIN ? INT16_MIN
            : rounded > INT16_MAX ? INT16_MAX : rounded);
    }
    return _mm_loadu_si128((const __m128i *)(const void *)result);
}

#define _mm_blendv_epi8(a, b, m) kbc_sse2_blendv_epi8((a), (b), (m))
#define _mm_cvtepi8_epi16(a) kbc_sse2_extend128((a), 1u, 2u, true)
#define _mm_cvtepu8_epi16(a) kbc_sse2_extend128((a), 1u, 2u, false)
#define _mm_cvtepi16_epi32(a) kbc_sse2_extend128((a), 2u, 4u, true)
#define _mm_cvtepu16_epi32(a) kbc_sse2_extend128((a), 2u, 4u, false)
#define _mm_cvtepi32_epi64(a) kbc_sse2_extend128((a), 4u, 8u, true)
#define _mm_cvtepu32_epi64(a) kbc_sse2_extend128((a), 4u, 8u, false)
#define _mm_mullo_epi32(a, b) kbc_sse2_mullo_epi32((a), (b))
#define _mm_mul_epi32(a, b) kbc_sse2_mul_epi32((a), (b))
#define _mm_maddubs_epi16(a, b) kbc_sse2_maddubs_epi16((a), (b))
#define _mm_mulhrs_epi16(a, b) kbc_sse2_mulhrs_epi16((a), (b))

"#,
    );
}
