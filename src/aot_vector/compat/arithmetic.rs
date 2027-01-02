use std::fmt::Write as _;

use super::*;

fn emit_vector_binary(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector binary element type".into()))?;
    if opcode == crate::instruction::opcode::VECTOR_DIVIDE && type4 < 8 {
        return Err(KbcError("invalid vector divide element type".into()));
    }
    if type4 >= 8 {
        let suffix = if type4 == 8 { "ps" } else { "pd" };
        let cast = if type4 == 8 {
            "_mm256_castps_si256"
        } else {
            "_mm256_castpd_si256"
        };
        let operation = match opcode {
            crate::instruction::opcode::VECTOR_ADD => "add",
            crate::instruction::opcode::VECTOR_SUBTRACT => "sub",
            crate::instruction::opcode::VECTOR_MULTIPLY => "mul",
            crate::instruction::opcode::VECTOR_DIVIDE => "div",
            _ => unreachable!(),
        };
        emit_vector_store(
            output,
            rd,
            format!(
                "{cast}(_mm256_{operation}_{suffix}(_mm256_loadu_{suffix}((const {} *)(const void *)vr[{ra}]), _mm256_loadu_{suffix}((const {} *)(const void *)vr[{rb}])))",
                if type4 == 8 { "float" } else { "double" },
                if type4 == 8 { "float" } else { "double" },
            ),
        );
    } else if opcode == crate::instruction::opcode::VECTOR_MULTIPLY && width == 1 {
        emit_vector_mul_i8(output, pc, rd, ra, rb, width);
    } else if opcode == crate::instruction::opcode::VECTOR_MULTIPLY && width == 8 {
        emit_vector_mul_i64(output, pc, rd, ra, rb, width);
    } else {
        let suffix = match width {
            1 => "epi8",
            2 => "epi16",
            4 => "epi32",
            8 => "epi64",
            _ => unreachable!(),
        };
        let operation = match opcode {
            crate::instruction::opcode::VECTOR_ADD => "add",
            crate::instruction::opcode::VECTOR_SUBTRACT => "sub",
            crate::instruction::opcode::VECTOR_MULTIPLY => "mullo",
            _ => unreachable!(),
        };
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_{operation}_{suffix}({}, {})",
                emit_vector_load(ra),
                emit_vector_load(rb)
            ),
        );
    }
    Ok(())
}

fn emit_vector_binary_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    width: usize,
    opcode: u8,
) {
    let operation = match opcode {
        crate::instruction::opcode::VECTOR_ADD => format!("kbc_a_{pc} + kbc_b_{pc}"),
        crate::instruction::opcode::VECTOR_SUBTRACT => format!("kbc_a_{pc} - kbc_b_{pc}"),
        crate::instruction::opcode::VECTOR_MULTIPLY => format!("kbc_a_{pc} * kbc_b_{pc}"),
        _ => unreachable!(),
    };
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_a_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);\n\
             \x20       const uint64_t kbc_b_{pc} = kbc_vread(vr[{rb}], kbc_lane_{pc}, {width}u);\n\
             \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, ({operation}) & kbc_vmask({width}u));\n\
             \x20   }}",
        32 / width
    )
    .unwrap();
}

fn emit_vector_mul_i8(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    width: usize,
) {
    let mut scalar = String::new();
    emit_vector_binary_scalar(&mut scalar, pc, rd, ra, rb, width, 0x4F);
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m256i kbc_mul_a_{pc} = {};\n\
         \x20   const __m256i kbc_mul_b_{pc} = {};\n\
         \x20   const __m256i kbc_mul_a_lo16_{pc} = _mm256_cvtepu8_epi16(_mm256_castsi256_si128(kbc_mul_a_{pc}));\n\
         \x20   const __m256i kbc_mul_a_hi16_{pc} = _mm256_cvtepu8_epi16(_mm256_extracti128_si256(kbc_mul_a_{pc}, 1));\n\
         \x20   const __m256i kbc_mul_b_lo16_{pc} = _mm256_cvtepu8_epi16(_mm256_castsi256_si128(kbc_mul_b_{pc}));\n\
         \x20   const __m256i kbc_mul_b_hi16_{pc} = _mm256_cvtepu8_epi16(_mm256_extracti128_si256(kbc_mul_b_{pc}, 1));\n\
         \x20   const __m256i kbc_mul_lo_{pc} = _mm256_and_si256(_mm256_mullo_epi16(kbc_mul_a_lo16_{pc}, kbc_mul_b_lo16_{pc}), _mm256_set1_epi16(0x00ff));\n\
         \x20   const __m256i kbc_mul_hi_{pc} = _mm256_and_si256(_mm256_mullo_epi16(kbc_mul_a_hi16_{pc}, kbc_mul_b_hi16_{pc}), _mm256_set1_epi16(0x00ff));\n\
         \x20   const __m256i kbc_mul_packed_{pc} = _mm256_packus_epi16(kbc_mul_lo_{pc}, kbc_mul_hi_{pc});",
        emit_vector_load(ra),
        emit_vector_load(rb)
    )
    .unwrap();
    emit_vector_store(
        output,
        rd,
        format!("_mm256_permute4x64_epi64(kbc_mul_packed_{pc}, _MM_SHUFFLE(3, 1, 2, 0))"),
    );
}

fn emit_vector_mul_i64(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    width: usize,
) {
    let mut scalar = String::new();
    emit_vector_binary_scalar(&mut scalar, pc, rd, ra, rb, width, 0x4F);
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m256i kbc_mul_a_{pc} = {};\n\
         \x20   const __m256i kbc_mul_b_{pc} = {};\n\
         \x20   const __m256i kbc_mul_a_hi_{pc} = _mm256_srli_epi64(kbc_mul_a_{pc}, 32);\n\
         \x20   const __m256i kbc_mul_b_hi_{pc} = _mm256_srli_epi64(kbc_mul_b_{pc}, 32);\n\
         \x20   const __m256i kbc_mul_low_{pc} = _mm256_mul_epu32(kbc_mul_a_{pc}, kbc_mul_b_{pc});\n\
         \x20   const __m256i kbc_mul_cross_{pc} = _mm256_add_epi64(\n\
         \x20       _mm256_mul_epu32(kbc_mul_a_{pc}, kbc_mul_b_hi_{pc}),\n\
         \x20       _mm256_mul_epu32(kbc_mul_a_hi_{pc}, kbc_mul_b_{pc}));",
        emit_vector_load(ra),
        emit_vector_load(rb)
    )
    .unwrap();
    emit_vector_store(
        output,
        rd,
        format!("_mm256_add_epi64(kbc_mul_low_{pc}, _mm256_slli_epi64(kbc_mul_cross_{pc}, 32))"),
    );
}

