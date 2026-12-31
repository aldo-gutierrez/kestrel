"""Scalar C equivalents of the ARM64 vector benchmark kernels."""

import re


# The cases operate on scalar arrays with the same initial lane values and
# loop-carried dependencies as target_cpu_benchmark.py.
BODIES = {
    "vmov": "for (unsigned j = 0; j < N32; ++j) v[5].u32[j] = iterations - i; for (unsigned j = 0; j < N32; ++j) v[0].u32[j] = v[5].u32[j];",
    "vload_vstore": "for (unsigned j = 0; j < N32; ++j) v[0].u32[j] = memory[j]; for (unsigned j = 0; j < N32; ++j) v[0].u32[j] += v[6].u32[j]; for (unsigned j = 0; j < N32; ++j) memory[j] = v[0].u32[j]; for (unsigned j = 0; j < N32; ++j) v[0].u32[j] = memory[j];",
    "vadd_i32": "for (unsigned j = 0; j < N32; ++j) v[5].u32[j] += v[6].u32[j];",
    "vsub_i16": "for (unsigned j = 0; j < N16; ++j) v[3].u16[j] -= v[4].u16[j];",
    "vmul_i8": "for (unsigned j = 0; j < N8; ++j) v[1].u8[j] *= v[2].u8[j];",
    "vmul_i64": "for (unsigned j = 0; j < N64; ++j) v[7].u64[j] *= v[8].u64[j];",
    "vadd_f32": "for (unsigned j = 0; j < N32; ++j) v[9].f32[j] += v[10].f32[j];",
    "vfdiv_f32": "for (unsigned j = 0; j < N32; ++j) v[9].f32[j] /= v[10].f32[j];",
    "vfma_f32": "for (unsigned j = 0; j < N32; ++j) v[11].f32[j] = fmaf(v[9].f32[j], v[10].f32[j], v[11].f32[j]);",
    "vfsqrt_f64": "for (unsigned j = 0; j < N64; ++j) v[11].f64[j] = sqrt(v[11].f64[j]) + v[12].f64[j];",
    "vabs_vneg_i16": "for (unsigned j = 0; j < N16; ++j) { uint16_t x = v[3].u16[j]; x = x & 0x8000u ? (uint16_t)(0u - x) : x; v[3].u16[j] = (uint16_t)(0u - x + v[4].u16[j]); }",
    "vneg_i32": "for (unsigned j = 0; j < N32; ++j) v[5].u32[j] = 0u - v[5].u32[j] + v[6].u32[j];",
    "vabs_vneg_f32": "for (unsigned j = 0; j < N32; ++j) v[9].f32[j] = -fabsf(v[9].f32[j]) + v[10].f32[j];",
    "vneg_f64": "for (unsigned j = 0; j < N64; ++j) v[11].f64[j] = -v[11].f64[j] + v[12].f64[j];",
    "bitwise": "for (unsigned j = 0; j < N32; ++j) v[5].u32[j] = (v[5].u32[j] ^ v[6].u32[j]) + v[6].u32[j];",
    "vand": "for (unsigned j = 0; j < N32; ++j) v[5].u32[j] = (v[5].u32[j] & v[6].u32[j]) + v[6].u32[j];",
    "vor": "for (unsigned j = 0; j < N32; ++j) v[5].u32[j] = (v[5].u32[j] | v[6].u32[j]) + v[6].u32[j];",
    "vnot": "for (unsigned j = 0; j < N32; ++j) v[5].u32[j] = ~v[5].u32[j] + v[6].u32[j];",
    "vmin_vmax_i32": "for (unsigned j = 0; j < N32; ++j) { int32_t x = v[5].s32[j], y = v[6].s32[j]; uint32_t m = (uint32_t)(x < y ? x : y); v[5].u32[j] = (m > v[6].u32[j] ? m : v[6].u32[j]) + v[6].u32[j]; }",
    "vmin_vmax_f32": "for (unsigned j = 0; j < N32; ++j) v[9].f32[j] = fmaxf(fminf(v[9].f32[j], v[10].f32[j]), v[10].f32[j]) + v[10].f32[j];",
    "vfround": "for (unsigned j = 0; j < N32; ++j) v[9].f32[j] = floorf(v[9].f32[j]) + v[10].f32[j];",
    "vshift_gpr": "for (unsigned j = 0; j < N64; ++j) v[7].s64[j] >>= 3;",
    "vshift_vr": "for (unsigned j = 0; j < N64; ++j) { uint64_t n = v[8].u64[j]; v[7].s64[j] = n >= 64 ? (v[7].s64[j] < 0 ? -1 : 0) : v[7].s64[j] >> n; }",
    "vcmp_mask": "for (unsigned j = 0; j < N32; ++j) { v[14].u32[j] = v[5].u32[j] == v[6].u32[j] ? UINT32_MAX : 0; v[5].u32[j] += v[6].u32[j]; }",
    "vtail_mask": "for (unsigned j = 0; j < N32; ++j) v[14].u32[j] = j < r7 ? 0 : UINT32_MAX; r7 = (r7 + 1) & (N32 - 1);",
    "vselect": "for (unsigned j = 0; j < N32; ++j) { v[5].u32[j] = v[14].u32[j] ? v[5].u32[j] : v[6].u32[j]; v[5].u32[j] += v[6].u32[j]; }",
    "vbroadcast": "for (unsigned j = 0; j < N32; ++j) v[5].u32[j] = (uint32_t)r1; ++r1;",
    "vextract_vinsert": "{ uint32_t extracted = v[5].u32[0]; v[5].u32[0] = extracted; for (unsigned j = 0; j < N32; ++j) v[5].u32[j] += v[6].u32[j]; }",
    "vzip_vunzip": "{ Vec a = v[5], b = v[6], zipped = {0}; for (unsigned j = 0; j < N32; j += 4) { zipped.u32[j] = a.u32[j]; zipped.u32[j+1] = b.u32[j]; zipped.u32[j+2] = a.u32[j+1]; zipped.u32[j+3] = b.u32[j+1]; } for (unsigned j = 0; j < N32; j += 4) { v[5].u32[j] = zipped.u32[j+1]; v[5].u32[j+1] = zipped.u32[j+3]; v[5].u32[j+2] = b.u32[j+1]; v[5].u32[j+3] = b.u32[j+3]; } }",
    "vzip_vunzip_feedback": "{ Vec a = v[5], b = v[6], zipped = {0}, unzipped = {0}; for (unsigned j = 0; j < N32; j += 4) { zipped.u32[j] = a.u32[j]; zipped.u32[j+1] = b.u32[j]; zipped.u32[j+2] = a.u32[j+1]; zipped.u32[j+3] = b.u32[j+1]; } for (unsigned j = 0; j < N32; j += 4) { unzipped.u32[j] = zipped.u32[j+1]; unzipped.u32[j+1] = zipped.u32[j+3]; unzipped.u32[j+2] = a.u32[j+1]; unzipped.u32[j+3] = a.u32[j+3]; } for (unsigned j = 0; j < N32; ++j) v[5].u32[j] = a.u32[j] + unzipped.u32[j]; }",
    "vreverse": "for (unsigned j = 0; j < N32 / 2; ++j) { uint32_t t = v[5].u32[j]; v[5].u32[j] = v[5].u32[N32 - 1 - j]; v[5].u32[N32 - 1 - j] = t; }",
    "vpermute": "{ Vec t = v[5]; for (unsigned j = 0; j < N32; ++j) v[5].u32[j] = t.u32[v[13].u32[j] & (N32 - 1)]; }",
    "vshuffle128": "{ Vec t = v[1]; for (unsigned j = 0; j < N8; ++j) { uint8_t x = v[2].u8[j]; v[1].u8[j] = (x & 128 ? 0 : t.u8[(j & ~15u) + (x & 15)]) + x; } }",
    "vreduce": "{ uint32_t sum = 0; for (unsigned j = 0; j < N32; ++j) sum += v[5].u32[j]; v[5].u32[0] = sum; for (unsigned j = 0; j < N32; ++j) v[5].u32[j] += v[6].u32[j]; }",
    "vavg": "for (unsigned j = 0; j < N32; ++j) v[5].s32[j] = (int32_t)(((int64_t)v[5].s32[j] + v[6].s32[j] + 1) >> 1);",
    "vcvt_i2f": "for (unsigned j = 0; j < N32; ++j) { v[9].f32[j] = (float)v[5].s32[j]; v[5].u32[j] += v[6].u32[j]; }",
    "vcvt_f2i_sat": "for (unsigned j = 0; j < N32; ++j) { float x = v[9].f32[j]; v[5].s32[j] = isnan(x) ? 0 : x >= 2147483648.0f ? INT32_MAX : x <= -2147483648.0f ? INT32_MIN : (int32_t)x; v[9].f32[j] += v[10].f32[j]; }",
    "vcvt_widen_narrow": "for (unsigned j = 0; j < N16; ++j) v[3].s16[j] = v[1].s8[j]; for (unsigned j = 0; j < N16; ++j) { v[1].u8[j] = (uint8_t)v[3].u16[j]; v[1].u8[j+N16] = (uint8_t)v[3].u16[j]; } for (unsigned j = 0; j < N8; ++j) v[1].u8[j] += v[2].u8[j];",
    "vcvt_f16_bf16": "for (unsigned j = 0; j < N32; ++j) { v[3].u16[j] = to_f16(v[9].f32[j]); v[3].u16[j+N32] = to_f16(v[10].f32[j]); v[4].u16[j] = to_bf16(v[9].f32[j]); v[4].u16[j+N32] = to_bf16(v[10].f32[j]); } for (unsigned j = 0; j < N32; ++j) { v[11].f32[j] = from_f16(v[3].u16[j]); v[12].u32[j] = (uint32_t)v[4].u16[j] << 16; v[9].f32[j] += v[10].f32[j]; v[11].f32[j] += v[12].f32[j]; }",
    "vextmul": "for (unsigned j = 0; j < N16; ++j) v[3].s16[j] = (int16_t)v[1].s8[j] * v[2].s8[j]; for (unsigned j = 0; j < N8; ++j) v[1].u8[j] += v[2].u8[j];",
    "vq15_vdot2": "for (unsigned j = 0; j < N16; ++j) { int32_t p = (int32_t)v[3].s16[j] * v[4].s16[j] + 16384; p = p >= 0 ? p / 32768 : -((-p + 32767) / 32768); v[3].s16[j] = p > 32767 ? 32767 : (int16_t)p; } for (unsigned j = 0; j < N32; ++j) v[5].u32[j] = (uint32_t)((int64_t)v[3].s16[2*j] * v[4].s16[2*j] + (int64_t)v[3].s16[2*j+1] * v[4].s16[2*j+1]); for (unsigned j = 0; j < N16; ++j) v[3].u16[j] += v[4].u16[j];",
    "vextadd_pair": "for (unsigned j = 0; j < N16; ++j) v[3].s16[j] = (int16_t)v[1].s8[2*j] + v[1].s8[2*j+1]; for (unsigned j = 0; j < N8; ++j) v[1].u8[j] += v[2].u8[j];",
    "vgather": "for (unsigned j = 0; j < N32; ++j) v[5].u32[j] = v[14].u32[j] ? memory[64 + v[13].u32[j]] : 0; for (unsigned j = 0; j < N32; ++j) v[13].u32[j] = (v[13].u32[j] + v[6].u32[j]) & 7;",
    "vdot4": "for (unsigned j = 0; j < N32; ++j) { int32_t sum = 0; for (unsigned k = 0; k < 4; ++k) sum += v[1].s8[4*j+k] * v[2].s8[4*j+k]; v[5].u32[j] = v[3].u32[j] + (uint32_t)sum; } for (unsigned j = 0; j < N32; ++j) v[3].u32[j] += v[5].u32[j];",
    "vpopcnt_i32": "for (unsigned j = 0; j < N32; ++j) v[5].u32[j] = (uint32_t)__builtin_popcount(v[5].u32[j]) + v[6].u32[j];",
    "masked_load_store": "for (unsigned j = 0; j < N32; ++j) { if (v[14].u32[j]) memory[j] += v[6].u32[j]; v[5].u32[j] = v[14].u32[j] ? memory[j] : 0; }",
}


