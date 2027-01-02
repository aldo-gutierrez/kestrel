use std::fmt::Write as _;

use super::*;

fn emit_vector_conversion(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    type4: u8,
    flags: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector conversion type".into()))?;
    if !matches!(type4, 8 | 9) || flags > 1 {
        return Err(KbcError(
            "invalid vector conversion type or signedness".into(),
        ));
    }
    let signed = flags == 0;
    if opcode == crate::instruction::opcode::VECTOR_CONVERT_INT_TO_FLOAT && type4 == 8 && signed {
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_castps_si256(_mm256_cvtepi32_ps(_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}])))"
            ),
        );
        return Ok(());
    }
    if opcode == crate::instruction::opcode::VECTOR_CONVERT_INT_TO_FLOAT && type4 == 8 && !signed {
        let mut scalar = String::new();
        emit_vector_conversion_scalar(&mut scalar, pc, opcode, rd, ra, type4, flags, width);
        emit_commented_scalar(output, &scalar);
        writeln!(
            output,
            "    const __m256i kbc_i2f_u32_{pc} = {};\n\
             \x20   const __m256i kbc_i2f_u32_low_{pc} = _mm256_and_si256(kbc_i2f_u32_{pc}, _mm256_set1_epi32(0xffff));\n\
             \x20   const __m256i kbc_i2f_u32_high_{pc} = _mm256_srli_epi32(kbc_i2f_u32_{pc}, 16);\n\
             \x20   const __m256 kbc_i2f_u32_low_float_{pc} = _mm256_cvtepi32_ps(kbc_i2f_u32_low_{pc});\n\
             \x20   const __m256 kbc_i2f_u32_high_float_{pc} = _mm256_cvtepi32_ps(kbc_i2f_u32_high_{pc});\n\
             \x20   const __m256 kbc_i2f_u32_scaled_{pc} = _mm256_mul_ps(kbc_i2f_u32_high_float_{pc}, _mm256_set1_ps(65536.0f));",
            emit_vector_load(ra)
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_castps_si256(_mm256_add_ps(kbc_i2f_u32_scaled_{pc}, kbc_i2f_u32_low_float_{pc}))"
            ),
        );
        return Ok(());
    }
    if opcode == crate::instruction::opcode::VECTOR_CONVERT_INT_TO_FLOAT && type4 == 9 {
        let mut scalar = String::new();
        emit_vector_conversion_scalar(&mut scalar, pc, opcode, rd, ra, type4, flags, width);
        emit_commented_scalar(output, &scalar);
        emit_vector_i64_to_f64(output, pc, rd, ra, signed);
        return Ok(());
    }
    if opcode == crate::instruction::opcode::VECTOR_CONVERT_FLOAT_TO_INT && type4 == 8 {
        let mut scalar = String::new();
        emit_vector_conversion_scalar(&mut scalar, pc, opcode, rd, ra, type4, flags, width);
        emit_commented_scalar(output, &scalar);
        emit_vector_f32_to_i32(output, pc, rd, ra, signed);
        return Ok(());
    }
    if opcode == crate::instruction::opcode::VECTOR_CONVERT_FLOAT_TO_INT && type4 == 9 {
        let mut scalar = String::new();
        emit_vector_conversion_scalar(&mut scalar, pc, opcode, rd, ra, type4, flags, width);
        emit_commented_scalar(output, &scalar);
        emit_vector_f64_to_i64(output, pc, rd, ra, signed);
        return Ok(());
    }
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_value_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);",
        32 / width
    )
    .unwrap();
    if opcode == crate::instruction::opcode::VECTOR_CONVERT_INT_TO_FLOAT {
        let expression = match (type4, signed) {
            (8, true) => format!("(float)(int32_t)(uint32_t)kbc_value_{pc}"),
            (8, false) => format!("(float)(uint32_t)kbc_value_{pc}"),
            (9, true) => format!("(double)(int64_t)kbc_value_{pc}"),
            (9, false) => format!("(double)kbc_value_{pc}"),
            _ => unreachable!(),
        };
        let float_type = if type4 == 8 { "float" } else { "double" };
        writeln!(
            output,
            "        const {float_type} kbc_converted_{pc} = {expression};\n\
                 \x20       uint64_t kbc_bits_{pc} = 0; memcpy(&kbc_bits_{pc}, &kbc_converted_{pc}, {width}u);\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_bits_{pc});"
        )
        .unwrap();
    } else {
        let float_expr = if type4 == 8 {
            format!("kbc_bits_f32((uint32_t)kbc_value_{pc})")
        } else {
            format!("kbc_bits_f64(kbc_value_{pc})")
        };
        writeln!(
            output,
            "        const uint64_t kbc_converted_{pc} = kbc_f2i_sat((double)({float_expr}), {}u, {signed});\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_converted_{pc});",
            if type4 == 8 { 32 } else { 64 }
        )
        .unwrap();
    }
    output.push_str("    }\n");
    Ok(())
}