fn emit_vector_fma(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    rc: usize,
    type4: u8,
    flags: u8,
) -> Result<(), KbcError> {
    let mut scalar = String::new();
    emit_vector_fma_scalar(&mut scalar, pc, rd, ra, rb, rc, type4, flags);
    output.push_str("    /* Scalar fallback retained for reference:\n");
    for line in scalar.lines() {
        writeln!(output, "     * {line}").unwrap();
    }
    output.push_str("     */\n");

    let (suffix, cast) = if type4 == 8 {
        ("ps", "_mm256_castps_si256")
    } else {
        ("pd", "_mm256_castpd_si256")
    };
    let operation = match flags {
        0 => "fmadd",
        1 => "fmsub",
        2 => "fnmadd",
        3 => "fnmsub",
        _ => return Err(KbcError("invalid vector FMA flags".into())),
    };
    let element_type = if type4 == 8 { "float" } else { "double" };
    emit_vector_store(
        output,
        rd,
        format!(
            "{cast}(_mm256_{operation}_{suffix}(_mm256_loadu_{suffix}((const {element_type} *)(const void *)vr[{ra}]), _mm256_loadu_{suffix}((const {element_type} *)(const void *)vr[{rb}]), _mm256_loadu_{suffix}((const {element_type} *)(const void *)vr[{rc}])))"
        ),
    );
    Ok(())
}

fn emit_vector_fma_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    rc: usize,
    type4: u8,
    flags: u8,
) {
    let width = if type4 == 8 { 4 } else { 8 };
    let (neg_a, neg_c) = match flags {
        0 => ("", ""),
        1 => ("", "-"),
        2 => ("-", ""),
        _ => ("-", "-"),
    };
    let float_type = if type4 == 8 { "float" } else { "double" };
    let bits_type = if type4 == 8 { "uint32_t" } else { "uint64_t" };
    let bits_f = if type4 == 8 {
        "kbc_bits_f32"
    } else {
        "kbc_bits_f64"
    };
    let fma = if type4 == 8 { "fmaf" } else { "fma" };
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
         \x20       const uint64_t kbc_abits_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);\n\
         \x20       const uint64_t kbc_bbits_{pc} = kbc_vread(vr[{rb}], kbc_lane_{pc}, {width}u);\n\
         \x20       const uint64_t kbc_cbits_{pc} = kbc_vread(vr[{rc}], kbc_lane_{pc}, {width}u);\n\
         \x20       const {float_type} kbc_fa_{pc} = {bits_f}(({bits_type})kbc_abits_{pc});\n\
         \x20       const {float_type} kbc_fb_{pc} = {bits_f}(({bits_type})kbc_bbits_{pc});\n\
         \x20       const {float_type} kbc_fc_{pc} = {bits_f}(({bits_type})kbc_cbits_{pc});\n\
         \x20       const {float_type} kbc_fr_{pc} = {fma}({neg_a}kbc_fa_{pc}, kbc_fb_{pc}, {neg_c}kbc_fc_{pc});\n\
         \x20       {bits_type} kbc_fbits_{pc}; memcpy(&kbc_fbits_{pc}, &kbc_fr_{pc}, sizeof(kbc_fbits_{pc}));\n\
         \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_fbits_{pc});\n\
         \x20   }}",
        32 / width
    )
    .unwrap();
}

fn emit_vector_sign(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    negate: bool,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector sign-operation type".into()))?;
    if type4 >= 8 {
        let value = emit_vector_load(ra);
        let sign = if type4 == 8 {
            "_mm256_set1_epi32((int)0x80000000u)"
        } else {
            "_mm256_set1_epi64x((long long)UINT64_C(0x8000000000000000))"
        };
        let expression = if negate {
            format!("_mm256_xor_si256({value}, {sign})")
        } else {
            format!("_mm256_andnot_si256({sign}, {value})")
        };
        emit_vector_store(output, rd, expression);
    } else if negate {
        let suffix = match width {
            1 => "epi8",
            2 => "epi16",
            4 => "epi32",
            8 => "epi64",
            _ => unreachable!(),
        };
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_sub_{suffix}(_mm256_setzero_si256(), {})",
                emit_vector_load(ra)
            ),
        );
    } else if type4 % 2 == 1 {
        emit_vector_copy(output, rd, ra);
    } else if width < 8 {
        let suffix = match width {
            1 => "epi8",
            2 => "epi16",
            4 => "epi32",
            _ => unreachable!(),
        };
        emit_vector_store(
            output,
            rd,
            format!("_mm256_abs_{suffix}({})", emit_vector_load(ra)),
        );
    } else {
        let mut scalar = String::new();
        writeln!(
            &mut scalar,
            "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
                 \x20       const uint64_t kbc_value_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, 8u);\n\
                 \x20       const int64_t kbc_signed_{pc} = kbc_vsign(kbc_value_{pc}, 64u);\n\
                 \x20       const uint64_t kbc_abs_{pc} = kbc_signed_{pc} < 0 ? 0u - kbc_value_{pc} : kbc_value_{pc};\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, 8u, kbc_abs_{pc});\n\
                 \x20   }}",
            32 / width
        )
        .unwrap();
        emit_commented_scalar(output, &scalar);
        let value = emit_vector_load(ra);
        writeln!(
            output,
            "    const __m256i kbc_abs_sign_{pc} = _mm256_cmpgt_epi64(_mm256_setzero_si256(), {value});"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_sub_epi64(_mm256_xor_si256({value}, kbc_abs_sign_{pc}), kbc_abs_sign_{pc})"
            ),
        );
    }
    Ok(())
}

fn emit_vector_minmax(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
) -> Result<(), KbcError> {
    let width = vector_width(type4)
        .ok_or_else(|| KbcError("invalid vector min/max element type".into()))?;
    if type4 < 8 && width < 8 {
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
        let operation = if opcode == crate::instruction::opcode::VECTOR_MIN {
            "min"
        } else {
            "max"
        };
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_{operation}_{suffix}({}, {})",
                emit_vector_load(ra),
                emit_vector_load(rb)
            ),
        );
    } else if type4 < 8 && width == 8 {
        let signed = type4 % 2 == 0;
        let condition = if signed {
            format!(
                "kbc_vsign(kbc_a_{pc}, 64u) {} kbc_vsign(kbc_b_{pc}, 64u)",
                if opcode == crate::instruction::opcode::VECTOR_MIN {
                    "<="
                } else {
                    ">="
                }
            )
        } else {
            format!(
                "kbc_a_{pc} {} kbc_b_{pc}",
                if opcode == crate::instruction::opcode::VECTOR_MIN {
                    "<="
                } else {
                    ">="
                }
            )
        };
        writeln!(
            output,
            "    /* Scalar fallback retained for reference:\n\
             \x20    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < 4u; ++kbc_lane_{pc}) {{\n\
             \x20        const uint64_t kbc_a_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, 8u);\n\
             \x20        const uint64_t kbc_b_{pc} = kbc_vread(vr[{rb}], kbc_lane_{pc}, 8u);\n\
             \x20        kbc_vwrite(vr[{rd}], kbc_lane_{pc}, 8u, ({condition}) ? kbc_a_{pc} : kbc_b_{pc});\n\
             \x20    }}\n\
             \x20    */"
        )
        .unwrap();
        let lhs = format!("kbc_minmax_a_{pc}");
        let rhs = format!("kbc_minmax_b_{pc}");
        writeln!(
            output,
            "    const __m256i {lhs} = {};\n\
             \x20   const __m256i {rhs} = {};",
            emit_vector_load(ra),
            emit_vector_load(rb)
        )
        .unwrap();
        let (compare_lhs, compare_rhs) = if signed {
            (lhs.clone(), rhs.clone())
        } else {
            let sign = "_mm256_set1_epi64x((long long)UINT64_C(0x8000000000000000))";
            (
                format!("_mm256_xor_si256({lhs}, {sign})"),
                format!("_mm256_xor_si256({rhs}, {sign})"),
            )
        };
        let (compare_left, compare_right) = if opcode == crate::instruction::opcode::VECTOR_MIN {
            (compare_lhs, compare_rhs)
        } else {
            (compare_rhs, compare_lhs)
        };
        let comparison = format!("_mm256_cmpgt_epi64({compare_left}, {compare_right})");
        emit_vector_store(
            output,
            rd,
            format!("_mm256_blendv_epi8({lhs}, {rhs}, {comparison})"),
        );
    } else {
        let mut scalar = String::new();
        emit_vector_minmax_scalar(&mut scalar, pc, rd, ra, rb, opcode, type4, width);
        emit_commented_scalar(output, &scalar);
        emit_vector_fp_minmax(output, pc, rd, ra, rb, opcode, type4);
    }
    Ok(())
}