HEADER = r"""
#include <stdbool.h>
#include <inttypes.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <time.h>

enum { N8 = WIDTH / 8, N16 = WIDTH / 16, N32 = WIDTH / 32, N64 = WIDTH / 64 };
typedef union {
    uint8_t u8[32]; int8_t s8[32];
    uint16_t u16[16]; int16_t s16[16];
    uint32_t u32[8]; int32_t s32[8]; float f32[8];
    uint64_t u64[4]; int64_t s64[4]; double f64[4];
} Vec;

static uint16_t to_f16(float x) { __fp16 h = (__fp16)x; uint16_t bits; memcpy(&bits, &h, 2); return bits; }
static float from_f16(uint16_t bits) { __fp16 h; memcpy(&h, &bits, 2); return (float)h; }
static uint16_t to_bf16(float x) {
    uint32_t bits; memcpy(&bits, &x, 4);
    if (isnan(x)) return (uint16_t)((bits >> 16) | 0x40u);
    return (uint16_t)((bits + 0x7fffu + ((bits >> 16) & 1u)) >> 16);
}
static void init(Vec *v, uint32_t *memory, uint32_t seed) {
    static const float f32a[] = {1.25f, -2.5f, 3.75f, -4.25f, 5.5f, -6.5f, 7.25f, -8.75f};
    static const float f32b[] = {1.5f, 2.25f, 1.75f, 2.5f, 1.25f, 3.5f, 2.0f, 1.125f};
    static const double f64a[] = {1.25, -2.5, 3.75, -4.25};
    static const double f64b[] = {1.5, 2.25, 1.75, 2.5};
    static const uint64_t i64a[] = {101, 203, 307, 409}, i64b[] = {3, 5, 7, 11};
    memset(v, 0, 16 * sizeof(*v));
    for (unsigned j = 0; j < N8; ++j) { v[1].u8[j] = j + 1; v[2].u8[j] = 3; }
    for (unsigned j = 0; j < N16; ++j) { v[3].s16[j] = (int16_t)j - 7; v[4].s16[j] = 2; }
    for (unsigned j = 0; j < N32; ++j) {
        v[5].u32[j] = (j + 1) ^ seed; v[6].u32[j] = 3; v[9].f32[j] = f32a[j];
        v[10].f32[j] = f32b[j]; v[13].u32[j] = j; v[14].u32[j] = UINT32_MAX;
    }
    for (unsigned j = 0; j < N64; ++j) {
        v[7].u64[j] = i64a[j]; v[8].u64[j] = i64b[j];
        v[11].f64[j] = f64a[j]; v[12].f64[j] = f64b[j];
    }
    for (unsigned j = 0; j < 64; ++j) memory[j] = j + 1;
    for (unsigned j = 0; j < 32; ++j) memory[64+j] = j + 11;
}
"""


