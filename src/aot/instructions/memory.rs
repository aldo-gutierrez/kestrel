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
        0x28 | 0x29 => {
            let displacement = sign_extend((word >> 4) & 0xFFF, 12);
            let (width, is_signed) = memory_type((word & 0xF) as u8).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid scalar memory type")
            })?;
            writeln!(
                output,
                "    uint64_t kbc_addr_{pc} = kbc_addr_add(r[{ra}], ({displacement}LL));"
            )
            .unwrap();
            if opcode == 0x28 {
                writeln!(
                    output,
                    "    r[{rd}] = kbc_load(kbc_addr_{pc}, {width}u, {is_signed});"
                )
                .unwrap();
            } else {
                writeln!(output, "    kbc_store(kbc_addr_{pc}, {width}u, r[{rd}]);").unwrap();
            }
        }
        0x2A => {
            let offset = (word & 0x000F_FFFF) as usize;
            let bytes = module.rodata.get(offset..offset + 8).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "constant is out of bounds")
            })?;
            let value = u64::from_le_bytes(bytes.try_into().expect("8-byte slice"));
            writeln!(output, "    r[{rd}] = UINT64_C(0x{value:016X});").unwrap();
        }
        0x2B => {
            let displacement = sign_extend((word >> 4) & 0xFFF, 12);
            writeln!(
                output,
                "    r[{rd}] = kbc_addr_add(r[{ra}], ({displacement}LL));"
            )
            .unwrap();
        }
        0x2C..=0x2F => {
            crate::aot_vector::emit_vector_instruction(output, function_index, pc, instruction)?;
        }
        0x30 => {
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
        0x31 | 0x32 => {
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
            if opcode == 0x31 {
                crate::aot_vector::emit_clear_upper(output, rd, vector_bytes);
            }
        }
        0x70 | 0x71 => {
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
            if opcode == 0x70 {
                writeln!(
                    output,
                    "    r[{rd}] = kbc_load(kbc_addr_{pc}, {width}u, {is_signed});"
                )
                .unwrap();
            } else {
                writeln!(output, "    kbc_store(kbc_addr_{pc}, {width}u, r[{rd}]);").unwrap();
            }
        }
        0x72 => {
            let offset = (word & 0x000F_FFFF) as usize;
            writeln!(
                output,
                "    r[{rd}] = (uint64_t)(uintptr_t)(kbc_globals + {offset}u);"
            )
            .unwrap();
        }
        0x73 => {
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
        0x74 => {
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
