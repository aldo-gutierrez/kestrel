pub(crate) fn emit_header(output: &mut String, cpu: crate::aot::AotCpu) {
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
            output.push_str(include_str!("aot_x86_avx_compat.h"));
            output.push_str(include_str!("aot_x86_sse41_compat.h"));
            output.push_str(include_str!("aot_x86_sse2_compat.h"));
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
            output.push_str(include_str!("aot_x86_avx_compat.h"));
            output.push_str(include_str!("aot_x86_sse41_compat.h"));
            output.push_str(include_str!("aot_x86_sse2_compat.h"));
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
            output.push_str(include_str!("aot_x86_avx_compat.h"));
            output.push_str(include_str!("aot_x86_sse41_compat.h"));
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
            output.push_str(include_str!("aot_x86_avx_compat.h"));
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