fn emit_vector_conversion_scalar(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    type4: u8,
    flags: u8,
    width: usize,
) {
    let signed = flags == 0;
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_value_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);",
        32 / width
    )
    .unwrap();
    if opcode == crate::instruction::opcode::VECTOR_CONVERT_INT_TO_FLOAT {
        let expression = match (type4, signed) {
            (8, true) => format!("(float)(int32_t)(uint32_t)kbc_value_{pc}"),
            (8, false) => format!("(float)(uint32_t)kbc_value_{pc}"),
            (9, true) => format!("(double)(int64_t)kbc_value_{pc}"),
            (9, false) => format!("(double)kbc_value_{pc}"),
            _ => unreachable!(),
        };
        let float_type = if type4 == 8 { "float" } else { "double" };
        writeln!(
            output,
            "        const {float_type} kbc_converted_{pc} = {expression};\n\
                 \x20       uint64_t kbc_bits_{pc} = 0; memcpy(&kbc_bits_{pc}, &kbc_converted_{pc}, {width}u);\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_bits_{pc});"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "        const uint64_t kbc_converted_{pc} = kbc_f2i_sat((double)kbc_bits_f32((uint32_t)kbc_value_{pc}), 32u, {signed});\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_converted_{pc});"
        )
        .unwrap();
    }
    output.push_str("    }\n");
}

fn emit_vector_f32_to_i32(output: &mut String, pc: usize, rd: usize, ra: usize, signed: bool) {
    writeln!(
        output,
        "    const __m256 kbc_f2i_f32_{pc} = _mm256_loadu_ps((const float *)(const void *)vr[{ra}]);\n\
         \x20   const __m256 kbc_f2i_nan_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, kbc_f2i_f32_{pc}, _CMP_UNORD_Q);"
    )
    .unwrap();
    if signed {
        writeln!(
            output,
            "    const __m256i kbc_f2i_truncated_{pc} = _mm256_cvttps_epi32(kbc_f2i_f32_{pc});\n\
             \x20   const __m256 kbc_f2i_high_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, _mm256_set1_ps(2147483648.0f), _CMP_GE_OQ);\n\
             \x20   const __m256 kbc_f2i_low_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, _mm256_set1_ps(-2147483648.0f), _CMP_LE_OQ);\n\
             \x20   const __m256i kbc_f2i_high_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_truncated_{pc}, _mm256_set1_epi32(INT32_MAX), _mm256_castps_si256(kbc_f2i_high_{pc}));\n\
             \x20   const __m256i kbc_f2i_low_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_high_clamped_{pc}, _mm256_set1_epi32(INT32_MIN), _mm256_castps_si256(kbc_f2i_low_{pc}));"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_blendv_epi8(kbc_f2i_low_clamped_{pc}, _mm256_setzero_si256(), _mm256_castps_si256(kbc_f2i_nan_{pc}))"
            ),
        );
    } else {
        writeln!(
            output,
            "    const __m256 kbc_f2i_half_range_{pc} = _mm256_set1_ps(2147483648.0f);\n\
             \x20   const __m256 kbc_f2i_high_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, kbc_f2i_half_range_{pc}, _CMP_GE_OQ);\n\
             \x20   const __m256i kbc_f2i_low_conversion_{pc} = _mm256_cvttps_epi32(kbc_f2i_f32_{pc});\n\
             \x20   const __m256i kbc_f2i_high_conversion_{pc} = _mm256_xor_si256(\n\
             \x20       _mm256_cvttps_epi32(_mm256_sub_ps(kbc_f2i_f32_{pc}, kbc_f2i_half_range_{pc})),\n\
             \x20       _mm256_set1_epi32((int)0x80000000u));\n\
             \x20   const __m256i kbc_f2i_range_value_{pc} = _mm256_blendv_epi8(\n\
             \x20       kbc_f2i_low_conversion_{pc}, kbc_f2i_high_conversion_{pc}, _mm256_castps_si256(kbc_f2i_high_{pc}));\n\
             \x20   const __m256 kbc_f2i_nonpositive_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, _mm256_setzero_ps(), _CMP_LE_OQ);\n\
             \x20   const __m256 kbc_f2i_overflow_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, _mm256_set1_ps(4294967296.0f), _CMP_GE_OQ);\n\
             \x20   const __m256i kbc_f2i_nonnegative_value_{pc} = _mm256_blendv_epi8(kbc_f2i_range_value_{pc}, _mm256_setzero_si256(), _mm256_castps_si256(kbc_f2i_nonpositive_{pc}));\n\
             \x20   const __m256i kbc_f2i_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_nonnegative_value_{pc}, _mm256_set1_epi32(-1), _mm256_castps_si256(kbc_f2i_overflow_{pc}));"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_blendv_epi8(kbc_f2i_clamped_{pc}, _mm256_setzero_si256(), _mm256_castps_si256(kbc_f2i_nan_{pc}))"
            ),
        );
    }
}

