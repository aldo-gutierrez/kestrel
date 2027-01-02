use std::fmt::Write as _;

use super::*;

pub(super) fn emit(
    output: &mut String,
    module: &Module,
    function: &Function,
    function_index: usize,
    pc: usize,
    _cpu: AotCpu,
    exceptions_enabled: bool,
    instruction: Instruction,
) -> Result<bool, KbcError> {
    let word = instruction.canonical_word();
    let rd = instruction.rd();
    let ra = instruction.ra();
    let rb = instruction.rb();
    let next = pc + 1;
    let opcode = instruction.opcode;
    match opcode {
        0x00 => writeln!(output, "    ;").unwrap(),
        0x01 => writeln!(output, "    kbc_trap({}u);", word & 0x000F_FFFF).unwrap(),
        0x02 => {
            let target = branch_target(pc, word & 0x00FF_FFFF, 24, function.instruction_count)?;
            writeln!(output, "    goto kbc_L{target};").unwrap();
        }
        0x03 => {
            let condition = word as u8 & 0xF;
            let target = branch_target(pc, (word >> 4) & 0xFFF, 12, function.instruction_count)?;
            let branch_ra = ((word >> 20) & 0xF) as usize;
            let branch_rb = ((word >> 16) & 0xF) as usize;
            let expression =
                compare_expression(condition, branch_ra, branch_rb).ok_or_else(|| {
                    unsupported(function_index, pc, opcode, "invalid integer comparison")
                })?;
            writeln!(
                output,
                "    if ({expression}) goto kbc_L{target}; else goto kbc_L{next};"
            )
            .unwrap();
        }
        0x06 => {
            let condition = word as u8 & 0x7;
            let type4 = if word & 0x8 == 0 { 8 } else { 9 };
            let target = branch_target(pc, (word >> 4) & 0xFFF, 12, function.instruction_count)?;
            let operator = match condition {
                0 => "==",
                1 => "!=",
                2 => "<",
                3 => ">=",
                4 => "<=",
                5 => ">",
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid floating-point branch condition",
                    ));
                }
            };
            let getter = if type4 == 8 {
                "kbc_get_f32"
            } else {
                "kbc_get_f64"
            };
            writeln!(
                output,
                "    if ({getter}(vr, {rd}) {operator} {getter}(vr, {ra})) goto kbc_L{target}; else goto kbc_L{next};"
            )
            .unwrap();
        }
        0x04 | 0x05 => {
            let target = branch_target(pc, word & 0x000F_FFFF, 20, function.instruction_count)?;
            let comparison = if opcode == 0x04 { "==" } else { "!=" };
            writeln!(
                output,
                "    if (r[{rd}] {comparison} 0) goto kbc_L{target}; else goto kbc_L{next};"
            )
            .unwrap();
        }
        0x07 => {
            let target = (word & 0x00FF_FFFF) as usize;
            if target >= module.program.functions.len() {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid direct call",
                ));
            }
            let callee_saved_mask = module.program.functions[target].callee_saved_mask;
            let target_signature =
                &module.program.signatures[module.program.functions[target].signature_index];
            writeln!(
                output,
                "    if ((r[15] & 31u) != 0) kbc_fail(\"stack pointer is not 32-byte aligned at call\");\n\
                     \x20   memset(kbc_call, 0, sizeof(kbc_call));\n\
                     \x20   memcpy(kbc_call, r, 8u * sizeof(uint64_t));\n\
                     \x20   memcpy(kbc_call + 10, r + 10, 4u * sizeof(uint64_t));\n\
                     \x20   kbc_call[15] = r[15];\n\
                     \x20   memcpy(kbc_call_vr, vr, sizeof(kbc_call_vr));"
            )
            .unwrap();
            for register in v128_vector_registers(&target_signature.argument_types, 8) {
                writeln!(output, "    memset(kbc_call_vr[{register}] + 16u, 0, 16u);").unwrap();
            }
            if exceptions_enabled {
                writeln!(
                    output,
                    "    if (!kbc_fn{target}(kbc_call, kbc_call_vr, pending)) {{"
                )
                .unwrap();
                emit_exception_dispatch(output, module, function_index, pc, "        ")?;
                output.push_str("    }\n");
            } else {
                writeln!(output, "    kbc_fn{target}(kbc_call, kbc_call_vr);").unwrap();
            }
            // The caller's registers remain unchanged until the callee returns.
            for register in 10..=13 {
                if callee_saved_mask & (1 << register) != 0 {
                    writeln!(output, "    kbc_call[{register}] = r[{register}];").unwrap();
                }
                if callee_saved_mask & (1 << (register + 16)) != 0 {
                    writeln!(
                        output,
                        "    memcpy(kbc_call_vr[{register}], vr[{register}], 32);"
                    )
                    .unwrap();
                }
            }
            writeln!(
                output,
                "    kbc_call[15] = r[15];\n\
                     \x20   memcpy(r, kbc_call, sizeof(kbc_call));\n\
                     \x20   memcpy(vr, kbc_call_vr, sizeof(kbc_call_vr));\n\
                     \x20   goto kbc_L{next};"
            )
            .unwrap();
        }
        0x09 => {
            let import_index = (word & 0x00FF_FFFF) as usize;
            let import = &module.program.imports[import_index];
            let signature = &module.program.signatures[import.signature_index];
            let arguments = (0..signature.argument_types.len())
                .map(|index| format!("r[{index}]"))
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(
                output,
                "    if ((r[15] & 31u) != 0) kbc_fail(\"stack pointer is not 32-byte aligned at call.ffi\");\n\
                 \x20   fenv_t kbc_fenv_{pc};\n\
                 \x20   if (fegetenv(&kbc_fenv_{pc}) != 0) kbc_fail(\"could not save floating-point environment\");\n\
                 \x20   r[0] = {}({arguments});\n\
                 \x20   if (fesetenv(&kbc_fenv_{pc}) != 0) kbc_fail(\"could not restore floating-point environment\");",
                import.name
            )
            .unwrap();
        }
        0x0A => {
            let signature = &module.program.signatures[function.signature_index];
            for register in v128_vector_registers(&signature.return_types, 2) {
                writeln!(output, "    memset(vr[{register}] + 16u, 0, 16u);").unwrap();
            }
            writeln!(
                output,
                "    if (r[15] != entry_sp) kbc_fail(\"function returned with an unbalanced stack pointer\");"
            )
            .unwrap();
            output.push_str(if exceptions_enabled {
                "    return true;\n"
            } else {
                "    return;\n"
            });
        }
        0x0B => {
            let condition = word as u8 & 0xF;
            let expression = (if (word >> 8) & 0xF == 4 {
                compare_expression_i32(condition, ra, rb)
            } else {
                compare_expression(condition, ra, rb)
            })
            .ok_or_else(|| unsupported(function_index, pc, opcode, "invalid integer comparison"))?;
            writeln!(output, "    r[{rd}] = (uint64_t)({expression});").unwrap();
        }
        0x0C => {
            let rc = ((word >> 8) & 0xF) as usize;
            writeln!(output, "    r[{rd}] = r[{rc}] != 0 ? r[{ra}] : r[{rb}];").unwrap();
        }
        0x0D => {
            let offset = (word & 0x000F_FFFF) as usize;
            let count = read_rodata_u32(&module.rodata, offset)?;
            let default = read_rodata_u32(&module.rodata, offset + 4)? as usize;
            if default >= function.instruction_count {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid branch-table default",
                ));
            }
            writeln!(output, "    switch (r[{rd}]) {{").unwrap();
            for index in 0..count as usize {
                let target = read_rodata_u32(&module.rodata, offset + 8 + index * 4)? as usize;
                if target >= function.instruction_count {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid branch-table target",
                    ));
                }
                writeln!(output, "    case {index}: goto kbc_L{target};").unwrap();
            }
            writeln!(output, "    default: goto kbc_L{default};\n    }}").unwrap();
        }
        0x0E => {
            return Err(unsupported(
                function_index,
                pc,
                opcode,
                "tail calls are not yet supported",
            ));
        }
        0x76 => {
            let condition = word as u8 & 0xF;
            let expression = compare_expression(condition, rd, ra).ok_or_else(|| {
                unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid conditional trap comparison",
                )
            })?;
            let code = (word >> 4) & 0xFFF;
            writeln!(output, "    if ({expression}) kbc_trap({code}u);").unwrap();
        }
        0x77 => {
            let tag_index = word & 0x000F_FFFF;
            writeln!(
                output,
                "    if (*pending != NULL) kbc_fail(\"nested pending KBC exception\");\n\
                     \x20   *pending = kbc_exception_create({tag_index}u, r, vr);"
            )
            .unwrap();
            let tag = &module.program.tags[tag_index as usize];
            let signature = &module.program.signatures[tag.signature_index];
            for register in v128_vector_registers(&signature.argument_types, 8) {
                writeln!(
                    output,
                    "    memset((*pending)->vector_payload[{register}] + 16u, 0, 16u);"
                )
                .unwrap();
            }
            emit_exception_dispatch(output, module, function_index, pc, "    ")?;
        }
        0x78 => {
            writeln!(
                output,
                "    if (*pending != NULL) kbc_fail(\"nested pending KBC exception\");\n\
                     \x20   *pending = kbc_exception_take(r[{ra}]);"
            )
            .unwrap();
            emit_exception_dispatch(output, module, function_index, pc, "    ")?;
        }
        0x79 => {
            writeln!(
                output,
                "    if (r[{ra}] != 0) kbc_exception_release(kbc_exception_take(r[{ra}]));"
            )
            .unwrap();
        }
        _ => unreachable!("unexpected instruction family"),
    }
    Ok(false)
}
