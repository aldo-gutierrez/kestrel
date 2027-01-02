use std::fmt::Write as _;

use crate::{Instruction, KbcError, aot::vector_width};

use super::{emit_clear_upper, emit_unary_halves, neon_load_as};

pub(super) fn emit_instruction(
    output: &mut String,
    pc: usize,
    instruction: Instruction,
) -> Result<bool, KbcError> {
    let rd = instruction.rd();
    let ra = instruction.ra();
    let rb = instruction.rb();
    let vector_bytes = instruction.vector_bytes;
    match instruction.opcode {
        crate::instruction::opcode::VECTOR_CONVERT_INT_TO_FLOAT
            if instruction.type4() == 8 && instruction.flags() <= 1 =>
        {
            let signed = instruction.flags() == 0;
            emit_unary_halves(output, pc, rd, ra, vector_bytes, |a| {
                if signed {
                    format!("vreinterpretq_u8_f32(vcvtq_f32_s32(vreinterpretq_s32_u8({a})))")
                } else {
                    format!("vreinterpretq_u8_f32(vcvtq_f32_u32(vreinterpretq_u32_u8({a})))")
                }
            });
        }
        crate::instruction::opcode::VECTOR_CONVERT_FLOAT_TO_INT
            if vector_bytes == 16 && instruction.type4() == 8 && instruction.flags() <= 1 =>
        {
            // AArch64 float-to-integer conversions saturate and map NaN to zero.
            let expression = if instruction.flags() == 0 {
                format!(
                    "vreinterpretq_u8_s32(vcvtq_s32_f32(vreinterpretq_f32_u8(vld1q_u8(vr[{ra}]))))"
                )
            } else {
                format!(
                    "vreinterpretq_u8_u32(vcvtq_u32_f32(vreinterpretq_f32_u8(vld1q_u8(vr[{ra}]))))"
                )
            };
            writeln!(output, "    vst1q_u8(vr[{rd}], {expression});").unwrap();
            emit_clear_upper(output, rd, vector_bytes);
        }
        crate::instruction::opcode::VECTOR_CONVERT_FLOAT_TO_INT
            if vector_bytes == 32 && instruction.type4() == 8 && instruction.flags() <= 1 =>
        {
            writeln!(
                output,
                "    kbc_arm_f32_to_i32_v256(vr[{rd}], vr[{ra}], {});",
                if instruction.flags() == 0 {
                    "true"
                } else {
                    "false"
                }
            )
            .unwrap();
        }
        crate::instruction::opcode::VECTOR_WIDEN if instruction.type4() <= 5 => {
            let type4 = instruction.type4();
            let signedness = if type4 & 1 == 0 { "s" } else { "u" };
            let bits = vector_width(type4).expect("verified integer type") * 8;
            let widened = bits * 2;
            let source_bytes = vector_bytes / 2;
            let offset = usize::from(instruction.flags()) * source_bytes;
            let source = neon_load_as(ra, offset, signedness, bits, source_bytes);
            writeln!(
                output,
                "    const {}{bits}x{}_t kbc_widen_src_{pc} = {source};\n\
                 \x20   const uint8x16_t kbc_widen_lo_{pc} = vreinterpretq_u8_{signedness}{widened}(vmovl_{signedness}{bits}(vget_low_{signedness}{bits}(kbc_widen_src_{pc})));",
                if signedness == "s" { "int" } else { "uint" },
                128 / bits
            )
            .unwrap();
            if vector_bytes == 32 {
                writeln!(
                    output,
                    "    const uint8x16_t kbc_widen_hi_{pc} = vreinterpretq_u8_{signedness}{widened}(vmovl_high_{signedness}{bits}(kbc_widen_src_{pc}));"
                )
                .unwrap();
            }
            writeln!(output, "    vst1q_u8(vr[{rd}], kbc_widen_lo_{pc});").unwrap();
            if vector_bytes == 32 {
                writeln!(output, "    vst1q_u8(vr[{rd}] + 16u, kbc_widen_hi_{pc});").unwrap();
            }
            emit_clear_upper(output, rd, vector_bytes);
        }
        crate::instruction::opcode::VECTOR_NARROW
            if matches!(instruction.type4(), 2 | 3) && instruction.flags() == 0 =>
        {
            for (name, register) in [("a", ra), ("b", rb)] {
                for half in 0..vector_bytes / 16 {
                    writeln!(
                        output,
                        "    const uint16x8_t kbc_narrow_{name}_{pc}_{half} = vreinterpretq_u16_u8(vld1q_u8(vr[{register}] + {}u));",
                        half * 16
                    )
                    .unwrap();
                }
            }
            if vector_bytes == 16 {
                writeln!(
                    output,
                    "    const uint8x16_t kbc_narrow_out_{pc} = vcombine_u8(vmovn_u16(kbc_narrow_a_{pc}_0), vmovn_u16(kbc_narrow_b_{pc}_0));\n\
                     \x20   vst1q_u8(vr[{rd}], kbc_narrow_out_{pc});"
                )
                .unwrap();
                emit_clear_upper(output, rd, vector_bytes);
            } else {
                writeln!(
                    output,
                    "    const uint8x16_t kbc_narrow_a_out_{pc} = vcombine_u8(vmovn_u16(kbc_narrow_a_{pc}_0), vmovn_u16(kbc_narrow_a_{pc}_1));\n\
                     \x20   const uint8x16_t kbc_narrow_b_out_{pc} = vcombine_u8(vmovn_u16(kbc_narrow_b_{pc}_0), vmovn_u16(kbc_narrow_b_{pc}_1));\n\
                     \x20   vst1q_u8(vr[{rd}], kbc_narrow_a_out_{pc});\n\
                     \x20   vst1q_u8(vr[{rd}] + 16u, kbc_narrow_b_out_{pc});"
                )
                .unwrap();
            }
        }
        crate::instruction::opcode::VECTOR_WIDEN if instruction.type4() == 0xA => {
            if instruction.flags() > 1 {
                return Err(KbcError("invalid f16 widening half".into()));
            }
            writeln!(
                output,
                "    kbc_arm_f16_widen_vector(vr[{rd}], vr[{ra}] + {}u, {vector_bytes}u);",
                usize::from(instruction.flags()) * (vector_bytes / 2)
            )
            .unwrap();
        }
        crate::instruction::opcode::VECTOR_WIDEN if instruction.type4() == 0xB => {
            if instruction.flags() > 1 {
                return Err(KbcError("invalid bf16 widening half".into()));
            }
            let offset = usize::from(instruction.flags()) * (vector_bytes / 2);
            if vector_bytes == 16 {
                writeln!(
                    output,
                    "    const uint16x4_t kbc_bf16_src_{pc} = vreinterpret_u16_u8(vld1_u8(vr[{ra}] + {offset}u));\n\
                     \x20   const uint8x16_t kbc_bf16_lo_{pc} = vreinterpretq_u8_u32(kbc_arm_bf16_widen(kbc_bf16_src_{pc}));\n\
                     \x20   vst1q_u8(vr[{rd}], kbc_bf16_lo_{pc});"
                )
                .unwrap();
                emit_clear_upper(output, rd, vector_bytes);
            } else {
                writeln!(
                    output,
                    "    const uint16x8_t kbc_bf16_src_{pc} = vreinterpretq_u16_u8(vld1q_u8(vr[{ra}] + {offset}u));\n\
                     \x20   const uint8x16_t kbc_bf16_lo_{pc} = vreinterpretq_u8_u32(kbc_arm_bf16_widen(vget_low_u16(kbc_bf16_src_{pc})));\n\
                     \x20   const uint8x16_t kbc_bf16_hi_{pc} = vreinterpretq_u8_u32(kbc_arm_bf16_widen(vget_high_u16(kbc_bf16_src_{pc})));\n\
                     \x20   vst1q_u8(vr[{rd}], kbc_bf16_lo_{pc});\n\
                     \x20   vst1q_u8(vr[{rd}] + 16u, kbc_bf16_hi_{pc});"
                )
                .unwrap();
            }
        }
        crate::instruction::opcode::VECTOR_NARROW
            if instruction.type4() == 8 && instruction.flags() == 0 =>
        {
            writeln!(
                output,
                "    kbc_arm_f16_narrow_vector(vr[{rd}], vr[{ra}], vr[{rb}], {vector_bytes}u);"
            )
            .unwrap();
        }
        crate::instruction::opcode::VECTOR_NARROW
            if instruction.type4() == 8 && instruction.flags() == 1 =>
        {
            if vector_bytes == 16 {
                writeln!(
                    output,
                    "    const uint32x4_t kbc_bf16_a_{pc} = vreinterpretq_u32_u8(vld1q_u8(vr[{ra}]));\n\
                     \x20   const uint32x4_t kbc_bf16_b_{pc} = vreinterpretq_u32_u8(vld1q_u8(vr[{rb}]));\n\
                     \x20   const uint8x16_t kbc_bf16_out_{pc} = vreinterpretq_u8_u16(vcombine_u16(kbc_arm_bf16_narrow(kbc_bf16_a_{pc}), kbc_arm_bf16_narrow(kbc_bf16_b_{pc})));\n\
                     \x20   vst1q_u8(vr[{rd}], kbc_bf16_out_{pc});"
                )
                .unwrap();
                emit_clear_upper(output, rd, vector_bytes);
            } else {
                for (name, register) in [("a", ra), ("b", rb)] {
                    writeln!(
                        output,
                        "    const uint32x4_t kbc_bf16_{name}_lo_{pc} = vreinterpretq_u32_u8(vld1q_u8(vr[{register}]));\n\
                         \x20   const uint32x4_t kbc_bf16_{name}_hi_{pc} = vreinterpretq_u32_u8(vld1q_u8(vr[{register}] + 16u));\n\
                         \x20   const uint8x16_t kbc_bf16_{name}_out_{pc} = vreinterpretq_u8_u16(vcombine_u16(kbc_arm_bf16_narrow(kbc_bf16_{name}_lo_{pc}), kbc_arm_bf16_narrow(kbc_bf16_{name}_hi_{pc})));"
                    )
                    .unwrap();
                }
                writeln!(
                    output,
                    "    vst1q_u8(vr[{rd}], kbc_bf16_a_out_{pc});\n\
                     \x20   vst1q_u8(vr[{rd}] + 16u, kbc_bf16_b_out_{pc});"
                )
                .unwrap();
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}