fn emit_vector_i64_to_f64(output: &mut String, pc: usize, rd: usize, ra: usize, signed: bool) {
    writeln!(
        output,
        "    const __m256i kbc_i2f_i64_{pc} = {};\n\
         \x20   const __m256i kbc_i2f_low_vec_{pc} = _mm256_permutevar8x32_epi32(kbc_i2f_i64_{pc}, _mm256_setr_epi32(0, 2, 4, 6, 0, 2, 4, 6));\n\
         \x20   const __m256i kbc_i2f_high_vec_{pc} = _mm256_permutevar8x32_epi32(kbc_i2f_i64_{pc}, _mm256_setr_epi32(1, 3, 5, 7, 1, 3, 5, 7));\n\
         \x20   const __m128i kbc_i2f_low32_{pc} = _mm256_castsi256_si128(kbc_i2f_low_vec_{pc});\n\
         \x20   const __m128i kbc_i2f_high32_{pc} = _mm256_castsi256_si128(kbc_i2f_high_vec_{pc});",
        emit_vector_load(ra)
    )
    .unwrap();
    if signed {
        writeln!(
            output,
            "    const __m256d kbc_i2f_high_double_{pc} = _mm256_cvtepi32_pd(kbc_i2f_high32_{pc});"
        )
        .unwrap();
    } else {
        emit_u32_to_f64(output, pc, "high", "kbc_i2f_high32");
    }
    emit_u32_to_f64(output, pc, "low", "kbc_i2f_low32");
    writeln!(
        output,
        "    const __m256d kbc_i2f_high_scaled_{pc} = _mm256_mul_pd(kbc_i2f_high_double_{pc}, _mm256_set1_pd(4294967296.0));\n\
         \x20   const __m256d kbc_i2f_result_{pc} = _mm256_add_pd(kbc_i2f_high_scaled_{pc}, kbc_i2f_low_double_{pc});"
    )
    .unwrap();
    emit_vector_store(
        output,
        rd,
        format!("_mm256_castpd_si256(kbc_i2f_result_{pc})"),
    );
}

fn emit_u32_to_f64(output: &mut String, pc: usize, name: &str, source: &str) {
    writeln!(
        output,
        "    const __m128i kbc_i2f_{name}_sign32_{pc} = _mm_cmplt_epi32({source}_{pc}, _mm_setzero_si128());\n\
         \x20   const __m256d kbc_i2f_{name}_signed_double_{pc} = _mm256_cvtepi32_pd({source}_{pc});\n\
         \x20   const __m256i kbc_i2f_{name}_sign64_{pc} = _mm256_cvtepi32_epi64(kbc_i2f_{name}_sign32_{pc});\n\
         \x20   const __m256d kbc_i2f_{name}_correction_{pc} = _mm256_and_pd(_mm256_castsi256_pd(kbc_i2f_{name}_sign64_{pc}), _mm256_set1_pd(4294967296.0));\n\
         \x20   const __m256d kbc_i2f_{name}_double_{pc} = _mm256_add_pd(kbc_i2f_{name}_signed_double_{pc}, kbc_i2f_{name}_correction_{pc});"
    )
    .unwrap();
}

fn emit_f64_to_u32_bits(output: &mut String, pc: usize, name: &str, input: &str) {
    writeln!(
        output,
        "    const __m256d kbc_f2i_{name}_high_mask_{pc} = _mm256_cmp_pd({input}, _mm256_set1_pd(2147483648.0), _CMP_GE_OQ);\n\
         \x20   const __m128i kbc_f2i_{name}_low_{pc} = _mm256_cvttpd_epi32({input});\n\
         \x20   const __m128i kbc_f2i_{name}_upper_{pc} = _mm256_cvttpd_epi32(_mm256_sub_pd({input}, _mm256_set1_pd(2147483648.0)));\n\
         \x20   const __m128i kbc_f2i_{name}_upper_bits_{pc} = _mm_xor_si128(kbc_f2i_{name}_upper_{pc}, _mm_set1_epi32((int)0x80000000u));\n\
         \x20   const __m128i kbc_f2i_{name}_mask32_{pc} = _mm_srai_epi32(_mm256_cvttpd_epi32(kbc_f2i_{name}_high_mask_{pc}), 31);\n\
         \x20   const __m128i kbc_f2i_{name}_bits_{pc} = _mm_blendv_epi8(kbc_f2i_{name}_low_{pc}, kbc_f2i_{name}_upper_bits_{pc}, kbc_f2i_{name}_mask32_{pc});"
    )
    .unwrap();
}

