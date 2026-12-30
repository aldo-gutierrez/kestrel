"""Measure representative KBC AOT vector kernels across the x86 CPU targets."""

import argparse
import csv
import os
import shutil
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
BENCH = ROOT / "target" / "doc-cpu-bench"
KBC = ROOT / "target" / "debug" / ("kbc.exe" if os.name == "nt" else "kbc")
RUST_RUNNER = ROOT / "target" / "release" / "examples" / (
    "target_cpu_benchmark.exe" if os.name == "nt" else "target_cpu_benchmark"
)
ITERATIONS = 500_000
SAMPLES = 7
TARGETS = ("sse2", "sse4.1", "avx", "avx2")


@dataclass(frozen=True)
class Case:
    name: str
    label: str
    extra_setup: str
    body: str
    post: str


CASES = [
    Case("vmov", "`vmov`", "", "vbroadcast.i32 vr5, r13\n  vmov vr0, vr5", "vextract.i32 r0, vr0[0]"),
    Case(
        "vload_vstore",
        "`vload.i32` + `vadd.i32` + `vstore.i32`",
        "",
        "vload vr0, [r4 + 0]\n  vadd.i32 vr0, vr0, vr6\n  vstore vr0, [r4 + 0]\n  vload vr0, [r4 + 0]",
        "vextract.i32 r0, vr0[0]",
    ),
    Case("vadd_i32", "`vadd.i32`", "", "vadd.i32 vr5, vr5, vr6", "vextract.i32 r0, vr5[0]"),
    Case("vsub_i16", "`vsub.i16`", "", "vsub.i16 vr3, vr3, vr4", "vextract.i16 r0, vr3[0]"),
    Case("vmul_i8", "`vmul.i8`", "", "vmul.i8 vr1, vr1, vr2", "vextract.i8 r0, vr1[0]"),
    Case("vmul_i64", "`vmul.i64`", "", "vmul.i64 vr7, vr7, vr8", "vextract.i64 r0, vr7[0]"),
    Case("vadd_f32", "`vadd.f32`", "", "vadd.f32 vr9, vr9, vr10", "vextract.i32 r0, vr9[0]"),
    Case("vfdiv_f32", "`vfdiv.f32`", "", "vfdiv.f32 vr9, vr9, vr10", "vextract.i32 r0, vr9[0]"),
    Case(
        "vfma_f32",
        "`vfma.f32`",
        "  vload.const vr9, f32_one\n  vload.const vr10, f32_one\n  vload.const vr11, f32_one\n",
        "vfmadd.f32 vr11, vr9, vr10, vr11",
        "vextract.i32 r0, vr11[0]",
    ),
    Case(
        "vfsqrt_f64",
        "`vfsqrt.f64` + `vadd.f64`",
        "",
        "vfsqrt.f64 vr11, vr11\n  vadd.f64 vr11, vr11, vr12",
        "vextract.i64 r0, vr11[0]",
    ),
    Case(
        "vabs_vneg_i16",
        "`vabs.i16` + `vneg.i16`",
        "",
        "vabs.i16 vr3, vr3\n  vneg.i16 vr3, vr3\n  vadd.i16 vr3, vr3, vr4",
        "vextract.i16 r0, vr3[0]",
    ),
    Case(
        "vneg_i32",
        "`vneg.i32`",
        "",
        "vneg.i32 vr5, vr5\n  vadd.i32 vr5, vr5, vr6",
        "vextract.i32 r0, vr5[0]",
    ),
    Case(
        "vabs_vneg_f32",
        "`vabs.f32` + `vneg.f32`",
        "",
        "vabs.f32 vr9, vr9\n  vneg.f32 vr9, vr9\n  vadd.f32 vr9, vr9, vr10",
        "vextract.i32 r0, vr9[0]",
    ),
    Case(
        "vneg_f64",
        "`vneg.f64`",
        "",
        "vneg.f64 vr11, vr11\n  vadd.f64 vr11, vr11, vr12",
        "vextract.i64 r0, vr11[0]",
    ),
    Case(
        "bitwise",
        "`vxor.i32` + `vadd.i32`",
        "",
        "vxor vr5, vr5, vr6\n  vadd.i32 vr5, vr5, vr6",
        "vextract.i32 r0, vr5[0]",
    ),
    Case("vand", "`vand` + `vadd.i32`", "", "vand vr5, vr5, vr6\n  vadd.i32 vr5, vr5, vr6", "vextract.i32 r0, vr5[0]"),
    Case("vor", "`vor` + `vadd.i32`", "", "vor vr5, vr5, vr6\n  vadd.i32 vr5, vr5, vr6", "vextract.i32 r0, vr5[0]"),
    Case("vnot", "`vnot` + `vadd.i32`", "", "vnot vr5, vr5\n  vadd.i32 vr5, vr5, vr6", "vextract.i32 r0, vr5[0]"),
    Case(
        "vmin_vmax_i32",
        "`vmin.i32` + `vmax.u32`",
        "",
        "vmin.i32 vr5, vr5, vr6\n  vmax.u32 vr5, vr5, vr6\n  vadd.i32 vr5, vr5, vr6",
        "vextract.i32 r0, vr5[0]",
    ),
    Case(
        "vmin_vmax_f32",
        "`vmin.f32` + `vmax.f32`",
        "",
        "vmin.f32 vr9, vr9, vr10\n  vmax.f32 vr9, vr9, vr10\n  vadd.f32 vr9, vr9, vr10",
        "vextract.i32 r0, vr9[0]",
    ),
    Case(
        "vfround",
        "`vfround.floor.f32` + `vadd.f32`",
        "",
        "vfround.floor.f32 vr9, vr9\n  vadd.f32 vr9, vr9, vr10",
        "vextract.i32 r0, vr9[0]",
    ),
    Case(
        "vshift_gpr",
        "`vshift.gpr.sra.i64`",
        "  addi r2, r0, 3\n",
        "vshift.gpr.sra.i64 vr7, vr7, r2",
        "vextract.i64 r0, vr7[0]",
    ),
    Case(
        "vshift_vr",
        "`vshift.vr.sra.i64`",
        "",
        "vshift.vr.sra.i64 vr7, vr7, vr8",
        "vextract.i64 r0, vr7[0]",
    ),
    Case(
        "vcmp_mask",
        "`vcmp.eq.i32` + `vmask.any`",
        "",
        "vcmp.eq.i32 vr14, vr5, vr6\n  vadd.i32 vr5, vr5, vr6",
        "vmask.any.i32 r0",
    ),
    Case(
        "vtail_mask",
        "`vtail.mask.i32` + `vmask.not` + `vmask.all`",
        "",
        "vtail.mask.i32 vr14, r7\n  vmask.not vr14, vr14\n  addi r7, r7, 1\n  andi r7, r7, 7",
        "vmask.all.i32 r0",
    ),
    Case(
        "vselect",
        "`vselect.i32` + `vadd.i32`",
        "  vtail.mask.i32 vr14, r7\n",
        "vselect.i32 vr5, vr5, vr6\n  vadd.i32 vr5, vr5, vr6",
        "vextract.i32 r0, vr5[0]",
    ),
    Case(
        "vbroadcast",
        "`vbroadcast.i32`",
        "",
        "vbroadcast.i32 vr5, r1\n  addi r1, r1, 1",
        "vextract.i32 r0, vr5[0]",
    ),
    Case(
        "vextract_vinsert",
        "`vextract.i32` + `vinsert.i32` + `vadd.i32`",
        "",
        "vextract.i32 r8, vr5[0]\n  vinsert.i32 vr5, vr5, r8, 0\n  vadd.i32 vr5, vr5, vr6",
        "vextract.i32 r0, vr5[0]",
    ),
    Case(
        "vzip_vunzip",
        "`vzip.lo.i32` + `vunzip.hi.i32`",
        "",
        "vzip.lo.i32 vr5, vr5, vr6\n  vunzip.hi.i32 vr5, vr5, vr6",
        "vextract.i32 r0, vr5[0]",
    ),
    Case("vreverse", "`vreverse.i32`", "", "vreverse.i32 vr5, vr5", "vextract.i32 r0, vr5[0]"),
    Case(
        "vpermute",
        "`vpermute.i32`",
        "",
        "vpermute.i32 vr5, vr5, vr13",
        "vextract.i32 r0, vr5[0]",
    ),
    Case(
        "vshuffle128",
        "`vshuffle128.b` + `vadd.i8`",
        "",
        "vshuffle128.b vr1, vr1, vr2\n  vadd.i8 vr1, vr1, vr2",
        "vextract.i32 r0, vr1[0]",
    ),
    Case(
        "vreduce",
        "`vreduce.add.i32` + `vadd.i32`",
        "",
        "vreduce.add.i32 vr5, vr5\n  vadd.i32 vr5, vr5, vr6",
        "vextract.i32 r0, vr5[0]",
    ),
    Case("vavg", "`vavg.i32`", "", "vavg.i32 vr5, vr5, vr6", "vextract.i32 r0, vr5[0]"),
    Case(
        "vcvt_i2f",
        "`vcvt.i2f.s.f32` + `vadd.i32`",
        "",
        "vcvt.i2f.s.f32 vr9, vr5\n  vadd.i32 vr5, vr5, vr6",
        "vextract.i32 r0, vr9[0]",
    ),
    Case(
        "vcvt_f2i_sat",
        "`vcvt.f2i.sat.s.f32` + `vadd.f32`",
        "",
        "vcvt.f2i.sat.s.f32 vr5, vr9\n  vadd.f32 vr9, vr9, vr10",
        "vextract.i32 r0, vr5[0]",
    ),
    Case(
        "vcvt_widen_narrow",
        "`vcvt.widen.lo.i8` + `vcvt.narrow.wrap.i16`",
        "",
        "vcvt.widen.lo.i8 vr3, vr1\n  vcvt.narrow.wrap.i16 vr1, vr3, vr3\n  vadd.i8 vr1, vr1, vr2",
        "vextract.i8 r0, vr1[0]",
    ),
    Case(
        "vcvt_f16_bf16",
        "F16/BF16 widen+narrow conversions",
        "  vload.const vr9, f32_one\n  vload.const vr10, f32_one\n",
        "vcvt.narrow.f16 vr3, vr9, vr10\n  vcvt.widen.lo.f16 vr11, vr3\n  vcvt.narrow.bf16 vr4, vr9, vr10\n  vcvt.widen.lo.bf16 vr12, vr4\n  vadd.f32 vr9, vr9, vr10\n  vadd.f32 vr11, vr11, vr12",
        "vextract.i32 r0, vr11[0]",
    ),
    Case(
        "vextmul",
        "`vextmul.lo.i8` + `vadd.i8`",
        "",
        "vextmul.lo.i8 vr3, vr1, vr2\n  vadd.i8 vr1, vr1, vr2",
        "vextract.i16 r0, vr3[0]",
    ),
    Case(
        "vq15_vdot2",
        "`vq15mulr.sat.i16` + `vdot2.i16.s`",
        "",
        "vq15mulr.sat.i16 vr3, vr3, vr4\n  vdot2.i16.s vr5, vr3, vr4\n  vadd.i16 vr3, vr3, vr4",
        "vextract.i32 r0, vr5[0]",
    ),
    Case(
        "vextadd_pair",
        "`vextadd.pair.s.i8` + `vadd.i8`",
        "",
        "vextadd.pair.s.i8 vr3, vr1\n  vadd.i8 vr1, vr1, vr2",
        "vextract.i16 r0, vr3[0]",
    ),
    Case(
        "vgather",
        "`vgather.i32.s.masked`",
        "  vtail.mask.i32 vr14, r7\n  vload.const vr0, index_mask\n  lea.global r4, gather_values\n",
        "vgather.i32.s.masked vr5, [r4 + vr13 * 4]\n  vadd.i32 vr13, vr13, vr6\n  vand vr13, vr13, vr0",
        "vextract.i32 r0, vr5[0]",
    ),
    Case(
        "vdot4",
        "`vdot4.s8s8.wrap` + `vadd.i32`",
        "",
        "vdot4.s8s8.wrap vr5, vr1, vr2, vr3\n  vadd.i32 vr3, vr3, vr5",
        "vextract.i32 r0, vr5[0]",
    ),
    Case(
        "vpopcnt_i32",
        "`vpopcnt.i32` + `vadd.i32`",
        "",
        "vpopcnt.i32 vr5, vr5\n  vadd.i32 vr5, vr5, vr6",
        "vextract.i32 r0, vr5[0]",
    ),
    Case(
        "masked_load_store",
        "masked `vload.i32` + `vadd.i32` + `vstore.i32`",
        "  vtail.mask.i32 vr14, r7\n",
        "vload.masked.i32 vr5, [r4 + 0]\n  vadd.i32 vr5, vr5, vr6\n  vstore.masked.i32 vr5, [r4 + 0]\n  vload.masked.i32 vr5, [r4 + 0]",
        "vextract.i32 r0, vr5[0]",
    ),
    Case(
        "scalar_popcnt",
        "Scalar `popcnt`",
        "  ld.const r1, scalar_a\n",
        "popcnt r2, r1\n  add r0, r0, r2\n  addi r1, r1, 1",
        "nop",
    ),
    Case(
        "scalar_clz_ctz",
        "Scalar `clz` + `ctz`",
        "  ld.const r1, scalar_a\n",
        "clz r2, r1\n  ctz r3, r1\n  xor r8, r2, r3\n  add r0, r0, r8\n  addi r1, r1, 1",
        "nop",
    ),
    Case(
        "scalar_pext_pdep",
        "Scalar `pext` + `pdep`",
        "  ld.const r1, scalar_a\n  ld.const r2, scalar_b\n",
        "pext r3, r1, r2\n  pdep r4, r3, r2\n  xor r8, r3, r4\n  add r0, r0, r8\n  addi r1, r1, 1",
        "nop",
    ),
    Case(
        "scalar_crc32c",
        "Scalar `crc32c.i64`",
        "  ld.const r1, scalar_a\n",
        "crc32c.i64 r2, r2, r1\n  add r0, r0, r2\n  addi r1, r1, 1",
        "nop",
    ),
]