fn emit_vector_minmax_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    opcode: u8,
    type4: u8,
    width: usize,
) {
    let operation = if opcode == crate::instruction::opcode::VECTOR_MIN {
        "min"
    } else {
        "max"
    };
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_a_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);\n\
             \x20       const uint64_t kbc_b_{pc} = kbc_vread(vr[{rb}], kbc_lane_{pc}, {width}u);",
        32 / width
    )
    .unwrap();
    if type4 == 8 {
        writeln!(
            output,
            "        const float kbc_result_{pc} = kbc_{operation}_f32(kbc_bits_f32((uint32_t)kbc_a_{pc}), kbc_bits_f32((uint32_t)kbc_b_{pc}));\n\
                 \x20       uint32_t kbc_bits_{pc}; memcpy(&kbc_bits_{pc}, &kbc_result_{pc}, sizeof(kbc_bits_{pc}));\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_bits_{pc});"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "        const double kbc_result_{pc} = kbc_{operation}_f64(kbc_bits_f64(kbc_a_{pc}), kbc_bits_f64(kbc_b_{pc}));\n\
                 \x20       uint64_t kbc_bits_{pc}; memcpy(&kbc_bits_{pc}, &kbc_result_{pc}, sizeof(kbc_bits_{pc}));\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_bits_{pc});"
        )
        .unwrap();
    }
    output.push_str("    }\n");
}

fn emit_vector_fp_minmax(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    opcode: u8,
    type4: u8,
) {
    let (suffix, vector_type, scalar_type, cast, zero, predicate) = if type4 == 8 {
        (
            "ps",
            "__m256",
            "float",
            "_mm256_castps_si256",
            "_mm256_setzero_ps()",
            "_CMP_EQ_OQ",
        )
    } else {
        (
            "pd",
            "__m256d",
            "double",
            "_mm256_castpd_si256",
            "_mm256_setzero_pd()",
            "_CMP_EQ_OQ",
        )
    };
    let intrinsic = if opcode == crate::instruction::opcode::VECTOR_MIN {
        "min"
    } else {
        "max"
    };
    let zero_operation = if opcode == crate::instruction::opcode::VECTOR_MIN {
        "or"
    } else {
        "and"
    };
    writeln!(
        output,
        "    const {vector_type} kbc_fp_a_{pc} = _mm256_loadu_{suffix}((const {scalar_type} *)(const void *)vr[{ra}]);\n\
         \x20   const {vector_type} kbc_fp_b_{pc} = _mm256_loadu_{suffix}((const {scalar_type} *)(const void *)vr[{rb}]);\n\
         \x20   const {vector_type} kbc_fp_nan_a_{pc} = _mm256_cmp_{suffix}(kbc_fp_a_{pc}, kbc_fp_a_{pc}, _CMP_UNORD_Q);\n\
         \x20   const {vector_type} kbc_fp_nan_b_{pc} = _mm256_cmp_{suffix}(kbc_fp_b_{pc}, kbc_fp_b_{pc}, _CMP_UNORD_Q);\n\
         \x20   const {vector_type} kbc_fp_base_{pc} = _mm256_{intrinsic}_{suffix}(kbc_fp_a_{pc}, kbc_fp_b_{pc});\n\
         \x20   const {vector_type} kbc_fp_one_nan_{pc} = _mm256_blendv_{suffix}(kbc_fp_base_{pc}, kbc_fp_a_{pc}, kbc_fp_nan_b_{pc});\n\
         \x20   const {vector_type} kbc_fp_nan_fixed_{pc} = _mm256_blendv_{suffix}(kbc_fp_one_nan_{pc}, kbc_fp_b_{pc}, kbc_fp_nan_a_{pc});\n\
         \x20   const {vector_type} kbc_fp_zero_mask_{pc} = _mm256_and_{suffix}(\n\
         \x20       _mm256_cmp_{suffix}(kbc_fp_a_{pc}, kbc_fp_b_{pc}, {predicate}),\n\
         \x20       _mm256_cmp_{suffix}(kbc_fp_a_{pc}, {zero}, {predicate}));\n\
         \x20   const __m256i kbc_fp_zero_bits_{pc} = _mm256_{zero_operation}_si256(\n\
         \x20       {cast}(kbc_fp_a_{pc}), {cast}(kbc_fp_b_{pc}));\n\
         \x20   const {vector_type} kbc_fp_zero_result_{pc} = _mm256_castsi256_{suffix}(kbc_fp_zero_bits_{pc});\n\
         \x20   const {vector_type} kbc_fp_result_{pc} = _mm256_blendv_{suffix}(kbc_fp_nan_fixed_{pc}, kbc_fp_zero_result_{pc}, kbc_fp_zero_mask_{pc});",
    )
    .unwrap();
    emit_vector_store(output, rd, format!("{cast}(kbc_fp_result_{pc})"));
}

