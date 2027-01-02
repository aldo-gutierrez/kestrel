mod exceptions;
mod instructions;
mod prune;
mod runtime;

use std::fmt::Write as _;

use crate::{Function, Instruction, KbcError, Module};

const STACK_SIZE: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AotCpu {
    Auto,
    Sse2,
    Sse2_32,
    Sse41,
    Avx,
    Avx2,
    Arm64,
}

impl AotCpu {
    fn resolve(self) -> Option<Self> {
        match self {
            Self::Auto => {
                #[cfg(target_arch = "x86_64")]
                {
                    if std::is_x86_feature_detected!("avx2")
                        && std::is_x86_feature_detected!("fma")
                        && std::is_x86_feature_detected!("f16c")
                    {
                        return Some(Self::Avx2);
                    }
                    if std::is_x86_feature_detected!("avx") {
                        return Some(Self::Avx);
                    }
                    if std::is_x86_feature_detected!("sse4.1") {
                        return Some(Self::Sse41);
                    }
                    return std::is_x86_feature_detected!("sse2").then_some(Self::Sse2);
                }
                #[cfg(target_arch = "x86")]
                {
                    return std::is_x86_feature_detected!("sse2").then_some(Self::Sse2_32);
                }
                #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
                {
                    Some(Self::Arm64)
                }
                #[cfg(not(any(
                    target_arch = "x86_64",
                    target_arch = "x86",
                    all(target_arch = "aarch64", target_os = "macos")
                )))]
                {
                    None
                }
            }
            cpu => Some(cpu),
        }
    }

    pub fn name(self) -> &'static str {
        match self.resolve() {
            Some(Self::Sse2) => "SSE2",
            Some(Self::Sse2_32) => "SSE2-32",
            Some(Self::Sse41) => "SSE4.1",
            Some(Self::Avx) => "AVX",
            Some(Self::Avx2) => "AVX2",
            Some(Self::Arm64) => "ARM64",
            Some(Self::Auto) | None => "unsupported",
        }
    }
}

pub fn generate_c(module: &Module) -> Result<String, KbcError> {
    generate_c_for(module, AotCpu::Auto)
}

