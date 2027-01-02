use std::fmt::Write as _;

use super::*;

fn emit_vector_zip(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    half: u8,
) -> Result<(), KbcError> {
    let width = vector_width(type4).ok_or_else(|| KbcError("invalid vector zip type".into()))?;
    if opcode == crate::instruction::opcode::VECTOR_ZIP {
        let suffix = match width {
            1 => "epi8",
            2 => "epi16",
            4 => "epi32",
            8 => "epi64",
            _ => unreachable!(),
        };
        let operation = if half == 0 { "unpacklo" } else { "unpackhi" };
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_{operation}_{suffix}({}, {})",
                emit_vector_load(ra),
                emit_vector_load(rb)
            ),
        );
    } else {
        let mut scalar = String::new();
        emit_vector_zip_scalar(&mut scalar, pc, rd, ra, rb, width, half);
        emit_commented_scalar(output, &scalar);
        let mask_a = vector_unzip_shuffle_mask(width, half, false);
        let mask_b = vector_unzip_shuffle_mask(width, half, true);
        writeln!(
            output,
            "    const __m256i kbc_unzip_a_{pc} = _mm256_shuffle_epi8({}, {mask_a});\n\
             \x20   const __m256i kbc_unzip_b_{pc} = _mm256_shuffle_epi8({}, {mask_b});",
            emit_vector_load(ra),
            emit_vector_load(rb),
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_or_si256(kbc_unzip_a_{pc}, kbc_unzip_b_{pc})"),
        );
    }
    Ok(())
}

fn emit_vector_zip_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    width: usize,
    half: u8,
) {
    let lanes_per_half = 16 / width;
    let output_half_base = lanes_per_half / 2;
    writeln!(
        output,
        "    uint8_t kbc_zip_a_{pc}[32], kbc_zip_b_{pc}[32], kbc_zip_out_{pc}[32] = {{0}};\n\
             \x20   memcpy(kbc_zip_a_{pc}, vr[{ra}], 32u);\n\
             \x20   memcpy(kbc_zip_b_{pc}, vr[{rb}], 32u);\n\
             \x20   for (unsigned kbc_half_{pc} = 0; kbc_half_{pc} < 2u; ++kbc_half_{pc}) {{\n\
             \x20       for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20           const unsigned kbc_source_lane_{pc} = kbc_half_{pc} * {lanes_per_half}u + kbc_lane_{pc} * 2u + {half}u;\n\
             \x20           const unsigned kbc_out_a_{pc} = kbc_half_{pc} * {lanes_per_half}u + kbc_lane_{pc};\n\
             \x20           const unsigned kbc_out_b_{pc} = kbc_out_a_{pc} + {output_half_base}u;\n\
             \x20           memcpy(kbc_zip_out_{pc} + kbc_out_a_{pc} * {width}u, kbc_zip_a_{pc} + kbc_source_lane_{pc} * {width}u, {width}u);\n\
             \x20           memcpy(kbc_zip_out_{pc} + kbc_out_b_{pc} * {width}u, kbc_zip_b_{pc} + kbc_source_lane_{pc} * {width}u, {width}u);\n\
             \x20       }}\n\
             \x20   }}\n\
             \x20   memcpy(vr[{rd}], kbc_zip_out_{pc}, 32u);",
        lanes_per_half / 2,
    )
    .unwrap();
}