fn emit_vector_f64_to_i64(output: &mut String, pc: usize, rd: usize, ra: usize, signed: bool) {
    writeln!(
        output,
        "    const __m256d kbc_f2i_input_{pc} = _mm256_loadu_pd((const double *)(const void *)vr[{ra}]);\n\
         \x20   const __m256d kbc_f2i_truncated_{pc} = _mm256_round_pd(kbc_f2i_input_{pc}, _MM_FROUND_TO_ZERO | _MM_FROUND_NO_EXC);"
    )
    .unwrap();
    if signed {
        writeln!(
            output,
            "    const __m256d kbc_f2i_magnitude_{pc} = _mm256_andnot_pd(_mm256_set1_pd(-0.0), kbc_f2i_truncated_{pc});"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "    const __m256d kbc_f2i_magnitude_{pc} = kbc_f2i_truncated_{pc};"
        )
        .unwrap();
    }
    writeln!(
        output,
        "    const __m256d kbc_f2i_high_double_{pc} = _mm256_round_pd(_mm256_mul_pd(kbc_f2i_magnitude_{pc}, _mm256_set1_pd(0.00000000023283064365386962890625)), _MM_FROUND_TO_ZERO | _MM_FROUND_NO_EXC);\n\
         \x20   const __m256d kbc_f2i_high_scaled_{pc} = _mm256_mul_pd(kbc_f2i_high_double_{pc}, _mm256_set1_pd(4294967296.0));\n\
         \x20   const __m256d kbc_f2i_low_double_{pc} = _mm256_sub_pd(kbc_f2i_magnitude_{pc}, kbc_f2i_high_scaled_{pc});"
    )
    .unwrap();
    emit_f64_to_u32_bits(output, pc, "high", &format!("kbc_f2i_high_double_{pc}"));
    emit_f64_to_u32_bits(output, pc, "low", &format!("kbc_f2i_low_double_{pc}"));
    writeln!(
        output,
        "    const __m256i kbc_f2i_high_qword_{pc} = _mm256_cvtepu32_epi64(kbc_f2i_high_bits_{pc});\n\
         \x20   const __m256i kbc_f2i_low_qword_{pc} = _mm256_cvtepu32_epi64(kbc_f2i_low_bits_{pc});\n\
         \x20   const __m256i kbc_f2i_magnitude_bits_{pc} = _mm256_or_si256(_mm256_slli_epi64(kbc_f2i_high_qword_{pc}, 32), kbc_f2i_low_qword_{pc});"
    )
    .unwrap();
    if signed {
        writeln!(
            output,
            "    const __m256d kbc_f2i_negative_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, _mm256_setzero_pd(), _CMP_LT_OQ);\n\
             \x20   const __m256i kbc_f2i_negated_{pc} = _mm256_sub_epi64(_mm256_setzero_si256(), kbc_f2i_magnitude_bits_{pc});\n\
             \x20   const __m256i kbc_f2i_signed_{pc} = _mm256_blendv_epi8(kbc_f2i_magnitude_bits_{pc}, kbc_f2i_negated_{pc}, _mm256_castpd_si256(kbc_f2i_negative_{pc}));\n\
             \x20   const __m256d kbc_f2i_too_high_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, _mm256_set1_pd(9223372036854775808.0), _CMP_GE_OQ);\n\
             \x20   const __m256d kbc_f2i_too_low_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, _mm256_set1_pd(-9223372036854775808.0), _CMP_LE_OQ);\n\
             \x20   const __m256i kbc_f2i_high_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_signed_{pc}, _mm256_set1_epi64x(INT64_MAX), _mm256_castpd_si256(kbc_f2i_too_high_{pc}));\n\
             \x20   const __m256i kbc_f2i_low_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_high_clamped_{pc}, _mm256_set1_epi64x(INT64_MIN), _mm256_castpd_si256(kbc_f2i_too_low_{pc}));\n\
             \x20   const __m256d kbc_f2i_nan_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, kbc_f2i_input_{pc}, _CMP_UNORD_Q);"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_blendv_epi8(kbc_f2i_low_clamped_{pc}, _mm256_setzero_si256(), _mm256_castpd_si256(kbc_f2i_nan_{pc}))"
            ),
        );
    } else {
        writeln!(
            output,
            "    const __m256d kbc_f2i_nonpositive_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, _mm256_setzero_pd(), _CMP_LE_OQ);\n\
             \x20   const __m256d kbc_f2i_too_high_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, _mm256_set1_pd(18446744073709551616.0), _CMP_GE_OQ);\n\
             \x20   const __m256i kbc_f2i_zero_clamped_{pc} = _mm256_andnot_si256(_mm256_castpd_si256(kbc_f2i_nonpositive_{pc}), kbc_f2i_magnitude_bits_{pc});\n\
             \x20   const __m256i kbc_f2i_high_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_zero_clamped_{pc}, _mm256_set1_epi64x(-1LL), _mm256_castpd_si256(kbc_f2i_too_high_{pc}));\n\
             \x20   const __m256d kbc_f2i_nan_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, kbc_f2i_input_{pc}, _CMP_UNORD_Q);"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_blendv_epi8(kbc_f2i_high_clamped_{pc}, _mm256_setzero_si256(), _mm256_castpd_si256(kbc_f2i_nan_{pc}))"
            ),
        );
    }
}

