use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

#[path = "../../tests/support/arm64_vector_fastpaths.rs"]
mod arm64_vector_fastpaths;

const PROGRAMS: [&str; 5] = [
    "rle_codec",
    "ppm_image_pipeline",
    "quantized_mlp",
    "particle_simulation",
    "cpu_instruction_conformance",
];
const AOT_TARGET_PROGRAMS: [&str; 15] = [
    "aot_call_state",
    "aot_tls_eh",
    "cpu_instruction_conformance",
    "extmul_conformance",
    "gpr_type_conformance",
    "i16_dot",
    "pairwise_extadd",
    "particle_simulation",
    "ppm_image_pipeline",
    "q15mulr_sat",
    "qmath_conformance",
    "quantized_mlp",
    "rle_codec",
    "v128_width",
    "vector_roundeven",
];
const FULL_OUTPUT_PROGRAMS: [&str; 3] = ["rle_codec", "ppm_image_pipeline", "quantized_mlp"];

fn example_source(root: &Path, name: &str, extension: &str) -> PathBuf {
    let directory = match name {
        "rle_codec" | "quantized_mlp" | "particle_simulation" => {
            format!("programs/{name}")
        }
        "ppm_image_pipeline" => "programs/ppm-image-pipeline".to_owned(),
        "i16_dot" | "pairwise_extadd" | "q15mulr_sat" => "instructions".to_owned(),
        _ => "conformance".to_owned(),
    };
    root.join("examples")
        .join(directory)
        .join(format!("{name}.{extension}"))
}

const SSE2_ONLY_CFLAGS: &[&str] = &[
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
];

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn avx_supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::is_x86_feature_detected!("avx")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

fn sse41_supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::is_x86_feature_detected!("sse4.1")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

fn sse2_supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        true
    }
    #[cfg(target_arch = "x86")]
    {
        std::is_x86_feature_detected!("sse2")
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        false
    }
}

fn check_sse2_targets(
    root: &Path,
    build_dir: &Path,
    compiler: &Path,
    kbc: &Path,
) -> Result<(), String> {
    let can_compile = cfg!(target_arch = "x86_64");
    let can_run = sse2_supported();
    if can_compile {
        println!("Compiling SSE2 AOT outputs with SSE3 and newer extensions disabled.");
    } else {
        println!("SSE2 AOT C generation checked; cross-compilation skipped.");
    }
    if can_compile && can_run {
        println!("SSE2-only AOT compile/run parity checks enabled.");
    }

    for name in AOT_TARGET_PROGRAMS {
        let source = example_source(root, name, "kasm");
        let aot_c = build_dir.join(format!("{name}_sse2.c"));
        generate_aot(kbc, &source, &aot_c, name, "sse2")?;

        if !can_compile {
            continue;
        }
        let aot_exe = executable_path(build_dir, &format!("{name}_sse2"));
        compile_sse2_c(compiler, &aot_c, &aot_exe, name)?;

        if can_run {
            let kbc_file = build_dir.join(format!("{name}_sse2.kbc"));
            assemble(kbc, &source, &kbc_file, name)?;
            let kbc_output = run_capture(
                kbc,
                &[OsString::from("run"), kbc_file.into_os_string()],
                &format!("Running {name} in KBC for SSE2 parity"),
                compiler,
            )?;
            let aot_output =
                run_capture(&aot_exe, &[], &format!("Running {name} SSE2 AOT"), compiler)?;
            let kbc_result = kbc_fingerprint(&kbc_output)?;
            let aot_result = result_fingerprint(&aot_output, &format!("{name} SSE2 AOT"))?;
            if kbc_result != aot_result {
                return Err(format!(
                    "{name} SSE2 result mismatch: KBC={kbc_result} SSE2={aot_result}"
                ));
            }
            println!("  matched SSE2 result={kbc_result} (KBC, SSE2 AOT)");
        }
    }
    Ok(())
}

fn check_arm64_targets(
    root: &Path,
    build_dir: &Path,
    compiler: &Path,
    kbc: &Path,
) -> Result<(), String> {
    let can_run = cfg!(all(target_arch = "aarch64", target_os = "macos"));
    let mut f16_v128_reference = None;
    let mut f16_v256_reference = None;
    let mut f32_reference = None;
    let mut minmax_reference = None;
    for (name, source) in [
        ("arm64_vector_fastpaths", arm64_vector_fastpaths::source()),
        (
            "arm64_v256_f32_to_i32",
            arm64_vector_fastpaths::conversion_source(),
        ),
        (
            "arm64_vector_optimizations",
            arm64_vector_fastpaths::optimization_source(),
        ),
        ("arm64_f32_minmax", arm64_vector_fastpaths::minmax_source()),
        (
            "arm64_logic_gather",
            arm64_vector_fastpaths::logic_gather_source(),
        ),
        (
            "arm64_vector_chains",
            arm64_vector_fastpaths::vector_chain_source(),
        ),
    ] {
        fs::write(build_dir.join(format!("{name}.kasm")), source)
            .map_err(|error| format!("writing {name} fixture: {error}"))?;
    }
    for name in AOT_TARGET_PROGRAMS.into_iter().chain([
        "arm64_v128_boundaries",
        "arm64_v128_fp16_exhaustive",
        "arm64_v256_boundaries",
        "arm64_v256_fp16_exhaustive",
        "arm64_vector_fastpaths",
        "arm64_v256_f32_to_i32",
        "arm64_vector_optimizations",
        "arm64_f32_minmax",
        "arm64_logic_gather",
        "arm64_vector_chains",
    ]) {
        let source = if matches!(
            name,
            "arm64_vector_fastpaths"
                | "arm64_v256_f32_to_i32"
                | "arm64_vector_optimizations"
                | "arm64_f32_minmax"
                | "arm64_logic_gather"
                | "arm64_vector_chains"
        ) {
            build_dir.join(format!("{name}.kasm"))
        } else {
            example_source(root, name, "kasm")
        };
        let aot_c = build_dir.join(format!("{name}_arm64.c"));
        generate_aot(kbc, &source, &aot_c, name, "arm64")?;
        if !can_run {
            continue;
        }
        let aot_exe = executable_path(build_dir, &format!("{name}_arm64"));
        checked_output(
            Command::new(compiler)
                .args(["-std=c11", "-O2", "-ffp-contract=off"])
                .arg(&aot_c)
                .arg("-lm")
                .arg("-o")
                .arg(&aot_exe),
            &format!("Compiling {name} ARM64 AOT C"),
        )?;
        let kbc_file = build_dir.join(format!("{name}_arm64.kbc"));
        assemble(kbc, &source, &kbc_file, name)?;
        let interpreted = run_capture(
            kbc,
            &[OsString::from("run"), kbc_file.into_os_string()],
            &format!("Running {name} in KBC for ARM64 parity"),
            compiler,
        )?;
        let native = run_capture(
            &aot_exe,
            &[],
            &format!("Running {name} ARM64 AOT"),
            compiler,
        )?;
        let expected = kbc_fingerprint(&interpreted)?;
        let actual = result_fingerprint(&native, &format!("{name} ARM64 AOT"))?;
        if expected != actual {
            return Err(format!(
                "{name} ARM64 result mismatch: KBC={expected} ARM64={actual}"
            ));
        }
        match name {
            "arm64_v128_fp16_exhaustive" => f16_v128_reference = Some(expected),
            "arm64_v256_fp16_exhaustive" => f16_v256_reference = Some(expected),
            "arm64_v256_f32_to_i32" => f32_reference = Some(expected),
            "arm64_f32_minmax" => minmax_reference = Some(expected),
            _ => {}
        }
        println!("  matched ARM64 result={actual} (KBC, ARM64 AOT)");
    }
    if can_run {
        check_arm64_masked_traps(root, build_dir, compiler, kbc)?;
        check_arm64_gather_traps(build_dir, compiler, kbc)?;
        check_arm64_gather_fastpath(build_dir, compiler)?;
        check_arm64_fpcr(
            build_dir,
            compiler,
            "arm64_v128_fp16_exhaustive",
            f16_v128_reference
                .as_deref()
                .ok_or("missing V128 F16 reference")?,
        )?;
        check_arm64_fpcr(
            build_dir,
            compiler,
            "arm64_v256_fp16_exhaustive",
            f16_v256_reference
                .as_deref()
                .ok_or("missing V256 F16 reference")?,
        )?;
        check_arm64_fpcr(
            build_dir,
            compiler,
            "arm64_v256_f32_to_i32",
            f32_reference
                .as_deref()
                .ok_or("missing V256 F32 conversion reference")?,
        )?;
        check_arm64_fpcr(
            build_dir,
            compiler,
            "arm64_f32_minmax",
            minmax_reference
                .as_deref()
                .ok_or("missing F32 min/max reference")?,
        )?;
    }
    Ok(())
}

