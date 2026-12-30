pub(crate) fn emit_compatibility_layer(output: &mut String) {
    output.push_str(
        r#"typedef struct {
    float lane[8];
} kbc_sse41_f32x8;

typedef struct {
    double lane[4];
} kbc_sse41_f64x4;

#define __m256 kbc_sse41_f32x8
#define __m256d kbc_sse41_f64x4

static inline kbc_sse41_f32x8 kbc_sse41_load_ps(const float *source) {
    kbc_sse41_f32x8 result;
    memcpy(&result, source, sizeof(result));
    return result;
}

static inline kbc_sse41_f64x4 kbc_sse41_load_pd(const double *source) {
    kbc_sse41_f64x4 result;
    memcpy(&result, source, sizeof(result));
    return result;
}

static inline void kbc_sse41_store_ps(float *destination, kbc_sse41_f32x8 value) {
    memcpy(destination, &value, sizeof(value));
}

static inline void kbc_sse41_store_pd(double *destination, kbc_sse41_f64x4 value) {
    memcpy(destination, &value, sizeof(value));
}

static inline kbc_sse41_f32x8 kbc_sse41_set1_ps(float value) {
    kbc_sse41_f32x8 result;
    for (unsigned lane = 0; lane < 8u; ++lane) result.lane[lane] = value;
    return result;
}

static inline kbc_sse41_f64x4 kbc_sse41_set1_pd(double value) {
    kbc_sse41_f64x4 result;
    for (unsigned lane = 0; lane < 4u; ++lane) result.lane[lane] = value;
    return result;
}

static inline kbc_sse41_f32x8 kbc_sse41_binary_ps(
        kbc_sse41_f32x8 a, kbc_sse41_f32x8 b, unsigned operation) {
    kbc_sse41_f32x8 result;
    for (unsigned lane = 0; lane < 8u; ++lane) {
        switch (operation) {
            case 0: result.lane[lane] = a.lane[lane] + b.lane[lane]; break;
            case 1: result.lane[lane] = a.lane[lane] - b.lane[lane]; break;
            case 2: result.lane[lane] = a.lane[lane] * b.lane[lane]; break;
            default: result.lane[lane] = a.lane[lane] / b.lane[lane]; break;
        }
    }
    return result;
}

static inline kbc_sse41_f64x4 kbc_sse41_binary_pd(
        kbc_sse41_f64x4 a, kbc_sse41_f64x4 b, unsigned operation) {
    kbc_sse41_f64x4 result;
    for (unsigned lane = 0; lane < 4u; ++lane) {
        switch (operation) {
            case 0: result.lane[lane] = a.lane[lane] + b.lane[lane]; break;
            case 1: result.lane[lane] = a.lane[lane] - b.lane[lane]; break;
            case 2: result.lane[lane] = a.lane[lane] * b.lane[lane]; break;
            default: result.lane[lane] = a.lane[lane] / b.lane[lane]; break;
        }
    }
    return result;
}

static inline kbc_sse41_f32x8 kbc_sse41_sqrt_ps(kbc_sse41_f32x8 value) {
    for (unsigned lane = 0; lane < 8u; ++lane) value.lane[lane] = sqrtf(value.lane[lane]);
    return value;
}

static inline kbc_sse41_f64x4 kbc_sse41_sqrt_pd(kbc_sse41_f64x4 value) {
    for (unsigned lane = 0; lane < 4u; ++lane) value.lane[lane] = sqrt(value.lane[lane]);
    return value;
}

static inline float kbc_sse41_min_ps(float a, float b) {
    return isnan(a) || isnan(b) || a >= b ? b : a;
}

static inline float kbc_sse41_max_ps(float a, float b) {
    return isnan(a) || isnan(b) || a <= b ? b : a;
}

static inline double kbc_sse41_min_pd(double a, double b) {
    return isnan(a) || isnan(b) || a >= b ? b : a;
}

static inline double kbc_sse41_max_pd(double a, double b) {
    return isnan(a) || isnan(b) || a <= b ? b : a;
}

static inline kbc_sse41_f32x8 kbc_sse41_minmax_ps(
        kbc_sse41_f32x8 a, kbc_sse41_f32x8 b, bool maximum) {
    for (unsigned lane = 0; lane < 8u; ++lane) {
        a.lane[lane] = maximum
            ? kbc_sse41_max_ps(a.lane[lane], b.lane[lane])
            : kbc_sse41_min_ps(a.lane[lane], b.lane[lane]);
    }
    return a;
}

static inline kbc_sse41_f64x4 kbc_sse41_minmax_pd(
        kbc_sse41_f64x4 a, kbc_sse41_f64x4 b, bool maximum) {
    for (unsigned lane = 0; lane < 4u; ++lane) {
        a.lane[lane] = maximum
            ? kbc_sse41_max_pd(a.lane[lane], b.lane[lane])
            : kbc_sse41_min_pd(a.lane[lane], b.lane[lane]);
    }
    return a;
}

static inline bool kbc_sse41_compare(double a, double b, int predicate) {
    const bool unordered = isnan(a) || isnan(b);
    switch (predicate) {
        case 0x00: return !unordered && a == b;
        case 0x03: return unordered;
        case 0x04: return unordered || a != b;
        case 0x11: return !unordered && a < b;
        case 0x12: return !unordered && a <= b;
        case 0x1D: return !unordered && a >= b;
        case 0x1E: return !unordered && a > b;
        default: return false;
    }
}

static inline kbc_sse41_f32x8 kbc_sse41_cmp_ps(
        kbc_sse41_f32x8 a, kbc_sse41_f32x8 b, int predicate) {
    kbc_sse41_f32x8 result;
    for (unsigned lane = 0; lane < 8u; ++lane) {
        const uint32_t bits = kbc_sse41_compare(a.lane[lane], b.lane[lane], predicate)
            ? UINT32_MAX : 0u;
        memcpy(&result.lane[lane], &bits, sizeof(bits));
    }
    return result;
}

static inline kbc_sse41_f64x4 kbc_sse41_cmp_pd(
        kbc_sse41_f64x4 a, kbc_sse41_f64x4 b, int predicate) {
    kbc_sse41_f64x4 result;
    for (unsigned lane = 0; lane < 4u; ++lane) {
        const uint64_t bits = kbc_sse41_compare(a.lane[lane], b.lane[lane], predicate)
            ? UINT64_MAX : 0u;
        memcpy(&result.lane[lane], &bits, sizeof(bits));
    }
    return result;
}

static inline kbc_sse41_f32x8 kbc_sse41_blend_ps(
        kbc_sse41_f32x8 a, kbc_sse41_f32x8 b, kbc_sse41_f32x8 mask) {
    kbc_sse41_f32x8 result;
    for (unsigned lane = 0; lane < 8u; ++lane) {
        uint32_t bits;
        memcpy(&bits, &mask.lane[lane], sizeof(bits));
        result.lane[lane] = (bits >> 31) != 0 ? b.lane[lane] : a.lane[lane];
    }
    return result;
}

static inline kbc_sse41_f64x4 kbc_sse41_blend_pd(
        kbc_sse41_f64x4 a, kbc_sse41_f64x4 b, kbc_sse41_f64x4 mask) {
    kbc_sse41_f64x4 result;
    for (unsigned lane = 0; lane < 4u; ++lane) {
        uint64_t bits;
        memcpy(&bits, &mask.lane[lane], sizeof(bits));
        result.lane[lane] = (bits >> 63) != 0 ? b.lane[lane] : a.lane[lane];
    }
    return result;
}

static inline double kbc_sse41_round_even(double value) {
    if (!isfinite(value) || value == 0.0) return value;
    const double lower = floor(value);
    const double fraction = value - lower;
    const double rounded = fraction < 0.5 ? lower
        : fraction > 0.5 ? lower + 1.0
        : fmod(fabs(lower), 2.0) == 0.0 ? lower : lower + 1.0;
    return rounded == 0.0 ? copysign(0.0, value) : rounded;
}

static inline double kbc_sse41_round(double value, int mode) {
    switch (mode & 3) {
        case 1: return floor(value);
        case 2: return ceil(value);
        case 3: return trunc(value);
        default: return kbc_sse41_round_even(value);
    }
}

static inline kbc_sse41_f32x8 kbc_sse41_round_ps(kbc_sse41_f32x8 value, int mode) {
    for (unsigned lane = 0; lane < 8u; ++lane) {
        value.lane[lane] = (float)kbc_sse41_round(value.lane[lane], mode);
    }
    return value;
}

static inline kbc_sse41_f64x4 kbc_sse41_round_pd(kbc_sse41_f64x4 value, int mode) {
    for (unsigned lane = 0; lane < 4u; ++lane) {
        value.lane[lane] = kbc_sse41_round(value.lane[lane], mode);
    }
    return value;
}

static inline kbc_sse41_f32x8 kbc_sse41_and_ps(
        kbc_sse41_f32x8 a, kbc_sse41_f32x8 b, bool invert_a) {
    kbc_sse41_f32x8 result;
    for (unsigned lane = 0; lane < 8u; ++lane) {
        uint32_t x, y;
        memcpy(&x, &a.lane[lane], sizeof(x));
        memcpy(&y, &b.lane[lane], sizeof(y));
        const uint32_t bits = (invert_a ? ~x : x) & y;
        memcpy(&result.lane[lane], &bits, sizeof(bits));
    }
    return result;
}

static inline kbc_sse41_f64x4 kbc_sse41_and_pd(
        kbc_sse41_f64x4 a, kbc_sse41_f64x4 b, bool invert_a) {
    kbc_sse41_f64x4 result;
    for (unsigned lane = 0; lane < 4u; ++lane) {
        uint64_t x, y;
        memcpy(&x, &a.lane[lane], sizeof(x));
        memcpy(&y, &b.lane[lane], sizeof(y));
        const uint64_t bits = (invert_a ? ~x : x) & y;
        memcpy(&result.lane[lane], &bits, sizeof(bits));
    }
    return result;
}

static inline kbc_sse41_f32x8 kbc_sse41_from_m128(__m128 value) {
    kbc_sse41_f32x8 result = {{0}};
    _mm_storeu_ps(result.lane, value);
    return result;
}

static inline kbc_sse41_f32x8 kbc_sse41_insert_m128(
        kbc_sse41_f32x8 value, __m128 half, int index) {
    _mm_storeu_ps(value.lane + (index & 1) * 4, half);
    return value;
}

static inline kbc_sse41_f32x8 kbc_sse41_i_to_ps(kbc_avx1_i256 value) {
    kbc_sse41_f32x8 result;
    for (unsigned lane = 0; lane < 8u; ++lane) {
        uint32_t bits = (uint32_t)kbc_avx1_get(value, lane, 4u);
        int32_t integer;
        memcpy(&integer, &bits, sizeof(integer));
        result.lane[lane] = (float)integer;
    }
    return result;
}

static inline kbc_sse41_f64x4 kbc_sse41_i_to_pd(__m128i value) {
    int32_t integers[4];
    memcpy(integers, &value, sizeof(integers));
    kbc_sse41_f64x4 result;
    for (unsigned lane = 0; lane < 4u; ++lane) result.lane[lane] = (double)integers[lane];
    return result;
}

static inline int32_t kbc_sse41_trunc_i32(double value) {
    if (isnan(value) || value < -2147483648.0 || value >= 2147483648.0) return INT32_MIN;
    return (int32_t)value;
}

static inline kbc_avx1_i256 kbc_sse41_ps_to_i(kbc_sse41_f32x8 value) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned lane = 0; lane < 8u; ++lane) {
        kbc_avx1_put(&result, lane, 4u, (uint32_t)kbc_sse41_trunc_i32(value.lane[lane]));
    }
    return result;
}

