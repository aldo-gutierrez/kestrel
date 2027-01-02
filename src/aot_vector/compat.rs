//! Shared intrinsic-shaped lowering for x86 targets and ARM64 compatibility headers.

mod arithmetic;
mod conversions;
mod masks;
mod memory;
mod permutations;
mod runtime;

pub(crate) use runtime::{RuntimeRequirements, emit_pause, emit_runtime_helpers};

use std::fmt::Write as _;

use crate::{
    Instruction, KbcError,
    aot::{sign_extend, unsupported, vector_width},
};

pub(crate) fn emit_vector_instruction(
    output: &mut String,
    function_index: usize,
    pc: usize,
    instruction: Instruction,
) -> Result<(), KbcError> {
    let word = instruction.canonical_word();
    let opcode = instruction.opcode;
    let rd = instruction.rd();
    let vector_bytes = instruction.vector_bytes;

    match opcode {
        crate::instruction::opcode::VECTOR_LOAD
            ..=crate::instruction::opcode::VECTOR_STORE_ALIGNED
        | crate::instruction::opcode::VECTOR_GATHER => {
            memory::emit_instruction(output, function_index, pc, instruction)?
        }
        crate::instruction::opcode::VECTOR_COMPARE..=crate::instruction::opcode::VECTOR_INSERT => {
            masks::emit_instruction(output, function_index, pc, instruction)?
        }
        crate::instruction::opcode::VECTOR_ZIP..=crate::instruction::opcode::VECTOR_REDUCE => {
            permutations::emit_instruction(output, function_index, pc, instruction)?
        }
        crate::instruction::opcode::VECTOR_CONVERT_INT_TO_FLOAT
            ..=crate::instruction::opcode::VECTOR_NARROW => {
            conversions::emit_instruction(output, function_index, pc, instruction)?
        }
        crate::instruction::opcode::VECTOR_MOVE
            ..=crate::instruction::opcode::VECTOR_SHIFT_VECTOR
        | crate::instruction::opcode::VECTOR_AVERAGE
        | crate::instruction::opcode::VECTOR_DOT4
        | crate::instruction::opcode::VECTOR_POPCOUNT
        | crate::instruction::opcode::VECTOR_EXTENDED_MULTIPLY
        | crate::instruction::opcode::VECTOR_Q15_MULTIPLY
        | crate::instruction::opcode::VECTOR_DOT2
        | crate::instruction::opcode::VECTOR_EXTENDED_ADD_PAIR => {
            arithmetic::emit_instruction(output, function_index, pc, instruction)?
        }
        _ => unreachable!("non-vector opcode routed to the compatibility backend"),
    }
    if matches!(
        opcode,
        crate::instruction::opcode::VECTOR_LOAD..=crate::instruction::opcode::VECTOR_STORE_ALIGNED
    ) {
        return Ok(());
    }
    if vector_bytes == 16 {
        let result_register = match opcode {
            crate::instruction::opcode::VECTOR_MASK_TEST => None,
            crate::instruction::opcode::VECTOR_COMPARE
                ..=crate::instruction::opcode::VECTOR_MASK_OPERATION => Some(14),
            crate::instruction::opcode::VECTOR_EXTRACT if word & 0x80 == 0 => None,
            _ => Some(rd),
        };
        if let Some(register) = result_register {
            crate::aot_vector::emit_clear_upper(output, register, vector_bytes);
        }
    }
    Ok(())
}

fn emit_vector_load(reg: usize) -> String {
    format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{reg}])")
}

fn emit_vector_store(output: &mut String, reg: usize, expression: String) {
    writeln!(
        output,
        "    _mm256_storeu_si256((__m256i *)(void *)vr[{reg}], {expression});"
    )
    .unwrap();
}

fn emit_vector_copy(output: &mut String, rd: usize, ra: usize) {
    emit_vector_store(output, rd, emit_vector_load(ra));
}

fn emit_commented_scalar(output: &mut String, scalar: &str) {
    output.push_str("    /* Scalar fallback retained for reference:\n");
    for line in scalar.lines() {
        writeln!(output, "     * {line}").unwrap();
    }
    output.push_str("     */\n");
}