COMMON_SETUP = """\
  vload.const vr1, i8_a
  vload.const vr2, i8_b
  vload.const vr3, i16_a
  vload.const vr4, i16_b
  vload.const vr5, i32_a
  vload.const vr6, i32_b
  vload.const vr7, i64_a
  vload.const vr8, i64_b
  vload.const vr9, f32_a
  vload.const vr10, f32_b
  vload.const vr11, f64_a
  vload.const vr12, f64_b
  vload.const vr13, indices
  lea.global r4, bench_memory
  addi r7, r0, 8
"""


def float32_bits(values):
    import struct

    return [struct.unpack("<I", struct.pack("<f", value))[0] for value in values]


def float64_bits(values):
    import struct

    return [struct.unpack("<Q", struct.pack("<d", value))[0] for value in values]


def directive(label, kind, values):
    return f"{label}:\n  .{kind} " + ", ".join(str(value) for value in values) + "\n"


def build_data():
    f32a = float32_bits([1.25, -2.5, 3.75, -4.25, 5.5, -6.5, 7.25, -8.75])
    f32b = float32_bits([1.5, 2.25, 1.75, 2.5, 1.25, 3.5, 2.0, 1.125])
    f64a = float64_bits([1.25, -2.5, 3.75, -4.25])
    f64b = float64_bits([1.5, 2.25, 1.75, 2.5])
    blocks = [
        directive("i8_a", "u8", list(range(1, 33))),
        directive("i8_b", "u8", [3] * 32),
        directive("i16_a", "i16", list(range(-7, 9))),
        directive("i16_b", "i16", [2] * 16),
        directive("i32_a", "i32", list(range(1, 9))),
        directive("i32_b", "i32", [3] * 8),
        directive("i64_a", "i64", [101, 203, 307, 409]),
        directive("i64_b", "i64", [3, 5, 7, 11]),
        directive("f32_a", "u32", f32a),
        directive("f32_b", "u32", f32b),
        directive("f32_one", "u32", [1065353216] * 8),
        directive("f64_a", "u64", f64a),
        directive("f64_b", "u64", f64b),
        directive("indices", "u32", list(range(8))),
        directive("index_mask", "u32", [7] * 8),
        directive("iterations", "u64", [ITERATIONS]),
        directive("scalar_a", "u64", [0x123456789ABCDEF0]),
        directive("scalar_b", "u64", [0x0F0F0F0F0F0F0F0F]),
    ]
    return (
        ".rodata\n.align 32\n"
        + "".join(blocks)
        + ".end\n.data\n.align 32\nbench_memory:\n"
        + directive("bench_words", "i32", list(range(1, 65)))
        + directive("gather_values", "i32", list(range(11, 43)))
        + ".end\n"
    )