static inline __m128i kbc_sse41_pd_to_i128(kbc_sse41_f64x4 value) {
    int32_t integers[4];
    for (unsigned lane = 0; lane < 4u; ++lane) {
        integers[lane] = kbc_sse41_trunc_i32(value.lane[lane]);
    }
    return _mm_loadu_si128((const __m128i *)(const void *)integers);
}

static inline kbc_sse41_f64x4 kbc_sse41_ps_to_pd(__m128 value) {
    float input[4];
    kbc_sse41_f64x4 result;
    _mm_storeu_ps(input, value);
    for (unsigned lane = 0; lane < 4u; ++lane) result.lane[lane] = (double)input[lane];
    return result;
}

static inline __m128 kbc_sse41_pd_to_ps(kbc_sse41_f64x4 value) {
    float result[4];
    for (unsigned lane = 0; lane < 4u; ++lane) result[lane] = (float)value.lane[lane];
    return _mm_loadu_ps(result);
}

static inline float kbc_f16_to_f32(uint16_t bits);
static inline uint16_t kbc_f32_to_f16(float value);

static inline kbc_sse41_f32x8 kbc_sse41_f16_to_ps(__m128i input) {
    uint16_t halves[8];
    kbc_sse41_f32x8 result;
    memcpy(halves, &input, sizeof(halves));
    for (unsigned lane = 0; lane < 8u; ++lane) result.lane[lane] = kbc_f16_to_f32(halves[lane]);
    return result;
}

