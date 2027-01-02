use std::fmt::Write as _;

use super::*;

fn emit_vector_compare(
    output: &mut String,
    pc: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector compare type".into()))?;
    let condition = flags & 0xF;
    let combine = (flags >> 4) & 3;
    if type4 >= 8 {
        let predicate = match condition {
            0 => "_CMP_EQ_OQ",
            1 => "_CMP_NEQ_UQ",
            2 => "_CMP_LT_OQ",
            3 => "_CMP_GE_OQ",
            4 => "_CMP_LE_OQ",
            5 => "_CMP_GT_OQ",
            _ => return Err(KbcError("invalid floating vector comparison".into())),
        };
        let suffix = if type4 == 8 { "ps" } else { "pd" };
        let scalar = if type4 == 8 { "float" } else { "double" };
        let cast = if type4 == 8 {
            "_mm256_castps_si256"
        } else {
            "_mm256_castpd_si256"
        };
        let cmp = format!(
            "{cast}(_mm256_cmp_{suffix}(_mm256_loadu_{suffix}((const {scalar} *)(const void *)vr[{ra}]), _mm256_loadu_{suffix}((const {scalar} *)(const void *)vr[{rb}]), {predicate}))"
        );
        let comparison = format!("({cmp})");
        let result = combine_mask_expression(combine, &comparison);
        emit_vector_store(output, 14, result);
    } else {
        let suffix = match width {
            1 => "epi8",
            2 => "epi16",
            4 => "epi32",
            8 => "epi64",
            _ => unreachable!(),
        };
        let mut lhs = emit_vector_load(ra);
        let mut rhs = emit_vector_load(rb);
        if condition >= 6 {
            let sign = match width {
                1 => "_mm256_set1_epi8((char)0x80)",
                2 => "_mm256_set1_epi16((short)0x8000)",
                4 => "_mm256_set1_epi32((int)0x80000000u)",
                8 => "_mm256_set1_epi64x((long long)UINT64_C(0x8000000000000000))",
                _ => unreachable!(),
            };
            lhs = format!("_mm256_xor_si256({lhs}, {sign})");
            rhs = format!("_mm256_xor_si256({rhs}, {sign})");
        }
        let compare = match condition {
            0 => format!("_mm256_cmpeq_{suffix}({lhs}, {rhs})"),
            1 => format!(
                "_mm256_xor_si256(_mm256_cmpeq_{suffix}({lhs}, {rhs}), _mm256_set1_epi32(-1))"
            ),
            2 => format!("_mm256_cmpgt_{suffix}({rhs}, {lhs})"),
            3 => format!(
                "_mm256_xor_si256(_mm256_cmpgt_{suffix}({rhs}, {lhs}), _mm256_set1_epi32(-1))"
            ),
            4 => format!(
                "_mm256_xor_si256(_mm256_cmpgt_{suffix}({lhs}, {rhs}), _mm256_set1_epi32(-1))"
            ),
            5 => format!("_mm256_cmpgt_{suffix}({lhs}, {rhs})"),
            6 => format!("_mm256_cmpgt_{suffix}({rhs}, {lhs})"),
            7 => format!(
                "_mm256_xor_si256(_mm256_cmpgt_{suffix}({rhs}, {lhs}), _mm256_set1_epi32(-1))"
            ),
            8 => format!(
                "_mm256_xor_si256(_mm256_cmpgt_{suffix}({lhs}, {rhs}), _mm256_set1_epi32(-1))"
            ),
            9 => format!("_mm256_cmpgt_{suffix}({lhs}, {rhs})"),
            _ => return Err(KbcError("invalid integer vector comparison".into())),
        };
        let result = combine_mask_expression(combine, &compare);
        emit_vector_store(output, 14, result);
    }
    let _ = pc;
    Ok(())
}

fn combine_mask_expression(combine: u8, comparison: &str) -> String {
    match combine {
        0 => comparison.to_owned(),
        1 => format!("_mm256_and_si256({}, {comparison})", emit_vector_load(14)),
        2 => format!("_mm256_or_si256({}, {comparison})", emit_vector_load(14)),
        3 => format!("_mm256_xor_si256({}, {comparison})", emit_vector_load(14)),
        _ => unreachable!(),
    }
}