def write_function(case, index):
    setup = COMMON_SETUP + case.extra_setup + "  ld.const r13, iterations\n"
    vector_extract = case.post.startswith("vextract.")
    if vector_extract:
        lane_type = case.post.split()[0].split(".")[1]
        register = case.post.split()[2].split("[")[0][2:]
        lane_width = int(lane_type[1:]) // 8
        lanes = 32 // lane_width
        observation = "".join(
            f"  vextract.{lane_type} r8, vr{register}[{lane}]\n  add r0, r0, r8\n"
            for lane in range(lanes)
        )
    elif case.post == "nop":
        observation = ""
    else:
        observation = "  " + case.post + "\n"
    body = "".join(f"  {line}\n" for line in case.body.splitlines())
    post = "".join(f"  {line}\n" for line in observation.splitlines())
    return (
        f".func bench{index} bench_sig\n"
        + setup
        + f"loop_{case.name}:\n"
        + body
        + "  addi r13, r13, -1\n"
        + f"  br.nz r13, loop_{case.name}\n"
        + post
        + "  ret\n.end\n"
    )


def write_module(cases):
    functions = "".join(write_function(case, index) for index, case in enumerate(cases))
    return (
        ".sig bench_sig () -> (u64)\n"
        ".entry bench0\n"
        + build_data()
        + functions
    )


