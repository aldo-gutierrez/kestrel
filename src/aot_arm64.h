#if !defined(__aarch64__) || !defined(__APPLE__)
#error "the ARM64 AOT target requires macOS on AArch64"
#endif
#include <arm_neon.h>
#if defined(__clang__)
#pragma clang fp contract(off)
#endif
#define KBC_HAVE_TARGET_INTRINSICS 0

#define _CMP_EQ_OQ 0x00
#define _CMP_UNORD_Q 0x03
#define _CMP_NEQ_UQ 0x04
#define _CMP_LT_OQ 0x11
#define _CMP_LE_OQ 0x12
#define _CMP_GE_OQ 0x1d
#define _CMP_GT_OQ 0x1e
#define _MM_FROUND_TO_NEAREST_INT 0
#define _MM_FROUND_TO_NEG_INF 1
#define _MM_FROUND_TO_POS_INF 2
#define _MM_FROUND_TO_ZERO 3
#define _MM_FROUND_NO_EXC 8
#define _MM_SHUFFLE(a, b, c, d) (((a) << 6) | ((b) << 4) | ((c) << 2) | (d))

typedef uint8x16_t __m128i;
typedef float32x4_t __m128;

static inline __m128i kbc_arm_load128(const void *p) {
    return vld1q_u8((const uint8_t *)p);
}
static inline void kbc_arm_store128(void *p, __m128i v) {
    vst1q_u8((uint8_t *)p, v);
}
static inline __m128i kbc_arm_load64(const void *p) {
    return vcombine_u8(vld1_u8((const uint8_t *)p), vdup_n_u8(0));
}
static inline __m128i kbc_arm_madd_i16(__m128i a, __m128i b) {
    int16x8_t x = vreinterpretq_s16_u8(a), y = vreinterpretq_s16_u8(b);
    int32x4_t lo = vmull_s16(vget_low_s16(x), vget_low_s16(y));
    int32x4_t hi = vmull_s16(vget_high_s16(x), vget_high_s16(y));
    return vreinterpretq_u8_s32(vpaddq_s32(lo, hi));
}
static inline __m128i kbc_arm_mul_epu32(__m128i a, __m128i b) {
    uint32x4_t x = vreinterpretq_u32_u8(a), y = vreinterpretq_u32_u8(b);
    return vreinterpretq_u8_u64(vmull_u32(vget_low_u32(vuzp1q_u32(x, x)),
                                          vget_low_u32(vuzp1q_u32(y, y))));
}

static inline uint32x4_t kbc_arm_minmax_f32(uint32x4_t a, uint32x4_t b, bool minimum) {
    /* Ordered integer keys preserve subnormals and avoid FPCR-dependent NaN handling. */
    const uint32x4_t magnitude = vdupq_n_u32(0x7fffffffu);
    const uint32x4_t infinity = vdupq_n_u32(0x7f800000u);
    const uint32x4_t sign = vdupq_n_u32(0x80000000u);
    const uint32x4_t nan_a = vcgtq_u32(vandq_u32(a, magnitude), infinity);
    const uint32x4_t nan_b = vcgtq_u32(vandq_u32(b, magnitude), infinity);
    const uint32x4_t key_a = veorq_u32(
        a, vorrq_u32(sign, vreinterpretq_u32_s32(vshrq_n_s32(vreinterpretq_s32_u32(a), 31))));
    const uint32x4_t key_b = veorq_u32(
        b, vorrq_u32(sign, vreinterpretq_u32_s32(vshrq_n_s32(vreinterpretq_s32_u32(b), 31))));
    const uint32x4_t choose_b = minimum ? vcgtq_u32(key_a, key_b) : vcgtq_u32(key_b, key_a);
    const uint32x4_t result = vbslq_u32(choose_b, b, a);
    return vbslq_u32(nan_a, b, vbslq_u32(nan_b, a, result));
}