pub fn generate_c_for(module: &Module, cpu: AotCpu) -> Result<String, KbcError> {
    let cpu = cpu.resolve().ok_or_else(|| {
        KbcError("AOT auto target is not supported on this host; select an explicit target for cross-generation".into())
    })?;
    let entry_func = module
        .program
        .entry_func
        .ok_or_else(|| KbcError("AOT requires an entry function".into()))?;
    let signature = module
        .entry_signature()
        .expect("entry function was verified");
    if !signature.argument_types.is_empty()
        || signature.return_types.len() != 1
        || !matches!(signature.return_types[0], 0..=7 | 0x10 | 0x14)
    {
        return Err(KbcError(
            "AOT currently requires a no-argument entry returning one GPR-class value".into(),
        ));
    }
    validate_native_symbols(module)?;
    if module.program.has_relocations {
        return Err(KbcError(
            "AOT currently does not support modules with relocations".into(),
        ));
    }
    if module.program.tags.iter().any(|tag| tag.imported) {
        return Err(KbcError(
            "AOT currently does not support imported exception tags".into(),
        ));
    }
    let exceptions_enabled = module.program.eh_regions.len() != 0
        || module.program.functions.iter().any(|function| {
            let start = function.code_word_offset;
            let end = start + function.instruction_count;
            module.program.code[start..end].iter().any(|word| {
                matches!(
                    Instruction::decode(*word).opcode,
                    crate::instruction::opcode::EXCEPTION_THROW
                        ..=crate::instruction::opcode::EXCEPTION_DROP
                )
            })
        });

    let mut runtime_requirements = crate::aot_vector::RuntimeRequirements::default();
    for function in &module.program.functions {
        let start = function.code_word_offset;
        let end = start + function.instruction_count;
        for word in &module.program.code[start..end] {
            match Instruction::decode(*word).opcode {
                crate::instruction::opcode::VECTOR_MASK_TEST => {
                    runtime_requirements.mask_bits = true
                }
                crate::instruction::opcode::PEXT..=crate::instruction::opcode::CRC32C => {
                    runtime_requirements.bit_helpers = true
                }
                _ => {}
            }
        }
    }

    let mut functions = String::new();
    for (function_index, function) in module.program.functions.iter().enumerate() {
        emit_function(
            &mut functions,
            module,
            function_index,
            function,
            cpu,
            exceptions_enabled,
        )?;
    }
    let needs_sse2_compat = functions.contains("_mm_") || functions.contains("kbc_sse2_");

    let mut output = String::new();
    output.push_str(
        "#include <fenv.h>\n\
         #include <inttypes.h>\n\
         #include <math.h>\n\
         #include <limits.h>\n\
         #include <stdbool.h>\n\
         #include <stdatomic.h>\n\
         #include <stdint.h>\n\
         #include <stdio.h>\n\
         #include <stdlib.h>\n\
         #include <string.h>\n\n",
    );
    if cpu == AotCpu::Arm64 {
        crate::aot_arm64::emit_header(&mut output, needs_sse2_compat);
    } else {
        crate::aot_x86::emit_header(&mut output, cpu);
    }

    writeln!(output, "#define KBC_RODATA_LEN {}", module.rodata.len()).unwrap();
    writeln!(output, "#define KBC_GLOBALS_LEN {}", module.globals.len()).unwrap();
    writeln!(output, "#define KBC_TLS_LEN {}", module.tls_len()).unwrap();
    let stack_size = emitted_stack_size(module);
    writeln!(output, "#define KBC_STACK_LEN {stack_size}\n").unwrap();
    emit_rodata(&mut output, &module.rodata);
    emit_globals(&mut output, &module.globals);
    emit_tls(&mut output, &module.tls_template);
    crate::aot_vector::emit_runtime_helpers(&mut output, runtime_requirements);
    runtime::emit(&mut output, exceptions_enabled);
    for import in &module.program.imports {
        let signature = &module.program.signatures[import.signature_index];
        let parameters = c_u64_parameters(signature.argument_types.len(), false);
        writeln!(output, "extern uint64_t {}({parameters});", import.name).unwrap();
    }
    for index in 0..module.program.functions.len() {
        if exceptions_enabled {
            writeln!(
                output,
                "static inline bool kbc_fn{index}(uint64_t r[16], uint8_t vr[16][32], kbc_exception **pending);"
            )
            .unwrap();
        } else {
            writeln!(
                output,
                "static inline void kbc_fn{index}(uint64_t r[16], uint8_t vr[16][32]);"
            )
            .unwrap();
        }
    }
    output.push('\n');

    output.push_str(&functions);

    for export in &module.program.exports {
        let function = &module.program.functions[export.function_index];
        let signature = &module.program.signatures[function.signature_index];
        let parameters = c_u64_parameters(signature.argument_types.len(), true);
        writeln!(
            output,
            "uint64_t {}({parameters}) {{\n\
             \x20   if (kbc_running) kbc_fail(\"reentrant KBC execution on one thread\");\n\
             \x20   kbc_enter_callback();\n\
             \x20   kbc_running = true;\n\
             \x20   uint64_t r[16] = {{0}};\n\
             \x20   uint8_t vr[16][32] = {{0}};",
            export.name
        )
        .unwrap();
        if exceptions_enabled {
            output.push_str("    kbc_exception *pending = NULL;\n");
        }
        writeln!(
            output,
            "    r[15] = (uint64_t)(uintptr_t)(kbc_stack + KBC_STACK_LEN);"
        )
        .unwrap();
        for index in 0..signature.argument_types.len() {
            writeln!(output, "    r[{index}] = arg{index};").unwrap();
        }
        if exceptions_enabled {
            writeln!(
                output,
                "    if (!kbc_fn{}(r, vr, &pending)) {{\n\
                 \x20       if (pending != NULL) kbc_exception_release(pending);\n\
                 \x20       kbc_fail(\"uncaught KBC exception in callback\");\n\
                 \x20   }}",
                export.function_index
            )
            .unwrap();
        } else {
            writeln!(output, "    kbc_fn{}(r, vr);", export.function_index).unwrap();
        }
        output.push_str(
            "    kbc_running = false;\n\
             \x20   atomic_fetch_sub(&kbc_heap_users, 1);\n\
             \x20   return r[0];\n\
             }\n",
        );
    }

    let runtime_init = if runtime_requirements.bit_helpers {
        "    kbc_runtime_init();\n"
    } else {
        ""
    };
    writeln!(
        output,
        "int main(void) {{\n\
             {runtime_init}\
             \x20   kbc_running = true;\n\
             \x20   uint64_t r[16] = {{0}};\n\
             \x20   uint8_t vr[16][32] = {{0}};\n\
             \x20   r[15] = (uint64_t)(uintptr_t)(kbc_stack + KBC_STACK_LEN);"
    )
    .unwrap();
    if exceptions_enabled {
        writeln!(
            output,
            "    kbc_exception *pending = NULL;\n\
             \x20   if (!kbc_fn{entry_func}(r, vr, &pending)) {{\n\
             \x20       if (pending != NULL) {{\n\
             \x20           fprintf(stderr, \"uncaught KBC exception tag %\" PRIu32 \"\\n\", pending->tag);\n\
             \x20           kbc_exception_release(pending);\n\
             \x20       }}\n\
             \x20       kbc_fail(\"uncaught KBC exception\");\n\
             \x20   }}"
        )
        .unwrap();
    } else {
        writeln!(output, "    kbc_fn{entry_func}(r, vr);").unwrap();
    }
    output.push_str(
        "    printf(\"result=%016\" PRIx64 \"\\n\", r[0]);\n\
         \x20   return 0;\n\
         }\n",
    );
    Ok(prune::unused_inline_helpers(&output))
}

