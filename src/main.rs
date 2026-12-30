use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!("usage:");
    eprintln!("  kbc run <module.kbc>");
    eprintln!("  kbc verify <module.kbc>");
    eprintln!("  kbc info <module.kbc>");
    eprintln!("  kbc asm <input.kasm> [-o <output.kbc>]");
    eprintln!(
        "  kbc aot <input.kasm> [-o <output.c>] [--cpu <auto|sse2|sse2-32|sse4.1|avx|avx2|arm64>]"
    );
    eprintln!("  kbc disasm <module.kbc>");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args = env::args_os().collect::<Vec<_>>();
    if args.len() < 3 {
        return usage();
    }

    let command = args[1].to_str().unwrap_or_default();
    if command == "asm" {
        let output_path = match args.len() {
            3 => PathBuf::from(&args[2]).with_extension("kbc"),
            5 if args[3] == "-o" => PathBuf::from(&args[4]),
            _ => return usage(),
        };
        let source = match fs::read_to_string(&args[2]) {
            Ok(source) => source,
            Err(err) => {
                eprintln!("kbc: could not read assembly: {err}");
                return ExitCode::from(1);
            }
        };
        let bytes = match kestrel::assemble(&source) {
            Ok(bytes) => bytes,
            Err(err) => {
                eprintln!("kbc: assembly failed: {err}");
                return ExitCode::from(1);
            }
        };
        if let Err(err) = fs::write(&output_path, &bytes) {
            eprintln!("kbc: could not write output: {err}");
            return ExitCode::from(1);
        }
        println!(
            "assembled {} bytes -> {}",
            bytes.len(),
            output_path.display()
        );
        return ExitCode::SUCCESS;
    }

    if command == "aot" {
        let mut output_path = PathBuf::from(&args[2]).with_extension("c");
        let mut cpu = kestrel::aot::AotCpu::Auto;
        let mut output_specified = false;
        let mut cpu_specified = false;
        let mut index = 3;
        while index < args.len() {
            if args[index] == "-o" && !output_specified && index + 1 < args.len() {
                output_path = PathBuf::from(&args[index + 1]);
                output_specified = true;
                index += 2;
            } else if args[index] == "--cpu" && !cpu_specified && index + 1 < args.len() {
                cpu = match args[index + 1].to_str() {
                    Some("auto") => kestrel::aot::AotCpu::Auto,
                    Some("sse2") => kestrel::aot::AotCpu::Sse2,
                    Some("sse2-32") => kestrel::aot::AotCpu::Sse2_32,
                    Some("sse4.1") => kestrel::aot::AotCpu::Sse41,
                    Some("avx") => kestrel::aot::AotCpu::Avx,
                    Some("avx2") => kestrel::aot::AotCpu::Avx2,
                    Some("arm64") => kestrel::aot::AotCpu::Arm64,
                    _ => return usage(),
                };
                cpu_specified = true;
                index += 2;
            } else {
                return usage();
            }
        }
        let source = match fs::read_to_string(&args[2]) {
            Ok(source) => source,
            Err(err) => {
                eprintln!("kbc: could not read assembly: {err}");
                return ExitCode::from(1);
            }
        };
        let bytes = match kestrel::assemble(&source) {
            Ok(bytes) => bytes,
            Err(err) => {
                eprintln!("kbc: assembly failed: {err}");
                return ExitCode::from(1);
            }
        };
        let module = match kestrel::Module::parse(&bytes) {
            Ok(module) => module,
            Err(err) => {
                eprintln!("kbc: invalid module: {err}");
                return ExitCode::from(1);
            }
        };
        let generated = match kestrel::aot::generate_c_for(&module, cpu) {
            Ok(generated) => generated,
            Err(err) => {
                eprintln!("kbc: AOT generation failed: {err}");
                return ExitCode::from(1);
            }
        };
        if let Err(err) = fs::write(&output_path, generated.as_bytes()) {
            eprintln!("kbc: could not write generated C: {err}");
            return ExitCode::from(1);
        }
        println!(
            "generated {} C {} bytes -> {}",
            cpu.name(),
            generated.len(),
            output_path.display()
        );
        return ExitCode::SUCCESS;
    }

    if args.len() != 3 || !matches!(command, "run" | "verify" | "info" | "disasm") {
        return usage();
    }

    let bytes = match fs::read(&args[2]) {
        Ok(bytes) => bytes,
        Err(err) => {
            eprintln!("kbc: could not read module: {err}");
            return ExitCode::from(1);
        }
    };

    if command == "disasm" {
        match kestrel::disassemble(&bytes) {
            Ok(text) => {
                print!("{text}");
                return ExitCode::SUCCESS;
            }
            Err(err) => {
                eprintln!("kbc: invalid module: {err}");
                return ExitCode::from(1);
            }
        }
    }

    let mut module = match kestrel::Module::parse(&bytes) {
        Ok(module) => module,
        Err(err) => {
            eprintln!("kbc: invalid module: {err}");
            return ExitCode::from(1);
        }
    };

    match command {
        "verify" => {
            let (major, minor) = module.version();
            println!(
                "valid KBC v{major}.{minor} module ({} functions, {} instructions)",
                module.function_count(),
                module.instruction_count()
            );
            ExitCode::SUCCESS
        }
        "info" => {
            let (major, minor) = module.version();
            println!("version: {major}.{minor}");
            match module.entry_func() {
                Some(index) => println!("entry_func: {index}"),
                None => println!("entry_func: none (library)"),
            }
            println!("functions: {}", module.function_count());
            println!("instructions: {}", module.instruction_count());
            println!("rodata_bytes: {}", module.rodata_len());
            println!("global_bytes: {}", module.global_len());
            if module.tls_len() > 0 {
                println!("tls_bytes: {}", module.tls_len());
            }
            if module.tag_count() > 0 || module.eh_region_count() > 0 {
                println!("tags: {}", module.tag_count());
                println!("eh_regions: {}", module.eh_region_count());
            }
            let imports: Vec<_> = module.imports().collect();
            println!("imports: {}", imports.len());
            for name in imports {
                println!("  import {name}");
            }
            let exports: Vec<_> = module.exports().collect();
            println!("exports: {}", exports.len());
            for (name, index) in exports {
                println!("  export {name} -> func[{index}]");
            }
            ExitCode::SUCCESS
        }
        "run" => {
            let Some(signature) = module.entry_signature().cloned() else {
                eprintln!("kbc: execution failed: library module has no entry function");
                return ExitCode::from(1);
            };
            if !signature.argument_types.is_empty() {
                eprintln!("kbc: execution failed: entry function requires arguments");
                return ExitCode::from(1);
            }
            match module.run_with_registers(kestrel::GuestRegisters::default()) {
                Ok(result) => {
                    let mut gpr_index = 0usize;
                    let mut vr_index = 0usize;
                    for ty in &signature.return_types {
                        match *ty {
                            0..=7 | 0x10 | 0x14 => {
                                println!("r{gpr_index} = {}", result.gpr[gpr_index]);
                                gpr_index += 1;
                            }
                            8 => {
                                let value = f32::from_le_bytes(
                                    result.vector[vr_index][..4].try_into().unwrap(),
                                );
                                println!("vr{vr_index} = {value}");
                                vr_index += 1;
                            }
                            9 => {
                                let value = f64::from_le_bytes(
                                    result.vector[vr_index][..8].try_into().unwrap(),
                                );
                                println!("vr{vr_index} = {value}");
                                vr_index += 1;
                            }
                            0x11 => {
                                println!("vr{vr_index} = {:02X?}", result.vector[vr_index]);
                                vr_index += 1;
                            }
                            _ => {}
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("kbc: execution failed: {err}");
                    ExitCode::from(1)
                }
            }
        }
        _ => unreachable!(),
    }
}
