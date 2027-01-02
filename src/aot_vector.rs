mod compat;

use std::fmt::Write as _;

pub(crate) use compat::{
    RuntimeRequirements, emit_pause, emit_runtime_helpers, emit_vector_instruction,
};

pub(crate) fn emit_clear_upper(output: &mut String, rd: usize, vector_bytes: usize) {
    if vector_bytes == 16 {
        writeln!(output, "    memset(vr[{rd}] + 16u, 0, 16u);").unwrap();
    }
}

pub(crate) fn emit_masked_memory_fallback(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    width: usize,
    vector_bytes: usize,
) {
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const unsigned kbc_offset_{pc} = kbc_lane_{pc} * {width}u;",
        vector_bytes / width
    )
    .unwrap();
    if opcode == crate::instruction::opcode::VECTOR_LOAD_MASKED {
        writeln!(
            output,
            "        if (vr[14][kbc_offset_{pc}] == 0) {{\n\
                 \x20           memset(vr[{rd}] + kbc_offset_{pc}, 0, {width}u);\n\
                 \x20       }} else {{\n\
                 \x20           const uint64_t kbc_lane_addr_{pc} = kbc_addr_add(kbc_addr_{pc}, (int64_t)kbc_offset_{pc});\n\
                 \x20           memcpy(vr[{rd}] + kbc_offset_{pc}, kbc_read_ptr(kbc_lane_addr_{pc}, {width}u), {width}u);\n\
                 \x20       }}"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "        if (vr[14][kbc_offset_{pc}] != 0) {{\n\
                 \x20           const uint64_t kbc_lane_addr_{pc} = kbc_addr_add(kbc_addr_{pc}, (int64_t)kbc_offset_{pc});\n\
                 \x20           memcpy(kbc_write_ptr(kbc_lane_addr_{pc}, {width}u), vr[{rd}] + kbc_offset_{pc}, {width}u);\n\
                 \x20       }}"
        )
        .unwrap();
    }
    output.push_str("    }\n");
}

pub(crate) fn emit_vector_gather_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    base_reg: usize,
    index_reg: usize,
    width: usize,
    lanes: usize,
    scale: u8,
    masked: bool,
    unsigned_index: bool,
) {
    writeln!(
        output,
        "    uint8_t kbc_gather_indices_{pc}[32], kbc_gather_result_{pc}[32] = {{0}};\n\
             \x20   memcpy(kbc_gather_indices_{pc}, vr[{index_reg}], 32u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {lanes}u; ++kbc_lane_{pc}) {{\n\
             \x20       const unsigned kbc_offset_{pc} = kbc_lane_{pc} * {width}u;\n\
             \x20       if ({}) {{\n\
             \x20           const uint64_t kbc_index_{pc} = kbc_vread(kbc_gather_indices_{pc}, kbc_lane_{pc}, {width}u);\n\
             \x20           const uint64_t kbc_addr_{pc} = kbc_vgather_address(r[{base_reg}], kbc_index_{pc}, {width}u, {scale}u, {unsigned_index});\n\
             \x20           memcpy(kbc_gather_result_{pc} + kbc_offset_{pc}, kbc_read_ptr(kbc_addr_{pc}, {width}u), {width}u);\n\
             \x20       }}\n\
             \x20   }}\n\
             \x20   memcpy(vr[{rd}], kbc_gather_result_{pc}, 32u);",
        if masked {
            format!("vr[14][kbc_offset_{pc}] != 0")
        } else {
            "true".to_owned()
        }
    )
    .unwrap();
}