fn emit_vector_widen_narrow(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    if opcode == crate::instruction::opcode::VECTOR_WIDEN {
        if matches!(type4, 0..=5) {
            let source_width = if type4 <= 1 {
                1
            } else if type4 <= 3 {
                2
            } else {
                4
            };
            let intrinsic = match type4 {
                0 => "_mm256_cvtepi8_epi16",
                1 => "_mm256_cvtepu8_epi16",
                2 => "_mm256_cvtepi16_epi32",
                3 => "_mm256_cvtepu16_epi32",
                4 => "_mm256_cvtepi32_epi64",
                5 => "_mm256_cvtepu32_epi64",
                _ => unreachable!(),
            };
            let source = format!(
                "_mm_loadu_si128((const __m128i *)(const void *)(vr[{ra}] + {}u))",
                flags as usize * (vector_bytes / 2)
            );
            emit_vector_store(output, rd, format!("{intrinsic}({source})"));
            let _ = source_width;
        } else if type4 == 8 {
            let source = format!(
                "_mm_loadu_ps((const float *)(const void *)(vr[{ra}] + {}u))",
                flags as usize * (vector_bytes / 2)
            );
            writeln!(
                output,
                "    _mm256_storeu_pd((double *)(void *)vr[{rd}], _mm256_cvtps_pd({source}));"
            )
            .unwrap();
        } else {
            let mut scalar = String::new();
            emit_vector_widen_fp16_scalar(&mut scalar, pc, rd, ra, type4, flags, vector_bytes);
            if matches!(type4, 0xA | 0xB) {
                emit_commented_scalar(output, &scalar);
                let source = format!(
                    "_mm_loadu_si128((const __m128i *)(const void *)(vr[{ra}] + {}u))",
                    flags as usize * (vector_bytes / 2)
                );
                let widened = if type4 == 0xA {
                    format!("_mm256_castps_si256(_mm256_cvtph_ps({source}))")
                } else {
                    format!("_mm256_slli_epi32(_mm256_cvtepu16_epi32({source}), 16)")
                };
                emit_vector_store(output, rd, widened);
            } else {
                output.push_str(&scalar);
            }
        }
    } else {
        let width =
            vector_width(type4).ok_or_else(|| KbcError("invalid vector narrowing type".into()))?;
        if vector_bytes == 16 {
            emit_vector_narrow_scalar(output, pc, rd, ra, rb, type4, flags, width, vector_bytes);
        } else if type4 == 9 {
            writeln!(
                output,
                "    const __m128 kbc_narrow_a_{pc} = _mm256_cvtpd_ps(_mm256_loadu_pd((const double *)(const void *)vr[{ra}]));\n\
                     \x20   const __m128 kbc_narrow_b_{pc} = _mm256_cvtpd_ps(_mm256_loadu_pd((const double *)(const void *)vr[{rb}]));\n\
                     \x20   __m256 kbc_narrow_out_{pc} = _mm256_castps128_ps256(kbc_narrow_a_{pc});\n\
                     \x20   kbc_narrow_out_{pc} = _mm256_insertf128_ps(kbc_narrow_out_{pc}, kbc_narrow_b_{pc}, 1);\n\
                     \x20   _mm256_storeu_ps((float *)(void *)vr[{rd}], kbc_narrow_out_{pc});"
            )
            .unwrap();
        } else if flags == 1 && type4 % 2 == 0 && matches!(type4, 2 | 4) {
            let pack = if type4 == 2 {
                "_mm256_packs_epi16"
            } else {
                "_mm256_packs_epi32"
            };
            let packed = format!("{pack}({}, {})", emit_vector_load(ra), emit_vector_load(rb));
            emit_vector_store(
                output,
                rd,
                format!("_mm256_permute4x64_epi64({packed}, _MM_SHUFFLE(3, 1, 2, 0))"),
            );
        } else if (2..=7).contains(&type4) {
            emit_vector_narrow_integer_avx2(output, pc, rd, ra, rb, type4, flags, width);
        } else if type4 == 8 && flags == 0 {
            emit_vector_narrow_f16(output, pc, rd, ra, rb);
        } else if type4 == 8 && flags == 1 {
            emit_vector_narrow_bf16(output, pc, rd, ra, rb);
        } else {
            emit_vector_narrow_scalar(output, pc, rd, ra, rb, type4, flags, width, vector_bytes);
        }
    }
    Ok(())
}

fn emit_vector_narrow_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
    width: usize,
    vector_bytes: usize,
) {
    let source_lanes = vector_bytes / width;
    let dest_width = width / 2;
    let type_signed = type4 % 2 == 0;
    writeln!(
        output,
        "    uint8_t kbc_narrow_a_{pc}[32], kbc_narrow_b_{pc}[32], kbc_narrow_out_{pc}[32] = {{0}};\n\
             \x20   memcpy(kbc_narrow_a_{pc}, vr[{ra}], 32u);\n\
             \x20   memcpy(kbc_narrow_b_{pc}, vr[{rb}], 32u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {source_lanes}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_src_a_{pc} = kbc_vread(kbc_narrow_a_{pc}, kbc_lane_{pc}, {width}u);\n\
             \x20       const uint64_t kbc_src_b_{pc} = kbc_vread(kbc_narrow_b_{pc}, kbc_lane_{pc}, {width}u);\n\
             \x20       uint64_t kbc_dst_a_{pc}, kbc_dst_b_{pc};"
    )
    .unwrap();
    if type4 == 8 {
        let convert = if flags == 0 {
            "kbc_f32_to_f16"
        } else {
            "kbc_f32_to_bf16"
        };
        writeln!(
            output,
            "        kbc_dst_a_{pc} = {convert}(kbc_bits_f32((uint32_t)kbc_src_a_{pc}));\n\
                 \x20       kbc_dst_b_{pc} = {convert}(kbc_bits_f32((uint32_t)kbc_src_b_{pc}));"
        )
        .unwrap();
    } else if type4 == 9 {
        writeln!(
            output,
            "        const float kbc_fa_{pc} = (float)kbc_bits_f64(kbc_src_a_{pc});\n\
                 \x20       const float kbc_fb_{pc} = (float)kbc_bits_f64(kbc_src_b_{pc});\n\
                 \x20       uint32_t kbc_fabits_{pc}, kbc_fbbits_{pc};\n\
                 \x20       memcpy(&kbc_fabits_{pc}, &kbc_fa_{pc}, sizeof(kbc_fabits_{pc}));\n\
                 \x20       memcpy(&kbc_fbbits_{pc}, &kbc_fb_{pc}, sizeof(kbc_fbbits_{pc}));\n\
                 \x20       kbc_dst_a_{pc} = kbc_fabits_{pc}; kbc_dst_b_{pc} = kbc_fbbits_{pc};"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "        kbc_dst_a_{pc} = kbc_narrow_integer(kbc_src_a_{pc}, {}u, {}u, {type_signed}, {});\n\
                 \x20       kbc_dst_b_{pc} = kbc_narrow_integer(kbc_src_b_{pc}, {}u, {}u, {type_signed}, {});",
            width * 8,
            dest_width * 8,
            flags == 1,
            width * 8,
            dest_width * 8,
            flags == 1,
        )
        .unwrap();
    }
    writeln!(
        output,
        "        kbc_vwrite(kbc_narrow_out_{pc}, kbc_lane_{pc}, {dest_width}u, kbc_dst_a_{pc});\n\
             \x20       kbc_vwrite(kbc_narrow_out_{pc}, {source_lanes}u + kbc_lane_{pc}, {dest_width}u, kbc_dst_b_{pc});\n\
             \x20   }}\n\
             \x20   memcpy(vr[{rd}], kbc_narrow_out_{pc}, 32u);"
    )
    .unwrap();
}

