use std::fmt::Write as _;

use super::*;

fn emit_vector_gather(
    output: &mut String,
    pc: usize,
    rd: usize,
    base_reg: usize,
    index_reg: usize,
    type4: u8,
    flags: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width = vector_width(type4).ok_or_else(|| KbcError("invalid vector gather type".into()))?;
    let lanes = vector_bytes / width;
    let scale = flags & 3;
    let masked = flags & 4 != 0;
    let unsigned_index = flags & 8 != 0;
    crate::aot_vector::emit_vector_gather_scalar(
        output,
        pc,
        rd,
        base_reg,
        index_reg,
        width,
        lanes,
        scale,
        masked,
        unsigned_index,
    );
    Ok(())
}

pub(super) fn emit_instruction(
    output: &mut String,
    _function_index: usize,
    pc: usize,
    instruction: Instruction,
) -> Result<(), KbcError> {
    let word = instruction.canonical_word();
    let rd = instruction.rd();
    let ra = instruction.ra();
    let rb = instruction.rb();
    let vector_bytes = instruction.vector_bytes;
    let opcode = instruction.opcode;
    match opcode {
        crate::instruction::opcode::VECTOR_LOAD
            ..=crate::instruction::opcode::VECTOR_STORE_ALIGNED => {
            let displacement = sign_extend((word >> 4) & 0xFFF, 12);
            let address = format!("kbc_addr_{pc}");
            writeln!(
                output,
                "    uint64_t {address} = kbc_addr_add(r[{ra}], ({displacement}LL));"
            )
            .unwrap();
            if vector_bytes == 16 {
                let is_load = matches!(opcode, 0x2C | 0x2D);
                if opcode == crate::instruction::opcode::VECTOR_LOAD_ALIGNED
                    || opcode == crate::instruction::opcode::VECTOR_STORE_ALIGNED
                {
                    writeln!(
                        output,
                        "    if (((uintptr_t){address} & 15u) != 0) kbc_fail(\"aligned v128 access address is not 16-byte aligned\");"
                    )
                    .unwrap();
                }
                writeln!(
                    output,
                    "    {} *kbc_ptr_{pc} = kbc_{}_ptr({address}, 16u);",
                    if is_load { "const uint8_t" } else { "uint8_t" },
                    if is_load { "read" } else { "write" }
                )
                .unwrap();
                if is_load {
                    writeln!(
                        output,
                        "    memcpy(vr[{rd}], kbc_ptr_{pc}, 16u);\n\
                         \x20   memset(vr[{rd}] + 16u, 0, 16u);"
                    )
                    .unwrap();
                } else {
                    writeln!(output, "    memcpy(kbc_ptr_{pc}, vr[{rd}], 16u);").unwrap();
                }
                return Ok(());
            }
            if opcode == crate::instruction::opcode::VECTOR_LOAD
                || opcode == crate::instruction::opcode::VECTOR_LOAD_ALIGNED
            {
                if opcode == crate::instruction::opcode::VECTOR_LOAD_ALIGNED {
                    writeln!(
                        output,
                        "    if (((uintptr_t){address} & 31u) != 0) kbc_fail(\"aligned vector load address is not 32-byte aligned\");"
                    )
                    .unwrap();
                }
                writeln!(
                    output,
                    "    const uint8_t *kbc_ptr_{pc} = kbc_read_ptr({address}, 32);"
                )
                .unwrap();
                let load_intrinsic = if opcode == crate::instruction::opcode::VECTOR_LOAD_ALIGNED {
                    "_mm256_load_si256"
                } else {
                    "_mm256_loadu_si256"
                };
                writeln!(
                    output,
                    "    _mm256_storeu_si256((__m256i *)(void *)vr[{rd}], {load_intrinsic}((const __m256i *)(const void *)kbc_ptr_{pc}));"
                )
                .unwrap();
            } else {
                if opcode == crate::instruction::opcode::VECTOR_STORE_ALIGNED {
                    writeln!(
                        output,
                        "    if (((uintptr_t){address} & 31u) != 0) kbc_fail(\"aligned vector store address is not 32-byte aligned\");"
                    )
                    .unwrap();
                }
                writeln!(
                    output,
                    "    uint8_t *kbc_ptr_{pc} = kbc_write_ptr({address}, 32);"
                )
                .unwrap();
                let store_intrinsic = if opcode == crate::instruction::opcode::VECTOR_STORE_ALIGNED
                {
                    "_mm256_store_si256"
                } else {
                    "_mm256_storeu_si256"
                };
                writeln!(
                    output,
                    "    {store_intrinsic}((__m256i *)(void *)kbc_ptr_{pc}, _mm256_loadu_si256((const __m256i *)(const void *)vr[{rd}]));"
                )
                .unwrap();
            }
        }
        crate::instruction::opcode::VECTOR_GATHER => emit_vector_gather(
            output,
            pc,
            rd,
            ra,
            rb,
            instruction.type4(),
            instruction.flags(),
            vector_bytes,
        )?,
        _ => unreachable!("unexpected vector opcode for this family"),
    }
    Ok(())
}
