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
        0x00..=0x07 | 0x09..=0x0E | 0x76..=0x79 => control::emit(
            output,
            module,
            function,
            function_index,
            pc,
            cpu,
            exceptions_enabled,
            instruction,
        )?,
        0x28..=0x32 | 0x70..=0x74 => memory::emit(
            output,
            module,
            function,
            function_index,
            pc,
            cpu,
            instruction,
        )?,
        0x4C..=0x6F | 0x80 | 0x82 | 0x84 | 0x86 => vector::emit(
            output,
            module,
            function,
            function_index,
            pc,
            cpu,
            instruction,
        )?,
        0x10..=0x27 | 0x38..=0x4B | 0x75 | 0x7A..=0x7D => scalar::emit(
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