fn emit_vector_mask_operation(
    output: &mut String,
    _pc: usize,
    rb: usize,
    type4: u8,
    operation: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector mask operation type".into()))?;
    if operation == 3 {
        emit_vector_store(
            output,
            14,
            format!(
                "_mm256_xor_si256({}, _mm256_set1_epi32(-1))",
                emit_vector_load(14)
            ),
        );
        return Ok(());
    }
    let lanes = 32 / width;
    let setr = match width {
        1 => "_mm256_setr_epi8",
        2 => "_mm256_setr_epi16",
        4 => "_mm256_setr_epi32",
        8 => "_mm256_setr_epi64x",
        _ => unreachable!(),
    };
    let lane_args = (0..lanes)
        .map(|lane| format!("((r[{rb}] >> {lane}u) & 1u) ? -1 : 0"))
        .collect::<Vec<_>>()
        .join(", ");
    let rhs = format!("{setr}({lane_args})");
    let lhs = emit_vector_load(14);
    let expression = match operation {
        0 => format!("_mm256_and_si256({lhs}, {rhs})"),
        1 => format!("_mm256_or_si256({lhs}, {rhs})"),
        2 => format!("_mm256_xor_si256({lhs}, {rhs})"),
        4 => rhs,
        _ => return Err(KbcError("invalid vector mask operation".into())),
    };
    emit_vector_store(output, 14, expression);
    Ok(())
}

fn emit_broadcast_gpr(output: &mut String, rd: usize, ra: usize, type4: u8, width: usize) {
    let (intrinsic, cast) = match width {
        1 => ("_mm256_set1_epi8", "(char)"),
        2 => ("_mm256_set1_epi16", "(short)"),
        4 => ("_mm256_set1_epi32", "(int)"),
        8 => ("_mm256_set1_epi64x", "(long long)"),
        _ => unreachable!(),
    };
    let _ = type4;
    emit_vector_store(output, rd, format!("{intrinsic}({cast}r[{ra}])"));
}

fn emit_broadcast_value(output: &mut String, rd: usize, _type4: u8, width: usize, value: String) {
    let (intrinsic, cast) = match width {
        1 => ("_mm256_set1_epi8", "(char)"),
        2 => ("_mm256_set1_epi16", "(short)"),
        4 => ("_mm256_set1_epi32", "(int)"),
        8 => ("_mm256_set1_epi64x", "(long long)"),
        _ => unreachable!(),
    };
    emit_vector_store(output, rd, format!("{intrinsic}({cast}{value})"));
}

