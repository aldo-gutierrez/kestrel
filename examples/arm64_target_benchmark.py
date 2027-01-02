"""Measure representative KBC V128 and V256 kernels on macOS ARM64."""

import argparse
import csv
import platform
import re
import sys

sys.dont_write_bytecode = True
import arm64_scalar_benchmark as scalar
import target_cpu_benchmark as bench


BENCH = bench.ROOT / "target" / "doc-arm64-bench"
CASES = [case for case in bench.CASES if not case.name.startswith("scalar_")]
zip_index = next(index for index, case in enumerate(CASES) if case.name == "vzip_vunzip")
CASES.insert(
    zip_index + 1,
    bench.Case(
        "vzip_vunzip_feedback",
        "`vzip.lo.i32` + `vunzip.hi.i32` + `vadd.i32` (feedback)",
        "",
        "vzip.lo.i32 vr0, vr5, vr6\n"
        "  vunzip.hi.i32 vr1, vr0, vr5\n"
        "  vadd.i32 vr5, vr5, vr1",
        "vextract.i32 r0, vr5[0]",
    ),
)


def vector_width(source, width):
    if width == 256:
        return source
    return re.sub(
        r"(?m)^(\s*)(v[a-z][a-z0-9.]*)(?=\s)",
        r"\1\2.v128",
        source,
    )


def write_function(case, index, width):
    setup = (
        bench.COMMON_SETUP
        + "  ld.const r10, bench_seed\n"
        + "  vbroadcast.i32 vr0, r10\n"
        + "  vxor vr5, vr5, vr0\n"
        + case.extra_setup
        + "  ld.const r13, iterations\n"
    )
    if width == 128:
        setup = setup.replace("addi r7, r0, 8", "addi r7, r0, 4")
    if case.post.startswith("vextract."):
        lane_type = case.post.split()[0].split(".")[1]
        register = case.post.split()[2].split("[")[0]
        lanes = width // int(lane_type[1:])
        observation = "".join(
            f"  shli r9, r0, 5\n  add r0, r9, r0\n"
            f"  vextract.{lane_type} r8, {register}[{lane}]\n  add r0, r0, r8\n"
            for lane in range(lanes)
        )
    else:
        observation = "  " + case.post + "\n"
    body = "".join(f"  {line.strip()}\n" for line in case.body.splitlines())
    if width == 128:
        body = body.replace("andi r7, r7, 7", "andi r7, r7, 3")
    return (
        f".func bench{index} bench_sig\n"
        + vector_width(setup, width)
        + f"loop_{case.name}:\n"
        + vector_width(body, width)
        + "  addi r13, r13, -1\n"
        + f"  br.nz r13, loop_{case.name}\n"
        + vector_width(observation, width)
        + "  ret\n.end\n"
    )


def write_module(cases, width, seed):
    data = bench.build_data().replace(
        ".end\n.data\n", f"bench_seed:\n  .u64 {seed}\n.end\n.data\n", 1
    )
    functions = [write_function(case, index, width) for index, case in enumerate(cases)]
    if len(cases) > 1:
        retention_calls = "".join(
            f"  call bench{index}\n" for index in range(1, len(cases))
        )
        # Keep every kernel reachable for AOT's unused-helper pruning.
        functions[0] = functions[0].replace(
            "  ret\n.end\n",
            "  addi r14, r0, 1\n"
            "  br.eq r14, r0, retain_benchmark_kernels\n"
            "  ret\n"
            "retain_benchmark_kernels:\n"
            + retention_calls
            + "  ret\n.end\n",
            1,
        )
    return (
        ".sig bench_sig () -> (u64)\n.entry bench0\n"
        + data
        + "".join(functions)
    )