fn emit_vector_shift(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    operation: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector shift element type".into()))?;
    let arithmetic = operation == 2;
    let left = operation == 0;
    if opcode == crate::instruction::opcode::VECTOR_SHIFT_GPR && width == 8 && arithmetic {
        let mut scalar = String::new();
        emit_vector_shift_scalar(&mut scalar, pc, opcode, rd, ra, rb, width, left, arithmetic);
        emit_commented_scalar(output, &scalar);
        writeln!(
            output,
            "    const __m256i kbc_shift_value_{pc} = {};\n\
             \x20   const __m128i kbc_shift_count_{pc} = kbc_cvtsi64_si128((long long)(r[{rb}] & 63u));\n\
             \x20   const __m256i kbc_shift_sign_{pc} = _mm256_cmpgt_epi64(_mm256_setzero_si256(), kbc_shift_value_{pc});\n\
             \x20   const __m256i kbc_shift_logical_{pc} = _mm256_srl_epi64(kbc_shift_value_{pc}, kbc_shift_count_{pc});\n\
             \x20   const __m256i kbc_shift_fill_{pc} = _mm256_andnot_si256(_mm256_srl_epi64(kbc_shift_sign_{pc}, kbc_shift_count_{pc}), kbc_shift_sign_{pc});",
            emit_vector_load(ra)
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_or_si256(kbc_shift_logical_{pc}, kbc_shift_fill_{pc})"),
        );
    } else if opcode == crate::instruction::opcode::VECTOR_SHIFT_GPR && width > 1 {
        let suffix = match width {
            2 => "epi16",
            4 => "epi32",
            8 => "epi64",
            _ => unreachable!(),
        };
        let intrinsic = if left {
            format!("_mm256_sll_{suffix}")
        } else if arithmetic {
            format!("_mm256_sra_{suffix}")
        } else {
            format!("_mm256_srl_{suffix}")
        };
        let bits = (width * 8 - 1) as u64;
        let count = format!("kbc_cvtsi64_si128((long long)(r[{rb}] & {bits}u))");
        emit_vector_store(
            output,
            rd,
            format!("{intrinsic}({}, {count})", emit_vector_load(ra)),
        );
    } else if opcode == crate::instruction::opcode::VECTOR_SHIFT_VECTOR && width == 4 {
        let suffix = if left {
            "sllv"
        } else if arithmetic {
            "srav"
        } else {
            "srlv"
        };
        let counts = format!(
            "_mm256_and_si256({}, _mm256_set1_epi32({}))",
            emit_vector_load(rb),
            width * 8 - 1
        );
        emit_vector_store(
            output,
            rd,
            format!("_mm256_{suffix}_epi32({}, {counts})", emit_vector_load(ra)),
        );
    } else if opcode == crate::instruction::opcode::VECTOR_SHIFT_VECTOR && width == 8 && !arithmetic
    {
        let suffix = if left { "sllv" } else { "srlv" };
        let counts = format!(
            "_mm256_and_si256({}, _mm256_set1_epi64x({}))",
            emit_vector_load(rb),
            width * 8 - 1
        );
        emit_vector_store(
            output,
            rd,
            format!("_mm256_{suffix}_epi64({}, {counts})", emit_vector_load(ra)),
        );
    } else if opcode == crate::instruction::opcode::VECTOR_SHIFT_VECTOR && width == 8 && arithmetic
    {
        let mut scalar = String::new();
        emit_vector_shift_scalar(&mut scalar, pc, opcode, rd, ra, rb, width, left, arithmetic);
        emit_commented_scalar(output, &scalar);
        writeln!(
            output,
            "    const __m256i kbc_shift_value_{pc} = {};\n\
             \x20   const __m256i kbc_shift_counts_{pc} = _mm256_and_si256({}, _mm256_set1_epi64x(63));\n\
             \x20   const __m256i kbc_shift_sign_{pc} = _mm256_cmpgt_epi64(_mm256_setzero_si256(), kbc_shift_value_{pc});\n\
             \x20   const __m256i kbc_shift_logical_{pc} = _mm256_srlv_epi64(kbc_shift_value_{pc}, kbc_shift_counts_{pc});\n\
             \x20   const __m256i kbc_shift_fill_{pc} = _mm256_andnot_si256(_mm256_srlv_epi64(kbc_shift_sign_{pc}, kbc_shift_counts_{pc}), kbc_shift_sign_{pc});",
            emit_vector_load(ra),
            emit_vector_load(rb)
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_or_si256(kbc_shift_logical_{pc}, kbc_shift_fill_{pc})"),
        );
    } else {
        emit_vector_shift_scalar(output, pc, opcode, rd, ra, rb, width, left, arithmetic);
    }
    Ok(())
}

fn emit_vector_shift_scalar(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    width: usize,
    left: bool,
    arithmetic: bool,
) {
    let count = if opcode == crate::instruction::opcode::VECTOR_SHIFT_GPR {
        format!("(r[{rb}] & {}u)", width * 8 - 1)
    } else {
        format!(
            "(kbc_vread(vr[{rb}], kbc_lane_{pc}, {width}u) & {}u)",
            width * 8 - 1
        )
    };
    let operation = if left {
        format!("kbc_a_{pc} << kbc_count_{pc}")
    } else if arithmetic {
        format!(
            "(uint64_t)(kbc_vsign(kbc_a_{pc}, {}u) >> kbc_count_{pc})",
            width * 8
        )
    } else {
        format!("kbc_a_{pc} >> kbc_count_{pc}")
    };
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_a_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);\n\
             \x20       const unsigned kbc_count_{pc} = (unsigned){count};\n\
             \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, ({operation}) & kbc_vmask({width}u));\n\
             \x20   }}",
        32 / width
    )
    .unwrap();
}

fn emit_vector_extmul(
    output: &mut String,
    function_index: usize,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let (widen_256, widen_128, multiply_256, multiply_128) = match type4 {
        0 => (
            "_mm256_cvtepi8_epi16",
            "_mm_cvtepi8_epi16",
            "_mm256_mullo_epi16",
            "_mm_mullo_epi16",
        ),
        1 => (
            "_mm256_cvtepu8_epi16",
            "_mm_cvtepu8_epi16",
            "_mm256_mullo_epi16",
            "_mm_mullo_epi16",
        ),
        2 => (
            "_mm256_cvtepi16_epi32",
            "_mm_cvtepi16_epi32",
            "_mm256_mullo_epi32",
            "_mm_mullo_epi32",
        ),
        3 => (
            "_mm256_cvtepu16_epi32",
            "_mm_cvtepu16_epi32",
            "_mm256_mullo_epi32",
            "_mm_mullo_epi32",
        ),
        4 => (
            "_mm256_cvtepi32_epi64",
            "_mm_cvtepi32_epi64",
            "_mm256_mul_epi32",
            "_mm_mul_epi32",
        ),
        5 => (
            "_mm256_cvtepu32_epi64",
            "_mm_cvtepu32_epi64",
            "_mm256_mul_epu32",
            "_mm_mul_epu32",
        ),
        _ => {
            return Err(unsupported(
                function_index,
                pc,
                0x80,
                "invalid vector extended-multiply type",
            ));
        }
    };
    if flags > 1 {
        return Err(unsupported(
            function_index,
            pc,
            0x80,
            "invalid vector extended-multiply half",
        ));
    }

    let source_offset = flags as usize * (vector_bytes / 2);
    let load_source = if vector_bytes == 16 {
        "_mm_loadl_epi64"
    } else {
        "_mm_loadu_si128"
    };
    let source_a =
        format!("{load_source}((const __m128i *)(const void *)(vr[{ra}] + {source_offset}u))");
    let source_b =
        format!("{load_source}((const __m128i *)(const void *)(vr[{rb}] + {source_offset}u))");

    if vector_bytes == 32 {
        let wide_a = format!("kbc_extmul_a_{pc}");
        let wide_b = format!("kbc_extmul_b_{pc}");
        writeln!(
            output,
            "    const __m256i {wide_a} = {widen_256}({source_a});\n\
             \x20   const __m256i {wide_b} = {widen_256}({source_b});"
        )
        .unwrap();
        emit_vector_store(output, rd, format!("{multiply_256}({wide_a}, {wide_b})"));
    } else {
        let wide_a = format!("kbc_extmul_a_{pc}");
        let wide_b = format!("kbc_extmul_b_{pc}");
        let product = format!("kbc_extmul_product_{pc}");
        writeln!(
            output,
            "    const __m128i {wide_a} = {widen_128}({source_a});\n\
             \x20   const __m128i {wide_b} = {widen_128}({source_b});\n\
             \x20   const __m128i {product} = {multiply_128}({wide_a}, {wide_b});"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_inserti128_si256(_mm256_setzero_si256(), {product}, 0)"),
        );
    }
    Ok(())
}