static inline __m128i kbc_sse41_ps_to_f16(kbc_sse41_f32x8 input, int rounding) {
    uint16_t halves[8];
    for (unsigned lane = 0; lane < 8u; ++lane) halves[lane] = kbc_f32_to_f16(input.lane[lane]);
    (void)rounding;
    return _mm_loadu_si128((const __m128i *)(const void *)halves);
}

static inline kbc_sse41_f32x8 kbc_sse41_fma_ps(
        kbc_sse41_f32x8 a, kbc_sse41_f32x8 b, kbc_sse41_f32x8 c, unsigned operation) {
    for (unsigned lane = 0; lane < 8u; ++lane) {
        const float x = (operation & 2u) != 0 ? -a.lane[lane] : a.lane[lane];
        const float y = (operation & 1u) != 0 ? -c.lane[lane] : c.lane[lane];
        a.lane[lane] = fmaf(x, b.lane[lane], y);
    }
    return a;
}

static inline kbc_sse41_f64x4 kbc_sse41_fma_pd(
        kbc_sse41_f64x4 a, kbc_sse41_f64x4 b, kbc_sse41_f64x4 c, unsigned operation) {
    for (unsigned lane = 0; lane < 4u; ++lane) {
        const double x = (operation & 2u) != 0 ? -a.lane[lane] : a.lane[lane];
        const double y = (operation & 1u) != 0 ? -c.lane[lane] : c.lane[lane];
        a.lane[lane] = fma(x, b.lane[lane], y);
    }
    return a;
}