static inline uint8x16_t kbc_arm_dot4(
        uint8x16_t a, uint8x16_t b, uint8x16_t accumulator, unsigned flags) {
    const unsigned mode = flags & 3u;
    if (mode == 1u) {
        const uint16x8_t lo = vmull_u8(vget_low_u8(a), vget_low_u8(b));
        const uint16x8_t hi = vmull_high_u8(a, b);
        const uint32x4_t sum = vpaddq_u32(vpaddlq_u16(lo), vpaddlq_u16(hi));
        const uint32x4_t acc = vreinterpretq_u32_u8(accumulator);
        return vreinterpretq_u8_u32(flags & 4u ? vqaddq_u32(acc, sum) : vaddq_u32(acc, sum));
    }
    const int8x16_t signed_b = vreinterpretq_s8_u8(b);
    int16x8_t lo, hi;
    if (mode == 0u) {
        const int8x16_t signed_a = vreinterpretq_s8_u8(a);
        lo = vmull_s8(vget_low_s8(signed_a), vget_low_s8(signed_b));
        hi = vmull_high_s8(signed_a, signed_b);
    } else {
        lo = vmulq_s16(vreinterpretq_s16_u16(vmovl_u8(vget_low_u8(a))), vmovl_s8(vget_low_s8(signed_b)));
        hi = vmulq_s16(vreinterpretq_s16_u16(vmovl_high_u8(a)), vmovl_high_s8(signed_b));
    }
    const int32x4_t sum = vpaddq_s32(vpaddlq_s16(lo), vpaddlq_s16(hi));
    const int32x4_t acc = vreinterpretq_s32_u8(accumulator);
    return vreinterpretq_u8_s32(flags & 4u ? vqaddq_s32(acc, sum) : vaddq_s32(acc, sum));
}

static inline float kbc_f16_to_f32(uint16_t bits);
static inline uint16_t kbc_f32_to_f16(float value);

static inline bool kbc_arm_ieee_mode(void) {
    uint64_t fpcr;
    __asm__ volatile("mrs %0, fpcr" : "=r"(fpcr) : : "memory");
    return (fpcr & ((UINT64_C(3) << 22) | (UINT64_C(7) << 24)
                    | (UINT64_C(1) << 19) | (UINT64_C(0x1f) << 8)
                    | (UINT64_C(1) << 15) | UINT64_C(3))) == 0;
}

static inline uint32_t kbc_arm_f32_to_i32_bits(uint32_t bits, bool is_signed) {
    const uint32_t exponent = (bits >> 23) & 0xffu;
    const uint32_t fraction = bits & 0x7fffffu;
    const bool negative = (bits >> 31) != 0;
    if (exponent == 0xffu && fraction != 0) return 0;
    if (exponent < 127u) return 0;
    if (negative && !is_signed) return 0;
    const uint32_t limit = negative ? 0x80000000u : is_signed ? 0x7fffffffu : 0xffffffffu;
    if (exponent >= 159u) return limit;
    const unsigned shift = exponent - 127u;
    const uint64_t significand = UINT64_C(0x800000) | fraction;
    const uint64_t magnitude = shift >= 23u
        ? significand << (shift - 23u) : significand >> (23u - shift);
    if (magnitude >= limit) return limit;
    return negative ? 0u - (uint32_t)magnitude : (uint32_t)magnitude;
}

static inline void kbc_arm_f32_to_i32_v256(
        uint8_t *dst, const uint8_t *src, bool is_signed) {
    uint8_t result[32];
    if (kbc_arm_ieee_mode()) {
        const float32x4_t lo = vreinterpretq_f32_u8(vld1q_u8(src));
        const float32x4_t hi = vreinterpretq_f32_u8(vld1q_u8(src + 16));
        const uint8x16_t out_lo = is_signed
            ? vreinterpretq_u8_s32(vcvtq_s32_f32(lo))
            : vreinterpretq_u8_u32(vcvtq_u32_f32(lo));
        const uint8x16_t out_hi = is_signed
            ? vreinterpretq_u8_s32(vcvtq_s32_f32(hi))
            : vreinterpretq_u8_u32(vcvtq_u32_f32(hi));
        vst1q_u8(result, out_lo);
        vst1q_u8(result + 16, out_hi);
    } else {
        for (unsigned lane = 0; lane < 8; ++lane) {
            uint32_t bits;
            memcpy(&bits, src + lane * 4, sizeof(bits));
            const uint32_t converted = kbc_arm_f32_to_i32_bits(bits, is_signed);
            memcpy(result + lane * 4, &converted, sizeof(converted));
        }
    }
    memcpy(dst, result, sizeof(result));
}