pub(super) fn emit_instruction(
    output: &mut String,
    function_index: usize,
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
        crate::instruction::opcode::VECTOR_COMPARE => {
            emit_vector_compare(output, pc, ra, rb, instruction.type4(), instruction.flags())?;
        }
        crate::instruction::opcode::VECTOR_TAIL_MASK => {
            let type4 = instruction.type4();
            let width = vector_width(type4)
                .ok_or_else(|| unsupported(function_index, pc, opcode, "invalid tail-mask type"))?;
            let lanes = 32 / width;
            let active_lanes = vector_bytes / width;
            let lanes_expression = format!("{active_lanes}u");
            let (setr, set1) = match width {
                1 => ("_mm256_setr_epi8", "_mm256_set1_epi8"),
                2 => ("_mm256_setr_epi16", "_mm256_set1_epi16"),
                4 => ("_mm256_setr_epi32", "_mm256_set1_epi32"),
                8 => ("_mm256_setr_epi64x", "_mm256_set1_epi64x"),
                _ => unreachable!(),
            };
            let lane_args = (0..lanes)
                .map(|lane| format!("{lane}"))
                .collect::<Vec<_>>()
                .join(", ");
            let index_set = format!("{setr}({lane_args})");
            let count = format!("((r[{ra}] < {lanes_expression}) ? r[{ra}] : {lanes_expression})");
            let count_set = format!("{set1}((long long){count})");
            let compare = match width {
                1 => "_mm256_cmpgt_epi8",
                2 => "_mm256_cmpgt_epi16",
                4 => "_mm256_cmpgt_epi32",
                8 => "_mm256_cmpgt_epi64",
                _ => unreachable!(),
            };
            emit_vector_store(output, 14, format!("{compare}({count_set}, {index_set})"));
        }
        crate::instruction::opcode::VECTOR_MASK_OPERATION => {
            emit_vector_mask_operation(output, pc, rb, instruction.type4(), instruction.flags())?
        }
        crate::instruction::opcode::VECTOR_MASK_TEST => {
            let type4 = instruction.type4();
            let width = vector_width(type4)
                .ok_or_else(|| unsupported(function_index, pc, opcode, "invalid mask-test type"))?;
            let mode = (word & 0x3) as u8;
            let lanes = vector_bytes / width;
            let lane_mask = if lanes == 32 {
                u32::MAX
            } else {
                (1u32 << lanes) - 1
            };
            writeln!(
                output,
                "    uint32_t kbc_maskbits_{pc} = kbc_mask_bits(vr[14], {width}u) & 0x{lane_mask:X}u;\n\
                     \x20   r[{rd}] = {};\n",
                match mode {
                    0 => format!("(uint64_t)(kbc_maskbits_{pc} != 0)"),
                    1 => format!(
                        "(uint64_t)(kbc_maskbits_{pc} == 0x{:08X}u)",
                        lane_mask
                    ),
                    2 => format!("(uint64_t)kbc_maskbits_{pc}"),
                    _ => unreachable!(),
                }
            )
            .unwrap();
        }
        crate::instruction::opcode::VECTOR_SELECT => {
            let mask = "_mm256_loadu_si256((const __m256i *)(const void *)vr[14])";
            let lhs = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}])");
            let rhs = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}])");
            emit_vector_store(
                output,
                rd,
                format!("_mm256_blendv_epi8({rhs}, {lhs}, {mask})"),
            );
        }
        crate::instruction::opcode::VECTOR_BROADCAST => {
            let type4 = instruction.type4();
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid vector broadcast type")
            })?;
            let lane = (word & 0x1F) as usize;
            if word & 0x80 == 0 {
                emit_broadcast_gpr(output, rd, ra, type4, width);
            } else {
                let lanes = vector_bytes / width;
                if lane >= lanes {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "broadcast lane is out of range",
                    ));
                }
                let value = format!("kbc_vread(vr[{ra}], {lane}u, {width}u)");
                emit_broadcast_value(output, rd, type4, width, value);
            }
        }
        crate::instruction::opcode::VECTOR_EXTRACT => {
            let type4 = instruction.type4();
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid vector extract type")
            })?;
            let lane = (word & 0x1F) as usize;
            if lane >= vector_bytes / width {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "extract lane is out of range",
                ));
            }
            if word & 0x80 == 0 {
                writeln!(
                    output,
                    "    r[{rd}] = kbc_vread(vr[{ra}], {lane}u, {width}u);"
                )
                .unwrap();
            } else {
                let value = format!("kbc_vread(vr[{ra}], {lane}u, {width}u)");
                writeln!(output, "    kbc_vwrite(vr[{rd}], 0u, {width}u, {value});").unwrap();
            }
        }
        crate::instruction::opcode::VECTOR_INSERT => {
            let type4 = instruction.type4();
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid vector insert type")
            })?;
            let lane = (word & 0x1F) as usize;
            if lane >= vector_bytes / width {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "insert lane is out of range",
                ));
            }
            let value = if word & 0x80 == 0 {
                format!("r[{rb}]")
            } else {
                format!("kbc_vread(vr[{rb}], 0u, {width}u)")
            };
            writeln!(
                output,
                "    uint64_t kbc_insert_{pc} = {value};\n\
                     \x20   memcpy(vr[{rd}], vr[{ra}], 32u);\n\
                     \x20   kbc_vwrite(vr[{rd}], {lane}u, {width}u, kbc_insert_{pc});"
            )
            .unwrap();
        }
        _ => unreachable!("unexpected vector opcode for this family"),
    }
    Ok(())
}