fn vector_unzip_shuffle_mask(width: usize, half: u8, source_b: bool) -> String {
    let controls = (0..32)
        .map(|byte| {
            let byte_in_half = byte % 16;
            let source_byte = if source_b {
                if byte_in_half < 8 {
                    return "-128".to_owned();
                }
                let output_lane = (byte_in_half - 8) / width;
                (output_lane * 2 + usize::from(half)) * width + (byte_in_half - 8) % width
            } else {
                if byte_in_half >= 8 {
                    return "-128".to_owned();
                }
                let output_lane = byte_in_half / width;
                (output_lane * 2 + usize::from(half)) * width + byte_in_half % width
            };
            source_byte.to_string()
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("_mm256_setr_epi8({controls})")
}

fn emit_vector_reverse(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector reverse type".into()))?;
    if vector_bytes == 16 {
        emit_vector_reverse_scalar(output, pc, rd, ra, width, vector_bytes);
        return Ok(());
    }
    match width {
        4 => {
            emit_vector_store(
                output,
                rd,
                format!(
                    "_mm256_permutevar8x32_epi32({}, _mm256_setr_epi32(7, 6, 5, 4, 3, 2, 1, 0))",
                    emit_vector_load(ra)
                ),
            );
        }
        8 => emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_permute4x64_epi64({}, _MM_SHUFFLE(0, 1, 2, 3))",
                emit_vector_load(ra)
            ),
        ),
        1 | 2 => {
            let mut scalar = String::new();
            emit_vector_reverse_scalar(&mut scalar, pc, rd, ra, width, vector_bytes);
            emit_commented_scalar(output, &scalar);
            let mask = vector_reverse_shuffle_mask(width);
            writeln!(
                output,
                "    const __m256i kbc_reverse_shuffled_{pc} = _mm256_shuffle_epi8({}, {mask});",
                emit_vector_load(ra)
            )
            .unwrap();
            emit_vector_store(
                output,
                rd,
                format!(
                    "_mm256_permute2x128_si256(kbc_reverse_shuffled_{pc}, kbc_reverse_shuffled_{pc}, 0x01)"
                ),
            );
        }
        _ => {
            emit_vector_reverse_scalar(output, pc, rd, ra, width, vector_bytes);
        }
    }
    Ok(())
}

fn emit_vector_reverse_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    width: usize,
    vector_bytes: usize,
) {
    writeln!(
        output,
        "    uint8_t kbc_reverse_{pc}[32]; memcpy(kbc_reverse_{pc}, vr[{ra}], 32u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       memcpy(vr[{rd}] + kbc_lane_{pc} * {width}u, kbc_reverse_{pc} + ({}u - 1u - kbc_lane_{pc}) * {width}u, {width}u);\n\
             \x20   }}",
        vector_bytes / width,
        vector_bytes / width,
    )
    .unwrap();
}