RUNTIME = r"""
#include <errno.h>
#include <stdlib.h>
static uint64_t kbc_bench_iterations, kbc_bench_seed;
static bool kbc_bench_parse(int argc, char **argv) {
    if (argc != 3) return false;
    char *end;
    errno = 0;
    unsigned long long iterations = strtoull(argv[1], &end, 10);
    if (errno || end == argv[1] || *end || !iterations || iterations > UINT32_MAX) return false;
    errno = 0;
    unsigned long long seed = strtoull(argv[2], &end, 10);
    if (errno || end == argv[2] || *end || seed > 15) return false;
    kbc_bench_iterations = iterations;
    kbc_bench_seed = seed;
    return true;
}
"""


def output_register(case):
    match = re.fullmatch(r"vextract\.i(8|16|32|64) r0, vr(\d+)\[0\]", case.post)
    if match:
        return int(match.group(2))
    if case.post in ("vmask.any.i32 r0", "vmask.all.i32 r0"):
        return 14
    raise ValueError(f"unsupported observation: {case.post}")


def source(cases, width, samples):
    names = {case.name for case in cases}
    if names != BODIES.keys():
        raise ValueError(f"scalar benchmark cases differ: {names ^ BODIES.keys()}")
    functions = []
    for case in cases:
        setup = ""
        if case.name == "vfma_f32":
            setup = "for (unsigned j = 0; j < N32; ++j) v[9].f32[j] = v[10].f32[j] = v[11].f32[j] = 1.0f;"
        elif case.name == "vcvt_f16_bf16":
            setup = "for (unsigned j = 0; j < N32; ++j) v[9].f32[j] = v[10].f32[j] = 1.0f;"
        if case.post.startswith("vextract."):
            match = re.fullmatch(r"vextract\.i(8|16|32|64) r0, vr(\d+)\[0\]", case.post)
            if not match:
                raise ValueError(f"unsupported observation: {case.post}")
            bits, reg = match.groups()
            observation = f"for (unsigned j = 0; j < N{bits}; ++j) result = result * 33u + v[{reg}].u{bits}[j];"
        elif case.post == "vmask.any.i32 r0":
            observation = "for (unsigned j = 0; j < N32; ++j) result |= v[14].u32[j] != 0;"
        elif case.post == "vmask.all.i32 r0":
            observation = "result = 1; for (unsigned j = 0; j < N32; ++j) result &= v[14].u32[j] != 0;"
        else:
            raise ValueError(f"unsupported observation: {case.post}")
        reg = output_register(case)
        functions.append(f"""
static uint64_t scalar_{case.name}(void) {{
    Vec v[16]; uint32_t memory[96]; uint64_t r1 = 0; unsigned r7 = N32;
    const uint64_t iterations = kbc_bench_iterations;
    init(v, memory, (uint32_t)kbc_bench_seed); {setup}
    for (uint64_t i = 0; i < iterations; ++i) {{
        __asm__ __volatile__("" : "+m" (*(uint8_t (*)[WIDTH / 8])v[{reg}].u8));
        {BODIES[case.name]}
    }}
    uint64_t result = 0; {observation}
    return result;
}}
""")
    entries = ",\n".join(f'{{"{case.name}", scalar_{case.name}}}' for case in cases)
    return f"#define WIDTH {width}\n" + HEADER + RUNTIME + "".join(functions) + f"""
static const struct {{ const char *name; uint64_t (*run)(void); }} cases[] = {{
{entries}
}};
int main(int argc, char **argv) {{
    if (!kbc_bench_parse(argc, argv)) {{
        fputs("expected positive iteration count and seed in 0..15\\n", stderr);
        return 2;
    }}
    for (unsigned i = 0; i < sizeof(cases) / sizeof(cases[0]); ++i) {{
        uint64_t values[{samples}], result = 0;
        for (unsigned j = 0; j < {samples}; ++j) {{
            struct timespec start, end;
            if (clock_gettime(CLOCK_MONOTONIC, &start)) return 2;
            result = cases[i].run();
            if (clock_gettime(CLOCK_MONOTONIC, &end)) return 2;
            values[j] = (uint64_t)(end.tv_sec - start.tv_sec) * 1000000000u
                + (uint64_t)(end.tv_nsec - start.tv_nsec);
        }}
        for (unsigned j = 1; j < {samples}; ++j) {{
            uint64_t value = values[j]; unsigned k = j;
            while (k && values[k-1] > value) {{ values[k] = values[k-1]; --k; }}
            values[k] = value;
        }}
        printf("%s\\t%" PRIu64 "\\t%016" PRIx64 "\\n", cases[i].name, values[{samples} / 2], result);
    }}
    return 0;
}}
"""