fn emit_vector_q15(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    vector_bytes: usize,
) {
    if vector_bytes == 32 {
        let lhs = format!("kbc_q15_a_{pc}");
        let rhs = format!("kbc_q15_b_{pc}");
        let product = format!("kbc_q15_product_{pc}");
        let overflow = format!("kbc_q15_overflow_{pc}");
        writeln!(
            output,
            "    const __m256i {lhs} = _mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]);\n\
             \x20   const __m256i {rhs} = _mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}]);\n\
             \x20   const __m256i {product} = _mm256_mulhrs_epi16({lhs}, {rhs});\n\
             \x20   const __m256i {overflow} = _mm256_and_si256(\
                 _mm256_cmpeq_epi16({lhs}, _mm256_set1_epi16((short)-32768)),\
                 _mm256_cmpeq_epi16({rhs}, _mm256_set1_epi16((short)-32768)));"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_blendv_epi8({product}, _mm256_set1_epi16((short)32767), {overflow})"),
        );
    } else {
        let lhs = format!("kbc_q15_a_{pc}");
        let rhs = format!("kbc_q15_b_{pc}");
        let product = format!("kbc_q15_product_{pc}");
        let overflow = format!("kbc_q15_overflow_{pc}");
        writeln!(
            output,
            "    const __m128i {lhs} = _mm_loadu_si128((const __m128i *)(const void *)vr[{ra}]);\n\
             \x20   const __m128i {rhs} = _mm_loadu_si128((const __m128i *)(const void *)vr[{rb}]);\n\
             \x20   const __m128i {product} = _mm_mulhrs_epi16({lhs}, {rhs});\n\
             \x20   const __m128i {overflow} = _mm_and_si128(\
                 _mm_cmpeq_epi16({lhs}, _mm_set1_epi16((short)-32768)),\
                 _mm_cmpeq_epi16({rhs}, _mm_set1_epi16((short)-32768)));"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_inserti128_si256(_mm256_setzero_si256(), _mm_blendv_epi8({product}, _mm_set1_epi16((short)32767), {overflow}), 0)"
            ),
        );
    }
}

fn emit_vector_extadd_pair(
    output: &mut String,
    function_index: usize,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    if type4 > 3 {
        return Err(unsupported(
            function_index,
            pc,
            0x86,
            "invalid pairwise extended-add type",
        ));
    }

    let signed = type4 & 1 == 0;
    if type4 < 2 {
        if vector_bytes == 32 {
            let input = format!("kbc_extadd_input_{pc}");
            let widened = if signed {
                format!("_mm256_xor_si256({input}, _mm256_set1_epi8((char)0x80))")
            } else {
                input.clone()
            };
            let sum = format!("_mm256_maddubs_epi16({widened}, _mm256_set1_epi8(1))");
            let result = if signed {
                format!("_mm256_sub_epi16({sum}, _mm256_set1_epi16(256))")
            } else {
                sum
            };
            writeln!(
                output,
                "    const __m256i {input} = _mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]);"
            )
            .unwrap();
            emit_vector_store(output, rd, result);
        } else {
            let input = format!("kbc_extadd_input_{pc}");
            let widened = if signed {
                format!("_mm_xor_si128({input}, _mm_set1_epi8((char)0x80))")
            } else {
                input.clone()
            };
            let sum = format!("_mm_maddubs_epi16({widened}, _mm_set1_epi8(1))");
            let result = if signed {
                format!("_mm_sub_epi16({sum}, _mm_set1_epi16(256))")
            } else {
                sum
            };
            writeln!(
                output,
                "    const __m128i {input} = _mm_loadu_si128((const __m128i *)(const void *)vr[{ra}]);"
            )
            .unwrap();
            emit_vector_store(
                output,
                rd,
                format!("_mm256_inserti128_si256(_mm256_setzero_si256(), {result}, 0)"),
            );
        }
    } else if vector_bytes == 32 {
        let input = format!("kbc_extadd_input_{pc}");
        let widened = if signed {
            input.clone()
        } else {
            format!("_mm256_xor_si256({input}, _mm256_set1_epi16((short)0x8000))")
        };
        let sum = format!("_mm256_madd_epi16({widened}, _mm256_set1_epi16(1))");
        let result = if signed {
            sum
        } else {
            format!("_mm256_add_epi32({sum}, _mm256_set1_epi32(65536))")
        };
        writeln!(
            output,
            "    const __m256i {input} = _mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]);"
        )
        .unwrap();
        emit_vector_store(output, rd, result);
    } else {
        let input = format!("kbc_extadd_input_{pc}");
        let widened = if signed {
            input.clone()
        } else {
            format!("_mm_xor_si128({input}, _mm_set1_epi16((short)0x8000))")
        };
        let sum = format!("_mm_madd_epi16({widened}, _mm_set1_epi16(1))");
        let result = if signed {
            sum
        } else {
            format!("_mm_add_epi32({sum}, _mm_set1_epi32(65536))")
        };
        writeln!(
            output,
            "    const __m128i {input} = _mm_loadu_si128((const __m128i *)(const void *)vr[{ra}]);"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_inserti128_si256(_mm256_setzero_si256(), {result}, 0)"),
        );
    }
    Ok(())
}

fn emit_vector_average_fallback(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    width: usize,
) {
    let signed = type4 % 2 == 0;
    let expression = if signed {
        format!(
            "(uint64_t)kbc_avg_s64(kbc_vsign(kbc_a_{pc}, {}u), kbc_vsign(kbc_b_{pc}, {}u))",
            width * 8,
            width * 8
        )
    } else {
        format!("kbc_avg_u64(kbc_a_{pc}, kbc_b_{pc})")
    };
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_a_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);\n\
             \x20       const uint64_t kbc_b_{pc} = kbc_vread(vr[{rb}], kbc_lane_{pc}, {width}u);\n\
             \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, {expression} & kbc_vmask({width}u));\n\
             \x20   }}",
        32 / width
    )
    .unwrap();
}

fn emit_vector_average_avx2(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    width: usize,
) {
    let signed = type4 % 2 == 0;
    let suffix = if width == 4 { "epi32" } else { "epi64" };
    let one = if width == 4 {
        "_mm256_set1_epi32(1)"
    } else {
        "_mm256_set1_epi64x(1)"
    };
    let shift = if signed && width == 4 {
        format!("_mm256_srai_epi32(kbc_average_xor_{pc}, 1)")
    } else if signed {
        format!(
            "_mm256_or_si256(_mm256_srli_epi64(kbc_average_xor_{pc}, 1), _mm256_and_si256(_mm256_cmpgt_epi64(_mm256_setzero_si256(), kbc_average_xor_{pc}), _mm256_set1_epi64x(INT64_MIN)))"
        )
    } else if width == 4 {
        format!("_mm256_srli_epi32(kbc_average_xor_{pc}, 1)")
    } else {
        format!("_mm256_srli_epi64(kbc_average_xor_{pc}, 1)")
    };
    let mut scalar = String::new();
    emit_vector_average_fallback(&mut scalar, pc, rd, ra, rb, type4, width);
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m256i kbc_average_a_{pc} = {};\n\
         \x20   const __m256i kbc_average_b_{pc} = {};\n\
         \x20   const __m256i kbc_average_xor_{pc} = _mm256_xor_si256(kbc_average_a_{pc}, kbc_average_b_{pc});\n\
         \x20   const __m256i kbc_average_floor_{pc} = _mm256_add_{suffix}(\n\
         \x20       _mm256_and_si256(kbc_average_a_{pc}, kbc_average_b_{pc}), {shift});\n\
         \x20   const __m256i kbc_average_odd_{pc} = _mm256_and_si256(kbc_average_xor_{pc}, {one});",
        emit_vector_load(ra),
        emit_vector_load(rb),
    )
    .unwrap();
    emit_vector_store(
        output,
        rd,
        format!("_mm256_add_{suffix}(kbc_average_floor_{pc}, kbc_average_odd_{pc})"),
    );
}

