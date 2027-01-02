use std::fmt::Write as _;

use super::*;

pub(super) fn emit(
    output: &mut String,
    module: &Module,
    _function: &Function,
    function_index: usize,
    pc: usize,
    cpu: AotCpu,
    instruction: Instruction,
) -> Result<bool, KbcError> {
    let word = instruction.canonical_word();
    let rd = instruction.rd();
    let ra = instruction.ra();
    let rb = instruction.rb();
    let vector_bytes = instruction.vector_bytes;
    let opcode = instruction.opcode;
    match opcode {
        crate::instruction::opcode::LOAD | crate::instruction::opcode::STORE => {
            let displacement = sign_extend((word >> 4) & 0xFFF, 12);
            let (width, is_signed) = memory_type((word & 0xF) as u8).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid scalar memory type")
            })?;
            writeln!(
                output,
                "    uint64_t kbc_addr_{pc} = kbc_addr_add(r[{ra}], ({displacement}LL));"
            )
            .unwrap();
            if opcode == crate::instruction::opcode::LOAD {
                writeln!(
                    output,
                    "    r[{rd}] = kbc_load(kbc_addr_{pc}, {width}u, {is_signed});"
                )
                .unwrap();
            } else {
                writeln!(output, "    kbc_store(kbc_addr_{pc}, {width}u, r[{rd}]);").unwrap();
            }
        }
        crate::instruction::opcode::LOAD_CONSTANT => {
            let offset = (word & 0x000F_FFFF) as usize;
            let bytes = module.rodata.get(offset..offset + 8).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "constant is out of bounds")
            })?;
            let value = u64::from_le_bytes(bytes.try_into().expect("8-byte slice"));
            writeln!(output, "    r[{rd}] = UINT64_C(0x{value:016X});").unwrap();
        }
        crate::instruction::opcode::LEA => {
            let displacement = sign_extend((word >> 4) & 0xFFF, 12);
            writeln!(
                output,
                "    r[{rd}] = kbc_addr_add(r[{ra}], ({displacement}LL));"
            )
            .unwrap();
        }
        crate::instruction::opcode::VECTOR_LOAD
            ..=crate::instruction::opcode::VECTOR_STORE_ALIGNED => {
            crate::aot_vector::emit_vector_instruction(output, function_index, pc, instruction)?;
        }
        crate::instruction::opcode::VECTOR_LOAD_CONSTANT => {
            let offset = (word & 0x000F_FFFF) as usize;
            let bytes = module
                .rodata
                .get(offset..offset + vector_bytes)
                .ok_or_else(|| {
                    unsupported(
                        function_index,
                        pc,
                        opcode,
                        "vector constant is out of bounds",
                    )
                })?;
            let _ = bytes;
            writeln!(
                output,
                "    memcpy(vr[{rd}], kbc_rodata + {offset}u, {vector_bytes}u);"
            )
            .unwrap();
            if vector_bytes < 32 {
                writeln!(
                    output,
                    "    memset(vr[{rd}] + {vector_bytes}u, 0, {}u);",
                    32 - vector_bytes
                )
                .unwrap();
            }
        }
        crate::instruction::opcode::VECTOR_LOAD_MASKED
        | crate::instruction::opcode::VECTOR_STORE_MASKED => {
            let displacement = sign_extend((word >> 4) & 0xFFF, 12);
            let type4 = (word & 0xF) as u8;
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid masked vector memory type",
                )
            })?;
            writeln!(
                output,
                "    uint64_t kbc_addr_{pc} = kbc_addr_add(r[{ra}], ({displacement}LL));"
            )
            .unwrap();
            if cpu == AotCpu::Arm64 && width == 4 {
                crate::aot_arm64::emit_masked_i32(output, pc, opcode, rd, vector_bytes);
            } else {
                crate::aot_vector::emit_masked_memory_fallback(
                    output,
                    pc,
                    opcode,
                    rd,
                    width,
                    vector_bytes,
                );
            }
            if opcode == crate::instruction::opcode::VECTOR_LOAD_MASKED {
                crate::aot_vector::emit_clear_upper(output, rd, vector_bytes);
            }
        }
        crate::instruction::opcode::LOAD_INDEXED | crate::instruction::opcode::STORE_INDEXED => {
            let scale = word & 0x3;
            let type4 = ((word >> 8) & 0xF) as u8;
            let (width, is_signed) = memory_type(type4).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid indexed memory type")
            })?;
            writeln!(
                output,
                "    uint64_t kbc_addr_{pc} = kbc_addr_index(r[{ra}], r[{rb}], {scale}u);"
            )
            .unwrap();
            if opcode == crate::instruction::opcode::LOAD_INDEXED {
                writeln!(
                    output,
                    "    r[{rd}] = kbc_load(kbc_addr_{pc}, {width}u, {is_signed});"
                )
                .unwrap();
            } else {
                writeln!(output, "    kbc_store(kbc_addr_{pc}, {width}u, r[{rd}]);").unwrap();
            }
        }
        crate::instruction::opcode::LEA_GLOBAL => {
            let offset = (word & 0x000F_FFFF) as usize;
            writeln!(
                output,
                "    r[{rd}] = (uint64_t)(uintptr_t)(kbc_globals + {offset}u);"
            )
            .unwrap();
        }
        crate::instruction::opcode::LEA_FUNCTION => {
            let target = (word & 0x000F_FFFF) as usize;
            if target >= module.program.functions.len() {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid function address",
                ));
            }
            writeln!(output, "    r[{rd}] = UINT64_C({target});").unwrap();
        }
        crate::instruction::opcode::TLS_ADDRESS => {
            let offset = word & 0x000F_FFFF;
            writeln!(
                output,
                "    r[{rd}] = (uint64_t)(uintptr_t)(kbc_tls + {offset}u);"
            )
            .unwrap();
        }
        _ => unreachable!("unexpected instruction family"),
    }
    Ok(false)
}
