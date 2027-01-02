mod conversions;
mod memory;
mod operations;

use std::fmt::Write as _;

use crate::{Function, Instruction, KbcError, Module, aot_vector::emit_clear_upper};

pub(crate) use memory::emit_masked_i32;

pub(crate) fn emit_header(output: &mut String, needs_sse2_compat: bool) {
    output.push_str(include_str!("aot_arm64.h"));
    output.push_str(include_str!("aot_x86_avx_compat.h"));
    output.push_str(include_str!("aot_x86_sse41_compat.h"));
    if needs_sse2_compat {
        output.push_str(include_str!("aot_x86_sse2_compat.h"));
    }
}

/// Returns false when the instruction needs the shared compatibility lowering.
pub(crate) fn emit_vector_instruction(
    output: &mut String,
    module: &Module,
    function: &Function,
    pc: usize,
    instruction: Instruction,
) -> Result<bool, KbcError> {
    match instruction.opcode {
        crate::instruction::opcode::VECTOR_CONVERT_INT_TO_FLOAT
        | crate::instruction::opcode::VECTOR_CONVERT_FLOAT_TO_INT
        | crate::instruction::opcode::VECTOR_WIDEN
        | crate::instruction::opcode::VECTOR_NARROW => {
            conversions::emit_instruction(output, pc, instruction)
        }
        crate::instruction::opcode::VECTOR_GATHER => {
            memory::emit_instruction(output, pc, instruction)
        }
        _ => operations::emit_instruction(
            output,
            pc,
            instruction,
            add_in_vector_chain(module, function, pc, instruction),
        ),
    }
}

fn add_in_vector_chain(
    module: &Module,
    function: &Function,
    pc: usize,
    instruction: Instruction,
) -> bool {
    if instruction.opcode != 0x4D || !matches!(instruction.type4(), 4 | 5) {
        return false;
    }
    let start = function.code_word_offset;
    let words = &module.program.code[start..start + function.instruction_count];
    let previous = pc
        .checked_sub(1)
        .map(|index| Instruction::decode(words[index]));
    let next = words.get(pc + 1).copied().map(Instruction::decode);
    // Keep dependent NEON operations together without changing isolated adds.
    previous.is_some_and(|op| {
        matches!(op.opcode, 0x31 | 0x54 | 0x5E | 0x62 | 0x63)
            && op.vector_bytes == instruction.vector_bytes
            && (op.rd() == instruction.ra() || op.rd() == instruction.rb())
    }) || next.is_some_and(|op| {
        op.vector_bytes == instruction.vector_bytes
            && match op.opcode {
                crate::instruction::opcode::VECTOR_STORE_MASKED => op.rd() == instruction.rd(),
                crate::instruction::opcode::VECTOR_BITWISE => {
                    op.ra() == instruction.rd() || (op.flags() != 3 && op.rb() == instruction.rd())
                }
                crate::instruction::opcode::VECTOR_SELECT
                | crate::instruction::opcode::VECTOR_ZIP
                | crate::instruction::opcode::VECTOR_UNZIP => {
                    op.ra() == instruction.rd() || op.rb() == instruction.rd()
                }
                _ => false,
            }
    })
}

fn neon_load_as(
    register: usize,
    offset: usize,
    signedness: &str,
    bits: usize,
    source_bytes: usize,
) -> String {
    let load = if source_bytes == 8 {
        format!("vcombine_u8(vld1_u8(vr[{register}] + {offset}u), vdup_n_u8(0))")
    } else {
        format!("vld1q_u8(vr[{register}] + {offset}u)")
    };
    if signedness == "u" && bits == 8 {
        load
    } else {
        format!("vreinterpretq_{signedness}{bits}_u8({load})")
    }
}

fn emit_binary_halves<F>(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    vector_bytes: usize,
    expression: F,
) where
    F: Fn(&str, &str) -> String,
{
    for half in 0..vector_bytes / 16 {
        let a = format!("kbc_a_{pc}_{half}");
        let b = format!("kbc_b_{pc}_{half}");
        let expression = expression(&a, &b);
        emit_load_half(output, ra, half, &a);
        emit_load_half(output, rb, half, &b);
        writeln!(
            output,
            "    const uint8x16_t kbc_result_{pc}_{half} = {expression};"
        )
        .unwrap();
    }

    emit_result_halves(output, pc, rd, vector_bytes, "kbc_result");
}

fn emit_unary_halves<F>(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    vector_bytes: usize,
    expression: F,
) where
    F: Fn(&str) -> String,
{
    for half in 0..vector_bytes / 16 {
        let input = format!("kbc_input_{pc}_{half}");
        let expression = expression(&input);
        emit_load_half(output, ra, half, &input);
        writeln!(
            output,
            "    const uint8x16_t kbc_unary_{pc}_{half} = {expression};"
        )
        .unwrap();
    }
    emit_result_halves(output, pc, rd, vector_bytes, "kbc_unary");
}

fn emit_load_half(output: &mut String, register: usize, half: usize, name: &str) {
    writeln!(
        output,
        "    const uint8x16_t {name} = vld1q_u8(vr[{register}] + {}u);",
        half * 16
    )
    .unwrap();
}

fn emit_result_halves(
    output: &mut String,
    pc: usize,
    rd: usize,
    vector_bytes: usize,
    result: &str,
) {
    // Store only after every half has been computed so register aliases are safe.
    for half in 0..vector_bytes / 16 {
        writeln!(
            output,
            "    vst1q_u8(vr[{rd}] + {}u, {result}_{pc}_{half});",
            half * 16
        )
        .unwrap();
    }
    emit_clear_upper(output, rd, vector_bytes);
}