fn emit_vector_dot4(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    rc: usize,
    flags: u8,
) -> Result<(), KbcError> {
    let mode = flags & 3;
    let mut scalar = String::new();
    emit_vector_dot4_scalar(&mut scalar, pc, rd, ra, rb, rc, flags)?;
    output.push_str("    /* Scalar fallback retained for reference:\n");
    for line in scalar.lines() {
        writeln!(output, "     * {line}").unwrap();
    }
    output.push_str("     */\n");

    let extend_a = if mode == 0 {
        "_mm256_cvtepi8_epi16"
    } else {
        "_mm256_cvtepu8_epi16"
    };
    let extend_b = if mode == 1 {
        "_mm256_cvtepu8_epi16"
    } else {
        "_mm256_cvtepi8_epi16"
    };
    writeln!(
        output,
        "    const __m256i kbc_dot_a_{pc} = {};\n\
         \x20   const __m256i kbc_dot_b_{pc} = {};\n\
         \x20   const __m256i kbc_dot_c_{pc} = {};\n\
         \x20   const __m128i kbc_dot_a_lo_{pc} = _mm256_castsi256_si128(kbc_dot_a_{pc});\n\
         \x20   const __m128i kbc_dot_a_hi_{pc} = _mm256_extracti128_si256(kbc_dot_a_{pc}, 1);\n\
         \x20   const __m128i kbc_dot_b_lo_{pc} = _mm256_castsi256_si128(kbc_dot_b_{pc});\n\
         \x20   const __m128i kbc_dot_b_hi_{pc} = _mm256_extracti128_si256(kbc_dot_b_{pc}, 1);\n\
         \x20   const __m256i kbc_dot_a_lo16_{pc} = {extend_a}(kbc_dot_a_lo_{pc});\n\
         \x20   const __m256i kbc_dot_a_hi16_{pc} = {extend_a}(kbc_dot_a_hi_{pc});\n\
         \x20   const __m256i kbc_dot_b_lo16_{pc} = {extend_b}(kbc_dot_b_lo_{pc});\n\
         \x20   const __m256i kbc_dot_b_hi16_{pc} = {extend_b}(kbc_dot_b_hi_{pc});\n\
         \x20   const __m256i kbc_dot_raw_lo_{pc} = _mm256_mullo_epi16(kbc_dot_a_lo16_{pc}, kbc_dot_b_lo16_{pc});\n\
         \x20   const __m256i kbc_dot_raw_hi_{pc} = _mm256_mullo_epi16(kbc_dot_a_hi16_{pc}, kbc_dot_b_hi16_{pc});",
        emit_vector_load(ra),
        emit_vector_load(rb),
        emit_vector_load(rc),
    )
    .unwrap();
    if mode == 1 {
        writeln!(
            output,
            "    const __m256i kbc_dot_products_lo_{pc} = _mm256_xor_si256(kbc_dot_raw_lo_{pc}, _mm256_set1_epi16(INT16_MIN));\n\
             \x20   const __m256i kbc_dot_products_hi_{pc} = _mm256_xor_si256(kbc_dot_raw_hi_{pc}, _mm256_set1_epi16(INT16_MIN));"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "    const __m256i kbc_dot_products_lo_{pc} = kbc_dot_raw_lo_{pc};\n\
             \x20   const __m256i kbc_dot_products_hi_{pc} = kbc_dot_raw_hi_{pc};"
        )
        .unwrap();
    }
    writeln!(
        output,
        "    const __m256i kbc_dot_pairs_lo_{pc} = _mm256_madd_epi16(kbc_dot_products_lo_{pc}, _mm256_set1_epi16(1));\n\
         \x20   const __m256i kbc_dot_pairs_hi_{pc} = _mm256_madd_epi16(kbc_dot_products_hi_{pc}, _mm256_set1_epi16(1));\n\
         \x20   const __m256i kbc_dot_sums_lo_{pc} = _mm256_hadd_epi32(kbc_dot_pairs_lo_{pc}, kbc_dot_pairs_lo_{pc});\n\
         \x20   const __m256i kbc_dot_sums_hi_{pc} = _mm256_hadd_epi32(kbc_dot_pairs_hi_{pc}, kbc_dot_pairs_hi_{pc});\n\
         \x20   const __m256i kbc_dot_lanes_lo_{pc} = _mm256_permutevar8x32_epi32(kbc_dot_sums_lo_{pc}, _mm256_setr_epi32(0, 1, 4, 5, 0, 1, 4, 5));\n\
         \x20   const __m256i kbc_dot_lanes_hi_{pc} = _mm256_permutevar8x32_epi32(kbc_dot_sums_hi_{pc}, _mm256_setr_epi32(0, 1, 4, 5, 0, 1, 4, 5));\n\
         \x20   const __m256i kbc_dot_vector_{pc} = _mm256_permute2x128_si256(kbc_dot_lanes_lo_{pc}, kbc_dot_lanes_hi_{pc}, 0x20);"
    )
    .unwrap();
    if mode == 1 {
        output.push_str("    const __m256i kbc_dot_corrected_");
        write!(
            output,
            "{pc} = _mm256_add_epi32(kbc_dot_vector_{pc}, _mm256_set1_epi32(131072));\n"
        )
        .unwrap();
    }
    let dot = if mode == 1 {
        format!("kbc_dot_corrected_{pc}")
    } else {
        format!("kbc_dot_vector_{pc}")
    };
    writeln!(
        output,
        "    const __m256i kbc_dot_acc_{pc} = _mm256_add_epi32(kbc_dot_c_{pc}, {dot});"
    )
    .unwrap();
    if flags & 4 != 0 {
        if mode == 1 {
            writeln!(
                output,
                "    const __m256i kbc_dot_unsigned_sign_{pc} = _mm256_set1_epi32((int)0x80000000u);\n\
                 \x20   const __m256i kbc_dot_overflow_{pc} = _mm256_cmpgt_epi32(\n\
                 \x20       _mm256_xor_si256(kbc_dot_c_{pc}, kbc_dot_unsigned_sign_{pc}),\n\
                 \x20       _mm256_xor_si256(kbc_dot_acc_{pc}, kbc_dot_unsigned_sign_{pc}));\n\
                 \x20   const __m256i kbc_dot_result_{pc} = _mm256_blendv_epi8(kbc_dot_acc_{pc}, _mm256_set1_epi32(-1), kbc_dot_overflow_{pc});"
            )
            .unwrap();
        } else {
            writeln!(
                output,
                "    const __m256i kbc_dot_overflow_bits_{pc} = _mm256_and_si256(\n\
                 \x20       _mm256_xor_si256(kbc_dot_c_{pc}, kbc_dot_acc_{pc}),\n\
                 \x20       _mm256_xor_si256({dot}, kbc_dot_acc_{pc}));\n\
                 \x20   const __m256i kbc_dot_overflow_{pc} = _mm256_cmpgt_epi32(_mm256_setzero_si256(), kbc_dot_overflow_bits_{pc});\n\
                 \x20   const __m256i kbc_dot_limit_{pc} = _mm256_blendv_epi8(_mm256_set1_epi32(INT32_MAX), _mm256_set1_epi32(INT32_MIN), _mm256_srai_epi32(kbc_dot_c_{pc}, 31));\n\
                 \x20   const __m256i kbc_dot_result_{pc} = _mm256_blendv_epi8(kbc_dot_acc_{pc}, kbc_dot_limit_{pc}, kbc_dot_overflow_{pc});"
            )
            .unwrap();
        }
        emit_vector_store(output, rd, format!("kbc_dot_result_{pc}"));
    } else {
        emit_vector_store(output, rd, format!("kbc_dot_acc_{pc}"));
    }
    Ok(())
}

