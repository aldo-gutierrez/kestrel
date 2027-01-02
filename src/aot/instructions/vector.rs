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
        0x4C..=0x6F | 0x80 | 0x82 | 0x84 | 0x86 => {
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