fn vector_reverse_shuffle_mask(width: usize) -> String {
    let controls = (0..32)
        .map(|byte| {
            let byte_in_half = byte % 16;
            let lane = byte_in_half / width;
            let lane_byte = byte_in_half % width;
            ((16 / width - 1 - lane) * width + lane_byte).to_string()
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("_mm256_setr_epi8({controls})")
}

fn emit_vector_permute(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector permute type".into()))?;
    let lane_count = vector_bytes / width;
    if width == 4 {
        let indices = emit_vector_load(rb);
        let valid = format!(
            "_mm256_cmpeq_epi32(_mm256_and_si256({indices}, _mm256_set1_epi32((int)~{}u)), _mm256_setzero_si256())",
            lane_count - 1
        );
        let permuted = format!(
            "_mm256_permutevar8x32_epi32({}, {indices})",
            emit_vector_load(ra)
        );
        emit_vector_store(output, rd, format!("_mm256_and_si256({permuted}, {valid})"));
    } else {
        writeln!(
            output,
            "    const uint64_t kbc_index0_{pc} = kbc_vread(vr[{rb}], 0u, 8u);\n\
                 \x20   const uint64_t kbc_index1_{pc} = kbc_vread(vr[{rb}], 1u, 8u);\n\
                 \x20   const uint64_t kbc_index2_{pc} = kbc_vread(vr[{rb}], 2u, 8u);\n\
                 \x20   const uint64_t kbc_index3_{pc} = kbc_vread(vr[{rb}], 3u, 8u);\n\
                 \x20   const __m256i kbc_perm_control_{pc} = _mm256_setr_epi32(\n\
                 \x20       (int)((kbc_index0_{pc} & {}u) * 2u), (int)((kbc_index0_{pc} & {}u) * 2u + 1u),\n\
                 \x20       (int)((kbc_index1_{pc} & {}u) * 2u), (int)((kbc_index1_{pc} & {}u) * 2u + 1u),\n\
                 \x20       (int)((kbc_index2_{pc} & {}u) * 2u), (int)((kbc_index2_{pc} & {}u) * 2u + 1u),\n\
                 \x20       (int)((kbc_index3_{pc} & {}u) * 2u), (int)((kbc_index3_{pc} & {}u) * 2u + 1u));\n\
                 \x20   const __m256i kbc_perm_valid_{pc} = _mm256_setr_epi64x(\n\
                 \x20       kbc_index0_{pc} < {lane_count}u ? -1LL : 0LL, kbc_index1_{pc} < {lane_count}u ? -1LL : 0LL,\n\
                 \x20       kbc_index2_{pc} < {lane_count}u ? -1LL : 0LL, kbc_index3_{pc} < {lane_count}u ? -1LL : 0LL);\n\
                 \x20   const __m256i kbc_permuted_{pc} = _mm256_permutevar8x32_epi32({}, kbc_perm_control_{pc});\n\
                 \x20   _mm256_storeu_si256((__m256i *)(void *)vr[{rd}], _mm256_and_si256(kbc_permuted_{pc}, kbc_perm_valid_{pc}));",
            lane_count - 1,
            lane_count - 1,
            lane_count - 1,
            lane_count - 1,
            lane_count - 1,
            lane_count - 1,
            lane_count - 1,
            lane_count - 1,
            emit_vector_load(ra)
        )
        .unwrap();
    }
    Ok(())
}

fn emit_vector_reduce(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    operation: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector reduction type".into()))?;
    if operation > 5 || (operation >= 3 && type4 >= 8) {
        return Err(KbcError("invalid vector reduction operation".into()));
    }
    if vector_bytes == 16 {
        emit_vector_reduce_scalar(output, pc, rd, ra, type4, operation, vector_bytes)?;
    } else if type4 < 8 {
        let mut scalar = String::new();
        emit_vector_reduce_scalar(&mut scalar, pc, rd, ra, type4, operation, vector_bytes)?;
        emit_commented_scalar(output, &scalar);
        emit_vector_reduce_avx2(output, pc, rd, ra, type4, operation, width);
    } else {
        emit_vector_reduce_scalar(output, pc, rd, ra, type4, operation, vector_bytes)?;
    }
    Ok(())
}

fn emit_vector_reduce_avx2(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    operation: u8,
    width: usize,
) {
    let mut stage = 0usize;
    let mut current = format!("kbc_reduce_vec_{pc}_{stage}");
    writeln!(
        output,
        "    const __m256i {current} = {};",
        emit_vector_load(ra)
    )
    .unwrap();
    stage += 1;

    let cross = format!("kbc_reduce_vec_{pc}_{stage}");
    writeln!(
        output,
        "    const __m256i {cross} = _mm256_permute2x128_si256({current}, {current}, 0x01);"
    )
    .unwrap();
    stage += 1;
    let next = format!("kbc_reduce_vec_{pc}_{stage}");
    writeln!(
        output,
        "    const __m256i {next} = {};",
        vector_reduce_combine(&current, &cross, type4, operation, width)
    )
    .unwrap();
    current = next;
    stage += 1;

    let mut shuffle_step = (16 / width) / 2;
    while shuffle_step != 0 {
        let shuffled = format!("kbc_reduce_vec_{pc}_{stage}");
        writeln!(
            output,
            "    const __m256i {shuffled} = _mm256_shuffle_epi8({current}, {});",
            vector_reduce_shuffle_mask(width, shuffle_step)
        )
        .unwrap();
        stage += 1;
        let next = format!("kbc_reduce_vec_{pc}_{stage}");
        writeln!(
            output,
            "    const __m256i {next} = {};",
            vector_reduce_combine(&current, &shuffled, type4, operation, width)
        )
        .unwrap();
        current = next;
        stage += 1;
        shuffle_step /= 2;
    }

    writeln!(
        output,
        "    uint64_t kbc_reduce_result_{pc} = 0;\n\
         \x20   memcpy(&kbc_reduce_result_{pc}, &{current}, {width}u);\n\
         \x20   kbc_vwrite(vr[{rd}], 0u, {width}u, kbc_reduce_result_{pc});"
    )
    .unwrap();
}

fn vector_reduce_combine(lhs: &str, rhs: &str, type4: u8, operation: u8, width: usize) -> String {
    match operation {
        0 => {
            let suffix = match width {
                1 => "epi8",
                2 => "epi16",
                4 => "epi32",
                8 => "epi64",
                _ => unreachable!(),
            };
            format!("_mm256_add_{suffix}({lhs}, {rhs})")
        }
        1 | 2 if width < 8 => {
            let signed = type4 % 2 == 0;
            let suffix = match (width, signed) {
                (1, true) => "epi8",
                (1, false) => "epu8",
                (2, true) => "epi16",
                (2, false) => "epu16",
                (4, true) => "epi32",
                (4, false) => "epu32",
                _ => unreachable!(),
            };
            format!(
                "_mm256_{}_{}({lhs}, {rhs})",
                if operation == 1 { "min" } else { "max" },
                suffix
            )
        }
        1 | 2 => {
            let signed = type4 % 2 == 0;
            let (compare_lhs, compare_rhs) = if signed {
                (lhs.to_owned(), rhs.to_owned())
            } else {
                let sign = "_mm256_set1_epi64x((long long)UINT64_C(0x8000000000000000))";
                (
                    format!("_mm256_xor_si256({lhs}, {sign})"),
                    format!("_mm256_xor_si256({rhs}, {sign})"),
                )
            };
            let (compare_left, compare_right) = if operation == 1 {
                (compare_lhs, compare_rhs)
            } else {
                (compare_rhs, compare_lhs)
            };
            let comparison = format!("_mm256_cmpgt_epi64({compare_left}, {compare_right})");
            format!("_mm256_blendv_epi8({lhs}, {rhs}, {comparison})")
        }
        3 => format!("_mm256_and_si256({lhs}, {rhs})"),
        4 => format!("_mm256_or_si256({lhs}, {rhs})"),
        5 => format!("_mm256_xor_si256({lhs}, {rhs})"),
        _ => unreachable!(),
    }
}

fn vector_reduce_shuffle_mask(width: usize, step: usize) -> String {
    let controls = (0..32)
        .map(|byte| {
            let half_byte = byte % 16;
            let lane = half_byte / width;
            let lane_byte = half_byte % width;
            (lane ^ step) * width + lane_byte
        })
        .map(|control| control.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    format!("_mm256_setr_epi8({controls})")
}

fn emit_vector_reduce_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    operation: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector reduction type".into()))?;
    if operation > 5 || (operation >= 3 && type4 >= 8) {
        return Err(KbcError("invalid vector reduction operation".into()));
    }
    writeln!(
        output,
        "    uint64_t kbc_reduce_{pc} = kbc_vread(vr[{ra}], 0u, {width}u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 1u; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_value_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);",
        vector_bytes / width
    )
    .unwrap();
    let expression = match operation {
        0 if type4 == 8 => format!(
            "kbc_bits_f32((uint32_t)kbc_reduce_{pc}) + kbc_bits_f32((uint32_t)kbc_value_{pc})"
        ),
        0 if type4 == 9 => format!("kbc_bits_f64(kbc_reduce_{pc}) + kbc_bits_f64(kbc_value_{pc})"),
        0 => format!("(kbc_reduce_{pc} + kbc_value_{pc}) & kbc_vmask({width}u)"),
        1 | 2 if type4 == 8 => format!(
            "kbc_{}_f32(kbc_bits_f32((uint32_t)kbc_reduce_{pc}), kbc_bits_f32((uint32_t)kbc_value_{pc}))",
            if operation == 1 { "min" } else { "max" }
        ),
        1 | 2 if type4 == 9 => format!(
            "kbc_{}_f64(kbc_bits_f64(kbc_reduce_{pc}), kbc_bits_f64(kbc_value_{pc}))",
            if operation == 1 { "min" } else { "max" }
        ),
        1 | 2 if type4 % 2 == 0 => format!(
            "(kbc_vsign(kbc_reduce_{pc}, {}u) {} kbc_vsign(kbc_value_{pc}, {}u)) ? kbc_reduce_{pc} : kbc_value_{pc}",
            width * 8,
            if operation == 1 { "<=" } else { ">=" },
            width * 8
        ),
        1 | 2 => format!(
            "(kbc_reduce_{pc} {} kbc_value_{pc}) ? kbc_reduce_{pc} : kbc_value_{pc}",
            if operation == 1 { "<=" } else { ">=" }
        ),
        3 => format!("kbc_reduce_{pc} & kbc_value_{pc}"),
        4 => format!("kbc_reduce_{pc} | kbc_value_{pc}"),
        5 => format!("kbc_reduce_{pc} ^ kbc_value_{pc}"),
        _ => unreachable!(),
    };
    if operation == 0 && type4 >= 8 {
        writeln!(
            output,
            "        const {} kbc_fp_reduce_{pc} = {expression};\n\
                 \x20       memcpy(&kbc_reduce_{pc}, &kbc_fp_reduce_{pc}, {width}u);",
            if type4 == 8 { "float" } else { "double" }
        )
        .unwrap();
    } else if matches!(operation, 1 | 2) && type4 >= 8 {
        writeln!(
            output,
            "        const {} kbc_fp_reduce_{pc} = {expression};\n\
                 \x20       memcpy(&kbc_reduce_{pc}, &kbc_fp_reduce_{pc}, {width}u);",
            if type4 == 8 { "float" } else { "double" }
        )
        .unwrap();
    } else {
        writeln!(output, "        kbc_reduce_{pc} = {expression};").unwrap();
    }
    output.push_str("    }\n");
    writeln!(
        output,
        "    kbc_vwrite(vr[{rd}], 0u, {width}u, kbc_reduce_{pc});"
    )
    .unwrap();
    Ok(())
}

pub(super) fn emit_instruction(
    output: &mut String,
    _function_index: usize,
    pc: usize,
    instruction: Instruction,
) -> Result<(), KbcError> {
    let rd = instruction.rd();
    let ra = instruction.ra();
    let rb = instruction.rb();
    let vector_bytes = instruction.vector_bytes;
    let opcode = instruction.opcode;
    match opcode {
        crate::instruction::opcode::VECTOR_ZIP | crate::instruction::opcode::VECTOR_UNZIP => {
            emit_vector_zip(
                output,
                pc,
                opcode,
                rd,
                ra,
                rb,
                instruction.type4(),
                instruction.flags(),
            )?;
        }
        crate::instruction::opcode::VECTOR_REVERSE => {
            emit_vector_reverse(output, pc, rd, ra, instruction.type4(), vector_bytes)?
        }
        crate::instruction::opcode::VECTOR_PERMUTE => {
            emit_vector_permute(output, pc, rd, ra, rb, instruction.type4(), vector_bytes)?
        }
        crate::instruction::opcode::VECTOR_SHUFFLE => {
            let controls = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}])");
            let too_large = format!(
                "_mm256_cmpeq_epi8(_mm256_min_epu8({controls}, _mm256_set1_epi8(16)), _mm256_set1_epi8(16))"
            );
            let safe_controls = format!(
                "_mm256_or_si256({controls}, _mm256_and_si256({too_large}, _mm256_set1_epi8((char)0x80)))"
            );
            let source = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}])");
            emit_vector_store(
                output,
                rd,
                format!("_mm256_shuffle_epi8({source}, {safe_controls})"),
            );
        }
        crate::instruction::opcode::VECTOR_REDUCE => {
            emit_vector_reduce(
                output,
                pc,
                rd,
                ra,
                instruction.type4(),
                instruction.flags(),
                vector_bytes,
            )?;
        }
        _ => unreachable!("unexpected vector opcode for this family"),
    }
    Ok(())
}
