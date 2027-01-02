use std::fmt::Write as _;

use crate::{Instruction, KbcError};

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
        0x6D if vector_bytes == 32
            && matches!(instruction.type4(), 4 | 5 | 8)
            && instruction.flags() & 7 == 6 =>
        {
            for half in 0..2 {
                let offset = half * 16;
                writeln!(
                    output,
                    "    const uint32x4_t kbc_gather_idx_{pc}_{half} = vreinterpretq_u32_u8(vld1q_u8(vr[{rb}] + {offset}u));\n\
                     \x20   const uint32x4_t kbc_gather_mask_{pc}_{half} = vandq_u32(vreinterpretq_u32_u8(vld1q_u8(vr[14] + {offset}u)), vdupq_n_u32(255));\n\
                     \x20   const uint32x4_t kbc_gather_bits_{pc}_{half} = vshlq_u32(vdupq_n_u32(1), vreinterpretq_s32_u32(kbc_gather_idx_{pc}_{half}));"
                )
                .unwrap();
            }
            // Eight in-range powers of two sum to 255 only when every index is distinct.
            writeln!(
                output,
                "    if (vminvq_u32(kbc_gather_mask_{pc}_0) != 0 && vminvq_u32(kbc_gather_mask_{pc}_1) != 0 &&\n\
                 \x20       vmaxvq_u32(kbc_gather_idx_{pc}_0) < 8 && vmaxvq_u32(kbc_gather_idx_{pc}_1) < 8 &&\n\
                 \x20       vaddvq_u32(kbc_gather_bits_{pc}_0) + vaddvq_u32(kbc_gather_bits_{pc}_1) == 255 &&\n\
                 \x20       r[{ra}] <= UINT64_MAX - 31u && kbc_can_read(r[{ra}], 32u)) {{\n\
                 \x20       const uint8_t *kbc_gather_base_{pc} = (const uint8_t *)(uintptr_t)r[{ra}];\n\
                 \x20       const uint8x16x2_t kbc_gather_table_{pc} = {{{{vld1q_u8(kbc_gather_base_{pc}), vld1q_u8(kbc_gather_base_{pc} + 16u)}}}};"
            )
            .unwrap();
            for half in 0..2 {
                writeln!(
                    output,
                    "        const uint32x4_t kbc_gather_bytes_{pc}_{half} = vorrq_u32(vmulq_n_u32(kbc_gather_idx_{pc}_{half}, 0x04040404u), vdupq_n_u32(0x03020100u));\n\
                     \x20       const uint8x16_t kbc_gather_out_{pc}_{half} = vqtbl2q_u8(kbc_gather_table_{pc}, vreinterpretq_u8_u32(kbc_gather_bytes_{pc}_{half}));"
                )
                .unwrap();
            }
            writeln!(
                output,
                "        vst1q_u8(vr[{rd}], kbc_gather_out_{pc}_0);\n\
                 \x20       vst1q_u8(vr[{rd}] + 16u, kbc_gather_out_{pc}_1);\n\
                 \x20   }} else {{"
            )
            .unwrap();
            crate::aot_vector::emit_vector_gather_scalar(
                output,
                pc,
                rd,
                ra,
                rb,
                4,
                8,
                2,
                true,
                instruction.flags() & 8 != 0,
            );
            output.push_str("    }\n");
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) fn emit_masked_i32(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    vector_bytes: usize,
) {
    let access = if opcode == crate::instruction::opcode::VECTOR_LOAD_MASKED {
        "read"
    } else {
        "write"
    };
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
    if opcode == crate::instruction::opcode::VECTOR_LOAD_MASKED {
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
        let source = if opcode == crate::instruction::opcode::VECTOR_LOAD_MASKED {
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
        let destination = if opcode == crate::instruction::opcode::VECTOR_LOAD_MASKED {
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
    crate::aot_vector::emit_masked_memory_fallback(output, pc, opcode, rd, 4, vector_bytes);
    output.push_str("    }\n");
}