fn emit_vector_dot4_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    rc: usize,
    flags: u8,
) -> Result<(), KbcError> {
    let mode = flags & 3;
    if mode > 2 || flags & !7 != 0 {
        return Err(KbcError("invalid vdot4 flags".into()));
    }
    writeln!(
        output,
        "    uint8_t kbc_dot_a_{pc}[32], kbc_dot_b_{pc}[32], kbc_dot_c_{pc}[32], kbc_dot_out_{pc}[32] = {{0}};\n\
             \x20   memcpy(kbc_dot_a_{pc}, vr[{ra}], 32u); memcpy(kbc_dot_b_{pc}, vr[{rb}], 32u); memcpy(kbc_dot_c_{pc}, vr[{rc}], 32u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < 8u; ++kbc_lane_{pc}) {{\n\
             \x20       const unsigned kbc_offset_{pc} = kbc_lane_{pc} * 4u;\n\
             \x20       uint32_t kbc_acc_{pc}; memcpy(&kbc_acc_{pc}, kbc_dot_c_{pc} + kbc_offset_{pc}, 4u);"
    )
    .unwrap();
    if mode == 1 {
        writeln!(
            output,
            "        uint64_t kbc_sum_{pc} = kbc_acc_{pc};\n\
                 \x20       for (unsigned kbc_byte_{pc} = 0; kbc_byte_{pc} < 4u; ++kbc_byte_{pc}) {{\n\
                 \x20           kbc_sum_{pc} += (uint64_t)kbc_dot_a_{pc}[kbc_offset_{pc} + kbc_byte_{pc}] * (uint64_t)kbc_dot_b_{pc}[kbc_offset_{pc} + kbc_byte_{pc}];\n\
                 \x20       }}\n\
                 \x20       uint32_t kbc_result_{pc} = (uint32_t)kbc_sum_{pc};"
        )
        .unwrap();
        if flags & 4 != 0 {
            output.push_str("        if (kbc_sum_");
            write!(output, "{pc} > UINT32_MAX) kbc_result_{pc} = UINT32_MAX;\n").unwrap();
        }
    } else {
        writeln!(
            output,
            "        int64_t kbc_sum_{pc} = (int32_t)kbc_acc_{pc};\n\
                 \x20       for (unsigned kbc_byte_{pc} = 0; kbc_byte_{pc} < 4u; ++kbc_byte_{pc}) {{\n\
                 \x20           const int64_t kbc_a_{pc} = {};\n\
                 \x20           const int64_t kbc_b_{pc} = (int8_t)kbc_dot_b_{pc}[kbc_offset_{pc} + kbc_byte_{pc}];\n\
                 \x20           kbc_sum_{pc} += kbc_a_{pc} * kbc_b_{pc};\n\
                 \x20       }}",
            if mode == 0 {
                format!("(int8_t)kbc_dot_a_{pc}[kbc_offset_{pc} + kbc_byte_{pc}]")
            } else {
                format!("(int64_t)kbc_dot_a_{pc}[kbc_offset_{pc} + kbc_byte_{pc}]")
            }
        )
        .unwrap();
        if flags & 4 != 0 {
            writeln!(
                output,
                "        if (kbc_sum_{pc} < INT32_MIN) kbc_sum_{pc} = INT32_MIN;\n\
                     \x20       if (kbc_sum_{pc} > INT32_MAX) kbc_sum_{pc} = INT32_MAX;"
            )
            .unwrap();
        }
        writeln!(
            output,
            "        const uint32_t kbc_result_{pc} = (uint32_t)kbc_sum_{pc};"
        )
        .unwrap();
    }
    writeln!(
        output,
        "        memcpy(kbc_dot_out_{pc} + kbc_offset_{pc}, &kbc_result_{pc}, 4u);\n\
             \x20   }}\n\
             \x20   memcpy(vr[{rd}], kbc_dot_out_{pc}, 32u);"
    )
    .unwrap();
    Ok(())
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
        crate::instruction::opcode::VECTOR_MOVE => emit_vector_copy(output, rd, ra),
        crate::instruction::opcode::VECTOR_ADD..=crate::instruction::opcode::VECTOR_DIVIDE => {
            let type4 = instruction.type4();
            emit_vector_binary(output, pc, opcode, rd, ra, rb, type4)?;
        }
        crate::instruction::opcode::VECTOR_FMA => {
            let rc = ((word >> 8) & 0xF) as usize;
            let type4 = ((word >> 4) & 0xF) as u8;
            let flags = (word & 0xF) as u8;
            if !matches!(type4, 8 | 9) || flags & !3 != 0 {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid vector FMA encoding",
                ));
            }
            emit_vector_fma(output, pc, rd, ra, rb, rc, type4, flags)?;
        }
        crate::instruction::opcode::VECTOR_SQRT => {
            let type4 = instruction.type4();
            let (load, store, sqrt) = match type4 {
                8 => (
                    format!("_mm256_loadu_ps((const float *)(const void *)vr[{ra}])"),
                    format!("_mm256_storeu_ps((float *)(void *)vr[{rd}], {{}});"),
                    "_mm256_sqrt_ps",
                ),
                9 => (
                    format!("_mm256_loadu_pd((const double *)(const void *)vr[{ra}])"),
                    format!("_mm256_storeu_pd((double *)(void *)vr[{rd}], {{}});"),
                    "_mm256_sqrt_pd",
                ),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid vector sqrt type",
                    ));
                }
            };
            let intrinsic = format!("{sqrt}({load})");
            writeln!(output, "    {}", store.replace("{}", &intrinsic)).unwrap();
        }
        crate::instruction::opcode::VECTOR_ABS_NEGATE => {
            let type4 = instruction.type4();
            let negate = word & 1 != 0;
            emit_vector_sign(output, pc, rd, ra, type4, negate)?;
        }
        crate::instruction::opcode::VECTOR_BITWISE => {
            let expression = match word & 0x3 {
                0 => format!(
                    "_mm256_and_si256(_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]), _mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}]))"
                ),
                1 => format!(
                    "_mm256_or_si256(_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]), _mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}]))"
                ),
                2 => format!(
                    "_mm256_xor_si256(_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]), _mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}]))"
                ),
                3 => format!(
                    "_mm256_xor_si256(_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]), _mm256_set1_epi32(-1))"
                ),
                _ => unreachable!(),
            };
            emit_vector_store(output, rd, expression);
        }
        crate::instruction::opcode::VECTOR_MIN | crate::instruction::opcode::VECTOR_MAX => {
            emit_vector_minmax(output, pc, opcode, rd, ra, rb, instruction.type4())?;
        }
        crate::instruction::opcode::VECTOR_ROUND => {
            let type4 = instruction.type4();
            let mode = (word & 0x3) as u8;
            let (load, store, round) = match type4 {
                8 => (
                    format!("_mm256_loadu_ps((const float *)(const void *)vr[{ra}])"),
                    format!("_mm256_storeu_ps((float *)(void *)vr[{rd}], {{}});"),
                    [
                        "_MM_FROUND_TO_NEG_INF",
                        "_MM_FROUND_TO_POS_INF",
                        "_MM_FROUND_TO_ZERO",
                        "_MM_FROUND_TO_NEAREST_INT",
                    ][mode as usize],
                ),
                9 => (
                    format!("_mm256_loadu_pd((const double *)(const void *)vr[{ra}])"),
                    format!("_mm256_storeu_pd((double *)(void *)vr[{rd}], {{}});"),
                    [
                        "_MM_FROUND_TO_NEG_INF",
                        "_MM_FROUND_TO_POS_INF",
                        "_MM_FROUND_TO_ZERO",
                        "_MM_FROUND_TO_NEAREST_INT",
                    ][mode as usize],
                ),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid vector rounding type",
                    ));
                }
            };
            let intrinsic = if type4 == 8 {
                format!("_mm256_round_ps({load}, {round} | _MM_FROUND_NO_EXC)")
            } else {
                format!("_mm256_round_pd({load}, {round} | _MM_FROUND_NO_EXC)")
            };
            writeln!(output, "    {}", store.replace("{}", &intrinsic)).unwrap();
        }
        crate::instruction::opcode::VECTOR_SHIFT_GPR
        | crate::instruction::opcode::VECTOR_SHIFT_VECTOR => {
            emit_vector_shift(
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
        crate::instruction::opcode::VECTOR_EXTENDED_MULTIPLY => {
            emit_vector_extmul(
                output,
                function_index,
                pc,
                rd,
                ra,
                rb,
                instruction.type4(),
                instruction.flags(),
                vector_bytes,
            )?;
        }
        crate::instruction::opcode::VECTOR_Q15_MULTIPLY => {
            emit_vector_q15(output, pc, rd, ra, rb, vector_bytes);
        }
        crate::instruction::opcode::VECTOR_DOT2 => {
            let lhs = emit_vector_load(ra);
            let rhs = emit_vector_load(rb);
            let expression = if vector_bytes == 32 {
                format!("_mm256_madd_epi16({lhs}, {rhs})")
            } else {
                let dot = format!("kbc_dot2_product_{pc}");
                writeln!(
                    output,
                    "    const __m128i {dot} = _mm_madd_epi16(\
                         _mm_loadu_si128((const __m128i *)(const void *)vr[{ra}]),\
                         _mm_loadu_si128((const __m128i *)(const void *)vr[{rb}]));"
                )
                .unwrap();
                format!("_mm256_inserti128_si256(_mm256_setzero_si256(), {dot}, 0)")
            };
            emit_vector_store(output, rd, expression);
        }
        crate::instruction::opcode::VECTOR_EXTENDED_ADD_PAIR => {
            emit_vector_extadd_pair(
                output,
                function_index,
                pc,
                rd,
                ra,
                instruction.type4(),
                vector_bytes,
            )?;
        }
        crate::instruction::opcode::VECTOR_AVERAGE => {
            let type4 = instruction.type4();
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid vector average type")
            })?;
            if matches!(type4, 1 | 3) {
                let avg = if width == 1 {
                    "_mm256_avg_epu8"
                } else {
                    "_mm256_avg_epu16"
                };
                let lhs = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}])");
                let rhs = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}])");
                emit_vector_store(output, rd, format!("{avg}({lhs}, {rhs})"));
            } else if type4 >= 4 {
                emit_vector_average_avx2(output, pc, rd, ra, rb, type4, width);
            } else {
                emit_vector_average_fallback(output, pc, rd, ra, rb, type4, width);
            }
        }
        crate::instruction::opcode::VECTOR_DOT4 => emit_vector_dot4(
            output,
            pc,
            rd,
            ra,
            rb,
            ((word >> 8) & 0xF) as usize,
            instruction.flags(),
        )?,
        crate::instruction::opcode::VECTOR_POPCOUNT => {
            let type4 = instruction.type4();
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid vector population-count type",
                )
            })?;
            if type4 > 7 {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid vector population-count type",
                ));
            }
            writeln!(
                output,
                "    const __m256i kbc_popcnt_input_{pc} = {} ;\n\
                 \x20   const __m256i kbc_popcnt_lookup_{pc} = _mm256_setr_epi8(\
                     0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4,\
                     0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4);\n\
                 \x20   const __m256i kbc_popcnt_nibble_mask_{pc} = _mm256_set1_epi8(0x0f);\n\
                 \x20   const __m256i kbc_popcnt_bytes_{pc} = _mm256_add_epi8(\
                     _mm256_shuffle_epi8(kbc_popcnt_lookup_{pc}, _mm256_and_si256(kbc_popcnt_input_{pc}, kbc_popcnt_nibble_mask_{pc})),\
                     _mm256_shuffle_epi8(kbc_popcnt_lookup_{pc}, _mm256_and_si256(_mm256_srli_epi16(kbc_popcnt_input_{pc}, 4), kbc_popcnt_nibble_mask_{pc})));",
                emit_vector_load(ra)
            )
            .unwrap();
            let result = match width {
                1 => format!("kbc_popcnt_bytes_{pc}"),
                2 => format!("_mm256_maddubs_epi16(kbc_popcnt_bytes_{pc}, _mm256_set1_epi8(1))"),
                4 => format!(
                    "_mm256_madd_epi16(_mm256_maddubs_epi16(kbc_popcnt_bytes_{pc}, _mm256_set1_epi8(1)), _mm256_set1_epi16(1))"
                ),
                8 => format!(
                    "_mm256_and_si256(_mm256_add_epi64(kbc_popcnt_dwords_{pc}, _mm256_srli_epi64(kbc_popcnt_dwords_{pc}, 32)), _mm256_set1_epi64x(0xffffffffLL))"
                ),
                _ => unreachable!(),
            };
            if width == 8 {
                writeln!(
                    output,
                    "    const __m256i kbc_popcnt_dwords_{pc} = _mm256_madd_epi16(\
                         _mm256_maddubs_epi16(kbc_popcnt_bytes_{pc}, _mm256_set1_epi8(1)),\
                         _mm256_set1_epi16(1));"
                )
                .unwrap();
            }
            emit_vector_store(output, rd, result);
        }
        _ => unreachable!("unexpected vector opcode for this family"),
    }
    Ok(())
}
