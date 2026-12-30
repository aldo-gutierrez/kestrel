# Contributor build and test instructions

Read [README.md](README.md) first for the project overview and the documented
CLion MinGW compiler location. The example workload source files and their
manual build commands are documented in
[examples/programs/README.md](examples/programs/README.md).

## Rust and KBC

Run the complete Rust, verifier, assembler, interpreter, and integration test
suite from the repository root:

```powershell
cargo fmt --all --check
cargo test
```

Build the KBC CLI and assemble/run a program with:

```powershell
cargo build --bin kbc
target\debug\kbc.exe asm examples\programs\rle_codec.kasm -o target\debug\rle_codec.kbc
target\debug\kbc.exe run target\debug\rle_codec.kbc
```

Build a Rust reference directly with:

```powershell
rustc --edition=2024 -O examples\programs\rle_codec.rs -o target\debug\rle_codec_rs.exe
target\debug\rle_codec_rs.exe
```

## C and cross-language parity

Run the compiler-backed parity checks from the repository root:

```sh
cargo run -p xtask -- parity
```

The Rust xtask requires Rust/Cargo and a C11-capable GCC or Clang, selected from
`CC`, `PATH`, or `--cc <compiler-path>`. It compares the C and Rust references,
KBC assembler/interpreter outputs, and (on AVX2-capable x86-64) compiled AOT C
outputs. It also compiles the TLS/EH AOT regression and exercises the
host-import KBC module through its Rust integration test. Unless the host is
x86-64 with AVX2, FMA, and F16C, it still checks AOT C generation and reports
the compile/run checks as skipped. Generated binaries and C files are written
under ignored `target\cross-language-parity`.

For a one-off C or AOT build, set `$gcc` to the compiler path found using
`README.md`, then use:

```powershell
& $gcc -std=c11 -O2 examples\programs\rle_codec.c -o target\debug\rle_codec_c.exe
target\debug\rle_codec_c.exe
cargo run -- aot examples\programs\rle_codec.kasm -o target\debug\rle_codec_aot.c
& $gcc -std=c11 -O2 -mavx2 -mfma -mf16c target\debug\rle_codec_aot.c -lm -o target\debug\rle_codec_aot.exe
target\debug\rle_codec_aot.exe
```

The generated AOT executables require an AVX2-, FMA3-, and F16C-capable x86-64
processor.