static inline uint16x4_t kbc_arm_f16_narrow(uint32x4_t bits) {
    const uint32x4_t exponent = vandq_u32(bits, vdupq_n_u32(0x7f800000u));
    const uint32x4_t fraction = vandq_u32(bits, vdupq_n_u32(0x007fffffu));
    const uint32x4_t is_nan = vandq_u32(
        vceqq_u32(exponent, vdupq_n_u32(0x7f800000u)),
        vcgtq_u32(fraction, vdupq_n_u32(0)));
    const float32x4_t safe = vreinterpretq_f32_u32(vbicq_u32(bits, is_nan));
    const uint16x4_t converted = vreinterpret_u16_f16(vcvt_f16_f32(safe));
    const uint32x4_t payload = vorrq_u32(
        vandq_u32(vshrq_n_u32(bits, 16), vdupq_n_u32(0x8000u)),
        vorrq_u32(vdupq_n_u32(0x7e00u), vshrq_n_u32(fraction, 13)));
    return vbsl_u16(vmovn_u32(is_nan), vmovn_u32(payload), converted);
}

static inline uint32x4_t kbc_arm_f16_widen(uint16x4_t values) {
    const uint32x4_t bits = vmovl_u16(values);
    const uint32x4_t exponent = vandq_u32(bits, vdupq_n_u32(0x7c00u));
    const uint32x4_t fraction = vandq_u32(bits, vdupq_n_u32(0x03ffu));
    const uint32x4_t is_nan = vandq_u32(
        vceqq_u32(exponent, vdupq_n_u32(0x7c00u)),
        vcgtq_u32(fraction, vdupq_n_u32(0)));
    const uint16x4_t safe = vbic_u16(values, vmovn_u32(is_nan));
    const uint32x4_t converted = vreinterpretq_u32_f32(vcvt_f32_f16(vreinterpret_f16_u16(safe)));
    const uint32x4_t payload = vorrq_u32(
        vshlq_n_u32(vandq_u32(bits, vdupq_n_u32(0x8000u)), 16),
        vorrq_u32(vdupq_n_u32(0x7fc00000u), vshlq_n_u32(fraction, 13)));
    return vbslq_u32(is_nan, payload, converted);
}

static inline void kbc_arm_f16_narrow_vector(
        uint8_t *dst, const uint8_t *a, const uint8_t *b, unsigned vector_bytes) {
    uint8_t result[32] = {0};
    if (kbc_arm_ieee_mode()) {
        const uint32x4_t a0 = vreinterpretq_u32_u8(vld1q_u8(a));
        const uint32x4_t b0 = vreinterpretq_u32_u8(vld1q_u8(b));
        if (vector_bytes == 16) {
            vst1q_u8(result, vreinterpretq_u8_u16(vcombine_u16(kbc_arm_f16_narrow(a0), kbc_arm_f16_narrow(b0))));
        } else {
            const uint32x4_t a1 = vreinterpretq_u32_u8(vld1q_u8(a + 16));
            const uint32x4_t b1 = vreinterpretq_u32_u8(vld1q_u8(b + 16));
            vst1q_u8(result, vreinterpretq_u8_u16(vcombine_u16(kbc_arm_f16_narrow(a0), kbc_arm_f16_narrow(a1))));
            vst1q_u8(result + 16, vreinterpretq_u8_u16(vcombine_u16(kbc_arm_f16_narrow(b0), kbc_arm_f16_narrow(b1))));
        }
    } else {
        for (unsigned lane = 0; lane < vector_bytes / 4; ++lane) {
            float av, bv;
            memcpy(&av, a + lane * 4, sizeof(av));
            memcpy(&bv, b + lane * 4, sizeof(bv));
            const uint16_t ah = kbc_f32_to_f16(av), bh = kbc_f32_to_f16(bv);
            memcpy(result + lane * 2, &ah, sizeof(ah));
            memcpy(result + vector_bytes / 2 + lane * 2, &bh, sizeof(bh));
        }
    }
    memcpy(dst, result, sizeof(result));
}

static inline void kbc_arm_f16_widen_vector(
        uint8_t *dst, const uint8_t *src, unsigned vector_bytes) {
    uint8_t result[32] = {0};
    if (kbc_arm_ieee_mode()) {
        const uint16x4_t lo = vreinterpret_u16_u8(vld1_u8(src));
        vst1q_u8(result, vreinterpretq_u8_u32(kbc_arm_f16_widen(lo)));
        if (vector_bytes == 32) {
            const uint16x4_t hi = vreinterpret_u16_u8(vld1_u8(src + 8));
            vst1q_u8(result + 16, vreinterpretq_u8_u32(kbc_arm_f16_widen(hi)));
        }
    } else {
        for (unsigned lane = 0; lane < vector_bytes / 4; ++lane) {
            uint16_t bits;
            memcpy(&bits, src + lane * 2, sizeof(bits));
            const float value = kbc_f16_to_f32(bits);
            memcpy(result + lane * 4, &value, sizeof(value));
        }
    }
    memcpy(dst, result, sizeof(result));
}

