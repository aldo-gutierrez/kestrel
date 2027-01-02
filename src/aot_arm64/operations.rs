use std::fmt::Write as _;

use crate::{Instruction, KbcError, aot::vector_width};

use super::{
    emit_binary_halves, emit_clear_upper, emit_result_halves, emit_unary_halves, neon_load_as,
};

pub(super) fn emit_instruction(
    output: &mut String,
    pc: usize,
    instruction: Instruction,
    neon_i32_add: bool,
) -> Result<bool, KbcError> {
    let rd = instruction.rd();
    let ra = instruction.ra();
    let rb = instruction.rb();
    let vector_bytes = instruction.vector_bytes;
    match instruction.opcode {
        crate::instruction::opcode::VECTOR_ADD..=crate::instruction::opcode::VECTOR_DIVIDE
            if matches!(instruction.type4(), 8 | 9) =>
        {
            let float_type = if instruction.type4() == 8 {
                "f32"
            } else {
                "f64"
            };
            let operation = match instruction.opcode {
                crate::instruction::opcode::VECTOR_ADD => "vadd",
                crate::instruction::opcode::VECTOR_SUBTRACT => "vsub",
                crate::instruction::opcode::VECTOR_MULTIPLY => "vmul",
                crate::instruction::opcode::VECTOR_DIVIDE => "vdiv",
                _ => unreachable!(),
            };
            emit_binary_halves(output, pc, rd, ra, rb, vector_bytes, |a, b| {
                format!(
                    "vreinterpretq_u8_{float_type}({operation}q_{float_type}(vreinterpretq_{float_type}_u8({a}), vreinterpretq_{float_type}_u8({b})))"
                )
            });
        }
        crate::instruction::opcode::VECTOR_SQRT if matches!(instruction.type4(), 8 | 9) => {
            let float_type = if instruction.type4() == 8 {
                "f32"
            } else {
                "f64"
            };
            emit_unary_halves(output, pc, rd, ra, vector_bytes, |input| {
                format!(
                    "vreinterpretq_u8_{float_type}(vsqrtq_{float_type}(vreinterpretq_{float_type}_u8({input})))"
                )
            });
        }
        crate::instruction::opcode::VECTOR_COMPARE if instruction.type4() == 8 => {
            let float_type = "f32";
            let condition = match instruction.flags() & 0x0f {
                0 => "vceqq",
                1 => "vmvnq", // Applied to the equality result for unordered-or-not-equal.
                2 => "vcltq",
                3 => "vcgeq",
                4 => "vcleq",
                5 => "vcgtq",
                _ => return Err(KbcError("invalid floating vector comparison".into())),
            };
            let combine = instruction.flags() >> 4 & 3;
            for half in 0..vector_bytes / 16 {
                let offset = half * 16;
                let a = format!("kbc_cmp_a_{pc}_{half}");
                let b = format!("kbc_cmp_b_{pc}_{half}");
                let compare = if condition == "vmvnq" {
                    format!("vmvnq_u32(vceqq_{float_type}({a}, {b}))")
                } else {
                    format!("{condition}_{float_type}({a}, {b})")
                };
                let result = if combine == 0 {
                    compare
                } else {
                    let operation = match combine {
                        1 => "vandq_u32",
                        2 => "vorrq_u32",
                        3 => "veorq_u32",
                        _ => unreachable!(),
                    };
                    format!(
                        "{operation}(vreinterpretq_u32_u8(vld1q_u8(vr[14] + {offset}u)), {compare})"
                    )
                };
                writeln!(
                    output,
                    "    const float32x4_t {a} = vreinterpretq_{float_type}_u8(vld1q_u8(vr[{ra}] + {offset}u));\n\
                     \x20   const float32x4_t {b} = vreinterpretq_{float_type}_u8(vld1q_u8(vr[{rb}] + {offset}u));\n\
                     \x20   const uint32x4_t kbc_cmp_result_{pc}_{half} = {result};"
                )
                .unwrap();
            }
            for half in 0..vector_bytes / 16 {
                writeln!(
                    output,
                    "    vst1q_u8(vr[14] + {}u, vreinterpretq_u8_u32(kbc_cmp_result_{pc}_{half}));",
                    half * 16
                )
                .unwrap();
            }
            emit_clear_upper(output, 14, vector_bytes);
        }
        crate::instruction::opcode::VECTOR_BROADCAST
            if instruction.canonical_word() & 0x80 == 0 =>
        {
            let bits = vector_width(instruction.type4())
                .ok_or_else(|| KbcError("invalid vector broadcast type".into()))?
                * 8;
            for half in 0..vector_bytes / 16 {
                writeln!(
                    output,
                    "    vst1q_u8(vr[{rd}] + {}u, vreinterpretq_u8_u{bits}(vdupq_n_u{bits}((uint{bits}_t)r[{ra}])));",
                    half * 16
                )
                .unwrap();
            }
            emit_clear_upper(output, rd, vector_bytes);
        }
        crate::instruction::opcode::VECTOR_SELECT => {
            let width = vector_width(instruction.type4())
                .ok_or_else(|| KbcError("invalid vector select type".into()))?;
            // A select lane uses its first mask byte even if the mask width differs.
            for half in 0..vector_bytes / 16 {
                let offset = half * 16;
                let mask = match width {
                    1 => format!("vcgtq_u8(vld1q_u8(vr[14] + {offset}u), vdupq_n_u8(0))"),
                    2 | 4 | 8 => {
                        let bits = width * 8;
                        format!(
                            "vreinterpretq_u8_u{bits}(vcgtq_u{bits}(vandq_u{bits}(vreinterpretq_u{bits}_u8(vld1q_u8(vr[14] + {offset}u)), vdupq_n_u{bits}(255)), vdupq_n_u{bits}(0)))"
                        )
                    }
                    _ => return Err(KbcError("invalid vector select width".into())),
                };
                writeln!(
                    output,
                    "    const uint8x16_t kbc_select_mask_{pc}_{half} = {mask};\n\
                     \x20   const uint8x16_t kbc_select_a_{pc}_{half} = vld1q_u8(vr[{ra}] + {offset}u);\n\
                     \x20   const uint8x16_t kbc_select_b_{pc}_{half} = vld1q_u8(vr[{rb}] + {offset}u);\n\
                     \x20   const uint8x16_t kbc_select_result_{pc}_{half} = vbslq_u8(kbc_select_mask_{pc}_{half}, kbc_select_a_{pc}_{half}, kbc_select_b_{pc}_{half});"
                )
                .unwrap();
            }
            emit_result_halves(output, pc, rd, vector_bytes, "kbc_select_result");
        }
        0x4D | 0x4E
            if instruction.type4() <= 7
                && (instruction.opcode == crate::instruction::opcode::VECTOR_SUBTRACT
                    || instruction.type4() <= 3
                    || neon_i32_add) =>
        {
            let bits = vector_width(instruction.type4()).expect("verified integer type") * 8;
            let operation = if instruction.opcode == crate::instruction::opcode::VECTOR_ADD {
                "vadd"
            } else {
                "vsub"
            };
            emit_binary_halves(output, pc, rd, ra, rb, vector_bytes, |a, b| {
                if bits == 8 {
                    format!("{operation}q_u8({a}, {b})")
                } else {
                    format!(
                        "vreinterpretq_u8_u{bits}({operation}q_u{bits}(vreinterpretq_u{bits}_u8({a}), vreinterpretq_u{bits}_u8({b})))"
                    )
                }
            });
        }
        crate::instruction::opcode::VECTOR_MULTIPLY if instruction.type4() <= 1 => {
            emit_binary_halves(output, pc, rd, ra, rb, vector_bytes, |a, b| {
                format!("vmulq_u8({a}, {b})")
            });
        }
        crate::instruction::opcode::VECTOR_MULTIPLY if matches!(instruction.type4(), 6 | 7) => {
            for lane in 0..vector_bytes / 8 {
                writeln!(
                    output,
                    "    uint64_t kbc_mul_a_{pc}_{lane}, kbc_mul_b_{pc}_{lane};\n\
                     \x20   memcpy(&kbc_mul_a_{pc}_{lane}, vr[{ra}] + {}u, 8u);\n\
                     \x20   memcpy(&kbc_mul_b_{pc}_{lane}, vr[{rb}] + {}u, 8u);",
                    lane * 8,
                    lane * 8
                )
                .unwrap();
            }
            for lane in 0..vector_bytes / 8 {
                writeln!(
                    output,
                    "    const uint64_t kbc_mul_result_{pc}_{lane} = kbc_mul_a_{pc}_{lane} * kbc_mul_b_{pc}_{lane};\n\
                     \x20   memcpy(vr[{rd}] + {}u, &kbc_mul_result_{pc}_{lane}, 8u);",
                    lane * 8
                )
                .unwrap();
            }
            emit_clear_upper(output, rd, vector_bytes);
        }
        crate::instruction::opcode::VECTOR_ABS_NEGATE if instruction.type4() <= 7 => {
            let bits = vector_width(instruction.type4()).expect("verified integer type") * 8;
            let negate = instruction.flags() & 1 != 0;
            emit_unary_halves(output, pc, rd, ra, vector_bytes, |input| {
                if !negate && instruction.type4() & 1 != 0 {
                    input.to_owned()
                } else {
                    let operation = if negate { "vneg" } else { "vabs" };
                    format!(
                        "vreinterpretq_u8_s{bits}({operation}q_s{bits}(vreinterpretq_s{bits}_u8({input})))"
                    )
                }
            });
        }
        crate::instruction::opcode::VECTOR_BITWISE => {
            if instruction.flags() == 3 {
                emit_unary_halves(output, pc, rd, ra, vector_bytes, |input| {
                    format!("vmvnq_u8({input})")
                });
            } else {
                let operation = match instruction.flags() {
                    0 => "vandq_u8",
                    1 => "vorrq_u8",
                    2 => "veorq_u8",
                    _ => return Err(KbcError("invalid vector bitwise flags".into())),
                };
                emit_binary_halves(output, pc, rd, ra, rb, vector_bytes, |a, b| {
                    format!("{operation}({a}, {b})")
                });
            }
        }
        crate::instruction::opcode::VECTOR_MIN | crate::instruction::opcode::VECTOR_MAX
            if instruction.type4() == 8 =>
        {
            let minimum = instruction.opcode == crate::instruction::opcode::VECTOR_MIN;
            emit_binary_halves(output, pc, rd, ra, rb, vector_bytes, |a, b| {
                format!(
                    "vreinterpretq_u8_u32(kbc_arm_minmax_f32(vreinterpretq_u32_u8({a}), vreinterpretq_u32_u8({b}), {minimum}))"
                )
            });
        }
        crate::instruction::opcode::VECTOR_SHIFT_GPR
            if instruction.type4() == 6 && instruction.flags() == 2 =>
        {
            writeln!(
                output,
                "    const int64x2_t kbc_shift_count_{pc} = vdupq_n_s64(-(int64_t)(r[{rb}] & 63u));"
            )
            .unwrap();
            emit_unary_halves(output, pc, rd, ra, vector_bytes, |input| {
                format!(
                    "vreinterpretq_u8_s64(vshlq_s64(vreinterpretq_s64_u8({input}), kbc_shift_count_{pc}))"
                )
            });
        }
        crate::instruction::opcode::VECTOR_SHIFT_VECTOR
            if instruction.type4() == 6 && instruction.flags() == 2 =>
        {
            emit_binary_halves(output, pc, rd, ra, rb, vector_bytes, |a, b| {
                format!(
                    "vreinterpretq_u8_s64(vshlq_s64(vreinterpretq_s64_u8({a}), vnegq_s64(vreinterpretq_s64_u64(vandq_u64(vreinterpretq_u64_u8({b}), vdupq_n_u64(63))))))"
                )
            });
        }
        crate::instruction::opcode::VECTOR_ZIP | crate::instruction::opcode::VECTOR_UNZIP => {
            let bits = vector_width(instruction.type4())
                .ok_or_else(|| KbcError("invalid vector zip type".into()))?
                * 8;
            let operation = if instruction.opcode == crate::instruction::opcode::VECTOR_ZIP {
                "vzip"
            } else {
                "vuzp"
            };
            let part = instruction.flags() + 1;
            emit_binary_halves(output, pc, rd, ra, rb, vector_bytes, |a, b| {
                if bits == 8 {
                    format!("{operation}{part}q_u8({a}, {b})")
                } else {
                    format!(
                        "vreinterpretq_u8_u{bits}({operation}{part}q_u{bits}(vreinterpretq_u{bits}_u8({a}), vreinterpretq_u{bits}_u8({b})))"
                    )
                }
            });
        }
        crate::instruction::opcode::VECTOR_SHUFFLE => {
            emit_binary_halves(output, pc, rd, ra, rb, vector_bytes, |a, b| {
                format!("vqtbl1q_u8({a}, {b})")
            });
        }
        0x67 if vector_bytes == 32
            && matches!(instruction.type4(), 4 | 5)
            && instruction.flags() == 0 =>
        {
            writeln!(
                output,
                "    const uint32x4_t kbc_reduce_lo_{pc} = vreinterpretq_u32_u8(vld1q_u8(vr[{ra}]));\n\
                 \x20   const uint32x4_t kbc_reduce_hi_{pc} = vreinterpretq_u32_u8(vld1q_u8(vr[{ra}] + 16u));\n\
                 \x20   const uint32_t kbc_reduce_result_{pc} = vaddvq_u32(kbc_reduce_lo_{pc}) + vaddvq_u32(kbc_reduce_hi_{pc});\n\
                 \x20   memcpy(vr[{rd}], &kbc_reduce_result_{pc}, sizeof(kbc_reduce_result_{pc}));"
            )
            .unwrap();
        }
        crate::instruction::opcode::VECTOR_DOT4 => {
            let rc = instruction.type4() as usize;
            let flags = instruction.flags();
            if flags & !7 != 0 || flags & 3 > 2 {
                return Err(KbcError("invalid vector dot-product flags".into()));
            }
            for half in 0..vector_bytes / 16 {
                let offset = half * 16;
                writeln!(
                    output,
                    "    const uint8x16_t kbc_dot_a_{pc}_{half} = vld1q_u8(vr[{ra}] + {offset}u);\n\
                     \x20   const uint8x16_t kbc_dot_b_{pc}_{half} = vld1q_u8(vr[{rb}] + {offset}u);\n\
                     \x20   const uint8x16_t kbc_dot_c_{pc}_{half} = vld1q_u8(vr[{rc}] + {offset}u);\n\
                     \x20   const uint8x16_t kbc_dot_result_{pc}_{half} = kbc_arm_dot4(kbc_dot_a_{pc}_{half}, kbc_dot_b_{pc}_{half}, kbc_dot_c_{pc}_{half}, {flags}u);"
                )
                .unwrap();
            }
            emit_result_halves(output, pc, rd, vector_bytes, "kbc_dot_result");
        }
        crate::instruction::opcode::VECTOR_POPCOUNT => {
            let width = vector_width(instruction.type4())
                .filter(|_| instruction.type4() <= 7)
                .ok_or_else(|| KbcError("invalid vector population-count type".into()))?;
            emit_unary_halves(output, pc, rd, ra, vector_bytes, |a| match width {
                1 => format!("vcntq_u8({a})"),
                2 => format!("vreinterpretq_u8_u16(vpaddlq_u8(vcntq_u8({a})))"),
                4 => format!("vreinterpretq_u8_u32(vpaddlq_u16(vpaddlq_u8(vcntq_u8({a}))))"),
                8 => format!(
                    "vreinterpretq_u8_u64(vpaddlq_u32(vpaddlq_u16(vpaddlq_u8(vcntq_u8({a})))))"
                ),
                _ => unreachable!(),
            });
        }
        crate::instruction::opcode::VECTOR_EXTENDED_MULTIPLY => {
            let type4 = instruction.type4();
            if type4 > 5 || instruction.flags() > 1 {
                return Err(KbcError("invalid vector extended-multiply encoding".into()));
            }
            let signedness = if type4 & 1 == 0 { "s" } else { "u" };
            let bits = vector_width(type4).expect("verified integer type") * 8;
            let widened = bits * 2;
            let c_type = if signedness == "s" { "int" } else { "uint" };
            let source_bytes = vector_bytes / 2;
            let offset = usize::from(instruction.flags()) * source_bytes;
            let load_a = neon_load_as(ra, offset, signedness, bits, source_bytes);
            let load_b = neon_load_as(rb, offset, signedness, bits, source_bytes);
            writeln!(
                output,
                "    const {c_type}{bits}x{}_t kbc_extmul_a_{pc} = {load_a};\n\
                 \x20   const {c_type}{bits}x{}_t kbc_extmul_b_{pc} = {load_b};\n\
                 \x20   const uint8x16_t kbc_extmul_lo_{pc} = vreinterpretq_u8_{signedness}{widened}(vmull_{signedness}{bits}(vget_low_{signedness}{bits}(kbc_extmul_a_{pc}), vget_low_{signedness}{bits}(kbc_extmul_b_{pc})));",
                128 / bits,
                128 / bits
            )
            .unwrap();
            if vector_bytes == 32 {
                writeln!(
                    output,
                    "    const uint8x16_t kbc_extmul_hi_{pc} = vreinterpretq_u8_{signedness}{widened}(vmull_high_{signedness}{bits}(kbc_extmul_a_{pc}, kbc_extmul_b_{pc}));"
                )
                .unwrap();
            }
            writeln!(output, "    vst1q_u8(vr[{rd}], kbc_extmul_lo_{pc});").unwrap();
            if vector_bytes == 32 {
                writeln!(output, "    vst1q_u8(vr[{rd}] + 16u, kbc_extmul_hi_{pc});").unwrap();
            }
            emit_clear_upper(output, rd, vector_bytes);
        }
        crate::instruction::opcode::VECTOR_Q15_MULTIPLY => {
            emit_binary_halves(output, pc, rd, ra, rb, vector_bytes, |a, b| {
                format!(
                    "vreinterpretq_u8_s16(vqrdmulhq_s16(vreinterpretq_s16_u8({a}), vreinterpretq_s16_u8({b})))"
                )
            })
        }
        crate::instruction::opcode::VECTOR_DOT2 => {
            emit_binary_halves(output, pc, rd, ra, rb, vector_bytes, |a, b| {
                format!(
                    "vreinterpretq_u8_s32(vpaddq_s32(vmull_s16(vget_low_s16(vreinterpretq_s16_u8({a})), vget_low_s16(vreinterpretq_s16_u8({b}))), vmull_high_s16(vreinterpretq_s16_u8({a}), vreinterpretq_s16_u8({b}))))"
                )
            })
        }
        crate::instruction::opcode::VECTOR_EXTENDED_ADD_PAIR => {
            let type4 = instruction.type4();
            if type4 > 3 {
                return Err(KbcError("invalid pairwise extended-add type".into()));
            }
            let signedness = if type4 & 1 == 0 { "s" } else { "u" };
            let bits = if type4 < 2 { 8 } else { 16 };
            let widened = bits * 2;
            for half in 0..vector_bytes / 16 {
                let source = neon_load_as(ra, half * 16, signedness, bits, 16);
                writeln!(
                    output,
                    "    const uint8x16_t kbc_extadd_{pc}_{half} = vreinterpretq_u8_{signedness}{widened}(vpaddlq_{signedness}{bits}({source}));"
                )
                .unwrap();
            }
            emit_result_halves(output, pc, rd, vector_bytes, "kbc_extadd");
        }
        _ => return Ok(false),
    }
    Ok(true)
}