fn emit_vector_narrow_integer_avx2(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
    width: usize,
) {
    let mut scalar = String::new();
    emit_vector_narrow_scalar(&mut scalar, pc, rd, ra, rb, type4, flags, width, 32);
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m256i kbc_narrow_a_{pc} = {};\n\
         \x20   const __m256i kbc_narrow_b_{pc} = {};",
        emit_vector_load(ra),
        emit_vector_load(rb)
    )
    .unwrap();

    if width == 2 {
        let (a, b) = if flags == 0 {
            (
                format!("_mm256_and_si256(kbc_narrow_a_{pc}, _mm256_set1_epi16(0x00ff))"),
                format!("_mm256_and_si256(kbc_narrow_b_{pc}, _mm256_set1_epi16(0x00ff))"),
            )
        } else {
            (
                format!("_mm256_min_epu16(kbc_narrow_a_{pc}, _mm256_set1_epi16(255))"),
                format!("_mm256_min_epu16(kbc_narrow_b_{pc}, _mm256_set1_epi16(255))"),
            )
        };
        writeln!(
            output,
            "    const __m256i kbc_narrow_a16_{pc} = {a};\n\
             \x20   const __m256i kbc_narrow_b16_{pc} = {b};\n\
             \x20   const __m256i kbc_narrow_packed_{pc} = _mm256_packus_epi16(kbc_narrow_a16_{pc}, kbc_narrow_b16_{pc});"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_permute4x64_epi64(kbc_narrow_packed_{pc}, _MM_SHUFFLE(3, 1, 2, 0))"),
        );
    } else if width == 4 {
        let (a, b) = if flags == 0 {
            (
                format!("_mm256_and_si256(kbc_narrow_a_{pc}, _mm256_set1_epi32(0xffff))"),
                format!("_mm256_and_si256(kbc_narrow_b_{pc}, _mm256_set1_epi32(0xffff))"),
            )
        } else {
            (
                format!("_mm256_min_epu32(kbc_narrow_a_{pc}, _mm256_set1_epi32(65535))"),
                format!("_mm256_min_epu32(kbc_narrow_b_{pc}, _mm256_set1_epi32(65535))"),
            )
        };
        writeln!(
            output,
            "    const __m256i kbc_narrow_a32_{pc} = {a};\n\
             \x20   const __m256i kbc_narrow_b32_{pc} = {b};\n\
             \x20   const __m256i kbc_narrow_packed_{pc} = _mm256_packus_epi32(kbc_narrow_a32_{pc}, kbc_narrow_b32_{pc});"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_permute4x64_epi64(kbc_narrow_packed_{pc}, _MM_SHUFFLE(3, 1, 2, 0))"),
        );
    } else {
        let signed = type4 % 2 == 0;
        if flags == 1 && signed {
            writeln!(
                output,
                "    const __m256i kbc_narrow_a_low_{pc} = _mm256_cmpgt_epi64(_mm256_set1_epi64x(INT32_MIN), kbc_narrow_a_{pc});\n\
                 \x20   const __m256i kbc_narrow_a_high_{pc} = _mm256_cmpgt_epi64(kbc_narrow_a_{pc}, _mm256_set1_epi64x(INT32_MAX));\n\
                 \x20   const __m256i kbc_narrow_b_low_{pc} = _mm256_cmpgt_epi64(_mm256_set1_epi64x(INT32_MIN), kbc_narrow_b_{pc});\n\
                 \x20   const __m256i kbc_narrow_b_high_{pc} = _mm256_cmpgt_epi64(kbc_narrow_b_{pc}, _mm256_set1_epi64x(INT32_MAX));\n\
                 \x20   const __m256i kbc_narrow_a_clamped_{pc} = _mm256_blendv_epi8(_mm256_blendv_epi8(kbc_narrow_a_{pc}, _mm256_set1_epi64x(INT32_MIN), kbc_narrow_a_low_{pc}), _mm256_set1_epi64x(INT32_MAX), kbc_narrow_a_high_{pc});\n\
                 \x20   const __m256i kbc_narrow_b_clamped_{pc} = _mm256_blendv_epi8(_mm256_blendv_epi8(kbc_narrow_b_{pc}, _mm256_set1_epi64x(INT32_MIN), kbc_narrow_b_low_{pc}), _mm256_set1_epi64x(INT32_MAX), kbc_narrow_b_high_{pc});"
            )
            .unwrap();
        } else if flags == 1 {
            let sign = "_mm256_set1_epi64x((long long)UINT64_C(0x8000000000000000))";
            writeln!(
                output,
                "    const __m256i kbc_narrow_sign_{pc} = {sign};\n\
                 \x20   const __m256i kbc_narrow_limit_{pc} = _mm256_set1_epi64x(4294967295LL);\n\
                 \x20   const __m256i kbc_narrow_over_a_{pc} = _mm256_cmpgt_epi64(_mm256_xor_si256(kbc_narrow_a_{pc}, kbc_narrow_sign_{pc}), _mm256_xor_si256(kbc_narrow_limit_{pc}, kbc_narrow_sign_{pc}));\n\
                 \x20   const __m256i kbc_narrow_over_b_{pc} = _mm256_cmpgt_epi64(_mm256_xor_si256(kbc_narrow_b_{pc}, kbc_narrow_sign_{pc}), _mm256_xor_si256(kbc_narrow_limit_{pc}, kbc_narrow_sign_{pc}));\n\
                 \x20   const __m256i kbc_narrow_a_clamped_{pc} = _mm256_blendv_epi8(kbc_narrow_a_{pc}, kbc_narrow_limit_{pc}, kbc_narrow_over_a_{pc});\n\
                 \x20   const __m256i kbc_narrow_b_clamped_{pc} = _mm256_blendv_epi8(kbc_narrow_b_{pc}, kbc_narrow_limit_{pc}, kbc_narrow_over_b_{pc});"
            )
            .unwrap();
        } else {
            writeln!(
                output,
                "    const __m256i kbc_narrow_a_clamped_{pc} = kbc_narrow_a_{pc};\n\
                 \x20   const __m256i kbc_narrow_b_clamped_{pc} = kbc_narrow_b_{pc};"
            )
            .unwrap();
        }
        writeln!(
            output,
            "    const __m256i kbc_narrow_a_words_{pc} = _mm256_permutevar8x32_epi32(kbc_narrow_a_clamped_{pc}, _mm256_setr_epi32(0, 2, 4, 6, 0, 2, 4, 6));\n\
             \x20   const __m256i kbc_narrow_b_words_{pc} = _mm256_permutevar8x32_epi32(kbc_narrow_b_clamped_{pc}, _mm256_setr_epi32(0, 2, 4, 6, 0, 2, 4, 6));\n\
             \x20   __m256i kbc_narrow_out_{pc} = _mm256_castsi128_si256(_mm256_castsi256_si128(kbc_narrow_a_words_{pc}));\n\
             \x20   kbc_narrow_out_{pc} = _mm256_inserti128_si256(kbc_narrow_out_{pc}, _mm256_castsi256_si128(kbc_narrow_b_words_{pc}), 1);"
        )
        .unwrap();
        emit_vector_store(output, rd, format!("kbc_narrow_out_{pc}"));
    }
}