def instrument_aot(source, width, seed):
    for register, value, replacement in (
        (10, seed, "kbc_bench_seed"),
        (13, bench.ITERATIONS, "kbc_bench_iterations"),
    ):
        original = f"    r[{register}] = UINT64_C(0x{value:016X});"
        if source.count(original) != len(CASES):
            raise RuntimeError(f"unexpected r{register} initialization in generated C")
        source = source.replace(original, f"    r[{register}] = {replacement};")

    for index, case in enumerate(CASES):
        setup = write_function(case, index, width).split(f"loop_{case.name}:\n", 1)[0]
        pc = sum(
            bool(line.strip()) and not line.strip().startswith(".")
            for line in setup.splitlines()
        )
        signature = f"static inline void kbc_fn{index}("
        start = source.find(signature)
        start = source.find(signature, start + len(signature))
        end = source.find("\n}\n", start)
        label = f"kbc_L{pc}: ;\n"
        position = source.find(label, start, end)
        if start < 0 or end < 0 or position < 0:
            raise RuntimeError(f"could not locate loop for {case.name}/V{width}")
        position += len(label)
        register = scalar.output_register(case)
        barrier = (
            f'    __asm__ __volatile__("" : "+m" '
            f'(*(uint8_t (*)[{width // 8}])vr[{register}]));\n'
        )
        source = source[:position] + barrier + source[position:]
    return source


def runtime_wrapper(c_source):
    wrapper = bench.wrapper_source(c_source)
    if "static inline void kbc_runtime_init" not in c_source.read_text(encoding="utf-8"):
        wrapper = wrapper.replace("    kbc_runtime_init();\n", "")
    wrapper = wrapper.replace(
        "typedef bool (*bench_fn)(uint64_t [16], uint8_t [16][32], kbc_exception **);",
        "typedef void (*bench_fn)(uint64_t [16], uint8_t [16][32]);",
    )
    wrapper = wrapper.replace("            kbc_exception *pending = NULL;\n", "")
    wrapper = wrapper.replace(
        "            const bool completed = bench_functions[case_index](r, vr, &pending);",
        "            bench_functions[case_index](r, vr);",
    )
    wrapper = wrapper.replace(
        "            if (!completed) {\n"
        "                fprintf(stderr, \"benchmark function %s failed\\n\", bench_names[case_index]);\n"
        "                return 3;\n"
        "            }\n",
        "",
    )
    marker = "#define main kbc_generated_main\n"
    entry = "int main(void) {\n"
    if wrapper.count(marker) != 1 or wrapper.count(entry) != 1:
        raise RuntimeError("unexpected benchmark wrapper structure")
    wrapper = wrapper.replace(marker, scalar.RUNTIME + "\n" + marker)
    return wrapper.replace(
        entry,
        "int main(int argc, char **argv) {\n"
        "    if (!kbc_bench_parse(argc, argv)) {\n"
        '        fputs("expected positive iteration count and seed in 0..15\\n", stderr);\n'
        "        return 2;\n"
        "    }\n",
    )


def per_iteration(elapsed):
    value = elapsed / bench.ITERATIONS
    return "<0.01" if value < 0.005 else f"{value:.2f}"