def checked(command, label):
    result = subprocess.run(
        command,
        cwd=ROOT,
        text=True,
        capture_output=True,
        env=os.environ.copy(),
    )
    if result.returncode:
        raise RuntimeError(
            f"{label} failed with exit code {result.returncode}:\n"
            f"{result.stdout}{result.stderr}"
        )
    return result.stdout


def resolve_compiler(requested):
    candidates = [requested, os.environ.get("CC"), "gcc", "clang"]
    for candidate in candidates:
        if not candidate:
            continue
        located = shutil.which(candidate)
        if located:
            return Path(located).resolve()
        path = Path(candidate).expanduser()
        if path.is_file():
            return path.resolve()
    raise RuntimeError("No C compiler found; pass its path with --cc or set CC.")


def target_flags(cpu):
    common = ["-std=c11", "-O2", "-Wall", "-Wextra", "-Wpedantic"]
    if cpu == "sse2":
        return common + [
            "-msse2",
            "-mno-sse3",
            "-mno-ssse3",
            "-mno-sse4.1",
            "-mno-sse4.2",
            "-mno-avx",
            "-mno-avx2",
            "-mno-fma",
            "-mno-f16c",
            "-mno-popcnt",
            "-mno-lzcnt",
            "-mno-sse4a",
            "-mno-bmi",
            "-mno-bmi2",
        ]
    if cpu == "sse4.1":
        return common + [
            "-msse4.1",
            "-mno-sse4.2",
            "-mno-avx",
            "-mno-avx2",
            "-mno-fma",
            "-mno-f16c",
            "-mno-popcnt",
            "-mno-lzcnt",
            "-mno-sse4a",
            "-mno-bmi",
            "-mno-bmi2",
        ]
    if cpu == "avx":
        return common + [
            "-mavx",
            "-mno-avx2",
            "-mno-fma",
            "-mno-f16c",
            "-mno-popcnt",
            "-mno-lzcnt",
            "-mno-sse4a",
            "-mno-bmi",
            "-mno-bmi2",
        ]
    return common + ["-mavx2", "-mfma", "-mf16c"]


