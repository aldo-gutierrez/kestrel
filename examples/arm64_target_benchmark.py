"""Measure representative KBC V128 and V256 kernels on macOS ARM64."""

import argparse
import csv
import platform
import re
import sys

sys.dont_write_bytecode = True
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
    setup = bench.COMMON_SETUP + case.extra_setup + "  ld.const r13, iterations\n"
    if width == 128:
        setup = setup.replace("addi r7, r0, 8", "addi r7, r0, 4")
    if case.post.startswith("vextract."):
        lane_type = case.post.split()[0].split(".")[1]
        register = case.post.split()[2].split("[")[0]
        lanes = width // int(lane_type[1:])
        observation = "".join(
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


def write_module(cases, width):
    return (
        ".sig bench_sig () -> (u64)\n.entry bench0\n"
        + bench.build_data()
        + "".join(write_function(case, index, width) for index, case in enumerate(cases))
    )


def measure(compiler):
    bench.checked(["cargo", "build", "--bin", "kbc"], "building KBC CLI")
    bench.checked(
        ["cargo", "build", "--release", "--example", "target_cpu_benchmark"],
        "building KBC interpreter runner",
    )
    bench.CASES = CASES
    results = {}
    for width in (128, 256):
        directory = BENCH / str(width)
        directory.mkdir(parents=True, exist_ok=True)
        combined = directory / "all_cases.kasm"
        combined.write_text(write_module(CASES, width), encoding="utf-8")
        for case in CASES:
            source = directory / f"{case.name}.kasm"
            binary = directory / f"{case.name}.kbc"
            source.write_text(write_module([case], width), encoding="utf-8")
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
        wrapper.write_text(bench.wrapper_source(c_source), encoding="utf-8")
        bench.checked(
            [
                str(compiler), "-std=c11", "-O2", "-ffp-contract=off",
                str(wrapper), "-lm", "-o", str(executable),
            ],
            f"compiling V{width} ARM64 benchmark",
        )
        output = bench.checked([str(executable)], f"timing V{width} ARM64 benchmark")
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
        print(f"V{width}: {len(times)} kernels verified", flush=True)

    with (BENCH / "medians.tsv").open("w", encoding="utf-8", newline="") as output:
        writer = csv.writer(output, delimiter="\t", lineterminator="\n")
        writer.writerow(["case", "v128_ns", "v256_ns"])
        for case in CASES:
            writer.writerow([case.name, results[128][case.name], results[256][case.name]])
    lines = [
        "| Instruction / kernel | V128 ns/iteration | V256 ns/iteration |",
        "|---|---:|---:|",
    ]
    for case in CASES:
        lines.append(
            f"| {case.label} | {results[128][case.name] / bench.ITERATIONS:.2f} "
            f"| {results[256][case.name] / bench.ITERATIONS:.2f} |"
        )
    (BENCH / "medians.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"Results: {BENCH}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cc", help="path to GCC or Clang (defaults to CC, gcc, then clang)")
    args = parser.parse_args()
    if sys.platform != "darwin" or platform.machine() != "arm64":
        parser.error("this benchmark requires macOS ARM64")
    try:
        measure(bench.resolve_compiler(args.cc))
    except (OSError, RuntimeError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
