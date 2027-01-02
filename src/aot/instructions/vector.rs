use super::*;

pub(super) fn emit(
    output: &mut String,
    module: &Module,
    function: &Function,
    function_index: usize,
    pc: usize,
    cpu: AotCpu,
    instruction: Instruction,
) -> Result<bool, KbcError> {
    let opcode = instruction.opcode;
    match opcode {
        crate::instruction::opcode::VECTOR_MOVE..=crate::instruction::opcode::VECTOR_POPCOUNT
        | crate::instruction::opcode::VECTOR_EXTENDED_MULTIPLY
        | crate::instruction::opcode::VECTOR_Q15_MULTIPLY
        | crate::instruction::opcode::VECTOR_DOT2
        | crate::instruction::opcode::VECTOR_EXTENDED_ADD_PAIR => {
            if cpu != AotCpu::Arm64
                || !crate::aot_arm64::emit_vector_instruction(
                    output,
                    module,
                    function,
                    pc,
                    instruction,
                )?
            {
                crate::aot_vector::emit_vector_instruction(
                    output,
                    function_index,
                    pc,
                    instruction,
                )?;
            }
        }
        _ => unreachable!("unexpected instruction family"),
    }
    Ok(false)
}