def wrapper_source(c_source):
    functions = ", ".join(f"kbc_fn{index}" for index in range(len(CASES)))
    names = ", ".join(f'"{case.name}"' for case in CASES)
    return f"""#define _POSIX_C_SOURCE 200809L
#include <inttypes.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#ifdef _WIN32
#include <windows.h>
static LARGE_INTEGER timer_frequency;
static bool timer_init(void) {{
    return QueryPerformanceFrequency(&timer_frequency) != 0;
}}
static bool timer_now(double *nanoseconds) {{
    LARGE_INTEGER counter;
    if (!QueryPerformanceCounter(&counter)) return false;
    *nanoseconds = (double)counter.QuadPart * 1000000000.0
        / (double)timer_frequency.QuadPart;
    return true;
}}
#else
#include <time.h>
static bool timer_init(void) {{ return true; }}
static bool timer_now(double *nanoseconds) {{
    struct timespec value;
    if (clock_gettime(CLOCK_MONOTONIC, &value) != 0) return false;
    *nanoseconds = (double)value.tv_sec * 1000000000.0 + (double)value.tv_nsec;
    return true;
}}
#endif

#define main kbc_generated_main
#include "{c_source.name}"
#undef main

typedef bool (*bench_fn)(uint64_t [16], uint8_t [16][32], kbc_exception **);
static bench_fn bench_functions[] = {{{functions}}};
static const char *bench_names[] = {{{names}}};

int main(void) {{
    enum {{ sample_count = {SAMPLES}, case_count = {len(CASES)} }};
    double samples[sample_count];
    uint8_t initial_globals[sizeof(kbc_globals)];
    uint8_t initial_tls[sizeof(kbc_tls)];
    uint8_t initial_stack[sizeof(kbc_stack)];
    if (!timer_init()) {{
        fputs("timer initialization failed\\n", stderr);
        return 2;
    }}
    kbc_runtime_init();
    memcpy(initial_globals, kbc_globals, sizeof(kbc_globals));
    memcpy(initial_tls, kbc_tls, sizeof(kbc_tls));
    memcpy(initial_stack, kbc_stack, sizeof(kbc_stack));
    for (unsigned case_index = 0; case_index < case_count; ++case_index) {{
        uint64_t result = 0;
        for (unsigned sample = 0; sample < sample_count; ++sample) {{
            uint64_t r[16] = {{0}};
            uint8_t vr[16][32] = {{{{0}}}};
            kbc_exception *pending = NULL;
            double start, end;
            r[15] = (uint64_t)(uintptr_t)(kbc_stack + KBC_STACK_LEN);
            memcpy(kbc_globals, initial_globals, sizeof(kbc_globals));
            memcpy(kbc_tls, initial_tls, sizeof(kbc_tls));
            memcpy(kbc_stack, initial_stack, sizeof(kbc_stack));
            if (!timer_now(&start)) {{
                fputs("timer read failed\\n", stderr);
                return 2;
            }}
            const bool completed = bench_functions[case_index](r, vr, &pending);
            if (!timer_now(&end)) {{
                fputs("timer read failed\\n", stderr);
                return 2;
            }}
            if (!completed) {{
                fprintf(stderr, "benchmark function %s failed\\n", bench_names[case_index]);
                return 3;
            }}
            result = r[0];
            samples[sample] = end - start;
        }}
        for (unsigned i = 1; i < sample_count; ++i) {{
            const double value = samples[i];
            unsigned j = i;
            while (j > 0 && samples[j - 1] > value) {{
                samples[j] = samples[j - 1];
                --j;
            }}
            samples[j] = value;
        }}
        printf("%s\\t%.0f\\t%016" PRIx64 "\\n",
            bench_names[case_index], samples[sample_count / 2], result);
    }}
    return 0;
}}
"""