static inline uint16x4_t kbc_arm_bf16_narrow(uint32x4_t bits) {
    const uint32x4_t upper = vshrq_n_u32(bits, 16);
    const uint32x4_t exponent = vandq_u32(bits, vdupq_n_u32(0x7f800000u));
    const uint32x4_t fraction = vandq_u32(bits, vdupq_n_u32(0x007fffffu));
    const uint32x4_t is_nan = vandq_u32(
        vceqq_u32(exponent, vdupq_n_u32(0x7f800000u)),
        vcgtq_u32(fraction, vdupq_n_u32(0)));
    const uint32x4_t bias = vaddq_u32(vdupq_n_u32(0x7fffu), vandq_u32(upper, vdupq_n_u32(1)));
    const uint32x4_t rounded = vshrq_n_u32(vaddq_u32(bits, bias), 16);
    return vmovn_u32(vbslq_u32(is_nan, vorrq_u32(upper, vdupq_n_u32(0x40u)), rounded));
}

static inline uint32x4_t kbc_arm_bf16_widen(uint16x4_t values) {
    const uint32x4_t bits = vshlq_n_u32(vmovl_u16(values), 16);
    const uint32x4_t exponent = vandq_u32(bits, vdupq_n_u32(0x7f800000u));
    const uint32x4_t fraction = vandq_u32(bits, vdupq_n_u32(0x007fffffu));
    const uint32x4_t is_nan = vandq_u32(
        vceqq_u32(exponent, vdupq_n_u32(0x7f800000u)),
        vcgtq_u32(fraction, vdupq_n_u32(0)));
    return vorrq_u32(bits, vandq_u32(is_nan, vdupq_n_u32(0x00400000u)));
}

#define _mm_loadu_si128(p) kbc_arm_load128(p)
#define _mm_storeu_si128(p, v) kbc_arm_store128((p), (v))
#define _mm_loadl_epi64(p) kbc_arm_load64(p)
#define _mm_loadu_ps(p) vld1q_f32(p)
#define _mm_storeu_ps(p, v) vst1q_f32((p), (v))
#define _mm_setzero_si128() vdupq_n_u8(0)
#define _mm_set1_epi8(x) vreinterpretq_u8_s8(vdupq_n_s8(x))
#define _mm_set1_epi16(x) vreinterpretq_u8_s16(vdupq_n_s16(x))
#define _mm_set1_epi32(x) vreinterpretq_u8_s32(vdupq_n_s32(x))
#define _mm_cvtsi64_si128(x) vreinterpretq_u8_s64(vsetq_lane_s64((x), vdupq_n_s64(0), 0))
#define _mm_cvtsi128_si64(x) vgetq_lane_s64(vreinterpretq_s64_u8(x), 0)
#define kbc_cvtsi64_si128(x) _mm_cvtsi64_si128(x)
#define kbc_cvtsi128_si64(x) _mm_cvtsi128_si64(x)
#define _mm_and_si128(a, b) vandq_u8((a), (b))
#define _mm_xor_si128(a, b) veorq_u8((a), (b))
#define _mm_cmpeq_epi16(a, b) vreinterpretq_u8_u16(vceqq_u16(vreinterpretq_u16_u8(a), vreinterpretq_u16_u8(b)))
#define _mm_cmplt_epi32(a, b) vreinterpretq_u8_u32(vcltq_s32(vreinterpretq_s32_u8(a), vreinterpretq_s32_u8(b)))
#define _mm_add_epi32(a, b) vreinterpretq_u8_u32(vaddq_u32(vreinterpretq_u32_u8(a), vreinterpretq_u32_u8(b)))
#define _mm_sub_epi16(a, b) vreinterpretq_u8_u16(vsubq_u16(vreinterpretq_u16_u8(a), vreinterpretq_u16_u8(b)))
#define _mm_mullo_epi16(a, b) vreinterpretq_u8_u16(vmulq_u16(vreinterpretq_u16_u8(a), vreinterpretq_u16_u8(b)))
#define _mm_mul_epu32(a, b) kbc_arm_mul_epu32((a), (b))
#define _mm_madd_epi16(a, b) kbc_arm_madd_i16((a), (b))
#define _mm_srai_epi32(a, n) vreinterpretq_u8_s32(vshrq_n_s32(vreinterpretq_s32_u8(a), (n)))
#define _mm_pause() __asm__ __volatile__("yield")

