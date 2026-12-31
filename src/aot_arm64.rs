use std::fmt::Write as _;

use crate::{Instruction, KbcError, aot::vector_width};

pub(crate) fn emit_header(output: &mut String) {
    output.push_str(include_str!("aot_arm64.h"));
    output.push_str(include_str!("aot_x86_avx_compat.h"));
    output.push_str(include_str!("aot_x86_sse41_compat.h"));
    output.push_str(include_str!("aot_x86_sse2_compat.h"));
}

pub(crate) fn emit_v128_instruction(
    output: &mut String,
    pc: usize,
    instruction: Instruction,
) -> Result<bool, KbcError> {
    let rd = instruction.rd();
    let ra = instruction.ra();
    let rb = instruction.rb();
    match instruction.opcode {
        0x5E => {
            let width = vector_width(instruction.type4())
                .ok_or_else(|| KbcError("invalid vector select type".into()))?;
            // A select lane uses its first mask byte even if the mask width differs.
            let mask = match width {
                1 => "vcgtq_u8(vld1q_u8(vr[14]), vdupq_n_u8(0))".to_owned(),
                2 | 4 | 8 => {
                    let bits = width * 8;
                    format!(
                        "vreinterpretq_u8_u{bits}(vcgtq_u{bits}(vandq_u{bits}(vreinterpretq_u{bits}_u8(vld1q_u8(vr[14])), vdupq_n_u{bits}(255)), vdupq_n_u{bits}(0)))"
                    )
                }
                _ => return Err(KbcError("invalid vector select width".into())),
            };
            writeln!(
                output,
                "    const uint8x16_t kbc_select_mask_{pc} = {mask};\n\
                 \x20   const uint8x16_t kbc_select_a_{pc} = vld1q_u8(vr[{ra}]);\n\
                 \x20   const uint8x16_t kbc_select_b_{pc} = vld1q_u8(vr[{rb}]);\n\
                 \x20   vst1q_u8(vr[{rd}], vbslq_u8(kbc_select_mask_{pc}, kbc_select_a_{pc}, kbc_select_b_{pc}));\n\
                 \x20   memset(vr[{rd}] + 16u, 0, 16u);"
            )
            .unwrap();
        }
        0x68 | 0x69 if instruction.type4() == 8 && instruction.flags() <= 1 => {
            let signed = instruction.flags() == 0;
            // AArch64 float-to-integer conversions saturate and map NaN to zero.
            let expression = match (instruction.opcode, signed) {
                (0x68, true) => format!(
                    "vreinterpretq_u8_f32(vcvtq_f32_s32(vreinterpretq_s32_u8(vld1q_u8(vr[{ra}]))))"
                ),
                (0x68, false) => format!(
                    "vreinterpretq_u8_f32(vcvtq_f32_u32(vreinterpretq_u32_u8(vld1q_u8(vr[{ra}]))))"
                ),
                (0x69, true) => format!(
                    "vreinterpretq_u8_s32(vcvtq_s32_f32(vreinterpretq_f32_u8(vld1q_u8(vr[{ra}]))))"
                ),
                (0x69, false) => format!(
                    "vreinterpretq_u8_u32(vcvtq_u32_f32(vreinterpretq_f32_u8(vld1q_u8(vr[{ra}]))))"
                ),
                _ => unreachable!(),
            };
            writeln!(
                output,
                "    vst1q_u8(vr[{rd}], {expression});\n\
                 \x20   memset(vr[{rd}] + 16u, 0, 16u);"
            )
            .unwrap();
        }
        _ => return Ok(false),
    }
    Ok(true)
}
