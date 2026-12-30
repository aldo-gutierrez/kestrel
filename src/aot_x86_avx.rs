pub(crate) fn emit_compatibility_layer(output: &mut String) {
    output.push_str(
        r#"typedef struct {
    uint8_t bytes[32];
} kbc_avx1_i256;

#define __m256i kbc_avx1_i256

static inline uint64_t kbc_avx1_mask(unsigned width) {
    return width == 8u ? UINT64_MAX : (UINT64_C(1) << (width * 8u)) - 1u;
}

static inline uint64_t kbc_avx1_get(kbc_avx1_i256 value, unsigned lane, unsigned width) {
    uint64_t result = 0;
    memcpy(&result, value.bytes + lane * width, width);
    return result;
}

static inline void kbc_avx1_put(kbc_avx1_i256 *value, unsigned lane, unsigned width, uint64_t bits) {
    memcpy(value->bytes + lane * width, &bits, width);
}

static inline int64_t kbc_avx1_signed(uint64_t value, unsigned width) {
    const uint64_t mask = kbc_avx1_mask(width);
    const uint64_t sign = UINT64_C(1) << (width * 8u - 1u);
    value &= mask;
    return (value & sign) != 0
        ? -1 - (int64_t)((~value) & mask)
        : (int64_t)value;
}

static inline kbc_avx1_i256 kbc_avx1_zero(void) {
    kbc_avx1_i256 result = {{0}};
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_set1(unsigned width, uint64_t bits) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned lane = 0; lane < 32u / width; ++lane) {
        kbc_avx1_put(&result, lane, width, bits);
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_setr(unsigned width, const uint64_t *lanes) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned lane = 0; lane < 32u / width; ++lane) {
        kbc_avx1_put(&result, lane, width, lanes[lane]);
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_binary(
        kbc_avx1_i256 a, kbc_avx1_i256 b, unsigned width, unsigned operation) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    const uint64_t mask = kbc_avx1_mask(width);
    for (unsigned lane = 0; lane < 32u / width; ++lane) {
        const uint64_t x = kbc_avx1_get(a, lane, width);
        const uint64_t y = kbc_avx1_get(b, lane, width);
        uint64_t value;
        switch (operation) {
            case 0: value = x + y; break;
            case 1: value = x - y; break;
            case 2: value = x * y; break;
            case 3: value = x & y; break;
            case 4: value = x | y; break;
            case 5: value = x ^ y; break;
            default: value = (~x) & y; break;
        }
        kbc_avx1_put(&result, lane, width, value & mask);
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_compare(
        kbc_avx1_i256 a, kbc_avx1_i256 b, unsigned width, bool signed_lanes, bool greater) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    const uint64_t mask = kbc_avx1_mask(width);
    for (unsigned lane = 0; lane < 32u / width; ++lane) {
        const uint64_t x = kbc_avx1_get(a, lane, width);
        const uint64_t y = kbc_avx1_get(b, lane, width);
        const bool equal = x == y;
        const bool gt = signed_lanes
            ? kbc_avx1_signed(x, width) > kbc_avx1_signed(y, width)
            : x > y;
        kbc_avx1_put(&result, lane, width, (greater ? gt : equal) ? mask : 0);
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_minmax(
        kbc_avx1_i256 a, kbc_avx1_i256 b, unsigned width, bool signed_lanes, bool maximum) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned lane = 0; lane < 32u / width; ++lane) {
        const uint64_t x = kbc_avx1_get(a, lane, width);
        const uint64_t y = kbc_avx1_get(b, lane, width);
        const bool choose_x = signed_lanes
            ? (maximum ? kbc_avx1_signed(x, width) >= kbc_avx1_signed(y, width)
                       : kbc_avx1_signed(x, width) <= kbc_avx1_signed(y, width))
            : (maximum ? x >= y : x <= y);
        kbc_avx1_put(&result, lane, width, choose_x ? x : y);
    }
    return result;
}

static inline uint64_t kbc_avx1_shift_lane(uint64_t value, unsigned width, unsigned count, unsigned kind) {
    const unsigned bits = width * 8u;
    const uint64_t mask = kbc_avx1_mask(width);
    const bool negative = (value & (UINT64_C(1) << (bits - 1u))) != 0;
    if (count >= bits) return kind == 2u && negative ? mask : 0;
    if (kind == 0u) return (value << count) & mask;
    uint64_t result = value >> count;
    if (kind == 2u && negative && count != 0u) {
        result |= mask ^ (mask >> count);
    }
    return result & mask;
}

static inline kbc_avx1_i256 kbc_avx1_shift(
        kbc_avx1_i256 value, unsigned width, unsigned count, unsigned kind) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned lane = 0; lane < 32u / width; ++lane) {
        kbc_avx1_put(
            &result, lane, width,
            kbc_avx1_shift_lane(kbc_avx1_get(value, lane, width), width, count, kind));
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_variable_shift(
        kbc_avx1_i256 value, kbc_avx1_i256 counts, unsigned width, unsigned kind) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned lane = 0; lane < 32u / width; ++lane) {
        const unsigned count = (unsigned)kbc_avx1_get(counts, lane, width);
        kbc_avx1_put(
            &result, lane, width,
            kbc_avx1_shift_lane(kbc_avx1_get(value, lane, width), width, count, kind));
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_abs(kbc_avx1_i256 value, unsigned width) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    const uint64_t mask = kbc_avx1_mask(width);
    for (unsigned lane = 0; lane < 32u / width; ++lane) {
        const uint64_t x = kbc_avx1_get(value, lane, width);
        const uint64_t sign = UINT64_C(1) << (width * 8u - 1u);
        kbc_avx1_put(&result, lane, width, (x & sign) != 0 ? (0u - x) & mask : x);
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_pack(
        kbc_avx1_i256 a, kbc_avx1_i256 b, unsigned source_width,
        unsigned destination_width, bool unsigned_destination) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    const unsigned source_lanes_per_half = 16u / source_width;
    const unsigned result_lanes_per_half = 16u / destination_width;
    const uint64_t destination_mask = kbc_avx1_mask(destination_width);
    const int64_t signed_min = -(INT64_C(1) << (destination_width * 8u - 1u));
    const int64_t signed_max = (INT64_C(1) << (destination_width * 8u - 1u)) - 1;
    for (unsigned half = 0; half < 2u; ++half) {
        for (unsigned source = 0; source < 2u; ++source) {
            const kbc_avx1_i256 input = source == 0u ? a : b;
            const unsigned input_base = half * source_lanes_per_half;
            const unsigned output_base = half * result_lanes_per_half
                + source * source_lanes_per_half;
            for (unsigned lane = 0; lane < source_lanes_per_half; ++lane) {
                const uint64_t raw = kbc_avx1_get(input, input_base + lane, source_width);
                const int64_t signed_value = kbc_avx1_signed(raw, source_width);
                uint64_t narrowed;
                if (unsigned_destination) {
                    narrowed = signed_value <= 0 ? 0u
                        : (uint64_t)signed_value > destination_mask
                            ? destination_mask : (uint64_t)signed_value;
                } else {
                    const int64_t clamped = signed_value < signed_min ? signed_min
                        : signed_value > signed_max ? signed_max : signed_value;
                    narrowed = (uint64_t)clamped & destination_mask;
                }
                kbc_avx1_put(&result, output_base + lane, destination_width, narrowed);
            }
        }
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_maddubs(kbc_avx1_i256 a, kbc_avx1_i256 b) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned lane = 0; lane < 16u; ++lane) {
        const int64_t sum =
            (int64_t)kbc_avx1_get(a, lane * 2u, 1u)
                * kbc_avx1_signed(kbc_avx1_get(b, lane * 2u, 1u), 1u)
            + (int64_t)kbc_avx1_get(a, lane * 2u + 1u, 1u)
                * kbc_avx1_signed(kbc_avx1_get(b, lane * 2u + 1u, 1u), 1u);
        const int64_t clamped = sum < INT16_MIN ? INT16_MIN
            : sum > INT16_MAX ? INT16_MAX : sum;
        kbc_avx1_put(&result, lane, 2u, (uint64_t)clamped);
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_madd_epi16(kbc_avx1_i256 a, kbc_avx1_i256 b) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned lane = 0; lane < 8u; ++lane) {
        const int64_t sum =
            kbc_avx1_signed(kbc_avx1_get(a, lane * 2u, 2u), 2u)
                * kbc_avx1_signed(kbc_avx1_get(b, lane * 2u, 2u), 2u)
            + kbc_avx1_signed(kbc_avx1_get(a, lane * 2u + 1u, 2u), 2u)
                * kbc_avx1_signed(kbc_avx1_get(b, lane * 2u + 1u, 2u), 2u);
        kbc_avx1_put(&result, lane, 4u, (uint64_t)sum);
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_mulhrs_epi16(kbc_avx1_i256 a, kbc_avx1_i256 b) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned lane = 0; lane < 16u; ++lane) {
        const int64_t product =
            kbc_avx1_signed(kbc_avx1_get(a, lane, 2u), 2u)
            * kbc_avx1_signed(kbc_avx1_get(b, lane, 2u), 2u);
        const int64_t numerator = product + 0x4000;
        const int64_t rounded = numerator >= 0
            ? numerator / 0x8000
            : -((-numerator + 0x7FFF) / 0x8000);
        const int64_t clamped = rounded < INT16_MIN ? INT16_MIN
            : rounded > INT16_MAX ? INT16_MAX : rounded;
        kbc_avx1_put(&result, lane, 2u, (uint64_t)clamped);
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_average(kbc_avx1_i256 a, kbc_avx1_i256 b, unsigned width) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned lane = 0; lane < 32u / width; ++lane) {
        const uint64_t sum = kbc_avx1_get(a, lane, width) + kbc_avx1_get(b, lane, width) + 1u;
        kbc_avx1_put(&result, lane, width, sum >> 1);
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_shuffle_bytes(kbc_avx1_i256 input, kbc_avx1_i256 controls) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned lane = 0; lane < 32u; ++lane) {
        const uint8_t control = (uint8_t)kbc_avx1_get(controls, lane, 1u);
        if ((control & 0x80u) == 0) {
            const unsigned half = lane & ~15u;
            const unsigned source = half + (control & 15u);
            kbc_avx1_put(&result, lane, 1u, kbc_avx1_get(input, source, 1u));
        }
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_blend_bytes(
        kbc_avx1_i256 a, kbc_avx1_i256 b, kbc_avx1_i256 mask) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned lane = 0; lane < 32u; ++lane) {
        const kbc_avx1_i256 input =
            (kbc_avx1_get(mask, lane, 1u) & 0x80u) != 0 ? b : a;
        kbc_avx1_put(&result, lane, 1u, kbc_avx1_get(input, lane, 1u));
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_hadd_epi32(kbc_avx1_i256 a, kbc_avx1_i256 b) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned half = 0; half < 2u; ++half) {
        const unsigned base = half * 4u;
        for (unsigned pair = 0; pair < 2u; ++pair) {
            kbc_avx1_put(&result, base + pair,
                4u, kbc_avx1_get(a, base + pair * 2u, 4u)
                    + kbc_avx1_get(a, base + pair * 2u + 1u, 4u));
            kbc_avx1_put(&result, base + pair + 2u,
                4u, kbc_avx1_get(b, base + pair * 2u, 4u)
                    + kbc_avx1_get(b, base + pair * 2u + 1u, 4u));
        }
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_unpack(
        kbc_avx1_i256 a, kbc_avx1_i256 b, unsigned width, bool high) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    const unsigned lanes_per_half = 16u / width;
    const unsigned start = high ? lanes_per_half / 2u : 0u;
    for (unsigned half = 0; half < 2u; ++half) {
        const unsigned base = half * lanes_per_half;
        for (unsigned lane = 0; lane < lanes_per_half / 2u; ++lane) {
            const unsigned destination = base + lane * 2u;
            const unsigned source = base + start + lane;
            kbc_avx1_put(&result, destination, width, kbc_avx1_get(a, source, width));
            kbc_avx1_put(&result, destination + 1u, width, kbc_avx1_get(b, source, width));
        }
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_permute4x64(kbc_avx1_i256 value, int control) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned lane = 0; lane < 4u; ++lane) {
        const unsigned source = ((unsigned)control >> (lane * 2u)) & 3u;
        kbc_avx1_put(&result, lane, 8u, kbc_avx1_get(value, source, 8u));
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_permute2x128(
        kbc_avx1_i256 a, kbc_avx1_i256 b, int control) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned half = 0; half < 2u; ++half) {
        const unsigned shift = half == 0u ? 0u : 4u;
        if (((unsigned)control & (1u << (shift + 3u))) != 0) continue;
        const unsigned selection = ((unsigned)control >> shift) & 3u;
        const kbc_avx1_i256 source = selection < 2u ? a : b;
        const unsigned source_half = selection & 1u;
        memcpy(result.bytes + half * 16u, source.bytes + source_half * 16u, 16u);
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_permutevar8x32(
        kbc_avx1_i256 value, kbc_avx1_i256 indices) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned lane = 0; lane < 8u; ++lane) {
        const unsigned source = (unsigned)kbc_avx1_get(indices, lane, 4u) & 7u;
        kbc_avx1_put(&result, lane, 4u, kbc_avx1_get(value, source, 4u));
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_mul_even32(
        kbc_avx1_i256 a, kbc_avx1_i256 b, bool signed_lanes) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    for (unsigned lane = 0; lane < 4u; ++lane) {
        const uint64_t x = kbc_avx1_get(a, lane * 2u, 4u);
        const uint64_t y = kbc_avx1_get(b, lane * 2u, 4u);
        const uint64_t product = signed_lanes
            ? (uint64_t)(kbc_avx1_signed(x, 4u) * kbc_avx1_signed(y, 4u))
            : x * y;
        kbc_avx1_put(&result, lane, 8u, product);
    }
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_load(const void *source) {
    kbc_avx1_i256 result;
    memcpy(&result, source, sizeof(result));
    return result;
}

static inline void kbc_avx1_store(void *destination, kbc_avx1_i256 value) {
    memcpy(destination, &value, sizeof(value));
}

static inline uint32_t kbc_avx1_movemask(kbc_avx1_i256 value) {
    uint32_t result = 0;
    for (unsigned lane = 0; lane < 32u; ++lane) {
        result |= (uint32_t)(value.bytes[lane] >> 7) << lane;
    }
    return result;
}

static inline __m128i kbc_avx1_low128(kbc_avx1_i256 value) {
    return _mm_loadu_si128((const __m128i *)(const void *)value.bytes);
}

static inline __m128i kbc_avx1_half128(kbc_avx1_i256 value, int half) {
    return _mm_loadu_si128((const __m128i *)(const void *)(value.bytes + (half & 1) * 16));
}

static inline kbc_avx1_i256 kbc_avx1_from128(__m128i value) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    _mm_storeu_si128((__m128i *)(void *)result.bytes, value);
    return result;
}

#ifdef KBC_AVX_TARGET
static inline kbc_avx1_i256 kbc_avx1_from_ps(__m256 value) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    _mm256_storeu_ps((float *)(void *)result.bytes, value);
    return result;
}

static inline kbc_avx1_i256 kbc_avx1_from_pd(__m256d value) {
    kbc_avx1_i256 result = kbc_avx1_zero();
    _mm256_storeu_pd((double *)(void *)result.bytes, value);
    return result;
}

static inline __m256 kbc_avx1_to_ps(kbc_avx1_i256 value) {
    return _mm256_loadu_ps((const float *)(const void *)value.bytes);
}

static inline __m256d kbc_avx1_to_pd(kbc_avx1_i256 value) {
    return _mm256_loadu_pd((const double *)(const void *)value.bytes);
}
#endif

static inline kbc_avx1_i256 kbc_avx1_insert128(kbc_avx1_i256 value, __m128i half, int index) {
    _mm_storeu_si128(
        (__m128i *)(void *)(value.bytes + (index & 1) * 16), half);
    return value;
}

static inline kbc_avx1_i256 kbc_avx1_extend128(
        __m128i input, unsigned source_width, unsigned destination_width, bool signed_lanes) {
    uint8_t source[16];
    memcpy(source, &input, sizeof(source));
    kbc_avx1_i256 result = kbc_avx1_zero();
    const unsigned lanes = 16u / source_width;
    for (unsigned lane = 0; lane < lanes; ++lane) {
        uint64_t value = 0;
        memcpy(&value, source + lane * source_width, source_width);
        if (signed_lanes) value = (uint64_t)kbc_avx1_signed(value, source_width);
        kbc_avx1_put(&result, lane, destination_width, value);
    }
    return result;
}

#ifdef KBC_AVX_TARGET
static inline __m256 kbc_avx1_i32_to_ps(kbc_avx1_i256 input) {
    float values[8];
    for (unsigned lane = 0; lane < 8u; ++lane) {
        values[lane] = (float)(int32_t)kbc_avx1_get(input, lane, 4u);
    }
    return _mm256_loadu_ps(values);
}

static inline __m256d kbc_avx1_i32_to_pd(__m128i input) {
    int32_t values[4];
    memcpy(values, &input, sizeof(values));
    return _mm256_setr_pd((double)values[0], (double)values[1], (double)values[2], (double)values[3]);
}

static inline kbc_avx1_i256 kbc_avx1_ps_to_i32(__m256 input) {
    float values[8];
    kbc_avx1_i256 result = kbc_avx1_zero();
    _mm256_storeu_ps(values, input);
    for (unsigned half = 0; half < 2u; ++half) {
        const __m128i converted = _mm_cvttps_epi32(_mm_loadu_ps(values + half * 4u));
        _mm_storeu_si128((__m128i *)(void *)(result.bytes + half * 16u), converted);
    }
    return result;
}

static inline float kbc_f16_to_f32(uint16_t bits);
static inline uint16_t kbc_f32_to_f16(float value);

static inline __m256 kbc_avx1_f16_to_ps(__m128i input) {
    uint16_t halves[8];
    float values[8];
    memcpy(halves, &input, sizeof(halves));
    for (unsigned lane = 0; lane < 8u; ++lane) values[lane] = kbc_f16_to_f32(halves[lane]);
    return _mm256_loadu_ps(values);
}

static inline __m128i kbc_avx1_ps_to_f16(__m256 input, int rounding) {
    float values[8];
    uint16_t halves[8];
    _mm256_storeu_ps(values, input);
    for (unsigned lane = 0; lane < 8u; ++lane) halves[lane] = kbc_f32_to_f16(values[lane]);
    (void)rounding;
    return _mm_loadu_si128((const __m128i *)(const void *)halves);
}

static inline __m256 kbc_avx1_fma_ps(__m256 a, __m256 b, __m256 c, unsigned operation) {
    float av[8], bv[8], cv[8], result[8];
    _mm256_storeu_ps(av, a);
    _mm256_storeu_ps(bv, b);
    _mm256_storeu_ps(cv, c);
    for (unsigned lane = 0; lane < 8u; ++lane) {
        const float x = (operation & 2u) != 0 ? -av[lane] : av[lane];
        const float y = (operation & 1u) != 0 ? -cv[lane] : cv[lane];
        result[lane] = fmaf(x, bv[lane], y);
    }
    return _mm256_loadu_ps(result);
}

static inline __m256d kbc_avx1_fma_pd(__m256d a, __m256d b, __m256d c, unsigned operation) {
    double av[4], bv[4], cv[4], result[4];
    _mm256_storeu_pd(av, a);
    _mm256_storeu_pd(bv, b);
    _mm256_storeu_pd(cv, c);
    for (unsigned lane = 0; lane < 4u; ++lane) {
        const double x = (operation & 2u) != 0 ? -av[lane] : av[lane];
        const double y = (operation & 1u) != 0 ? -cv[lane] : cv[lane];
        result[lane] = fma(x, bv[lane], y);
    }
    return _mm256_loadu_pd(result);
}
#endif

#define _mm256_setzero_si256() kbc_avx1_zero()
#define _mm256_set1_epi8(x) kbc_avx1_set1(1u, (uint64_t)(x))
#define _mm256_set1_epi16(x) kbc_avx1_set1(2u, (uint64_t)(x))
#define _mm256_set1_epi32(x) kbc_avx1_set1(4u, (uint64_t)(x))
#define _mm256_set1_epi64x(x) kbc_avx1_set1(8u, (uint64_t)(x))
#define _mm256_setr_epi8(...) kbc_avx1_setr(1u, (const uint64_t[]){__VA_ARGS__})
#define _mm256_setr_epi16(...) kbc_avx1_setr(2u, (const uint64_t[]){__VA_ARGS__})
#define _mm256_setr_epi32(...) kbc_avx1_setr(4u, (const uint64_t[]){__VA_ARGS__})
#define _mm256_setr_epi64x(...) kbc_avx1_setr(8u, (const uint64_t[]){__VA_ARGS__})
#define _mm256_loadu_si256(p) kbc_avx1_load((const void *)(p))
#define _mm256_load_si256(p) kbc_avx1_load((const void *)(p))
#define _mm256_storeu_si256(p, x) kbc_avx1_store((void *)(p), (x))
#define _mm256_store_si256(p, x) kbc_avx1_store((void *)(p), (x))
#define _mm256_movemask_epi8(x) ((uint32_t)(kbc_avx1_movemask((x))))
#define _mm256_add_epi8(a, b) kbc_avx1_binary((a), (b), 1u, 0u)
#define _mm256_add_epi16(a, b) kbc_avx1_binary((a), (b), 2u, 0u)
#define _mm256_add_epi32(a, b) kbc_avx1_binary((a), (b), 4u, 0u)
#define _mm256_add_epi64(a, b) kbc_avx1_binary((a), (b), 8u, 0u)
#define _mm256_sub_epi8(a, b) kbc_avx1_binary((a), (b), 1u, 1u)
#define _mm256_sub_epi16(a, b) kbc_avx1_binary((a), (b), 2u, 1u)
#define _mm256_sub_epi32(a, b) kbc_avx1_binary((a), (b), 4u, 1u)
#define _mm256_sub_epi64(a, b) kbc_avx1_binary((a), (b), 8u, 1u)
#define _mm256_mullo_epi8(a, b) kbc_avx1_binary((a), (b), 1u, 2u)
#define _mm256_mullo_epi16(a, b) kbc_avx1_binary((a), (b), 2u, 2u)
#define _mm256_mullo_epi32(a, b) kbc_avx1_binary((a), (b), 4u, 2u)
#define _mm256_and_si256(a, b) kbc_avx1_binary((a), (b), 8u, 3u)
#define _mm256_or_si256(a, b) kbc_avx1_binary((a), (b), 8u, 4u)
#define _mm256_xor_si256(a, b) kbc_avx1_binary((a), (b), 8u, 5u)
#define _mm256_andnot_si256(a, b) kbc_avx1_binary((a), (b), 8u, 6u)
#define _mm256_cmpeq_epi8(a, b) kbc_avx1_compare((a), (b), 1u, false, false)
#define _mm256_cmpeq_epi16(a, b) kbc_avx1_compare((a), (b), 2u, false, false)
#define _mm256_cmpeq_epi32(a, b) kbc_avx1_compare((a), (b), 4u, false, false)
#define _mm256_cmpeq_epi64(a, b) kbc_avx1_compare((a), (b), 8u, false, false)
#define _mm256_cmpgt_epi8(a, b) kbc_avx1_compare((a), (b), 1u, true, true)
#define _mm256_cmpgt_epi16(a, b) kbc_avx1_compare((a), (b), 2u, true, true)
#define _mm256_cmpgt_epi32(a, b) kbc_avx1_compare((a), (b), 4u, true, true)
#define _mm256_cmpgt_epi64(a, b) kbc_avx1_compare((a), (b), 8u, true, true)
#define _mm256_min_epu8(a, b) kbc_avx1_minmax((a), (b), 1u, false, false)
#define _mm256_min_epu16(a, b) kbc_avx1_minmax((a), (b), 2u, false, false)
#define _mm256_min_epu32(a, b) kbc_avx1_minmax((a), (b), 4u, false, false)
#define _mm256_min_epi8(a, b) kbc_avx1_minmax((a), (b), 1u, true, false)
#define _mm256_min_epi16(a, b) kbc_avx1_minmax((a), (b), 2u, true, false)
#define _mm256_min_epi32(a, b) kbc_avx1_minmax((a), (b), 4u, true, false)
#define _mm256_max_epu8(a, b) kbc_avx1_minmax((a), (b), 1u, false, true)
#define _mm256_max_epu16(a, b) kbc_avx1_minmax((a), (b), 2u, false, true)
#define _mm256_max_epu32(a, b) kbc_avx1_minmax((a), (b), 4u, false, true)
#define _mm256_max_epi8(a, b) kbc_avx1_minmax((a), (b), 1u, true, true)
#define _mm256_max_epi16(a, b) kbc_avx1_minmax((a), (b), 2u, true, true)
#define _mm256_max_epi32(a, b) kbc_avx1_minmax((a), (b), 4u, true, true)
#define _mm256_avg_epu8(a, b) kbc_avx1_average((a), (b), 1u)
#define _mm256_avg_epu16(a, b) kbc_avx1_average((a), (b), 2u)
#define _mm256_abs_epi8(a) kbc_avx1_abs((a), 1u)
#define _mm256_abs_epi16(a) kbc_avx1_abs((a), 2u)
#define _mm256_abs_epi32(a) kbc_avx1_abs((a), 4u)
#define _mm256_slli_epi32(a, n) kbc_avx1_shift((a), 4u, (unsigned)(n), 0u)
#define _mm256_slli_epi64(a, n) kbc_avx1_shift((a), 8u, (unsigned)(n), 0u)
#define _mm256_srli_epi16(a, n) kbc_avx1_shift((a), 2u, (unsigned)(n), 1u)
#define _mm256_srli_epi32(a, n) kbc_avx1_shift((a), 4u, (unsigned)(n), 1u)
#define _mm256_srli_epi64(a, n) kbc_avx1_shift((a), 8u, (unsigned)(n), 1u)
#define _mm256_srai_epi32(a, n) kbc_avx1_shift((a), 4u, (unsigned)(n), 2u)
#define _mm256_sll_epi16(a, n) kbc_avx1_shift((a), 2u, (unsigned)kbc_cvtsi128_si64(n), 0u)
#define _mm256_sll_epi32(a, n) kbc_avx1_shift((a), 4u, (unsigned)kbc_cvtsi128_si64(n), 0u)
#define _mm256_sll_epi64(a, n) kbc_avx1_shift((a), 8u, (unsigned)kbc_cvtsi128_si64(n), 0u)
#define _mm256_srl_epi16(a, n) kbc_avx1_shift((a), 2u, (unsigned)kbc_cvtsi128_si64(n), 1u)
#define _mm256_srl_epi32(a, n) kbc_avx1_shift((a), 4u, (unsigned)kbc_cvtsi128_si64(n), 1u)
#define _mm256_srl_epi64(a, n) kbc_avx1_shift((a), 8u, (unsigned)kbc_cvtsi128_si64(n), 1u)
#define _mm256_sra_epi16(a, n) kbc_avx1_shift((a), 2u, (unsigned)kbc_cvtsi128_si64(n), 2u)
#define _mm256_sra_epi32(a, n) kbc_avx1_shift((a), 4u, (unsigned)kbc_cvtsi128_si64(n), 2u)
#define _mm256_sra_epi64(a, n) kbc_avx1_shift((a), 8u, (unsigned)kbc_cvtsi128_si64(n), 2u)
#define _mm256_sllv_epi32(a, n) kbc_avx1_variable_shift((a), (n), 4u, 0u)
#define _mm256_sllv_epi64(a, n) kbc_avx1_variable_shift((a), (n), 8u, 0u)
#define _mm256_srlv_epi32(a, n) kbc_avx1_variable_shift((a), (n), 4u, 1u)
#define _mm256_srlv_epi64(a, n) kbc_avx1_variable_shift((a), (n), 8u, 1u)
#define _mm256_srav_epi32(a, n) kbc_avx1_variable_shift((a), (n), 4u, 2u)
#define _mm256_srav_epi64(a, n) kbc_avx1_variable_shift((a), (n), 8u, 2u)
#define _mm256_packs_epi16(a, b) kbc_avx1_pack((a), (b), 2u, 1u, false)
#define _mm256_packus_epi16(a, b) kbc_avx1_pack((a), (b), 2u, 1u, true)
#define _mm256_packs_epi32(a, b) kbc_avx1_pack((a), (b), 4u, 2u, false)
#define _mm256_packus_epi32(a, b) kbc_avx1_pack((a), (b), 4u, 2u, true)
#define _mm256_maddubs_epi16(a, b) kbc_avx1_maddubs((a), (b))
#define _mm256_madd_epi16(a, b) kbc_avx1_madd_epi16((a), (b))
#define _mm256_mulhrs_epi16(a, b) kbc_avx1_mulhrs_epi16((a), (b))
#define _mm256_mul_epi32(a, b) kbc_avx1_mul_even32((a), (b), true)
#define _mm256_mul_epu32(a, b) kbc_avx1_mul_even32((a), (b), false)
#define _mm256_hadd_epi32(a, b) kbc_avx1_hadd_epi32((a), (b))
#define _mm256_unpacklo_epi8(a, b) kbc_avx1_unpack((a), (b), 1u, false)
#define _mm256_unpacklo_epi16(a, b) kbc_avx1_unpack((a), (b), 2u, false)
#define _mm256_unpacklo_epi32(a, b) kbc_avx1_unpack((a), (b), 4u, false)
#define _mm256_unpacklo_epi64(a, b) kbc_avx1_unpack((a), (b), 8u, false)
#define _mm256_unpackhi_epi8(a, b) kbc_avx1_unpack((a), (b), 1u, true)
#define _mm256_unpackhi_epi16(a, b) kbc_avx1_unpack((a), (b), 2u, true)
#define _mm256_unpackhi_epi32(a, b) kbc_avx1_unpack((a), (b), 4u, true)
#define _mm256_unpackhi_epi64(a, b) kbc_avx1_unpack((a), (b), 8u, true)
#define _mm256_shuffle_epi8(a, b) kbc_avx1_shuffle_bytes((a), (b))
#define _mm256_blendv_epi8(a, b, m) kbc_avx1_blend_bytes((a), (b), (m))
#define _mm256_permute4x64_epi64(a, c) kbc_avx1_permute4x64((a), (c))
#define _mm256_permute2x128_si256(a, b, c) kbc_avx1_permute2x128((a), (b), (c))
#define _mm256_permutevar8x32_epi32(a, b) kbc_avx1_permutevar8x32((a), (b))
#define _mm256_extracti128_si256(a, i) kbc_avx1_half128((a), (i))
#define _mm256_inserti128_si256(a, b, i) kbc_avx1_insert128((a), (b), (i))
#define _mm256_castsi128_si256(a) kbc_avx1_from128((a))
#define _mm256_castsi256_si128(a) kbc_avx1_low128((a))
#define _mm256_cvtepi8_epi16(a) kbc_avx1_extend128((a), 1u, 2u, true)
#define _mm256_cvtepu8_epi16(a) kbc_avx1_extend128((a), 1u, 2u, false)
#define _mm256_cvtepi16_epi32(a) kbc_avx1_extend128((a), 2u, 4u, true)
#define _mm256_cvtepu16_epi32(a) kbc_avx1_extend128((a), 2u, 4u, false)
#define _mm256_cvtepi32_epi64(a) kbc_avx1_extend128((a), 4u, 8u, true)
#define _mm256_cvtepu32_epi64(a) kbc_avx1_extend128((a), 4u, 8u, false)
#ifdef KBC_AVX_TARGET
#define _mm256_cvtepi32_ps(a) kbc_avx1_i32_to_ps((a))
#define _mm256_cvtepi32_pd(a) kbc_avx1_i32_to_pd((a))
#define _mm256_cvttps_epi32(a) kbc_avx1_ps_to_i32((a))
#define _mm256_cvtph_ps(a) kbc_avx1_f16_to_ps((a))
#define _mm256_cvtps_ph(a, r) kbc_avx1_ps_to_f16((a), (r))
#define _mm256_fmadd_ps(a, b, c) kbc_avx1_fma_ps((a), (b), (c), 0u)
#define _mm256_fmsub_ps(a, b, c) kbc_avx1_fma_ps((a), (b), (c), 1u)
#define _mm256_fnmadd_ps(a, b, c) kbc_avx1_fma_ps((a), (b), (c), 2u)
#define _mm256_fnmsub_ps(a, b, c) kbc_avx1_fma_ps((a), (b), (c), 3u)
#define _mm256_fmadd_pd(a, b, c) kbc_avx1_fma_pd((a), (b), (c), 0u)
#define _mm256_fmsub_pd(a, b, c) kbc_avx1_fma_pd((a), (b), (c), 1u)
#define _mm256_fnmadd_pd(a, b, c) kbc_avx1_fma_pd((a), (b), (c), 2u)
#define _mm256_fnmsub_pd(a, b, c) kbc_avx1_fma_pd((a), (b), (c), 3u)
#define _mm256_castps_si256(a) kbc_avx1_from_ps((a))
#define _mm256_castpd_si256(a) kbc_avx1_from_pd((a))
#define _mm256_castsi256_ps(a) kbc_avx1_to_ps((a))
#define _mm256_castsi256_pd(a) kbc_avx1_to_pd((a))
#endif

"#,
    );
}
