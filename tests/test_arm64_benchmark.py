import platform
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "examples"))
import arm64_target_benchmark as benchmark


@unittest.skipUnless(
    sys.platform == "darwin" and platform.machine() == "arm64",
    "requires macOS ARM64",
)
class Arm64BenchmarkTests(unittest.TestCase):
    def test_runtime_inputs_and_compiled_loops(self):
        bench = benchmark.bench
        old_bench, old_cases = benchmark.BENCH, bench.CASES
        old_iterations, old_samples = bench.ITERATIONS, bench.SAMPLES
        self.addCleanup(setattr, benchmark, "BENCH", old_bench)
        self.addCleanup(setattr, bench, "CASES", old_cases)
        self.addCleanup(setattr, bench, "ITERATIONS", old_iterations)
        self.addCleanup(setattr, bench, "SAMPLES", old_samples)

        (ROOT / "target").mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=ROOT / "target") as temporary:
            root = Path(temporary)
            benchmark.BENCH = root / "bench"
            bench.ITERATIONS, bench.SAMPLES = 17, 1
            benchmark.measure("/usr/bin/clang", seed=7)

            for width in (128, 256):
                for kind in ("scalar", "arm64"):
                    executable = benchmark.BENCH / str(width) / f"all_{kind}_bench"
                    disassembly = bench.checked(
                        ["otool", "-tvV", str(executable)], f"disassembling {kind}/V{width}"
                    )
                    functions = {}
                    current = None
                    for line in disassembly.splitlines():
                        if line.startswith("_") and line.endswith(":"):
                            current = line[1:-1]
                            functions[current] = False
                        elif current:
                            branch = re.match(
                                r"^([0-9a-f]+)\s+(?:b(?:\.[a-z]+)?|cbn?z|tbn?z)"
                                r"\s+.*?(0x[0-9a-f]+)",
                                line,
                            )
                            if branch and int(branch[2], 16) < int(branch[1], 16):
                                functions[current] = True
                    for index, case in enumerate(benchmark.CASES):
                        name = f"scalar_{case.name}" if kind == "scalar" else f"kbc_fn{index}"
                        self.assertTrue(functions.get(name), f"{kind}/V{width}/{name} has no loop")

                    for arguments in (("0", "7"), ("1", "16")):
                        invalid = subprocess.run(
                            [str(executable), *arguments], capture_output=True, text=True
                        )
                        self.assertNotEqual(invalid.returncode, 0)
                        self.assertTrue(invalid.stderr)

                for iterations, seed in ((1, 0), (2, 15), (257, 3)):
                    bench.ITERATIONS = iterations
                    directory = root / f"reference-{width}-{iterations}-{seed}"
                    directory.mkdir()
                    for case in benchmark.CASES:
                        source = directory / f"{case.name}.kasm"
                        binary = directory / f"{case.name}.kbc"
                        source.write_text(
                            benchmark.write_module([case], width, seed), encoding="utf-8"
                        )
                        bench.checked(
                            [str(bench.KBC), "asm", str(source), "-o", str(binary)],
                            f"assembling {case.name}",
                        )
                    expected = dict(
                        line.split("\t")
                        for line in bench.checked(
                            [str(bench.RUST_RUNNER), str(directory)], "running KBC references"
                        ).splitlines()
                    )
                    self.assertEqual(len(expected), len(benchmark.CASES))
                    for kind in ("scalar", "arm64"):
                        executable = benchmark.BENCH / str(width) / f"all_{kind}_bench"
                        output = bench.checked(
                            [str(executable), str(iterations), str(seed)],
                            f"running {kind}/V{width}",
                        )
                        results = {}
                        for line in output.splitlines():
                            name, _, result = line.split("\t")
                            self.assertNotIn(name, results)
                            results[name] = result.lower()
                        self.assertEqual(results, expected)


if __name__ == "__main__":
    unittest.main()