fn check_arm64_gather_traps(build_dir: &Path, compiler: &Path, kbc: &Path) -> Result<(), String> {
    for (name, indices, base, constant_base, interpreter_error, aot_error) in [
        (
            "arm64_gather_tail_trap",
            "gather_permutation",
            "gather_tail",
            false,
            "memory load is outside module memory",
            "memory read is outside module memory",
        ),
        (
            "arm64_gather_negative_trap",
            "gather_negative",
            "scratch",
            false,
            "memory load is outside module memory",
            "memory read is outside module memory",
        ),
        (
            "arm64_gather_overflow_trap",
            "gather_permutation",
            "shift_count_max",
            true,
            "vector gather address overflows",
            "memory address overflows",
        ),
    ] {
        let source = build_dir.join(format!("{name}.kasm"));
        let binary = build_dir.join(format!("{name}.kbc"));
        let generated = build_dir.join(format!("{name}.c"));
        let executable = executable_path(build_dir, name);
        fs::write(
            &source,
            arm64_vector_fastpaths::gather_trap_source(indices, base, constant_base),
        )
        .map_err(|error| format!("writing {name}: {error}"))?;
        assemble(kbc, &source, &binary, name)?;
        generate_aot(kbc, &source, &generated, name, "arm64")?;
        checked_output(
            Command::new(compiler)
                .args(["-std=c11", "-O2", "-ffp-contract=off"])
                .arg(&generated)
                .arg("-lm")
                .arg("-o")
                .arg(&executable),
            &format!("Compiling {name}"),
        )?;
        for (program, args, expected) in [
            (
                kbc,
                vec![OsString::from("run"), binary.clone().into_os_string()],
                interpreter_error,
            ),
            (executable.as_path(), Vec::new(), aot_error),
        ] {
            let output = Command::new(program)
                .args(args)
                .output()
                .map_err(|error| format!("running {name}: {error}"))?;
            if output.status.success()
                || !String::from_utf8_lossy(&output.stderr).contains(expected)
            {
                return Err(format!(
                    "{name} did not trap as expected: {}",
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
        }
    }
    println!("  ARM64 gather bounds traps match the interpreter");
    Ok(())
}

fn check_arm64_gather_fastpath(build_dir: &Path, compiler: &Path) -> Result<(), String> {
    let original = build_dir.join("arm64_logic_gather_arm64.c");
    let traced = build_dir.join("arm64_logic_gather_traced.c");
    let driver = build_dir.join("arm64_logic_gather_driver.c");
    let executable = executable_path(build_dir, "arm64_logic_gather_driver");
    let source = fs::read_to_string(&original)
        .map_err(|error| format!("reading {}: {error}", original.display()))?;
    let marker = "        const uint8_t *kbc_gather_base_";
    if !source.contains(marker) {
        return Err("missing ARM64 gather fast path in generated C".into());
    }
    fs::write(
        &traced,
        format!(
            "static unsigned kbc_test_gather_hits;\n{}",
            source.replace(
                marker,
                "        ++kbc_test_gather_hits;\n        const uint8_t *kbc_gather_base_"
            )
        ),
    )
    .map_err(|error| format!("writing gather trace: {error}"))?;
    // Three lane types, two index modes, two destinations, and two safe bases.
    fs::write(
        &driver,
        "#define main kbc_generated_main\n\
         #include \"arm64_logic_gather_traced.c\"\n\
         #undef main\n\
         int main(void) {\n\
         \x20   int result = kbc_generated_main();\n\
         \x20   if (kbc_test_gather_hits != 24u) {\n\
         \x20       fprintf(stderr, \"unexpected gather fast-path hits: %u\\n\", kbc_test_gather_hits);\n\
         \x20       return 1;\n\
         \x20   }\n\
         \x20   return result;\n\
         }\n",
    )
    .map_err(|error| format!("writing gather trace driver: {error}"))?;
    checked_output(
        Command::new(compiler)
            .args(["-std=c11", "-O2", "-ffp-contract=off"])
            .arg(&driver)
            .arg("-lm")
            .arg("-o")
            .arg(&executable),
        "Compiling ARM64 gather trace",
    )?;
    checked_output(&mut Command::new(&executable), "Running ARM64 gather trace")?;
    println!("  ARM64 gather permutation and fallback paths exercised");
    Ok(())
}

fn check_arm64_masked_traps(
    root: &Path,
    build_dir: &Path,
    compiler: &Path,
    kbc: &Path,
) -> Result<(), String> {
    for (name, interpreter_error, aot_error) in [
        (
            "arm64_v128_masked_load_trap",
            "memory load is outside module memory",
            "memory read is outside module memory",
        ),
        (
            "arm64_v128_masked_store_trap",
            "memory store is outside writable module memory",
            "memory write is outside writable module memory",
        ),
        (
            "arm64_v256_masked_load_trap",
            "memory load is outside module memory",
            "memory read is outside module memory",
        ),
        (
            "arm64_v256_masked_store_trap",
            "memory store is outside writable module memory",
            "memory write is outside writable module memory",
        ),
    ] {
        let source = example_source(root, name, "kasm");
        let binary = build_dir.join(format!("{name}.kbc"));
        let generated = build_dir.join(format!("{name}.c"));
        let executable = executable_path(build_dir, name);
        assemble(kbc, &source, &binary, name)?;
        generate_aot(kbc, &source, &generated, name, "arm64")?;
        checked_output(
            Command::new(compiler)
                .args(["-std=c11", "-O2", "-ffp-contract=off"])
                .arg(&generated)
                .arg("-lm")
                .arg("-o")
                .arg(&executable),
            &format!("Compiling {name}"),
        )?;
        for (program, args, expected) in [
            (
                kbc,
                vec![OsString::from("run"), binary.clone().into_os_string()],
                interpreter_error,
            ),
            (executable.as_path(), Vec::new(), aot_error),
        ] {
            let output = Command::new(program)
                .args(args)
                .output()
                .map_err(|error| format!("running {name}: {error}"))?;
            if output.status.success()
                || !String::from_utf8_lossy(&output.stderr).contains(expected)
            {
                return Err(format!(
                    "{name} did not trap as expected: {}",
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
        }
    }
    println!("  ARM64 masked load/store bounds traps match the interpreter");
    Ok(())
}

fn check_arm64_fpcr(
    build_dir: &Path,
    compiler: &Path,
    fixture: &str,
    expected: &str,
) -> Result<(), String> {
    let name = format!("{fixture}_fpcr_driver");
    let driver = build_dir.join(format!("{name}.c"));
    let executable = executable_path(build_dir, &name);
    let mut source =
        format!("#define main kbc_generated_main\n#include \"{fixture}_arm64.c\"\n#undef main\n");
    source.push_str(
        r#"int main(int argc, char **argv) {
    if (argc != 2) return 2;
    const uint64_t requested = strtoull(argv[1], NULL, 0);
    uint64_t original, actual;
    __asm__ volatile("mrs %0, fpcr" : "=r"(original));
    const uint64_t changed = original | requested;
    __asm__ volatile("msr fpcr, %0; isb" :: "r"(changed) : "memory");
    __asm__ volatile("mrs %0, fpcr" : "=r"(actual));
    if ((actual & requested) != requested) {
        __asm__ volatile("msr fpcr, %0; isb" :: "r"(original) : "memory");
        return 77;
    }
    const int result = kbc_generated_main();
    __asm__ volatile("msr fpcr, %0; isb" :: "r"(original) : "memory");
    return result;
}
"#,
    );
    fs::write(&driver, source)
        .map_err(|error| format!("writing FPCR conformance driver: {error}"))?;
    checked_output(
        Command::new(compiler)
            .args(["-std=c11", "-O2", "-ffp-contract=off"])
            .arg(&driver)
            .arg("-lm")
            .arg("-o")
            .arg(&executable),
        "Compiling FPCR conformance",
    )?;
    let mut tested = 0;
    for mode in ["0x80000", "0x400000", "0x100", "0x400", "0x1000"] {
        let output = Command::new(&executable)
            .arg(mode)
            .output()
            .map_err(|error| format!("running FPCR conformance: {error}"))?;
        if output.status.code() == Some(77) {
            println!("  FPCR mode {mode} unavailable on this host; skipped");
            continue;
        }
        let output = check_output(output, "FPCR conformance")?;
        let actual = result_fingerprint(&String::from_utf8_lossy(&output), "FPCR conformance")?;
        if actual != expected {
            return Err(format!(
                "{fixture} FPCR mode {mode} mismatch: expected {expected}, got {actual}"
            ));
        }
        tested += 1;
    }
    if tested == 0 {
        println!("  No non-default FPCR modes were available for {fixture}");
    } else {
        println!("  {fixture} matches the interpreter in {tested} non-default FPCR modes");
    }
    Ok(())
}

fn check_avx_targets(
    root: &Path,
    build_dir: &Path,
    compiler: &Path,
    kbc: &Path,
) -> Result<(), String> {
    let can_compile = cfg!(target_arch = "x86_64");
    let can_run = avx_supported();
    if can_compile {
        println!("Compiling AVX-only AOT outputs with AVX2/FMA3/F16C disabled.");
    } else {
        println!("AVX-only AOT C generation checked; cross-compilation skipped.");
    }
    if can_compile && can_run {
        println!("AVX-only AOT compile/run parity checks enabled.");
    }

    for name in AOT_TARGET_PROGRAMS {
        let source = example_source(root, name, "kasm");
        let aot_c = build_dir.join(format!("{name}_avx.c"));
        generate_aot(kbc, &source, &aot_c, name, "avx")?;

        if !can_compile {
            continue;
        }
        let aot_exe = executable_path(build_dir, &format!("{name}_avx"));
        compile_avx_c(compiler, &aot_c, &aot_exe, name)?;

        if can_run {
            let kbc_file = build_dir.join(format!("{name}_avx.kbc"));
            assemble(kbc, &source, &kbc_file, name)?;
            let kbc_output = run_capture(
                kbc,
                &[OsString::from("run"), kbc_file.into_os_string()],
                &format!("Running {name} in KBC for AVX parity"),
                compiler,
            )?;
            let aot_output =
                run_capture(&aot_exe, &[], &format!("Running {name} AVX AOT"), compiler)?;
            let kbc_result = kbc_fingerprint(&kbc_output)?;
            let aot_result = result_fingerprint(&aot_output, &format!("{name} AVX AOT"))?;
            if kbc_result != aot_result {
                return Err(format!(
                    "{name} AVX result mismatch: KBC={kbc_result} AVX={aot_result}"
                ));
            }
            println!("  matched AVX result={kbc_result} (KBC, AVX AOT)");
        }
    }
    Ok(())
}

fn check_sse41_targets(
    root: &Path,
    build_dir: &Path,
    compiler: &Path,
    kbc: &Path,
) -> Result<(), String> {
    let can_compile = cfg!(target_arch = "x86_64");
    let can_run = sse41_supported();
    if can_compile {
        println!("Compiling SSE4.1 AOT outputs with AVX, SSE4.2, FMA3, and F16C disabled.");
    } else {
        println!("SSE4.1 AOT C generation checked; cross-compilation skipped.");
    }
    if can_compile && can_run {
        println!("SSE4.1-only AOT compile/run parity checks enabled.");
    }

    for name in AOT_TARGET_PROGRAMS {
        let source = example_source(root, name, "kasm");
        let aot_c = build_dir.join(format!("{name}_sse41.c"));
        generate_aot(kbc, &source, &aot_c, name, "sse4.1")?;

        if !can_compile {
            continue;
        }
        let aot_exe = executable_path(build_dir, &format!("{name}_sse41"));
        compile_sse41_c(compiler, &aot_c, &aot_exe, name)?;

        if can_run {
            let kbc_file = build_dir.join(format!("{name}_sse41.kbc"));
            assemble(kbc, &source, &kbc_file, name)?;
            let kbc_output = run_capture(
                kbc,
                &[OsString::from("run"), kbc_file.into_os_string()],
                &format!("Running {name} in KBC for SSE4.1 parity"),
                compiler,
            )?;
            let aot_output = run_capture(
                &aot_exe,
                &[],
                &format!("Running {name} SSE4.1 AOT"),
                compiler,
            )?;
            let kbc_result = kbc_fingerprint(&kbc_output)?;
            let aot_result = result_fingerprint(&aot_output, &format!("{name} SSE4.1 AOT"))?;
            if kbc_result != aot_result {
                return Err(format!(
                    "{name} SSE4.1 result mismatch: KBC={kbc_result} SSE4.1={aot_result}"
                ));
            }
            println!("  matched SSE4.1 result={kbc_result} (KBC, SSE4.1 AOT)");
        }
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let (command, compiler) = parse_args()?;
    if command != "parity" && command != "invoices" && command != "ray-scene" {
        return Err(
            "usage: cargo run -p xtask -- <parity|invoices|ray-scene> [--cc <compiler>]".into(),
        );
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("could not locate repository root")?
        .to_path_buf();
    let compiler = select_c_compiler(compiler)?;
    let build_dir = root.join("target").join("cross-language-parity");
    fs::create_dir_all(&build_dir)
        .map_err(|error| format!("creating {}: {error}", build_dir.display()))?;

    println!("Using C compiler: {}", compiler.display());
    run_inherit(
        Command::new("cargo")
            .current_dir(&root)
            .args(["build", "--bin", "kbc"]),
        "Building the KBC CLI",
    )?;
    let kbc = root
        .join("target")
        .join("debug")
        .join(format!("kbc{}", env::consts::EXE_SUFFIX));
    if command == "invoices" {
        return check_invoices(&root, &build_dir, &compiler, &kbc);
    }
    if command == "ray-scene" {
        return check_ray_scene(&root, &build_dir, &compiler, &kbc);
    }
    let can_run_aot = aot_supported();
    if can_run_aot {
        println!("AVX2 AOT compile/run checks enabled.");
    } else {
        println!(
            "AVX2 AOT compile/run checks skipped (host lacks x86-64 AVX2/FMA/F16C); AOT C generation is still checked."
        );
    }

    for name in PROGRAMS {
        check_program(&root, &build_dir, &compiler, &kbc, name, can_run_aot)?;
    }

    check_fixture(
        &root,
        &build_dir,
        &compiler,
        &kbc,
        "gpr_type_conformance",
        can_run_aot,
    )?;
    check_fixture(
        &root,
        &build_dir,
        &compiler,
        &kbc,
        "v128_width",
        can_run_aot,
    )?;
    check_fixture(
        &root,
        &build_dir,
        &compiler,
        &kbc,
        "aot_tls_eh",
        can_run_aot,
    )?;
    check_sse2_targets(&root, &build_dir, &compiler, &kbc)?;
    check_sse41_targets(&root, &build_dir, &compiler, &kbc)?;
    check_avx_targets(&root, &build_dir, &compiler, &kbc)?;
    check_arm64_targets(&root, &build_dir, &compiler, &kbc)?;
    check_host_integration(&root, &build_dir, &compiler, &kbc)?;
    check_ray_scene(&root, &build_dir, &compiler, &kbc)?;
    if cfg!(windows) {
        println!(
            "Invoice parity skipped on Windows: a matching Rust/C linker toolchain is required."
        );
    } else {
        check_invoices(&root, &build_dir, &compiler, &kbc)?;
    }
    run_inherit(
        Command::new("cargo").current_dir(&root).args([
            "test",
            "--test",
            "programs",
            "host_integration_matches_reference_fingerprint",
        ]),
        "Testing the KBC host-import integration",
    )?;

    println!(
        "All supported cross-language outputs match. Artifacts: {}",
        build_dir.display()
    );
    Ok(())
}

fn check_ray_scene(root: &Path, build_dir: &Path, cc: &Path, kbc: &Path) -> Result<(), String> {
    let cpu = if cfg!(target_arch = "x86_64") {
        "sse2"
    } else if cfg!(all(target_arch = "aarch64", target_os = "macos")) {
        "arm64"
    } else {
        println!("Ray scene AOT execution is not supported on this host.");
        return Ok(());
    };
    let programs = root.join("examples/programs/ray_scene");
    let dir = build_dir.join("ray_scene");
    fs::create_dir_all(&dir).map_err(|e| format!("creating ray scene directory: {e}"))?;
    let c_source = programs.join("ray_scene.c");
    let rust_source = programs.join("ray_scene.rs");
    let asm_source = programs.join("ray_scene.kasm");
    let c_exe = executable_path(&dir, "ray_c");
    let rust_exe = executable_path(&dir, "ray_rust");
    let aot_exe = executable_path(&dir, "ray_aot");
    let generated = dir.join("ray_aot.c");
    checked_output(
        Command::new(cc)
            .args(["-std=c11", "-O2", "-ffp-contract=off"])
            .arg(&c_source)
            .arg("-lm")
            .arg("-o")
            .arg(&c_exe),
        "Compiling C ray scene",
    )?;
    compile_rust(&rust_source, &rust_exe, "ray scene")?;
    generate_aot(kbc, &asm_source, &generated, "ray scene", cpu)?;
    let mut compile = Command::new(cc);
    compile.args(["-std=c11", "-O2", "-ffp-contract=off", "-DKBC_SCENE_HOST"]);
    if cpu == "sse2" {
        compile.args(SSE2_ONLY_CFLAGS);
    }
    checked_output(
        compile
            .arg(&generated)
            .arg(&c_source)
            .arg("-lm")
            .arg("-o")
            .arg(&aot_exe),
        "Compiling KBC ray scene",
    )?;

    let cases = [
        ("default", "q\n", 1),
        ("right", "d\nq\n", 2),
        ("left", "a\nq\n", 2),
        ("up", "w\nq\n", 2),
        ("down", "s\nq\n", 2),
        ("zoom-in", "+\nq\n", 2),
        ("zoom-out", "-\nq\n", 2),
        ("zoom-limit", "+\n+\nq\n", 2),
        ("reset", "d\nw\n+\nr\nq\n", 5),
        ("invalid", "invalid\nq\n", 1),
        ("eof", "", 1),
    ];
    let mut initial = Vec::new();
    let mut zoomed = Vec::new();
    for (name, input, frames) in cases {
        let mut images = Vec::new();
        for (implementation, exe) in [("c", &c_exe), ("rust", &rust_exe), ("aot", &aot_exe)] {
            let run_dir = dir.join(implementation);
            fs::create_dir_all(&run_dir).map_err(|e| e.to_string())?;
            let output = run_with_input(exe, &run_dir, input)?;
            if !output.status.success() {
                return Err(format!(
                    "ray scene {implementation} {name} failed: {}",
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
            let text = String::from_utf8_lossy(&output.stdout);
            if text.matches("Rendered ray_scene.ppm").count() != frames {
                return Err(format!(
                    "ray scene {implementation} {name} rendered the wrong number of frames"
                ));
            }
            let image = fs::read(run_dir.join("ray_scene.ppm")).map_err(|e| e.to_string())?;
            const HEADER: &[u8] = b"P6\n320 180\n255\n";
            if image.len() != HEADER.len() + 320 * 180 * 3 || !image.starts_with(HEADER) {
                return Err(format!(
                    "ray scene {implementation} produced an invalid PPM"
                ));
            }
            images.push(image);
        }
        for (implementation, image) in [("C", &images[0]), ("AOT", &images[2])] {
            if let Some((index, (a, b))) = image
                .iter()
                .zip(&images[1])
                .enumerate()
                .find(|(_, (a, b))| a.abs_diff(**b) > 1)
            {
                return Err(format!(
                    "ray scene {implementation} {name} differs at byte {index}: {a} vs {b}"
                ));
            }
        }
        match name {
            "default" => initial = images[1].clone(),
            "zoom-in" => {
                if images[1] == initial {
                    return Err("ray scene zoom-in did not change the image".into());
                }
                zoomed = images[1].clone();
            }
            "zoom-limit" if images[1] != zoomed => {
                return Err("ray scene zoom exceeded its limit".into());
            }
            "reset" | "invalid" | "eof" if images[1] != initial => {
                return Err(format!("ray scene {name} changed the initial camera"));
            }
            "right" | "left" | "up" | "down" | "zoom-out" if images[1] == initial => {
                return Err(format!("ray scene {name} did not change the image"));
            }
            _ => {}
        }
    }
    let failure_dir = dir.join("write-failure");
    fs::create_dir_all(failure_dir.join("ray_scene.ppm")).map_err(|e| e.to_string())?;
    for (name, exe) in [("C", &c_exe), ("Rust", &rust_exe), ("AOT", &aot_exe)] {
        let output = run_with_input(exe, &failure_dir, "")?;
        if output.status.success() || output.stderr.is_empty() {
            return Err(format!(
                "ray scene {name} did not report an image write error"
            ));
        }
    }
    println!("Ray scene camera commands and C, Rust, and KBC images match.");
    Ok(())
}

fn check_invoices(root: &Path, build_dir: &Path, cc: &Path, kbc: &Path) -> Result<(), String> {
    let cpu = if cfg!(target_arch = "x86_64") {
        "sse2"
    } else if cfg!(all(target_arch = "aarch64", target_os = "macos")) {
        "arm64"
    } else {
        println!("Invoice AOT execution is not supported on this host.");
        return Ok(());
    };
    let programs = root.join("examples/programs/invoices");
    let dir = build_dir.join("invoices");
    fs::create_dir_all(&dir).map_err(|e| format!("creating invoice conformance directory: {e}"))?;
    let rustlib = dir.join("libinvoices_host.a");
    checked_output(
        Command::new("rustc")
            .args(["--edition=2024", "-O", "--crate-type=staticlib"])
            .arg(programs.join("invoices_host.rs"))
            .arg("-o")
            .arg(&rustlib),
        "Compiling Rust invoice host library",
    )?;
    for language in ["c", "rust"] {
        let source = programs.join(format!("invoices_{language}.kasm"));
        let generated = dir.join(format!("invoices_{language}.c"));
        let exe = executable_path(&dir, &format!("invoices_{language}"));
        generate_aot(kbc, &source, &generated, "invoices", cpu)?;
        let mut compile = Command::new(cc);
        compile
            .args(["-std=c11", "-O2", "-ffp-contract=off"])
            .arg(&generated);
        if cpu == "sse2" {
            compile.args(SSE2_ONLY_CFLAGS);
        }
        compile.arg(if language == "c" {
            programs.join("invoices_host.c")
        } else {
            rustlib.clone()
        });
        if !cfg!(windows) {
            compile.arg("-pthread");
        }
        if cfg!(target_os = "linux") {
            compile.arg("-ldl");
        }
        compile.arg("-lm").arg("-o").arg(&exe);
        checked_output(&mut compile, "Compiling invoice AOT executable")?;
        for (input, count) in [("\n", 10_000), ("0\n", 0), ("1\n", 1), ("237\n", 237)] {
            let output = run_with_input(&exe, &dir, input)?;
            if !output.status.success() {
                return Err(format!(
                    "invoice {language} failed: {}",
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
            let mut state = 1234u64;
            let mut expected = 0u64;
            for _ in 0..count {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                expected += state % 1000 + 1;
            }
            let text = String::from_utf8(output.stdout).map_err(|e| e.to_string())?;
            if !text.contains(&format!("grand_total_cents={expected}\n"))
                || fs::read_to_string(dir.join("invoice_total.txt")).map_err(|e| e.to_string())?
                    != format!("{expected}\n")
            {
                return Err(format!("invoice {language} total mismatch for {count}"));
            }
            let mut progress = std::collections::BTreeMap::<u64, Vec<u64>>::new();
            let mut finished = std::collections::BTreeMap::<u64, (u64, u64)>::new();
            for line in text.lines() {
                if let Some((_, worker)) = line.split_once("worker=") {
                    let mut fields = worker.split_whitespace();
                    let id = fields
                        .next()
                        .ok_or("missing worker id")?
                        .parse::<u64>()
                        .map_err(|e| e.to_string())?;
                    let field = fields.next().ok_or("missing worker status")?;
                    let subtotal = fields
                        .next()
                        .and_then(|s| s.strip_prefix("subtotal_cents="))
                        .ok_or("missing worker subtotal")?
                        .parse::<u64>()
                        .map_err(|e| e.to_string())?;
                    if let Some(value) = field.strip_prefix("processed=") {
                        progress
                            .entry(id)
                            .or_default()
                            .push(value.parse::<u64>().map_err(|e| e.to_string())?);
                    } else if let Some(value) = field.strip_prefix("finished=") {
                        let count = value.parse::<u64>().map_err(|e| e.to_string())?;
                        if finished.insert(id, (count, subtotal)).is_some() {
                            return Err("duplicate worker result".into());
                        }
                    } else {
                        return Err("invalid worker status".into());
                    }
                }
            }
            if finished.values().map(|(count, _)| count).sum::<u64>() != count
                || finished.values().map(|(_, total)| total).sum::<u64>() != expected
            {
                return Err(format!(
                    "invoice {language} worker count mismatch for {count}"
                ));
            }
            for (id, (count, _)) in &finished {
                let expected_progress = (1..=count / 100).map(|n| n * 100).collect::<Vec<_>>();
                if progress.remove(id).unwrap_or_default() != expected_progress {
                    return Err(format!(
                        "invoice {language} progress mismatch for worker {id}"
                    ));
                }
            }
            if !progress.is_empty() {
                return Err("progress from unknown worker".into());
            }
        }
        for input in ["-1\n", "invalid\n"] {
            let output = run_with_input(&exe, &dir, input)?;
            if output.status.success() || output.stderr.is_empty() {
                return Err(format!(
                    "invoice {language} accepted invalid input {input:?}"
                ));
            }
        }
    }
    let bounds_asm = dir.join("heap_bounds.kasm");
    let bounds_host = dir.join("heap_bounds_host.c");
    let bounds_c = dir.join("heap_bounds.c");
    let bounds_exe = executable_path(&dir, "heap_bounds");
    fs::write(
        &bounds_asm,
        ".sig main_sig () -> (u64)\n\
         .sig host_sig extern_c () -> (u64)\n\
         .entry main\n\
         .import \"kbc_host_alloc_one\" host_sig\n\
         .func main main_sig\n\
         call.ffi kbc_host_alloc_one\n\
         ld.u64 r0, [r0]\n\
         ret\n\
         .end\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &bounds_host,
        "#include <stdint.h>\n#include <stddef.h>\n\
         extern void *kbc_heap_alloc(size_t);\n\
         uint64_t kbc_host_alloc_one(void) { return (uint64_t)(uintptr_t)kbc_heap_alloc(1); }\n",
    )
    .map_err(|e| e.to_string())?;
    generate_aot(kbc, &bounds_asm, &bounds_c, "heap bounds", cpu)?;
    let mut compile = Command::new(cc);
    compile.args(["-std=c11", "-O2", "-ffp-contract=off"]);
    if cpu == "sse2" {
        compile.args(SSE2_ONLY_CFLAGS);
    }
    checked_output(
        compile
            .arg(&bounds_c)
            .arg(&bounds_host)
            .arg("-lm")
            .arg("-o")
            .arg(&bounds_exe),
        "Compiling heap bounds conformance",
    )?;
    let output = run_with_input(&bounds_exe, &dir, "")?;
    if output.status.success()
        || !String::from_utf8_lossy(&output.stderr).contains("memory read is outside module memory")
    {
        return Err("out-of-bounds AOT heap load did not fail as expected".into());
    }
    let fenv_asm = dir.join("fenv.kasm");
    let fenv_host = dir.join("fenv_host.c");
    let fenv_c = dir.join("fenv.c");
    let fenv_exe = executable_path(&dir, "fenv");
    fs::write(
        &fenv_asm,
        ".sig main_sig () -> (u64)\n\
         .sig host_sig extern_c () -> (u64)\n\
         .entry main\n\
         .import \"kbc_host_change_rounding\" host_sig\n\
         .import \"kbc_host_check_rounding\" host_sig\n\
         .func main main_sig\n\
         call.ffi kbc_host_change_rounding\n\
         br.z r0, failed\n\
         call.ffi kbc_host_check_rounding\n\
         ret\n\
         failed:\n\
         trap 1\n\
         .end\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        &fenv_host,
        "#include <stdint.h>\n#include <fenv.h>\n\
         uint64_t kbc_host_change_rounding(void) { return fesetround(FE_DOWNWARD) == 0; }\n\
         uint64_t kbc_host_check_rounding(void) { return fegetround() == FE_TONEAREST; }\n",
    )
    .map_err(|e| e.to_string())?;
    generate_aot(kbc, &fenv_asm, &fenv_c, "floating point environment", cpu)?;
    let mut compile = Command::new(cc);
    compile.args(["-std=c11", "-O2", "-ffp-contract=off"]);
    if cpu == "sse2" {
        compile.args(SSE2_ONLY_CFLAGS);
    }
    checked_output(
        compile
            .arg(&fenv_c)
            .arg(&fenv_host)
            .arg("-lm")
            .arg("-o")
            .arg(&fenv_exe),
        "Compiling floating point environment conformance",
    )?;
    let output = run_with_input(&fenv_exe, &dir, "")?;
    if !output.status.success()
        || !String::from_utf8_lossy(&output.stdout).contains("result=0000000000000001")
    {
        return Err("AOT import did not preserve the floating-point environment".into());
    }
    println!("Invoice C and Rust hosts matched independent totals.");
    Ok(())
}

fn run_with_input(exe: &Path, dir: &Path, input: &str) -> Result<Output, String> {
    let mut child = Command::new(exe)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("starting executable: {e}"))?;
    child
        .stdin
        .take()
        .ok_or("missing stdin")?
        .write_all(input.as_bytes())
        .map_err(|e| e.to_string())?;
    child.wait_with_output().map_err(|e| e.to_string())
}

fn parse_args() -> Result<(String, Option<OsString>), String> {
    let mut args = env::args_os().skip(1);
    let command = args
        .next()
        .and_then(|arg| arg.into_string().ok())
        .ok_or("usage: cargo run -p xtask -- <parity|invoices|ray-scene> [--cc <compiler>]")?;
    let mut compiler = None;
    while let Some(arg) = args.next() {
        if arg == OsStr::new("--cc") {
            if compiler.is_some() {
                return Err("--cc may only be specified once".into());
            }
            compiler = Some(args.next().ok_or("--cc requires a compiler path")?);
        } else {
            return Err(format!("unknown argument: {}", arg.to_string_lossy()));
        }
    }
    Ok((command, compiler))
}

fn select_c_compiler(explicit: Option<OsString>) -> Result<PathBuf, String> {
    let candidates = if let Some(path) = explicit {
        vec![path]
    } else if let Some(path) = env::var_os("CC") {
        vec![path]
    } else {
        vec!["cc".into(), "clang".into(), "gcc".into()]
    };

    for candidate in candidates {
        let mut command = Command::new(&candidate);
        command.arg("--version");
        if command.output().is_ok_and(|output| output.status.success()) {
            return Ok(PathBuf::from(candidate));
        }
        if explicit_or_env_compiler_was_set() {
            return Err(format!(
                "C compiler {} could not be run; choose one with --cc <compiler> or CC",
                candidate.to_string_lossy()
            ));
        }
    }
    Err("a C11 compiler is required; install GCC or Clang, or set CC / pass --cc <compiler>".into())
}

fn explicit_or_env_compiler_was_set() -> bool {
    env::args_os().any(|arg| arg == OsStr::new("--cc")) || env::var_os("CC").is_some()
}

fn aot_supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::is_x86_feature_detected!("avx2")
            && std::is_x86_feature_detected!("fma")
            && std::is_x86_feature_detected!("f16c")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

fn check_program(
    root: &Path,
    build_dir: &Path,
    compiler: &Path,
    kbc: &Path,
    name: &str,
    can_run_aot: bool,
) -> Result<(), String> {
    println!("Building and comparing {name}...");
    let source_c = example_source(root, name, "c");
    let source_rs = example_source(root, name, "rs");
    let source_asm = example_source(root, name, "kasm");
    let c_exe = executable_path(build_dir, &format!("{name}_c"));
    let rs_exe = executable_path(build_dir, &format!("{name}_rs"));
    let kbc_file = build_dir.join(format!("{name}.kbc"));
    let aot_c = build_dir.join(format!("{name}_aot.c"));
    let aot_exe = executable_path(build_dir, &format!("{name}_aot"));

    compile_c(compiler, &source_c, &c_exe, false, name)?;
    compile_rust(&source_rs, &rs_exe, name)?;
    assemble(kbc, &source_asm, &kbc_file, name)?;
    generate_aot(kbc, &source_asm, &aot_c, name, "avx2")?;
    if can_run_aot {
        compile_c(compiler, &aot_c, &aot_exe, true, name)?;
    }

    let c_output = run_capture(
        &c_exe,
        &[],
        &format!("Running {name} C reference"),
        compiler,
    )?;
    let rs_output = run_capture(
        &rs_exe,
        &[],
        &format!("Running {name} Rust reference"),
        compiler,
    )?;
    let kbc_output = run_capture(
        kbc,
        &[OsString::from("run"), kbc_file.clone().into_os_string()],
        &format!("Running {name} in KBC"),
        compiler,
    )?;
    let c_result = result_fingerprint(&c_output, &format!("{name} C"))?;
    let rs_result = result_fingerprint(&rs_output, &format!("{name} Rust"))?;
    let kbc_result = kbc_fingerprint(&kbc_output)?;

    if c_result != rs_result || c_result != kbc_result {
        return Err(format!(
            "{name} result mismatch: C={c_result} Rust={rs_result} KBC={kbc_result}"
        ));
    }
    if FULL_OUTPUT_PROGRAMS.contains(&name)
        && normalize_output(&c_output) != normalize_output(&rs_output)
    {
        return Err(format!("{name} C and Rust reference output differs"));
    }

    if can_run_aot {
        let aot_output = run_capture(&aot_exe, &[], &format!("Running {name} AOT"), compiler)?;
        let aot_result = result_fingerprint(&aot_output, &format!("{name} AOT"))?;
        if aot_result != c_result {
            return Err(format!(
                "{name} AOT result mismatch: C={c_result} AOT={aot_result}"
            ));
        }
        println!("  matched result={c_result} (C, Rust, KBC, AOT)");
    } else {
        println!("  matched result={c_result} (C, Rust, KBC); AOT compile/run skipped");
    }
    Ok(())
}

fn check_fixture(
    root: &Path,
    build_dir: &Path,
    compiler: &Path,
    kbc: &Path,
    name: &str,
    can_run_aot: bool,
) -> Result<(), String> {
    println!("Checking {name}...");
    let source = example_source(root, name, "kasm");
    let kbc_file = build_dir.join(format!("{name}.kbc"));
    let aot_c = build_dir.join(format!("{name}_aot.c"));
    assemble(kbc, &source, &kbc_file, name)?;
    generate_aot(kbc, &source, &aot_c, name, "avx2")?;
    let kbc_output = run_capture(
        kbc,
        &[OsString::from("run"), kbc_file.clone().into_os_string()],
        &format!("Running {name} in KBC"),
        compiler,
    )?;
    let kbc_result = kbc_fingerprint(&kbc_output)?;

    if can_run_aot {
        let aot_exe = executable_path(build_dir, &format!("{name}_aot"));
        compile_c(compiler, &aot_c, &aot_exe, true, name)?;
        let aot_output = run_capture(&aot_exe, &[], &format!("Running {name} AOT"), compiler)?;
        let aot_result = result_fingerprint(&aot_output, &format!("{name} AOT"))?;
        if kbc_result != aot_result {
            return Err(format!(
                "{name} result mismatch: KBC={kbc_result} AOT={aot_result}"
            ));
        }
        if name == "v128_width" && kbc_result != "0000000000000239" {
            return Err(format!(
                "v128_width returned unexpected result {kbc_result}"
            ));
        }
        if name == "aot_tls_eh" && kbc_result != "000000000000002a" {
            return Err(format!(
                "aot_tls_eh returned unexpected result {kbc_result}"
            ));
        }
        println!("  matched result={kbc_result} (KBC, AOT)");
    } else {
        println!("  KBC result={kbc_result}; AOT compile/run skipped");
    }
    Ok(())
}

fn check_host_integration(
    root: &Path,
    build_dir: &Path,
    compiler: &Path,
    kbc: &Path,
) -> Result<(), String> {
    println!("Building and comparing host-integration references...");
    let program_dir = root.join("examples/programs/host_integration");
    let c_source = program_dir.join("host_integration.c");
    let rs_source = program_dir.join("host_integration.rs");
    let asm_source = program_dir.join("host_integration.kasm");
    let c_exe = executable_path(build_dir, "host_integration_c");
    let rs_exe = executable_path(build_dir, "host_integration_rs");
    let kbc_file = build_dir.join("host_integration.kbc");

    compile_c(compiler, &c_source, &c_exe, false, "host integration")?;
    compile_rust(&rs_source, &rs_exe, "host integration")?;
    assemble(kbc, &asm_source, &kbc_file, "host integration")?;
    let c_output = run_capture(
        &c_exe,
        &[],
        "Running host integration C reference",
        compiler,
    )?;
    let rs_output = run_capture(
        &rs_exe,
        &[],
        "Running host integration Rust reference",
        compiler,
    )?;
    let c_result = result_fingerprint(&c_output, "Host integration C")?;
    let rs_result = result_fingerprint(&rs_output, "Host integration Rust")?;
    if c_result != "5bcc1cfc24d89136" || rs_result != c_result {
        return Err(format!(
            "Host integration result mismatch: C={c_result} Rust={rs_result}"
        ));
    }
    if normalize_output(&c_output) != normalize_output(&rs_output) {
        return Err("Host integration C and Rust reference output differs".into());
    }
    println!("  matched host integration result={c_result}");
    Ok(())
}

fn compile_c(
    compiler: &Path,
    source: &Path,
    output: &Path,
    aot: bool,
    label: &str,
) -> Result<(), String> {
    let mut command = Command::new(compiler);
    command.args(["-std=c11", "-O2", "-Wall", "-Wextra", "-Wpedantic"]);
    if aot {
        command.args(["-mavx2", "-mfma", "-mf16c"]);
    }
    if source
        .file_name()
        .is_some_and(|name| name == "particle_simulation.c")
        || source
            .file_name()
            .is_some_and(|name| name == "particle_simulation_aot.c")
    {
        command.arg("-ffp-contract=off");
    }
    if label == "host integration" {
        command.arg("-pthread");
    }
    command.arg(source).arg("-lm").arg("-o").arg(output);
    checked_output(&mut command, &format!("Compiling {label} C")).map(|_| ())
}

fn compile_avx_c(compiler: &Path, source: &Path, output: &Path, label: &str) -> Result<(), String> {
    let mut command = Command::new(compiler);
    command.args([
        "-std=c11",
        "-O2",
        "-Wall",
        "-Wextra",
        "-Wpedantic",
        "-mavx",
        "-mno-avx2",
        "-mno-fma",
        "-mno-f16c",
        "-mno-popcnt",
        "-mno-lzcnt",
        "-mno-sse4a",
        "-mno-bmi",
        "-mno-bmi2",
    ]);
    if source
        .file_name()
        .is_some_and(|name| name == "particle_simulation_avx.c")
    {
        command.arg("-ffp-contract=off");
    }
    command.arg(source).arg("-lm").arg("-o").arg(output);
    checked_output(&mut command, &format!("Compiling {label} AVX-only AOT C")).map(|_| ())
}

fn compile_sse41_c(
    compiler: &Path,
    source: &Path,
    output: &Path,
    label: &str,
) -> Result<(), String> {
    let mut command = Command::new(compiler);
    command.args([
        "-std=c11",
        "-O2",
        "-Wall",
        "-Wextra",
        "-Wpedantic",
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
        "-DKBC_DISABLE_OPTIONAL_CPU_DISPATCH",
    ]);
    if source
        .file_name()
        .is_some_and(|name| name == "particle_simulation_sse41.c")
    {
        command.arg("-ffp-contract=off");
    }
    command.arg(source).arg("-lm").arg("-o").arg(output);
    checked_output(
        &mut command,
        &format!("Compiling {label} SSE4.1-only AOT C"),
    )
    .map(|_| ())
}

fn compile_sse2_c(
    compiler: &Path,
    source: &Path,
    output: &Path,
    label: &str,
) -> Result<(), String> {
    let mut command = Command::new(compiler);
    command
        .args(["-std=c11", "-O2", "-Wall", "-Wextra", "-Wpedantic"])
        .args(SSE2_ONLY_CFLAGS)
        .arg("-DKBC_DISABLE_OPTIONAL_CPU_DISPATCH");
    if source
        .file_name()
        .is_some_and(|name| name == "particle_simulation_sse2.c")
    {
        command.arg("-ffp-contract=off");
    }
    command.arg(source).arg("-lm").arg("-o").arg(output);
    checked_output(&mut command, &format!("Compiling {label} SSE2-only AOT C")).map(|_| ())
}

fn compile_rust(source: &Path, output: &Path, label: &str) -> Result<(), String> {
    checked_output(
        Command::new("rustc")
            .args(["--edition=2024", "-O"])
            .arg(source)
            .arg("-o")
            .arg(output),
        &format!("Compiling {label} Rust"),
    )
    .map(|_| ())
}

fn assemble(kbc: &Path, source: &Path, output: &Path, label: &str) -> Result<(), String> {
    checked_output(
        Command::new(kbc)
            .arg("asm")
            .arg(source)
            .arg("-o")
            .arg(output),
        &format!("Assembling {label} KBC"),
    )
    .map(|_| ())
}

fn generate_aot(
    kbc: &Path,
    source: &Path,
    output: &Path,
    label: &str,
    cpu: &str,
) -> Result<(), String> {
    checked_output(
        Command::new(kbc)
            .arg("aot")
            .arg(source)
            .args(["--cpu", cpu])
            .arg("-o")
            .arg(output),
        &format!("Generating {label} {cpu} AOT C"),
    )
    .map(|_| ())
}

fn run_capture(
    program: &Path,
    args: &[OsString],
    label: &str,
    compiler: &Path,
) -> Result<String, String> {
    let mut command = Command::new(program);
    command.args(args);
    if let Some(directory) = compiler
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
    {
        let mut paths =
            env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>();
        paths.insert(0, directory.to_path_buf());
        let path = env::join_paths(paths)
            .map_err(|error| format!("could not prepare C compiler runtime PATH: {error}"))?;
        command.env("PATH", path);
    }
    let output = checked_output(&mut command, label)?;
    Ok(String::from_utf8_lossy(&output).into_owned())
}

fn checked_output(command: &mut Command, label: &str) -> Result<Vec<u8>, String> {
    let output = command
        .output()
        .map_err(|error| format!("{label}: could not start process: {error}"))?;
    check_output(output, label)
}

fn check_output(output: Output, label: &str) -> Result<Vec<u8>, String> {
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(format!(
            "{label} failed with {}:\n{}{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

fn run_inherit(command: &mut Command, label: &str) -> Result<(), String> {
    let status = command
        .status()
        .map_err(|error| format!("{label}: could not start process: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{label} failed with {status}"))
    }
}

fn executable_path(directory: &Path, name: &str) -> PathBuf {
    directory.join(format!("{name}{}", env::consts::EXE_SUFFIX))
}

fn result_fingerprint(output: &str, label: &str) -> Result<String, String> {
    for line in output.lines() {
        if let Some(value) = line.trim().strip_prefix("result=") {
            let value = value.trim();
            if (1..=16).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                let number = u64::from_str_radix(value, 16)
                    .map_err(|error| format!("{label} has invalid fingerprint: {error}"))?;
                return Ok(format!("{number:016x}"));
            }
        }
    }
    Err(format!(
        "{label} did not print a result= fingerprint:\n{output}"
    ))
}

fn kbc_fingerprint(output: &str) -> Result<String, String> {
    for line in output.lines() {
        if let Some((_, value)) = line.trim().split_once('=') {
            if line.trim().starts_with("r0") {
                let number = value
                    .trim()
                    .parse::<u64>()
                    .map_err(|error| format!("KBC interpreter printed an invalid r0: {error}"))?;
                return Ok(format!("{number:016x}"));
            }
        }
    }
    Err(format!("KBC interpreter did not print r0:\n{output}"))
}

fn normalize_output(output: &str) -> String {
    output
        .replace("\r\n", "\n")
        .trim_end_matches('\n')
        .to_owned()
}