def measure(compiler, seed=7):
    bench.checked(["cargo", "build", "--bin", "kbc"], "building KBC CLI")
    bench.checked(
        ["cargo", "build", "--release", "--example", "target_cpu_benchmark"],
        "building KBC interpreter runner",
    )
    bench.CASES = CASES
    results = {}
    scalar_results = {}
    for width in (128, 256):
        directory = BENCH / str(width)
        directory.mkdir(parents=True, exist_ok=True)
        combined = directory / "all_cases.kasm"
        combined.write_text(write_module(CASES, width, seed), encoding="utf-8")
        for case in CASES:
            source = directory / f"{case.name}.kasm"
            binary = directory / f"{case.name}.kbc"
            source.write_text(write_module([case], width, seed), encoding="utf-8")
            bench.checked(
                [str(bench.KBC), "asm", str(source), "-o", str(binary)],
                f"assembling V{width}/{case.name}",
            )
        reference_output = bench.checked(
            [str(bench.RUST_RUNNER), str(directory)], f"running V{width} references"
        )
        references = dict(line.split("\t") for line in reference_output.splitlines())
        if references.keys() != {case.name for case in CASES}:
            raise RuntimeError(f"V{width} interpreter result set mismatch")

        c_source = directory / "all_arm64.c"
        wrapper = directory / "all_arm64_bench.c"
        executable = directory / "all_arm64_bench"
        bench.checked(
            [str(bench.KBC), "aot", str(combined), "--cpu", "arm64", "-o", str(c_source)],
            f"generating V{width} ARM64 C",
        )
        c_source.write_text(
            instrument_aot(c_source.read_text(encoding="utf-8"), width, seed),
            encoding="utf-8",
        )
        wrapper.write_text(runtime_wrapper(c_source), encoding="utf-8")
        bench.checked(
            [
                str(compiler), "-std=c11", "-O2", "-ffp-contract=off",
                str(wrapper), "-lm", "-o", str(executable),
            ],
            f"compiling V{width} ARM64 benchmark",
        )
        arguments = [str(bench.ITERATIONS), str(seed)]
        output = bench.checked([str(executable), *arguments], f"timing V{width} ARM64 benchmark")
        times = {}
        for line in output.splitlines():
            name, elapsed, result = line.split("\t")
            if name in times or name not in references:
                raise RuntimeError(f"unexpected or duplicate V{width} result: {name}")
            if result.lower() != references[name].lower():
                raise RuntimeError(
                    f"{name}/V{width} result mismatch: "
                    f"KBC={references[name]} AOT={result}"
                )
            times[name] = int(elapsed)
        if times.keys() != references.keys():
            raise RuntimeError(f"V{width} benchmark result set mismatch")
        results[width] = times

        scalar_source = directory / "all_scalar.c"
        scalar_executable = directory / "all_scalar_bench"
        scalar_source.write_text(
            scalar.source(CASES, width, bench.SAMPLES), encoding="utf-8"
        )
        bench.checked(
            [
                str(compiler), "-std=c11", "-O2", "-ffp-contract=off",
                "-fno-tree-vectorize", "-fno-tree-slp-vectorize",
                str(scalar_source), "-lm", "-o", str(scalar_executable),
            ],
            f"compiling V{width} scalar benchmark",
        )
        output = bench.checked(
            [str(scalar_executable), *arguments], f"timing V{width} scalar benchmark"
        )
        scalar_times = {}
        for line in output.splitlines():
            name, elapsed, result = line.split("\t")
            if name in scalar_times or name not in references:
                raise RuntimeError(f"unexpected or duplicate V{width} scalar result: {name}")
            if result.lower() != references[name].lower():
                raise RuntimeError(
                    f"{name}/V{width} scalar result mismatch: "
                    f"KBC={references[name]} scalar={result}"
                )
            scalar_times[name] = int(elapsed)
        if scalar_times.keys() != references.keys():
            raise RuntimeError(f"V{width} scalar benchmark result set mismatch")
        scalar_results[width] = scalar_times
        print(f"V{width}: {len(times)} vector and scalar kernels verified", flush=True)

    with (BENCH / "medians.tsv").open("w", encoding="utf-8", newline="") as output:
        writer = csv.writer(output, delimiter="\t", lineterminator="\n")
        writer.writerow(["case", "scalar128_ns", "v128_ns", "scalar256_ns", "v256_ns"])
        for case in CASES:
            writer.writerow([
                case.name, scalar_results[128][case.name], results[128][case.name],
                scalar_results[256][case.name], results[256][case.name],
            ])
    lines = [
        "| Instruction / kernel | Scalar 128 ns/iteration | V128 ns/iteration | Scalar 256 ns/iteration | V256 ns/iteration |",
        "|---|---:|---:|---:|---:|",
    ]
    for case in CASES:
        lines.append(
            f"| {case.label} | {per_iteration(scalar_results[128][case.name])} "
            f"| {per_iteration(results[128][case.name])} "
            f"| {per_iteration(scalar_results[256][case.name])} "
            f"| {per_iteration(results[256][case.name])} |"
        )
    (BENCH / "medians.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    (BENCH / "metadata.txt").write_text(
        f"iterations={bench.ITERATIONS}\nseed={seed}\n", encoding="utf-8"
    )
    print(f"Results: {BENCH}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cc", help="path to GCC or Clang (defaults to CC, gcc, then clang)")
    parser.add_argument("--iterations", type=int, default=bench.ITERATIONS)
    parser.add_argument("--seed", type=int, default=7, help="integer lane seed in 0..15")
    args = parser.parse_args()
    if sys.platform != "darwin" or platform.machine() != "arm64":
        parser.error("this benchmark requires macOS ARM64")
    if not 1 <= args.iterations <= 0xFFFFFFFF:
        parser.error("--iterations must be in 1..4294967295")
    if not 0 <= args.seed <= 15:
        parser.error("--seed must be in 0..15")
    bench.ITERATIONS = args.iterations
    try:
        measure(bench.resolve_compiler(args.cc), args.seed)
    except (OSError, RuntimeError, ValueError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
