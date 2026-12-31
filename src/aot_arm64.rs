use std::fmt::Write as _;

use crate::{Instruction, KbcError, aot::vector_width};

pub(crate) fn emit_header(output: &mut String) {
    output.push_str(include_str!("aot_arm64.h"));
    output.push_str(include_str!("aot_x86_avx_compat.h"));
    output.push_str(include_str!("aot_x86_sse41_compat.h"));
    output.push_str(include_str!("aot_x86_sse2_compat.h"));
}

pub(crate) fn emit_vector_instruction(
    output: &mut String,
    pc: usize,
    instruction: Instruction,
) -> Result<bool, KbcError> {
    let rd = instruction.rd();
    let ra = instruction.ra();
    let rb = instruction.rb();
    let vector_bytes = instruction.vector_bytes;
    match instruction.opcode {
        0x5E => {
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
            for half in 0..vector_bytes / 16 {
                writeln!(
                    output,
                    "    vst1q_u8(vr[{rd}] + {}u, kbc_select_result_{pc}_{half});",
                    half * 16
                )
                .unwrap();
            }
            if vector_bytes == 16 {
                writeln!(output, "    memset(vr[{rd}] + 16u, 0, 16u);").unwrap();
            }
        }
        0x68 if instruction.type4() == 8 && instruction.flags() <= 1 => {
            let signed = instruction.flags() == 0;
            emit_unary_halves(output, pc, rd, ra, vector_bytes, |a| {
                if signed {
                    format!("vreinterpretq_u8_f32(vcvtq_f32_s32(vreinterpretq_s32_u8({a})))")
                } else {
                    format!("vreinterpretq_u8_f32(vcvtq_f32_u32(vreinterpretq_u32_u8({a})))")
                }
            });
        }
        0x69 if vector_bytes == 16 && instruction.type4() == 8 && instruction.flags() <= 1 => {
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
            writeln!(
                output,
                "    vst1q_u8(vr[{rd}], {expression});\n\
                 \x20   memset(vr[{rd}] + 16u, 0, 16u);"
            )
            .unwrap();
        }
        0x69 if vector_bytes == 32 && instruction.type4() == 8 && instruction.flags() <= 1 => {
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
        0x4D if instruction.type4() <= 3 => {
            let bits = vector_width(instruction.type4()).expect("verified integer type") * 8;
            emit_binary_halves(output, pc, rd, ra, rb, vector_bytes, |a, b| {
                if bits == 8 {
                    format!("vaddq_u8({a}, {b})")
                } else {
                    format!(
                        "vreinterpretq_u8_u{bits}(vaddq_u{bits}(vreinterpretq_u{bits}_u8({a}), vreinterpretq_u{bits}_u8({b})))"
                    )
                }
            });
        }
        0x4F if instruction.type4() <= 1 => {
            emit_binary_halves(output, pc, rd, ra, rb, vector_bytes, |a, b| {
                format!("vmulq_u8({a}, {b})")
            });
        }
        0x62 | 0x63 => {
            let bits = vector_width(instruction.type4())
                .ok_or_else(|| KbcError("invalid vector zip type".into()))?
                * 8;
            let operation = if instruction.opcode == 0x62 {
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
        0x66 => {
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
        0x6E => {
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
            for half in 0..vector_bytes / 16 {
                writeln!(
                    output,
                    "    vst1q_u8(vr[{rd}] + {}u, kbc_dot_result_{pc}_{half});",
                    half * 16
                )
                .unwrap();
            }
            if vector_bytes == 16 {
                writeln!(output, "    memset(vr[{rd}] + 16u, 0, 16u);").unwrap();
            }
        }
        0x6F => {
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
        0x80 => {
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
            } else {
                writeln!(output, "    memset(vr[{rd}] + 16u, 0, 16u);").unwrap();
            }
        }
        0x6A if instruction.type4() == 0xA => {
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
        0x6A if instruction.type4() == 0xB => {
            if instruction.flags() > 1 {
                return Err(KbcError("invalid bf16 widening half".into()));
            }
            let offset = usize::from(instruction.flags()) * (vector_bytes / 2);
            if vector_bytes == 16 {
                writeln!(
                    output,
                    "    const uint16x4_t kbc_bf16_src_{pc} = vreinterpret_u16_u8(vld1_u8(vr[{ra}] + {offset}u));\n\
                     \x20   const uint8x16_t kbc_bf16_lo_{pc} = vreinterpretq_u8_u32(kbc_arm_bf16_widen(kbc_bf16_src_{pc}));\n\
                     \x20   vst1q_u8(vr[{rd}], kbc_bf16_lo_{pc});\n\
                     \x20   memset(vr[{rd}] + 16u, 0, 16u);"
                )
                .unwrap();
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
        0x6B if instruction.type4() == 8 && instruction.flags() == 0 => {
            writeln!(
                output,
                "    kbc_arm_f16_narrow_vector(vr[{rd}], vr[{ra}], vr[{rb}], {vector_bytes}u);"
            )
            .unwrap();
        }
        0x6B if instruction.type4() == 8 && instruction.flags() == 1 => {
            if vector_bytes == 16 {
                writeln!(
                    output,
                    "    const uint32x4_t kbc_bf16_a_{pc} = vreinterpretq_u32_u8(vld1q_u8(vr[{ra}]));\n\
                     \x20   const uint32x4_t kbc_bf16_b_{pc} = vreinterpretq_u32_u8(vld1q_u8(vr[{rb}]));\n\
                     \x20   const uint8x16_t kbc_bf16_out_{pc} = vreinterpretq_u8_u16(vcombine_u16(kbc_arm_bf16_narrow(kbc_bf16_a_{pc}), kbc_arm_bf16_narrow(kbc_bf16_b_{pc})));\n\
                     \x20   vst1q_u8(vr[{rd}], kbc_bf16_out_{pc});\n\
                     \x20   memset(vr[{rd}] + 16u, 0, 16u);"
                )
                .unwrap();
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
        0x82 => emit_binary_halves(output, pc, rd, ra, rb, vector_bytes, |a, b| {
            format!(
                "vreinterpretq_u8_s16(vqrdmulhq_s16(vreinterpretq_s16_u8({a}), vreinterpretq_s16_u8({b})))"
            )
        }),
        0x84 => emit_binary_halves(output, pc, rd, ra, rb, vector_bytes, |a, b| {
            format!(
                "vreinterpretq_u8_s32(vpaddq_s32(vmull_s16(vget_low_s16(vreinterpretq_s16_u8({a})), vget_low_s16(vreinterpretq_s16_u8({b}))), vmull_high_s16(vreinterpretq_s16_u8({a}), vreinterpretq_s16_u8({b}))))"
            )
        }),
        0x86 => {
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
            for half in 0..vector_bytes / 16 {
                writeln!(
                    output,
                    "    vst1q_u8(vr[{rd}] + {}u, kbc_extadd_{pc}_{half});",
                    half * 16
                )
                .unwrap();
            }
            if vector_bytes == 16 {
                writeln!(output, "    memset(vr[{rd}] + 16u, 0, 16u);").unwrap();
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn neon_load_as(
    register: usize,
    offset: usize,
    signedness: &str,
    bits: usize,
    source_bytes: usize,
) -> String {
    let load = if source_bytes == 8 {
        format!("vcombine_u8(vld1_u8(vr[{register}] + {offset}u), vdup_n_u8(0))")
    } else {
        format!("vld1q_u8(vr[{register}] + {offset}u)")
    };
    if signedness == "u" && bits == 8 {
        load
    } else {
        format!("vreinterpretq_{signedness}{bits}_u8({load})")
    }
}

pub(crate) fn emit_masked_i32_fastpath(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    vector_bytes: usize,
) {
    let access = if opcode == 0x31 { "read" } else { "write" };
    for half in 0..vector_bytes / 16 {
        writeln!(
            output,
            "    const uint32x4_t kbc_mask_{pc}_{half} = vandq_u32(vreinterpretq_u32_u8(vld1q_u8(vr[14] + {}u)), vdupq_n_u32(255));",
            half * 16
        )
        .unwrap();
    }
    let active = (0..vector_bytes / 16)
        .map(|half| format!("vminvq_u32(kbc_mask_{pc}_{half}) != 0"))
        .collect::<Vec<_>>()
        .join(" && ");
    writeln!(
        output,
        "    if ({active} && kbc_can_{access}(kbc_addr_{pc}, {vector_bytes}u)) {{"
    )
    .unwrap();
    if opcode == 0x31 {
        writeln!(
            output,
            "        const uint8_t *kbc_src_{pc} = (const uint8_t *)(uintptr_t)kbc_addr_{pc};"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "        uint8_t *kbc_dst_{pc} = (uint8_t *)(uintptr_t)kbc_addr_{pc};"
        )
        .unwrap();
    }
    for half in 0..vector_bytes / 16 {
        let offset = half * 16;
        let source = if opcode == 0x31 {
            format!("kbc_src_{pc} + {offset}u")
        } else {
            format!("vr[{rd}] + {offset}u")
        };
        writeln!(
            output,
            "        const uint8x16_t kbc_data_{pc}_{half} = vld1q_u8({source});"
        )
        .unwrap();
    }
    for half in 0..vector_bytes / 16 {
        let offset = half * 16;
        let destination = if opcode == 0x31 {
            format!("vr[{rd}] + {offset}u")
        } else {
            format!("kbc_dst_{pc} + {offset}u")
        };
        writeln!(
            output,
            "        vst1q_u8({destination}, kbc_data_{pc}_{half});"
        )
        .unwrap();
    }
    output.push_str("    } else {\n");
}

fn emit_binary_halves<F>(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    vector_bytes: usize,
    expression: F,
) where
    F: Fn(&str, &str) -> String,
{
    for half in 0..vector_bytes / 16 {
        let offset = half * 16;
        let a = format!("kbc_a_{pc}_{half}");
        let b = format!("kbc_b_{pc}_{half}");
        let expression = expression(&a, &b);
        writeln!(
            output,
            "    const uint8x16_t {a} = vld1q_u8(vr[{ra}] + {offset}u);\n\
                 \x20   const uint8x16_t {b} = vld1q_u8(vr[{rb}] + {offset}u);\n\
                 \x20   const uint8x16_t kbc_result_{pc}_{half} = {expression};"
        )
        .unwrap();
    }

    for half in 0..vector_bytes / 16 {
        writeln!(
            output,
            "    vst1q_u8(vr[{rd}] + {}u, kbc_result_{pc}_{half});",
            half * 16
        )
        .unwrap();
    }
    if vector_bytes == 16 {
        writeln!(output, "    memset(vr[{rd}] + 16u, 0, 16u);").unwrap();
    }
}

fn emit_unary_halves<F>(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    vector_bytes: usize,
    expression: F,
) where
    F: Fn(&str) -> String,
{
    for half in 0..vector_bytes / 16 {
        let offset = half * 16;
        let input = format!("kbc_input_{pc}_{half}");
        let expression = expression(&input);
        writeln!(
            output,
            "    const uint8x16_t {input} = vld1q_u8(vr[{ra}] + {offset}u);\n\
             \x20   const uint8x16_t kbc_unary_{pc}_{half} = {expression};"
        )
        .unwrap();
    }
    for half in 0..vector_bytes / 16 {
        writeln!(
            output,
            "    vst1q_u8(vr[{rd}] + {}u, kbc_unary_{pc}_{half});",
            half * 16
        )
        .unwrap();
    }
    if vector_bytes == 16 {
        writeln!(output, "    memset(vr[{rd}] + 16u, 0, 16u);").unwrap();
    }
}