static inline kbc_sse41_f32x8 kbc_sse41_from_i(kbc_avx1_i256 value) {
    kbc_sse41_f32x8 result;
    memcpy(&result, &value, sizeof(result));
    return result;
}

static inline kbc_sse41_f64x4 kbc_sse41_from_i_pd(kbc_avx1_i256 value) {
    kbc_sse41_f64x4 result;
    memcpy(&result, &value, sizeof(result));
    return result;
}

static inline kbc_avx1_i256 kbc_sse41_to_i(kbc_sse41_f32x8 value) {
    kbc_avx1_i256 result;
    memcpy(&result, &value, sizeof(result));
    return result;
}

static inline kbc_avx1_i256 kbc_sse41_to_i_pd(kbc_sse41_f64x4 value) {
    kbc_avx1_i256 result;
    memcpy(&result, &value, sizeof(result));
    return result;
}

#define _mm256_loadu_ps(p) kbc_sse41_load_ps((p))
#define _mm256_loadu_pd(p) kbc_sse41_load_pd((p))
#define _mm256_storeu_ps(p, x) kbc_sse41_store_ps((p), (x))
#define _mm256_storeu_pd(p, x) kbc_sse41_store_pd((p), (x))
#define _mm256_setzero_ps() ((kbc_sse41_f32x8){{0}})
#define _mm256_setzero_pd() ((kbc_sse41_f64x4){{0}})
#define _mm256_set1_ps(x) kbc_sse41_set1_ps((x))
#define _mm256_set1_pd(x) kbc_sse41_set1_pd((x))
#define _mm256_add_ps(a, b) kbc_sse41_binary_ps((a), (b), 0u)
#define _mm256_sub_ps(a, b) kbc_sse41_binary_ps((a), (b), 1u)
#define _mm256_mul_ps(a, b) kbc_sse41_binary_ps((a), (b), 2u)
#define _mm256_div_ps(a, b) kbc_sse41_binary_ps((a), (b), 3u)
#define _mm256_add_pd(a, b) kbc_sse41_binary_pd((a), (b), 0u)
#define _mm256_sub_pd(a, b) kbc_sse41_binary_pd((a), (b), 1u)
#define _mm256_mul_pd(a, b) kbc_sse41_binary_pd((a), (b), 2u)
#define _mm256_div_pd(a, b) kbc_sse41_binary_pd((a), (b), 3u)
#define _mm256_sqrt_ps(a) kbc_sse41_sqrt_ps((a))
#define _mm256_sqrt_pd(a) kbc_sse41_sqrt_pd((a))
#define _mm256_min_ps(a, b) kbc_sse41_minmax_ps((a), (b), false)
#define _mm256_max_ps(a, b) kbc_sse41_minmax_ps((a), (b), true)
#define _mm256_min_pd(a, b) kbc_sse41_minmax_pd((a), (b), false)
#define _mm256_max_pd(a, b) kbc_sse41_minmax_pd((a), (b), true)
#define _mm256_cmp_ps(a, b, p) kbc_sse41_cmp_ps((a), (b), (p))
#define _mm256_cmp_pd(a, b, p) kbc_sse41_cmp_pd((a), (b), (p))
#define _mm256_blendv_ps(a, b, m) kbc_sse41_blend_ps((a), (b), (m))
#define _mm256_blendv_pd(a, b, m) kbc_sse41_blend_pd((a), (b), (m))
#define _mm256_round_ps(a, m) kbc_sse41_round_ps((a), (m))
#define _mm256_round_pd(a, m) kbc_sse41_round_pd((a), (m))
#define _mm256_and_ps(a, b) kbc_sse41_and_ps((a), (b), false)
#define _mm256_andnot_ps(a, b) kbc_sse41_and_ps((a), (b), true)
#define _mm256_and_pd(a, b) kbc_sse41_and_pd((a), (b), false)
#define _mm256_andnot_pd(a, b) kbc_sse41_and_pd((a), (b), true)
#define _mm256_castps128_ps256(a) kbc_sse41_from_m128((a))
#define _mm256_insertf128_ps(a, b, i) kbc_sse41_insert_m128((a), (b), (i))
#define _mm256_cvtepi32_ps(a) kbc_sse41_i_to_ps((a))
#define _mm256_cvtepi32_pd(a) kbc_sse41_i_to_pd((a))
#define _mm256_cvttps_epi32(a) kbc_sse41_ps_to_i((a))
#define _mm256_cvttpd_epi32(a) kbc_sse41_pd_to_i128((a))
#define _mm256_cvtps_pd(a) kbc_sse41_ps_to_pd((a))
#define _mm256_cvtpd_ps(a) kbc_sse41_pd_to_ps((a))
#define _mm256_cvtph_ps(a) kbc_sse41_f16_to_ps((a))
#define _mm256_cvtps_ph(a, r) kbc_sse41_ps_to_f16((a), (r))
#define _mm256_fmadd_ps(a, b, c) kbc_sse41_fma_ps((a), (b), (c), 0u)
#define _mm256_fmsub_ps(a, b, c) kbc_sse41_fma_ps((a), (b), (c), 1u)
#define _mm256_fnmadd_ps(a, b, c) kbc_sse41_fma_ps((a), (b), (c), 2u)
#define _mm256_fnmsub_ps(a, b, c) kbc_sse41_fma_ps((a), (b), (c), 3u)
#define _mm256_fmadd_pd(a, b, c) kbc_sse41_fma_pd((a), (b), (c), 0u)
#define _mm256_fmsub_pd(a, b, c) kbc_sse41_fma_pd((a), (b), (c), 1u)
#define _mm256_fnmadd_pd(a, b, c) kbc_sse41_fma_pd((a), (b), (c), 2u)
#define _mm256_fnmsub_pd(a, b, c) kbc_sse41_fma_pd((a), (b), (c), 3u)
#define _mm256_castps_si256(a) kbc_sse41_to_i((a))
#define _mm256_castpd_si256(a) kbc_sse41_to_i_pd((a))
#define _mm256_castsi256_ps(a) kbc_sse41_from_i((a))
#define _mm256_castsi256_pd(a) kbc_sse41_from_i_pd((a))

"#,
    );
}