fn emit_vector_narrow_fp_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    convert: &str,
) {
    writeln!(
        output,
        "    uint8_t kbc_narrow_a_{pc}[32], kbc_narrow_b_{pc}[32], kbc_narrow_out_{pc}[32] = {{0}};\n\
         \x20   memcpy(kbc_narrow_a_{pc}, vr[{ra}], 32u);\n\
         \x20   memcpy(kbc_narrow_b_{pc}, vr[{rb}], 32u);\n\
         \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < 8u; ++kbc_lane_{pc}) {{\n\
         \x20       const uint32_t kbc_bits_a_{pc} = (uint32_t)kbc_vread(kbc_narrow_a_{pc}, kbc_lane_{pc}, 4u);\n\
         \x20       const uint32_t kbc_bits_b_{pc} = (uint32_t)kbc_vread(kbc_narrow_b_{pc}, kbc_lane_{pc}, 4u);\n\
         \x20       const uint16_t kbc_narrow_a_value_{pc} = {convert}(kbc_bits_f32(kbc_bits_a_{pc}));\n\
         \x20       const uint16_t kbc_narrow_b_value_{pc} = {convert}(kbc_bits_f32(kbc_bits_b_{pc}));\n\
         \x20       kbc_vwrite(kbc_narrow_out_{pc}, kbc_lane_{pc}, 2u, kbc_narrow_a_value_{pc});\n\
         \x20       kbc_vwrite(kbc_narrow_out_{pc}, 8u + kbc_lane_{pc}, 2u, kbc_narrow_b_value_{pc});\n\
         \x20   }}\n\
         \x20   memcpy(vr[{rd}], kbc_narrow_out_{pc}, 32u);"
    )
    .unwrap();
}

fn emit_vector_narrow_f16(output: &mut String, pc: usize, rd: usize, ra: usize, rb: usize) {
    let mut scalar = String::new();
    emit_vector_narrow_fp_scalar(&mut scalar, pc, rd, ra, rb, "kbc_f32_to_f16");
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m128i kbc_narrow_f16_a_{pc} = _mm256_cvtps_ph(\n\
         \x20       _mm256_loadu_ps((const float *)(const void *)vr[{ra}]),\n\
         \x20       _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC);\n\
         \x20   const __m128i kbc_narrow_f16_b_{pc} = _mm256_cvtps_ph(\n\
         \x20       _mm256_loadu_ps((const float *)(const void *)vr[{rb}]),\n\
         \x20       _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC);\n\
         \x20   __m256i kbc_narrow_f16_out_{pc} = _mm256_castsi128_si256(kbc_narrow_f16_a_{pc});\n\
         \x20   kbc_narrow_f16_out_{pc} = _mm256_inserti128_si256(kbc_narrow_f16_out_{pc}, kbc_narrow_f16_b_{pc}, 1);"
    )
    .unwrap();
    emit_vector_store(output, rd, format!("kbc_narrow_f16_out_{pc}"));
}

