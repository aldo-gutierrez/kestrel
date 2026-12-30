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