fn validate_native_symbols(module: &Module) -> Result<(), KbcError> {
    let mut names = std::collections::HashSet::new();
    for (name, signature) in module
        .program
        .imports
        .iter()
        .map(|import| {
            (
                &import.name,
                &module.program.signatures[import.signature_index],
            )
        })
        .chain(module.program.exports.iter().map(|export| {
            let function = &module.program.functions[export.function_index];
            (
                &export.name,
                &module.program.signatures[function.signature_index],
            )
        }))
    {
        let mut bytes = name.bytes();
        if !bytes
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
            || !bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            || !(name.starts_with("kbc_host_") || name.starts_with("kbc_export_"))
            || !names.insert(name)
        {
            return Err(KbcError(format!(
                "unsupported or duplicate AOT native symbol {name:?}"
            )));
        }
        if signature.argument_types.len() > 8
            || signature.argument_types.iter().any(|ty| *ty != 7)
            || signature.return_types.as_slice() != [7]
        {
            return Err(KbcError(format!(
                "AOT native symbol {name:?} requires at most eight u64 arguments and one u64 result"
            )));
        }
    }
    Ok(())
}

fn c_u64_parameters(count: usize, named: bool) -> String {
    if count == 0 {
        return "void".into();
    }
    (0..count)
        .map(|index| {
            if named {
                format!("uint64_t arg{index}")
            } else {
                "uint64_t".into()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn emit_rodata(output: &mut String, bytes: &[u8]) {
    writeln!(
        output,
        "_Alignas(32) static const uint8_t kbc_rodata[{}] = {{",
        bytes.len().max(1)
    )
    .unwrap();
    if bytes.is_empty() {
        output.push_str("    0\n");
    } else {
        for (index, byte) in bytes.iter().enumerate() {
            if index % 16 == 0 {
                output.push_str("    ");
            }
            write!(output, "0x{byte:02X}, ").unwrap();
            if index % 16 == 15 || index + 1 == bytes.len() {
                output.push('\n');
            }
        }
    }
    output.push_str("};\n\n");
}

fn emit_globals(output: &mut String, bytes: &[u8]) {
    writeln!(
        output,
        "_Alignas(32) static uint8_t kbc_globals[{}] = {{",
        bytes.len().max(1)
    )
    .unwrap();
    let mut emitted = false;
    for (index, byte) in bytes.iter().enumerate().filter(|(_, byte)| **byte != 0) {
        writeln!(output, "    [{index}] = 0x{byte:02X},").unwrap();
        emitted = true;
    }
    if !emitted {
        output.push_str("    0\n");
    }
    output.push_str("};\n\n");
}

fn emit_tls(output: &mut String, bytes: &[u8]) {
    writeln!(
        output,
        "_Alignas(32) static _Thread_local uint8_t kbc_tls[{}] = {{",
        bytes.len().max(1)
    )
    .unwrap();
    if bytes.is_empty() {
        output.push_str("    0\n");
    } else {
        for (index, byte) in bytes.iter().enumerate().filter(|(_, byte)| **byte != 0) {
            writeln!(output, "    [{index}] = 0x{byte:02X},").unwrap();
        }
        if bytes.iter().all(|byte| *byte == 0) {
            output.push_str("    0\n");
        }
    }
    output.push_str("};\n\n");
}

fn emit_function(
    output: &mut String,
    module: &Module,
    function_index: usize,
    function: &Function,
    cpu: AotCpu,
    exceptions_enabled: bool,
) -> Result<(), KbcError> {
    let start = function.code_word_offset;
    let end = start + function.instruction_count;
    let words = &module.program.code[start..end];

    writeln!(
        output,
        "static inline {} kbc_fn{function_index}(uint64_t r[16], uint8_t vr[16][32]{} ) {{\n\
             \x20   const uint64_t entry_sp = r[15];",
        if exceptions_enabled { "bool" } else { "void" },
        if exceptions_enabled {
            ", kbc_exception **pending"
        } else {
            ""
        }
    )
    .unwrap();
    let signature = &module.program.signatures[function.signature_index];
    for register in v128_vector_registers(&signature.argument_types, 8) {
        writeln!(output, "    memset(vr[{register}] + 16u, 0, 16u);").unwrap();
    }
    if words.iter().any(|word| (*word >> 24) as u8 == 0x07) {
        output.push_str("    uint64_t kbc_call[16];\n    uint8_t kbc_call_vr[16][32];\n");
    }
    let mut emitted_instructions = Vec::with_capacity(words.len());
    for (pc, word) in words.iter().copied().enumerate() {
        let mut instruction_output = String::new();
        instructions::emit_instruction(
            &mut instruction_output,
            module,
            function,
            function_index,
            pc,
            word,
            cpu,
            exceptions_enabled,
        )?;
        emitted_instructions.push(instruction_output);
    }

    let mut labels = vec![false; emitted_instructions.len()];
    if let Some(entry_label) = labels.first_mut() {
        *entry_label = true;
    }
    for instruction_output in &emitted_instructions {
        for target in instruction_output.split("goto kbc_L").skip(1) {
            let digits = target
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>();
            if let Ok(target) = digits.parse::<usize>() {
                if let Some(label) = labels.get_mut(target) {
                    *label = true;
                }
            }
        }
    }

    output.push_str("    (void)vr;\n    (void)entry_sp;\n");
    if exceptions_enabled {
        output.push_str("    (void)pending;\n");
    }
    output.push_str("    goto kbc_L0;\n");
    for (pc, instruction_output) in emitted_instructions.iter().enumerate() {
        if labels[pc] {
            writeln!(output, "kbc_L{pc}: ;").unwrap();
        }
        output.push_str(instruction_output);
    }
    output.push_str("}\n\n");
    Ok(())
}

fn emitted_stack_size(module: &Module) -> usize {
    if module
        .program
        .functions
        .iter()
        .any(|function| function.frame_bytes != 0)
        || module.program.functions.iter().any(|function| {
            let start = function.code_word_offset;
            let end = start + function.instruction_count;
            module.program.code[start..end].iter().any(|word| {
                let instruction = Instruction::decode(*word);
                instruction.opcode == crate::instruction::opcode::ADD_IMMEDIATE
                    && instruction.rd() == 15
            })
        })
    {
        STACK_SIZE
    } else {
        32
    }
}

fn v128_vector_registers(value_types: &[u8], limit: usize) -> Vec<usize> {
    let mut vector_register = 0;
    let mut registers = Vec::new();
    for ty in value_types {
        if matches!(*ty, 8 | 9 | 0x11 | 0x15) {
            if *ty == 0x15 && vector_register < limit {
                registers.push(vector_register);
            }
            vector_register += 1;
        }
    }
    registers
}

pub(crate) fn vector_width(type4: u8) -> Option<usize> {
    Some(match type4 {
        0 | 1 => 1,
        2 | 3 => 2,
        4 | 5 | 8 => 4,
        6 | 7 | 9 => 8,
        _ => return None,
    })
}

fn read_rodata_u32(bytes: &[u8], offset: usize) -> Result<u32, KbcError> {
    let value = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| KbcError("AOT branch table is out of bounds".into()))?;
    Ok(u32::from_le_bytes(value.try_into().expect("4-byte slice")))
}

fn branch_target(
    pc: usize,
    immediate: u32,
    bits: u32,
    instruction_count: usize,
) -> Result<usize, KbcError> {
    let target = pc as i64 + 1 + sign_extend(immediate, bits);
    if target < 0 || target >= instruction_count as i64 {
        return Err(KbcError(format!(
            "AOT branch target is out of bounds at instruction {pc}"
        )));
    }
    Ok(target as usize)
}

pub(crate) fn sign_extend(value: u32, bits: u32) -> i64 {
    ((value << (32 - bits)) as i32 >> (32 - bits)) as i64
}

fn compare_expression(condition: u8, ra: usize, rb: usize) -> Option<String> {
    let (operator, signed) = match condition {
        0 => ("==", false),
        1 => ("!=", false),
        2 => ("<", true),
        3 => (">=", true),
        4 => ("<=", true),
        5 => (">", true),
        6 => ("<", false),
        7 => (">=", false),
        8 => ("<=", false),
        9 => (">", false),
        _ => return None,
    };
    if signed {
        Some(format!("(int64_t)r[{ra}] {operator} (int64_t)r[{rb}]"))
    } else {
        Some(format!("r[{ra}] {operator} r[{rb}]"))
    }
}

fn compare_expression_i32(condition: u8, ra: usize, rb: usize) -> Option<String> {
    let (operator, signed) = match condition {
        0 => ("==", false),
        1 => ("!=", false),
        2 => ("<", true),
        3 => (">=", true),
        4 => ("<=", true),
        5 => (">", true),
        6 => ("<", false),
        7 => (">=", false),
        8 => ("<=", false),
        9 => (">", false),
        _ => return None,
    };
    if signed {
        Some(format!(
            "(int32_t)(uint32_t)r[{ra}] {operator} (int32_t)(uint32_t)r[{rb}]"
        ))
    } else {
        Some(format!("(uint32_t)r[{ra}] {operator} (uint32_t)r[{rb}]"))
    }
}

fn memory_type(type4: u8) -> Option<(usize, bool)> {
    Some(match type4 {
        0 => (1, true),
        1 => (1, false),
        2 => (2, true),
        3 => (2, false),
        4 => (4, true),
        5 => (4, false),
        6 => (8, true),
        7 => (8, false),
        _ => return None,
    })
}

pub(crate) fn unsupported(function: usize, pc: usize, opcode: u8, detail: &str) -> KbcError {
    KbcError(format!(
        "AOT C backend does not support {detail} (function {function}, instruction {pc}, opcode 0x{opcode:02X})"
    ))
}

#[cfg(all(
    test,
    not(any(
        target_arch = "x86_64",
        target_arch = "x86",
        all(target_arch = "aarch64", target_os = "macos")
    ))
))]
mod tests {
    use super::*;

    #[test]
    fn auto_rejects_unsupported_host_but_explicit_targets_remain_available() {
        let bytes = crate::assemble(
            ".sig main_sig () -> (u64)\n.entry main\n.func main main_sig\n  ret\n.end\n",
        )
        .unwrap();
        let module = Module::parse(&bytes).unwrap();
        assert_eq!(AotCpu::Auto.name(), "unsupported");
        assert!(
            generate_c_for(&module, AotCpu::Auto)
                .unwrap_err()
                .0
                .contains("select an explicit target")
        );
        assert!(generate_c_for(&module, AotCpu::Avx2).is_ok());
    }
}
