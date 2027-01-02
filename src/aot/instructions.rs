mod control;
mod memory;
mod scalar;
mod vector;

use super::*;

use super::exceptions::emit_exception_dispatch;

pub(super) fn emit_instruction(
    output: &mut String,
    module: &Module,
    function: &Function,
    function_index: usize,
    pc: usize,
    word: u32,
    cpu: AotCpu,
    exceptions_enabled: bool,
) -> Result<(), KbcError> {
    let instruction = Instruction::decode(word);
    let opcode = instruction.opcode;

    let _ = match opcode {
        crate::instruction::opcode::NOP..=crate::instruction::opcode::CALL
        | crate::instruction::opcode::CALL_FFI..=crate::instruction::opcode::CALL_TAIL
        | crate::instruction::opcode::TRAP_CONDITIONAL
            ..=crate::instruction::opcode::EXCEPTION_DROP => control::emit(
            output,
            module,
            function,
            function_index,
            pc,
            cpu,
            exceptions_enabled,
            instruction,
        )?,
        crate::instruction::opcode::LOAD..=crate::instruction::opcode::VECTOR_STORE_MASKED
        | crate::instruction::opcode::LOAD_INDEXED..=crate::instruction::opcode::TLS_ADDRESS => {
            memory::emit(
                output,
                module,
                function,
                function_index,
                pc,
                cpu,
                instruction,
            )?
        }
        crate::instruction::opcode::VECTOR_MOVE..=crate::instruction::opcode::VECTOR_POPCOUNT
        | crate::instruction::opcode::VECTOR_EXTENDED_MULTIPLY
        | crate::instruction::opcode::VECTOR_Q15_MULTIPLY
        | crate::instruction::opcode::VECTOR_DOT2
        | crate::instruction::opcode::VECTOR_EXTENDED_ADD_PAIR => vector::emit(
            output,
            module,
            function,
            function_index,
            pc,
            cpu,
            instruction,
        )?,
        crate::instruction::opcode::MOVE..=crate::instruction::opcode::BITCAST
        | crate::instruction::opcode::FLOAT_ADD..=crate::instruction::opcode::ROTATE_RIGHT
        | crate::instruction::opcode::ALU_OVERFLOW
        | crate::instruction::opcode::PAUSE..=crate::instruction::opcode::CRC32C => scalar::emit(
            output,
            module,
            function,
            function_index,
            pc,
            cpu,
            instruction,
        )?,
        _ => {
            return Err(unsupported(
                function_index,
                pc,
                opcode,
                "instruction has no C lowering",
            ));
        }
    };
    Ok(())
}