def measure(args):
    BENCH.mkdir(parents=True, exist_ok=True)
    compiler = resolve_compiler(args.cc)
    os.environ["PATH"] = str(compiler.parent) + os.pathsep + os.environ.get("PATH", "")

    checked(["cargo", "build", "--bin", "kbc"], "building KBC CLI")
    checked(
        ["cargo", "build", "--release", "--example", "target_cpu_benchmark"],
        "building KBC interpreter runner",
    )

    combined_source = BENCH / "all_cases.kasm"
    combined_source.write_text(write_module(CASES), encoding="utf-8")
    for case in CASES:
        source = BENCH / f"{case.name}.kasm"
        binary = BENCH / f"{case.name}.kbc"
        source.write_text(write_module([case]), encoding="utf-8")
        checked(
            [str(KBC), "asm", str(source), "-o", str(binary)],
            f"assembling interpreter reference/{case.name}",
        )

    reference_output = checked([str(RUST_RUNNER), str(BENCH)], "running KBC references")
    references = {}
    for line in reference_output.splitlines():
        name, result = line.split("\t")
        references[name] = result
    expected_names = {case.name for case in CASES}
    if references.keys() != expected_names:
        raise RuntimeError(
            f"interpreter result set mismatch: expected {len(expected_names)}, "
            f"got {len(references)}"
        )

    results = {case.name: {} for case in CASES}
    generated_sources = {}
    for cpu in TARGETS:
        c_source = BENCH / f"all_{cpu}.c"
        wrapper = BENCH / f"all_{cpu}_bench.c"
        executable = BENCH / f"all_{cpu}_bench.exe"
        checked(
            [
                str(KBC),
                "aot",
                str(combined_source),
                "--cpu",
                cpu,
                "-o",
                str(c_source),
            ],
            f"generating benchmark C/{cpu}",
        )
        generated_sources[cpu] = c_source
        wrapper.write_text(wrapper_source(c_source), encoding="utf-8")
        checked(
            [str(compiler), *target_flags(cpu), str(wrapper), "-lm", "-o", str(executable)],
            f"compiling benchmark/{cpu}",
        )
        output = checked([str(executable)], f"timing target/{cpu}")
        for line in output.splitlines():
            name, elapsed, result = line.split("\t")
            if result.lower() != references[name].lower():
                raise RuntimeError(
                    f"{name}/{cpu} result mismatch: "
                    f"KBC={references[name]} AOT={result}"
                )
            results[name][cpu] = int(elapsed)

    scalar_flags = target_flags("sse2") + [
        "-fno-tree-vectorize",
        "-fno-tree-slp-vectorize",
        "-DKBC_DISABLE_OPTIONAL_CPU_DISPATCH",
    ]
    scalar_wrapper = BENCH / "all_scalar_bench.c"
    scalar_executable = BENCH / "all_scalar_bench.exe"
    scalar_wrapper.write_text(
        wrapper_source(generated_sources["sse2"]),
        encoding="utf-8",
    )
    checked(
        [
            str(compiler),
            *scalar_flags,
            str(scalar_wrapper),
            "-lm",
            "-o",
            str(scalar_executable),
        ],
        "compiling scalar C baseline",
    )
    output = checked([str(scalar_executable)], "timing scalar C baseline")
    scalar_times = {}
    for line in output.splitlines():
        name, elapsed, result = line.split("\t")
        if result.lower() != references[name].lower():
            raise RuntimeError(
                f"{name}/scalar C result mismatch: KBC={references[name]} C={result}"
            )
        scalar_times[name] = int(elapsed)

    tsv_path = BENCH / "measured_speedups.tsv"
    with tsv_path.open("w", encoding="utf-8", newline="") as output_file:
        writer = csv.writer(output_file, delimiter="\t", lineterminator="\n")
        writer.writerow(["case", "scalar_c_ns", "sse2_ns", "sse4.1_ns", "avx_ns", "avx2_ns"])
        for case in CASES:
            writer.writerow(
                [
                    case.name,
                    scalar_times[case.name],
                    *(results[case.name][cpu] for cpu in TARGETS),
                ]
            )

    table_lines = [
        "| Instruction / kernel | Scalar C | SSE2 | SSE4.1 | AVX | AVX2 |",
        "|---|---:|---:|---:|---:|---:|",
    ]
    for case in CASES:
        scalar = scalar_times[case.name]
        ratios = [1.0] + [
            scalar / results[case.name][cpu]
            for cpu in TARGETS
        ]
        table_lines.append(
            f"| {case.label} | " + " | ".join(f"{ratio:.2f}x" for ratio in ratios) + " |"
        )
        print(
            f"{case.name}\tscalar-C={scalar}ns\t"
            + "\t".join(
                f"{cpu.upper()}={ratio:.2f}x"
                for cpu, ratio in zip(TARGETS, ratios[1:])
            )
        )

    markdown_path = BENCH / "measured_speedups.md"
    markdown_path.write_text("\n".join(table_lines) + "\n", encoding="utf-8")
    print(f"Markdown table: {markdown_path}")
    print(f"Raw medians: {tsv_path}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--cc",
        help="path to GCC or Clang (defaults to CC, then gcc, then clang)",
    )
    args = parser.parse_args()
    try:
        measure(args)
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