fn emit_vector_narrow_bf16(output: &mut String, pc: usize, rd: usize, ra: usize, rb: usize) {
    let mut scalar = String::new();
    emit_vector_narrow_fp_scalar(&mut scalar, pc, rd, ra, rb, "kbc_f32_to_bf16");
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m256i kbc_bf16_a_bits_{pc} = {};\n\
         \x20   const __m256i kbc_bf16_b_bits_{pc} = {};",
        emit_vector_load(ra),
        emit_vector_load(rb)
    )
    .unwrap();
    for side in ["a", "b"] {
        writeln!(
            output,
            "    const __m256i kbc_bf16_{side}_abs_{pc} = _mm256_and_si256(kbc_bf16_{side}_bits_{pc}, _mm256_set1_epi32(0x7fffffff));\n\
             \x20   const __m256i kbc_bf16_{side}_nan_{pc} = _mm256_cmpgt_epi32(kbc_bf16_{side}_abs_{pc}, _mm256_set1_epi32(0x7f800000));\n\
             \x20   const __m256i kbc_bf16_{side}_bias_{pc} = _mm256_add_epi32(_mm256_set1_epi32(0x7fff), _mm256_and_si256(_mm256_srli_epi32(kbc_bf16_{side}_bits_{pc}, 16), _mm256_set1_epi32(1)));\n\
             \x20   const __m256i kbc_bf16_{side}_rounded_{pc} = _mm256_srli_epi32(_mm256_add_epi32(kbc_bf16_{side}_bits_{pc}, kbc_bf16_{side}_bias_{pc}), 16);\n\
             \x20   const __m256i kbc_bf16_{side}_nan_value_{pc} = _mm256_or_si256(_mm256_srli_epi32(kbc_bf16_{side}_bits_{pc}, 16), _mm256_set1_epi32(0x40));\n\
             \x20   const __m256i kbc_bf16_{side}_value_{pc} = _mm256_blendv_epi8(kbc_bf16_{side}_rounded_{pc}, kbc_bf16_{side}_nan_value_{pc}, kbc_bf16_{side}_nan_{pc});\n\
             \x20   const __m256i kbc_bf16_{side}_centered_{pc} = _mm256_sub_epi32(kbc_bf16_{side}_value_{pc}, _mm256_set1_epi32(32768));"
        )
        .unwrap();
    }
    writeln!(
        output,
        "    const __m256i kbc_bf16_packed_{pc} = _mm256_packs_epi32(kbc_bf16_a_centered_{pc}, kbc_bf16_b_centered_{pc});\n\
         \x20   const __m256i kbc_bf16_ordered_{pc} = _mm256_permute4x64_epi64(kbc_bf16_packed_{pc}, _MM_SHUFFLE(3, 1, 2, 0));"
    )
    .unwrap();
    emit_vector_store(
        output,
        rd,
        format!("_mm256_xor_si256(kbc_bf16_ordered_{pc}, _mm256_set1_epi16(INT16_MIN))"),
    );
}

fn emit_vector_widen_fp16_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    flags: u8,
    vector_bytes: usize,
) {
    writeln!(
        output,
        "    uint8_t kbc_widen_source_{pc}[32]; memcpy(kbc_widen_source_{pc}, vr[{ra}], 32u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const unsigned kbc_source_lane_{pc} = {}u * {}u + kbc_lane_{pc};\n\
             \x20       const uint16_t kbc_half_{pc} = (uint16_t)kbc_vread(kbc_widen_source_{pc}, kbc_source_lane_{pc}, 2u);\n\
             \x20       const float kbc_float_{pc} = {};\n\
             \x20       uint32_t kbc_bits_{pc}; memcpy(&kbc_bits_{pc}, &kbc_float_{pc}, sizeof(kbc_bits_{pc}));\n\
             \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, 4u, kbc_bits_{pc});\n\
             \x20   }}",
        vector_bytes / 4,
        flags,
        vector_bytes / 4,
        if type4 == 0xA {
            format!("kbc_f16_to_f32(kbc_half_{pc})")
        } else {
            format!("kbc_bf16_to_f32(kbc_half_{pc})")
        }
    )
    .unwrap();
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
        crate::instruction::opcode::VECTOR_CONVERT_INT_TO_FLOAT
        | crate::instruction::opcode::VECTOR_CONVERT_FLOAT_TO_INT => {
            emit_vector_conversion(
                output,
                pc,
                opcode,
                rd,
                ra,
                instruction.type4(),
                instruction.flags(),
            )?;
        }
        crate::instruction::opcode::VECTOR_WIDEN | crate::instruction::opcode::VECTOR_NARROW => {
            emit_vector_widen_narrow(
                output,
                pc,
                opcode,
                rd,
                ra,
                rb,
                instruction.type4(),
                instruction.flags(),
                vector_bytes,
            )?;
        }
        _ => unreachable!("unexpected vector opcode for this family"),
    }
    Ok(())
}
