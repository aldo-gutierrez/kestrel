use super::{
    Function, GPR_F32_SELECTOR, I32_SELECTOR, Instruction, KbcError, Signature,
    check_gpr_destination, check_gpr_register, check_memory_base_register, check_target,
    check_vr_register, error, lane_width, read_u32, sign_extend, validate_callable_signature,
    validate_register_only_signature,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn verify_code(
    code: &[u32],
    functions: &[Function],
    signatures: &[Signature],
    rodata: &[u8],
    global_size: usize,
    tls_size: usize,
    imports_count: usize,
    tags_count: usize,
) -> Result<(), KbcError> {
    for (function_index, function) in functions.iter().enumerate() {
        let start = function.code_word_offset;
        let end = start + function.instruction_count;
        let body = &code[start..end];
        for (pc, word) in body.iter().copied().enumerate() {
            let instruction = Instruction::decode(word);
            let opcode = instruction.opcode;
            let vector_bytes = instruction.vector_bytes;
            let rd = instruction.rd();
            let ra = instruction.ra();
            let rb = instruction.rb();
            let type4 = instruction.type4();
            let flags = instruction.flags();

            match opcode {
                crate::instruction::opcode::NOP | crate::instruction::opcode::RETURN => {
                    if word & 0x00FF_FFFF != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: unused bits must be zero"
                        )));
                    }
                }
                crate::instruction::opcode::TRAP => {
                    if rd != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: trap rd must be zero"
                        )));
                    }
                }
                crate::instruction::opcode::JMP => {
                    let offset = sign_extend(word & 0x00FF_FFFF, 24);
                    check_target(function, pc, offset, function_index)?;
                }
                crate::instruction::opcode::BRANCH => {
                    if word & 0xF > 9 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid condition"
                        )));
                    }
                    check_gpr_register(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_target(
                        function,
                        pc,
                        sign_extend((word >> 4) & 0xFFF, 12),
                        function_index,
                    )?;
                }
                crate::instruction::opcode::BRANCH_FLOAT => {
                    let condition = (word & 0xF) as u8;
                    if condition & 0x7 > 5 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid floating-point branch condition"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_target(
                        function,
                        pc,
                        sign_extend((word >> 4) & 0xFFF, 12),
                        function_index,
                    )?;
                }
                crate::instruction::opcode::TRAP_CONDITIONAL => {
                    if word & 0xF > 9 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid trap.cond condition"
                        )));
                    }
                    check_gpr_register(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                crate::instruction::opcode::BRANCH_ZERO
                | crate::instruction::opcode::BRANCH_NONZERO => {
                    check_gpr_register(rd, pc)?;
                    check_target(
                        function,
                        pc,
                        sign_extend(word & 0x000F_FFFF, 20),
                        function_index,
                    )?;
                }
                crate::instruction::opcode::CALL | crate::instruction::opcode::CALL_TAIL => {
                    let target = (word & 0x00FF_FFFF) as usize;
                    let callee = functions.get(target).ok_or_else(|| {
                        error(format!(
                            "function {function_index}, instruction {pc}: call target is out of bounds"
                        ))
                    })?;
                    let callee_signature = &signatures[callee.signature_index];
                    validate_callable_signature(
                        callee_signature,
                        opcode == crate::instruction::opcode::CALL_TAIL,
                        function_index,
                        pc,
                    )?;
                    if opcode == crate::instruction::opcode::CALL_TAIL {
                        let caller_signature = &signatures[function.signature_index];
                        validate_register_only_signature(caller_signature, function_index, pc)?;
                        if caller_signature.return_types != callee_signature.return_types {
                            return Err(error(format!(
                                "function {function_index}, instruction {pc}: tail-call return signature mismatch"
                            )));
                        }
                    }
                }
                crate::instruction::opcode::CALL_FFI => {
                    if (word & 0x00FF_FFFF) as usize >= imports_count {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: foreign import index is out of bounds"
                        )));
                    }
                }
                crate::instruction::opcode::CALL_INDIRECT => {
                    check_gpr_register(ra, pc)?;
                    match rd {
                        0 => {
                            if word & 0xFFFF != 0 {
                                return Err(error(format!(
                                    "function {function_index}, instruction {pc}: invalid indirect call encoding"
                                )));
                            }
                        }
                        1 => {
                            let expected_index = (word & 0xFFFF) as usize;
                            let expected = signatures.get(expected_index).ok_or_else(|| {
                                error(format!(
                                    "function {function_index}, instruction {pc}: typed indirect call signature is out of bounds"
                                ))
                            })?;
                            validate_callable_signature(expected, false, function_index, pc)?;
                        }
                        _ => {
                            return Err(error(format!(
                                "function {function_index}, instruction {pc}: invalid indirect call encoding"
                            )));
                        }
                    }
                }
                crate::instruction::opcode::CALL_INDIRECT_TAIL => {
                    if ra == 15 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid indirect tail-call encoding"
                        )));
                    }
                    check_gpr_register(ra, pc)?;
                    let caller_signature = &signatures[function.signature_index];
                    validate_register_only_signature(caller_signature, function_index, pc)?;
                    match rd {
                        0 => {
                            if word & 0xFFFF != 0 {
                                return Err(error(format!(
                                    "function {function_index}, instruction {pc}: invalid indirect tail-call encoding"
                                )));
                            }
                        }
                        1 => {
                            let expected_index = (word & 0xFFFF) as usize;
                            let expected = signatures.get(expected_index).ok_or_else(|| {
                                error(format!(
                                    "function {function_index}, instruction {pc}: typed indirect tail-call signature is out of bounds"
                                ))
                            })?;
                            validate_callable_signature(expected, true, function_index, pc)?;
                            if caller_signature.return_types != expected.return_types {
                                return Err(error(format!(
                                    "function {function_index}, instruction {pc}: typed indirect tail-call return signature mismatch"
                                )));
                            }
                        }
                        _ => {
                            return Err(error(format!(
                                "function {function_index}, instruction {pc}: invalid indirect tail-call encoding"
                            )));
                        }
                    }
                }
                crate::instruction::opcode::SET_CONDITION => {
                    if !matches!(type4, 0 | I32_SELECTOR) || flags & 0xF0 != 0 || flags & 0x0F > 9 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid set.cond encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                crate::instruction::opcode::SELECT => {
                    if flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid select encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                    check_gpr_register(type4 as usize, pc)?;
                }
                crate::instruction::opcode::BRANCH_TABLE => {
                    check_gpr_register(rd, pc)?;
                    let offset = (word & 0x000F_FFFF) as usize;
                    if !offset.is_multiple_of(4)
                        || offset.checked_add(8).is_none_or(|end| end > rodata.len())
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: branch table descriptor is out of bounds or misaligned"
                        )));
                    }
                    let entry_count = read_u32(rodata, offset)? as usize;
                    let descriptor_size = entry_count
                        .checked_mul(4)
                        .and_then(|entries_size| entries_size.checked_add(8))
                        .ok_or_else(|| error("branch table descriptor size overflows"))?;
                    if offset
                        .checked_add(descriptor_size)
                        .is_none_or(|end| end > rodata.len())
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: branch table entries are out of bounds"
                        )));
                    }
                    for entry_index in 0..=entry_count {
                        let target_offset = offset + 4 + entry_index * 4;
                        let target = read_u32(rodata, target_offset)? as usize;
                        if target >= function.instruction_count {
                            return Err(error(format!(
                                "function {function_index}, instruction {pc}: branch table target is out of bounds"
                            )));
                        }
                    }
                }
                crate::instruction::opcode::MOVE => {
                    if rb != 0 || type4 != 0 || flags != 0 {
                        return Err(error(format!("instruction {pc}: invalid mov encoding")));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                crate::instruction::opcode::VECTOR_LOAD
                    ..=crate::instruction::opcode::VECTOR_STORE_ALIGNED => {
                    if word & 0xF != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector memory encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                }
                crate::instruction::opcode::VECTOR_LOAD_MASKED
                | crate::instruction::opcode::VECTOR_STORE_MASKED => {
                    if word & 0xF > 9 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid masked vector memory type"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                }
                crate::instruction::opcode::ATOMIC_LOAD => {
                    let order = flags & 0x7;
                    if rb != 0 || !matches!(order, 0 | 1 | 4) || type4 != 0 || flags >> 5 != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid atomic.load encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                }
                crate::instruction::opcode::ATOMIC_STORE => {
                    let order = flags & 0x7;
                    if rd != 0 || type4 != 0 || !matches!(order, 0 | 2 | 4) || flags >> 5 != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid atomic.store encoding"
                        )));
                    }
                    check_memory_base_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                crate::instruction::opcode::ATOMIC_COMPARE_EXCHANGE => {
                    if !matches!(flags & 0x7, 0..=4) || flags >> 5 != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid atomic.cas encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                    check_gpr_register(type4 as usize, pc)?;
                }
                crate::instruction::opcode::ATOMIC_RMW => {
                    if type4 != 0 || !matches!(flags & 0x7, 0..=4) || flags >> 5 > 5 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid atomic.rmw encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                crate::instruction::opcode::ATOMIC_FENCE => {
                    if rd != 0 || ra != 0 || rb != 0 || type4 != 0 || !matches!(flags, 1..=4) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid atomic.fence encoding"
                        )));
                    }
                }
                crate::instruction::opcode::VECTOR_LOAD_CONSTANT => {
                    let offset = (word & 0x000F_FFFF) as usize;
                    if !offset.is_multiple_of(vector_bytes)
                        || offset
                            .checked_add(vector_bytes)
                            .is_none_or(|end| end > rodata.len())
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: vector constant is out of bounds or misaligned"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                }
                crate::instruction::opcode::ADD_IMMEDIATE => {
                    if !matches!(word & 0xF, 0 | 4) {
                        return Err(error(format!("instruction {pc}: invalid addi encoding")));
                    }
                    if rd == 15 || ra == 15 {
                        if word & 0xF != 0
                            || rd != 15
                            || ra != 15
                            || sign_extend((word >> 4) & 0xFFF, 12) % 8 != 0
                        {
                            return Err(error(format!(
                                "instruction {pc}: stack pointer may only be adjusted by aligned addi sp, sp"
                            )));
                        }
                    } else {
                        check_gpr_destination(rd, pc)?;
                        check_gpr_register(ra, pc)?;
                    }
                }
                crate::instruction::opcode::ADD
                    ..=crate::instruction::opcode::MULTIPLY_HIGH_UNSIGNED
                | crate::instruction::opcode::DIVIDE_SIGNED..=crate::instruction::opcode::XOR
                | crate::instruction::opcode::SHIFT_LEFT
                    ..=crate::instruction::opcode::SHIFT_RIGHT_SIGNED => {
                    if !matches!(type4, 0 | I32_SELECTOR) || flags != 0 {
                        return Err(error(format!(
                            "instruction {pc}: invalid scalar integer encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                crate::instruction::opcode::NOT => {
                    if rb != 0 || !matches!(type4, 0 | I32_SELECTOR) || flags != 0 {
                        return Err(error(format!("instruction {pc}: invalid not encoding")));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                crate::instruction::opcode::SHIFT_LEFT_IMMEDIATE => {
                    if !matches!(word & 0xF, 0 | 4) {
                        return Err(error(format!("instruction {pc}: invalid shli encoding")));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                crate::instruction::opcode::SHIFT_RIGHT_IMMEDIATE => {
                    if !matches!(word & 0xF, 0 | 1 | 4 | 5) {
                        return Err(error(format!("instruction {pc}: invalid shri encoding")));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                crate::instruction::opcode::ALU_IMMEDIATE => {
                    if !matches!(word & 0xF, 0 | 1 | 2 | 4 | 5 | 6) {
                        return Err(error(format!(
                            "instruction {pc}: invalid immediate ALU encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                crate::instruction::opcode::BIT_COUNT => {
                    if rb != 0 || !matches!(type4, 0 | I32_SELECTOR) || flags > 2 {
                        return Err(error(format!(
                            "instruction {pc}: invalid bit-count encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                crate::instruction::opcode::EXTEND => {
                    if rb != 0 || type4 > 5 || flags > 1 {
                        return Err(error(format!(
                            "instruction {pc}: invalid extension encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                crate::instruction::opcode::BITCAST => {
                    let width_type_valid = matches!(type4, 4 | 6 | 8 | 9);
                    if rb != 0 || flags > 1 || !width_type_valid {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid bitcast encoding"
                        )));
                    }
                    if flags == 0 {
                        check_vr_register(rd, pc)?;
                        check_gpr_register(ra, pc)?;
                    } else {
                        check_gpr_register(rd, pc)?;
                        check_vr_register(ra, pc)?;
                    }
                }
                crate::instruction::opcode::LOAD | crate::instruction::opcode::STORE => {
                    if (word & 0xF) > 7 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid scalar memory type"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                }
                crate::instruction::opcode::LOAD_CONSTANT => {
                    let offset = (word & 0x000F_FFFF) as usize;
                    if !offset.is_multiple_of(8)
                        || offset.checked_add(8).is_none_or(|end| end > rodata.len())
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: constant is out of bounds or misaligned"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                }
                crate::instruction::opcode::LEA => {
                    if (word & 0xF) != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid lea encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                }
                crate::instruction::opcode::FLOAT_ADD
                    ..=crate::instruction::opcode::FLOAT_DIVIDE => {
                    if !matches!(type4, 8 | 9 | GPR_F32_SELECTOR) || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid scalar FP binary encoding"
                        )));
                    }
                    if type4 == GPR_F32_SELECTOR {
                        check_gpr_register(rd, pc)?;
                        check_gpr_register(ra, pc)?;
                        check_gpr_register(rb, pc)?;
                    } else {
                        check_vr_register(rd, pc)?;
                        check_vr_register(ra, pc)?;
                        check_vr_register(rb, pc)?;
                    }
                }
                crate::instruction::opcode::FLOAT_FMA => {
                    if flags & 0x0C != 0 || !matches!(flags >> 4, 8 | 9 | GPR_F32_SELECTOR) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid fma encoding"
                        )));
                    }
                    if flags >> 4 == GPR_F32_SELECTOR {
                        check_gpr_register(rd, pc)?;
                        check_gpr_register(ra, pc)?;
                        check_gpr_register(rb, pc)?;
                        check_gpr_register(type4 as usize, pc)?;
                    } else {
                        check_vr_register(rd, pc)?;
                        check_vr_register(ra, pc)?;
                        check_vr_register(rb, pc)?;
                        check_vr_register(type4 as usize, pc)?;
                    }
                }
                crate::instruction::opcode::FLOAT_SQRT
                | crate::instruction::opcode::FLOAT_ABS_NEGATE
                | crate::instruction::opcode::FLOAT_ROUND => {
                    let valid_flags = match opcode {
                        crate::instruction::opcode::FLOAT_SQRT => flags == 0,
                        crate::instruction::opcode::FLOAT_ABS_NEGATE => flags <= 1,
                        crate::instruction::opcode::FLOAT_ROUND => flags <= 3,
                        _ => unreachable!(),
                    };
                    if rb != 0 || !valid_flags || !matches!(type4, 8 | 9 | GPR_F32_SELECTOR) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid scalar FP unary encoding"
                        )));
                    }
                    if type4 == GPR_F32_SELECTOR {
                        check_gpr_register(rd, pc)?;
                        check_gpr_register(ra, pc)?;
                    } else {
                        check_vr_register(rd, pc)?;
                        check_vr_register(ra, pc)?;
                    }
                }
                crate::instruction::opcode::FLOAT_COPY_SIGN
                    ..=crate::instruction::opcode::FLOAT_MAX => {
                    if !matches!(type4, 8 | 9 | GPR_F32_SELECTOR) || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid scalar FP binary encoding"
                        )));
                    }
                    if type4 == GPR_F32_SELECTOR {
                        check_gpr_register(rd, pc)?;
                        check_gpr_register(ra, pc)?;
                        check_gpr_register(rb, pc)?;
                    } else {
                        check_vr_register(rd, pc)?;
                        check_vr_register(ra, pc)?;
                        check_vr_register(rb, pc)?;
                    }
                }
                crate::instruction::opcode::FLOAT_SET_CONDITION => {
                    if !matches!(type4, 8 | 9 | GPR_F32_SELECTOR) || flags & 0xF0 != 0 || flags > 5
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid fset.cond encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    if type4 == GPR_F32_SELECTOR {
                        check_gpr_register(ra, pc)?;
                        check_gpr_register(rb, pc)?;
                    } else {
                        check_vr_register(ra, pc)?;
                        check_vr_register(rb, pc)?;
                    }
                }
                crate::instruction::opcode::FLOAT_SELECT => {
                    if flags & 0x0F != 0 || !matches!(flags >> 4, 8 | 9 | GPR_F32_SELECTOR) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid fselect encoding"
                        )));
                    }
                    if flags >> 4 == GPR_F32_SELECTOR {
                        check_gpr_register(rd, pc)?;
                        check_gpr_register(ra, pc)?;
                        check_gpr_register(rb, pc)?;
                    } else {
                        check_vr_register(rd, pc)?;
                        check_vr_register(ra, pc)?;
                        check_vr_register(rb, pc)?;
                    }
                    check_gpr_register(type4 as usize, pc)?;
                }
                crate::instruction::opcode::CONVERT_INT_TO_FLOAT
                | crate::instruction::opcode::CONVERT_FLOAT_TO_INT => {
                    if !matches!(type4, 8 | 9 | GPR_F32_SELECTOR) || flags > 7 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid scalar FP conversion encoding"
                        )));
                    }
                    if opcode == crate::instruction::opcode::CONVERT_INT_TO_FLOAT {
                        if type4 == GPR_F32_SELECTOR {
                            check_gpr_register(rd, pc)?;
                        } else {
                            check_vr_register(rd, pc)?;
                        }
                        check_gpr_register(ra, pc)?;
                    } else {
                        check_gpr_destination(rd, pc)?;
                        if type4 == GPR_F32_SELECTOR {
                            check_gpr_register(ra, pc)?;
                        } else {
                            check_vr_register(ra, pc)?;
                        }
                    }
                }
                crate::instruction::opcode::CONVERT_FLOAT_TO_FLOAT => {
                    if rb != 0
                        || !matches!(type4, 8 | 9 | GPR_F32_SELECTOR)
                        || (type4 == 9 && flags > 1)
                        || (type4 != 9 && flags != 0)
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid cvt.f2f encoding"
                        )));
                    }
                    match (type4, flags) {
                        (GPR_F32_SELECTOR, 0) => {
                            check_gpr_register(rd, pc)?;
                            check_vr_register(ra, pc)?;
                        }
                        (9, 1) => {
                            check_vr_register(rd, pc)?;
                            check_gpr_register(ra, pc)?;
                        }
                        _ => {
                            check_vr_register(rd, pc)?;
                            check_vr_register(ra, pc)?;
                        }
                    }
                }
                crate::instruction::opcode::PREFETCH => {
                    if rd != 0 || (word & 0xF) != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid prefetch encoding"
                        )));
                    }
                    check_memory_base_register(ra, pc)?;
                }
                crate::instruction::opcode::BYTE_SWAP => {
                    if !matches!(type4, 4..=7) || rb != 0 || flags != 0 {
                        return Err(error(format!("instruction {pc}: invalid bswap encoding")));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                crate::instruction::opcode::VECTOR_MOVE => {
                    if rb != 0 || type4 != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vmov encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                crate::instruction::opcode::VECTOR_ADD
                | crate::instruction::opcode::VECTOR_SUBTRACT
                | crate::instruction::opcode::VECTOR_MULTIPLY
                | crate::instruction::opcode::VECTOR_MIN
                | crate::instruction::opcode::VECTOR_MAX => {
                    if type4 > 9 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector arithmetic encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                crate::instruction::opcode::VECTOR_DIVIDE => {
                    if !matches!(type4, 8 | 9) || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector divide encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                crate::instruction::opcode::VECTOR_FMA => {
                    if !matches!(flags >> 4, 8 | 9) || flags & 0xC != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector FMA encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                    check_vr_register(type4 as usize, pc)?;
                }
                crate::instruction::opcode::VECTOR_SQRT => {
                    if !matches!(type4, 8 | 9) || rb != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector square-root encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                crate::instruction::opcode::VECTOR_ABS_NEGATE => {
                    if type4 > 9 || flags > 1 || rb != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector sign-operation encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                crate::instruction::opcode::VECTOR_BITWISE => {
                    if type4 != 0 || flags > 3 || (flags == 3 && rb != 0) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector bitwise encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    if flags != 3 {
                        check_vr_register(rb, pc)?;
                    }
                }
                crate::instruction::opcode::VECTOR_ROUND => {
                    if !matches!(type4, 8 | 9) || rb != 0 || flags & !0x3 != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector rounding encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                crate::instruction::opcode::VECTOR_SHIFT_GPR
                | crate::instruction::opcode::VECTOR_SHIFT_VECTOR => {
                    let valid_type = if opcode == crate::instruction::opcode::VECTOR_SHIFT_GPR {
                        type4 <= 7
                    } else {
                        (4..=7).contains(&type4)
                    };
                    if !valid_type || flags > 2 || (flags == 2 && !type4.is_multiple_of(2)) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector shift encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    if opcode == crate::instruction::opcode::VECTOR_SHIFT_GPR {
                        check_gpr_register(rb, pc)?;
                    } else {
                        check_vr_register(rb, pc)?;
                    }
                }
                crate::instruction::opcode::VECTOR_COMPARE => {
                    let condition = flags & 0xF;
                    if rd != 14
                        || type4 > 9
                        || flags >> 6 != 0
                        || (type4 >= 8 && condition > 5)
                        || (type4 < 8 && condition > 9)
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector compare encoding"
                        )));
                    }
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                crate::instruction::opcode::VECTOR_TAIL_MASK => {
                    if rd != 14 || rb != 0 || type4 > 9 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector tail-mask encoding"
                        )));
                    }
                    check_gpr_register(ra, pc)?;
                }
                crate::instruction::opcode::VECTOR_MASK_OPERATION => {
                    let valid = match flags {
                        0..=2 => rd == 14 && ra == 14 && type4 <= 9,
                        3 => rd == 14 && ra == 14 && rb == 0 && type4 == 0,
                        4 => rd == 14 && ra == 0 && type4 <= 9,
                        _ => false,
                    };
                    if !valid {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector mask operation"
                        )));
                    }
                    if flags != 3 {
                        check_gpr_register(rb, pc)?;
                    }
                }
                crate::instruction::opcode::VECTOR_MASK_TEST => {
                    if ra != 0 || rb != 0 || type4 > 9 || flags > 2 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector mask test encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                }
                crate::instruction::opcode::VECTOR_SELECT => {
                    if type4 > 9 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vselect encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                crate::instruction::opcode::VECTOR_BROADCAST => {
                    let lane = (flags & 0x1F) as usize;
                    if rb != 0
                        || type4 > 9
                        || flags & 0x60 != 0
                        || (flags & 0x80 == 0 && flags != 0)
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector broadcast encoding"
                        )));
                    }
                    let width = lane_width(type4)?;
                    if flags & 0x80 != 0 && lane >= vector_bytes / width {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: broadcast lane is out of range"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    if flags & 0x80 == 0 {
                        check_gpr_register(ra, pc)?;
                    } else {
                        check_vr_register(ra, pc)?;
                    }
                }
                crate::instruction::opcode::VECTOR_EXTRACT => {
                    let lane = (flags & 0x1F) as usize;
                    if type4 > 9 || flags & 0x60 != 0 || rb != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector extract encoding"
                        )));
                    }
                    if lane >= vector_bytes / lane_width(type4)? {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: extract lane is out of range"
                        )));
                    }
                    if flags & 0x80 == 0 {
                        check_gpr_destination(rd, pc)?;
                    } else {
                        check_vr_register(rd, pc)?;
                    }
                    check_vr_register(ra, pc)?;
                }
                crate::instruction::opcode::VECTOR_INSERT => {
                    let lane = (flags & 0x1F) as usize;
                    if type4 > 9 || flags & 0x60 != 0 || lane >= vector_bytes / lane_width(type4)? {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector insert encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    if flags & 0x80 == 0 {
                        check_gpr_register(rb, pc)?;
                    } else {
                        check_vr_register(rb, pc)?;
                    }
                }
                crate::instruction::opcode::VECTOR_REVERSE => {
                    if type4 > 9 || rb != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector reverse encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                crate::instruction::opcode::VECTOR_ZIP
                | crate::instruction::opcode::VECTOR_UNZIP => {
                    if type4 > 9 || flags > 1 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector zip encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                crate::instruction::opcode::VECTOR_PERMUTE => {
                    if !matches!(type4, 4..=9) || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector permute encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                crate::instruction::opcode::VECTOR_SHUFFLE => {
                    if type4 != 0 || flags > 1 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector byte-shuffle encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                crate::instruction::opcode::VECTOR_REDUCE => {
                    if type4 > 9 || flags > 5 || rb != 0 || (flags >= 3 && type4 >= 8) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector reduction encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                crate::instruction::opcode::VECTOR_CONVERT_INT_TO_FLOAT
                | crate::instruction::opcode::VECTOR_CONVERT_FLOAT_TO_INT => {
                    if !matches!(type4, 8 | 9) || flags > 1 || rb != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector conversion encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                crate::instruction::opcode::VECTOR_WIDEN => {
                    if !matches!(type4, 0..=5 | 8 | 0xA | 0xB) || flags > 1 || rb != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector widening encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                crate::instruction::opcode::VECTOR_NARROW => {
                    if !matches!(type4, 2..=9) || flags > 1 || (type4 == 9 && flags != 0) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector narrowing encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                crate::instruction::opcode::VECTOR_AVERAGE => {
                    if type4 > 7 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector average encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                crate::instruction::opcode::VECTOR_GATHER => {
                    if !(4..=9).contains(&type4) || flags & !0xF != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vgather encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                crate::instruction::opcode::VECTOR_DOT4 => {
                    if (flags & 0x3) > 2 || flags & !0x7 != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vdot4 encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                    check_vr_register(type4 as usize, pc)?;
                }
                crate::instruction::opcode::VECTOR_POPCOUNT => {
                    if type4 > 7 || rb != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector population-count encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                crate::instruction::opcode::VECTOR_EXTENDED_MULTIPLY => {
                    if type4 > 5 || flags > 1 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vextmul encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                crate::instruction::opcode::VECTOR_Q15_MULTIPLY => {
                    if type4 != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vq15mulr encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                crate::instruction::opcode::VECTOR_DOT2 => {
                    if type4 != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vdot2 encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                crate::instruction::opcode::VECTOR_EXTENDED_ADD_PAIR => {
                    if type4 > 3 || rb != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid pairwise extended-add encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                crate::instruction::opcode::PEXT | crate::instruction::opcode::PDEP => {
                    if type4 != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid {} encoding",
                            if opcode == crate::instruction::opcode::PEXT {
                                "pext"
                            } else {
                                "pdep"
                            }
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                crate::instruction::opcode::CRC32C => {
                    if type4 > 7 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid crc32c encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                crate::instruction::opcode::ROTATE_LEFT
                | crate::instruction::opcode::ROTATE_RIGHT => {
                    if !matches!(type4, 0 | I32_SELECTOR) || flags != 0 {
                        return Err(error(format!("instruction {pc}: invalid rotate encoding")));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                crate::instruction::opcode::LOAD_INDEXED
                | crate::instruction::opcode::STORE_INDEXED => {
                    if type4 > 7 || flags & !0x3 != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid indexed memory encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                crate::instruction::opcode::LEA_GLOBAL => {
                    let offset = (word & 0x000F_FFFF) as usize;
                    if offset >= global_size {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: global address is out of bounds"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                }
                crate::instruction::opcode::LEA_FUNCTION => {
                    let target = (word & 0x000F_FFFF) as usize;
                    if target >= functions.len() {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: function address is out of bounds"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                }
                crate::instruction::opcode::TLS_ADDRESS => {
                    let offset = (word & 0x000F_FFFF) as usize;
                    if offset >= tls_size {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: TLS address is out of bounds"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                }
                crate::instruction::opcode::ALU_OVERFLOW => {
                    let rc = type4 as usize;
                    if flags & 0xF0 != 0 || flags & 0x3 > 2 || rd == rc {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid alu.ovf encoding"
                        )));
                    }
                    check_gpr_register(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                    check_gpr_register(rc, pc)?;
                }
                crate::instruction::opcode::EXCEPTION_THROW => {
                    let tag_index = (word & 0x000F_FFFF) as usize;
                    if rd != 0 || tag_index >= tags_count {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid eh.throw encoding or tag index"
                        )));
                    }
                }
                crate::instruction::opcode::EXCEPTION_THROW_REFERENCE
                | crate::instruction::opcode::EXCEPTION_DROP => {
                    if rd != 0 || rb != 0 || type4 != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid eh.throw.ref/eh.drop encoding"
                        )));
                    }
                    check_gpr_register(ra, pc)?;
                }
                crate::instruction::opcode::PAUSE => {
                    if word & 0x00FF_FFFF != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid pause encoding"
                        )));
                    }
                }
                _ => {
                    return Err(error(format!(
                        "function {function_index}, instruction {pc}: opcode 0x{opcode:02X} is not supported by this interpreter"
                    )));
                }
            }
        }

        let last_opcode = (body[body.len() - 1] >> 24) as u8;
        if !matches!(last_opcode, 0x01 | 0x02 | 0x0A | 0x0E | 0x0F | 0x77 | 0x78) {
            return Err(error(format!(
                "function {function_index} does not end with a supported unconditional terminator"
            )));
        }
    }
    Ok(())
}
