use std::collections::BTreeSet;
use std::fmt::Write;

use crate::instruction::mnemonic as m;
use crate::{KbcError, VerifiedModule};

const HEADER_SIZE: usize = 64;
const DIRECTORY_ENTRY_SIZE: usize = 16;
const FUNCTION_RECORD_SIZE: usize = 24;

pub fn disassemble(bytes: &[u8]) -> Result<String, KbcError> {
    // Verify the module before disassembling.
    VerifiedModule::parse(bytes)?;

    let section_count = read_u32(bytes, 24) as usize;
    let entry_func = read_u32(bytes, 28);
    let checksum = read_u32(bytes, 36);

    let mut sections = [None::<(usize, usize)>; 16];
    for index in 0..section_count {
        let entry = HEADER_SIZE + index * DIRECTORY_ENTRY_SIZE;
        let kind = read_u32(bytes, entry) as usize;
        let offset = read_u32(bytes, entry + 8) as usize;
        let size = read_u32(bytes, entry + 12) as usize;
        sections[kind] = Some((offset, size));
    }

    let sec = |kind: usize| -> &[u8] {
        match sections[kind] {
            Some((offset, size)) if kind != 3 && kind != 13 => &bytes[offset..offset + size],
            _ => &[],
        }
    };

    let rodata = sec(1);
    let data = sec(2);
    let bss_size = sections[3].map_or(0, |(_, s)| s);
    let reloc = sec(4);
    let sigs_bytes = sec(5);
    let imports_bytes = sec(6);
    let exports_bytes = sec(7);
    let funcs_bytes = sec(8);
    let code_bytes = sec(9);
    let strings = sec(10);
    let tdata = sec(12);
    let tbss_size = sections[13].map_or(0, |(_, s)| s);
    let tags_bytes = sec(14);
    let eh_bytes = sec(15);

    let mut out = String::new();
    writeln!(out, "; KBC v1.0 disassembly").unwrap();
    if checksum != 0 {
        writeln!(out, ".checksum crc32c").unwrap();
    }
    if entry_func == u32::MAX {
        writeln!(out, ".entry none").unwrap();
    } else {
        writeln!(out, ".entry f{entry_func}").unwrap();
    }
    writeln!(out).unwrap();

    // Signatures
    let mut sig_cursor = 0usize;
    let mut sig_idx = 0usize;
    while sig_cursor < sigs_bytes.len() {
        let cc = sigs_bytes[sig_cursor];
        let arg_count = sigs_bytes[sig_cursor + 2] as usize;
        let ret_count = sigs_bytes[sig_cursor + 3] as usize;
        let args = &sigs_bytes[sig_cursor + 4..sig_cursor + 4 + arg_count];
        let rets = &sigs_bytes[sig_cursor + 4 + arg_count..sig_cursor + 4 + arg_count + ret_count];
        let cc_str = if cc == 1 { " extern_c" } else { "" };
        let args_str = args
            .iter()
            .map(|&t| sig_type_name(t))
            .collect::<Vec<_>>()
            .join(", ");
        let rets_str = rets
            .iter()
            .map(|&t| sig_type_name(t))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(out, ".sig s{sig_idx}{cc_str} ({args_str}) -> ({rets_str})").unwrap();
        let record_len = 4 + arg_count + ret_count;
        sig_cursor += (record_len + 3) & !3;
        sig_idx += 1;
    }
    writeln!(out).unwrap();

    // Data sections
    emit_data_section(&mut out, ".rodata", rodata);
    emit_data_section(&mut out, ".data", data);
    if bss_size != 0 {
        writeln!(out, ".bss {bss_size}").unwrap();
    }
    emit_data_section(&mut out, ".tdata", tdata);
    if tbss_size != 0 {
        writeln!(out, ".tbss {tbss_size}").unwrap();
    }

    // Relocations
    if !reloc.is_empty() {
        for rec in reloc.chunks_exact(16) {
            let target_sec = match read_u32(rec, 0) {
                1 => ".rodata",
                2 => ".data",
                12 => ".tdata",
                other => {
                    writeln!(out, "; unknown reloc section {other}").unwrap();
                    continue;
                }
            };
            let target_off = read_u32(rec, 4);
            let kind = read_u32(rec, 8);
            let source_ref = read_u32(rec, 12);
            let kind_name = match kind {
                0 => "addr_data",
                1 => "addr_bss",
                2 => "addr_rodata",
                3 => "addr_func",
                _ => "unknown",
            };
            if kind == 3 {
                writeln!(
                    out,
                    ".reloc {target_sec} {target_off} {kind_name} f{source_ref}"
                )
                .unwrap();
            } else {
                writeln!(
                    out,
                    ".reloc {target_sec} {target_off} {kind_name} {source_ref}"
                )
                .unwrap();
            }
        }
        writeln!(out).unwrap();
    }

    // Imports
    let mut import_names = Vec::new();
    for rec in imports_bytes.chunks_exact(8) {
        let name = read_cstr(strings, read_u32(rec, 0) as usize);
        let sig_i = read_u32(rec, 4);
        writeln!(out, ".import \"{name}\" s{sig_i}").unwrap();
        import_names.push(name);
    }

    // Exports
    for rec in exports_bytes.chunks_exact(8) {
        let name = read_cstr(strings, read_u32(rec, 0) as usize);
        let func_i = read_u32(rec, 4);
        writeln!(out, ".export \"{name}\" f{func_i}").unwrap();
    }

    // Tags
    for (idx, rec) in tags_bytes.chunks_exact(12).enumerate() {
        let sig_i = read_u32(rec, 0);
        let attr = read_u32(rec, 4);
        let name_off = read_u32(rec, 8);
        if attr & 1 != 0 {
            let name = read_cstr(strings, name_off as usize);
            writeln!(out, ".tag t{idx} s{sig_i} imported \"{name}\"").unwrap();
        } else if name_off != u32::MAX {
            let name = read_cstr(strings, name_off as usize);
            writeln!(out, ".tag t{idx} s{sig_i} local \"{name}\"").unwrap();
        } else {
            writeln!(out, ".tag t{idx} s{sig_i} local").unwrap();
        }
    }
    if !imports_bytes.is_empty() || !exports_bytes.is_empty() || !tags_bytes.is_empty() {
        writeln!(out).unwrap();
    }

    struct DisasmRegion {
        start_word: usize,
        end_word: usize,
        parent: u32,
        clauses: Vec<(u32, u32, usize)>,
    }

    // Parse EH table for per-function emission.
    let mut eh_regions_per_func: Vec<Vec<DisasmRegion>> = (0..funcs_bytes.len()
        / FUNCTION_RECORD_SIZE)
        .map(|_| Vec::new())
        .collect();
    if eh_bytes.len() >= 8 {
        let region_count = read_u32(eh_bytes, 0) as usize;
        let clause_count = read_u32(eh_bytes, 4) as usize;
        let clauses_start = 8 + region_count * 24;
        let mut clauses = Vec::with_capacity(clause_count);
        for i in 0..clause_count {
            let off = clauses_start + i * 12;
            clauses.push((
                read_u32(eh_bytes, off),
                read_u32(eh_bytes, off + 4),
                read_u32(eh_bytes, off + 8) as usize,
            ));
        }
        for i in 0..region_count {
            let off = 8 + i * 24;
            let func_idx = read_u32(eh_bytes, off) as usize;
            let start_w = read_u32(eh_bytes, off + 4) as usize;
            let end_w = read_u32(eh_bytes, off + 8) as usize;
            let parent = read_u32(eh_bytes, off + 12);
            let c_start = read_u32(eh_bytes, off + 16) as usize;
            let c_count = read_u32(eh_bytes, off + 20) as usize;
            eh_regions_per_func[func_idx].push(DisasmRegion {
                start_word: start_w,
                end_word: end_w,
                parent,
                clauses: clauses[c_start..c_start + c_count].to_vec(),
            });
        }
    }

    let code_words: Vec<u32> = code_bytes
        .chunks_exact(4)
        .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
        .collect();

    // Functions
    for (func_idx, rec) in funcs_bytes.chunks_exact(FUNCTION_RECORD_SIZE).enumerate() {
        let code_off = read_u32(rec, 0) as usize;
        let insn_count = read_u32(rec, 4) as usize;
        let sig_i = read_u32(rec, 8);
        let frame_bytes = read_u32(rec, 12);
        let callee_saved = read_u32(rec, 16);
        let flags = read_u32(rec, 20);

        write!(out, ".func f{func_idx} s{sig_i}").unwrap();
        if frame_bytes != 0 {
            write!(out, " frame={frame_bytes}").unwrap();
        }
        if callee_saved != 0 {
            let mut saved = Vec::new();
            for r in 10..=13 {
                if callee_saved & (1 << r) != 0 {
                    saved.push(format!("r{r}"));
                }
            }
            for v in 10..=13 {
                if callee_saved & (1 << (v + 16)) != 0 {
                    saved.push(format!("vr{v}"));
                }
            }
            write!(out, " saved={}", saved.join(",")).unwrap();
        }
        if flags & 1 != 0 {
            write!(out, " extern_c").unwrap();
        }
        writeln!(out).unwrap();

        let body = &code_words[code_off..code_off + insn_count];
        let mut label_pcs = BTreeSet::<usize>::new();
        for (pc, &word) in body.iter().enumerate() {
            if let Some(target) = branch_target_pc(word, pc) {
                label_pcs.insert(target);
            }
        }
        for region in &eh_regions_per_func[func_idx] {
            label_pcs.insert(region.start_word);
            if region.end_word < insn_count {
                label_pcs.insert(region.end_word);
            }
            for &(_, _, target_w) in &region.clauses {
                label_pcs.insert(target_w);
            }
        }

        for region in &eh_regions_per_func[func_idx] {
            let start_lbl = format!("L{}", region.start_word);
            let end_lbl = if region.end_word == insn_count {
                "$end".to_string()
            } else {
                format!("L{}", region.end_word)
            };
            let parent_str = if region.parent == u32::MAX {
                String::new()
            } else {
                format!(" parent={}", region.parent)
            };
            let clause_strs: Vec<String> = region
                .clauses
                .iter()
                .map(|&(kind, tag_i, target_w)| match kind {
                    0 => format!("catch t{tag_i} -> L{target_w}"),
                    1 => format!("catch.ref t{tag_i} -> L{target_w}"),
                    2 => format!("catch.all -> L{target_w}"),
                    3 => format!("catch.all.ref -> L{target_w}"),
                    _ => unreachable!(),
                })
                .collect();
            writeln!(
                out,
                "  .eh_region {start_lbl} {end_lbl}{parent_str} {{ {} }}",
                clause_strs.join("; ")
            )
            .unwrap();
        }

        for (pc, &word) in body.iter().enumerate() {
            if label_pcs.contains(&pc) {
                writeln!(out, "L{pc}:").unwrap();
            }
            let text = disassemble_instruction(word, pc, &import_names);
            writeln!(out, "  {text}").unwrap();
        }
        writeln!(out, ".end\n").unwrap();
    }

    Ok(out)
}

fn emit_data_section(out: &mut String, name: &str, bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    writeln!(out, "{name}").unwrap();
    for chunk in bytes.chunks(16) {
        let items = chunk
            .iter()
            .map(|b| format!("0x{b:02X}"))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(out, "  .bytes {items}").unwrap();
    }
    writeln!(out, ".end\n").unwrap();
}

fn branch_target_pc(word: u32, pc: usize) -> Option<usize> {
    let op = (word >> 24) as u8;
    let offset = match op {
        crate::instruction::opcode::JMP => sign_extend(word & 0x00FF_FFFF, 24),
        crate::instruction::opcode::BRANCH | crate::instruction::opcode::BRANCH_FLOAT => {
            sign_extend((word >> 4) & 0xFFF, 12)
        }
        crate::instruction::opcode::BRANCH_ZERO | crate::instruction::opcode::BRANCH_NONZERO => {
            sign_extend(word & 0x000F_FFFF, 20)
        }
        _ => return None,
    };
    usize::try_from(pc as i64 + 1 + offset).ok()
}

fn format_gpr(reg: u32) -> String {
    if reg == 15 {
        "sp".to_string()
    } else {
        format!("r{reg}")
    }
}

fn format_mem_imm(ra: u32, imm: i64) -> String {
    let base = format_gpr(ra);
    if imm == 0 {
        format!("[{base}]")
    } else if imm > 0 {
        format!("[{base} + {imm}]")
    } else {
        format!("[{base} - {}]", -imm)
    }
}

fn disassemble_instruction(word: u32, pc: usize, import_names: &[String]) -> String {
    let instruction = crate::Instruction::decode(word);
    if instruction.vector_bytes == 16 {
        let decoded = disassemble_instruction_base(instruction.canonical_word(), pc, import_names);
        if let Some((mnemonic, operands)) = decoded.split_once(' ') {
            return format!("{mnemonic}{} {operands}", m::VECTOR_128_SUFFIX);
        }
        return format!("{decoded}{}", m::VECTOR_128_SUFFIX);
    }
    disassemble_instruction_base(word, pc, import_names)
}

fn disassemble_instruction_base(word: u32, pc: usize, import_names: &[String]) -> String {
    let op = (word >> 24) as u8;
    let rd = (word >> 20) & 0xF;
    let ra = (word >> 16) & 0xF;
    let rb = (word >> 12) & 0xF;
    let type4 = (word >> 8) & 0xF;
    let flags = word & 0xFF;
    let i12_imm = sign_extend((word >> 4) & 0xFFF, 12);
    let i12_type = word & 0xF;

    match op {
        crate::instruction::opcode::NOP => m::NOP.to_string(),
        crate::instruction::opcode::TRAP => format!("{} {}", m::TRAP, word & 0x000F_FFFF),
        crate::instruction::opcode::JMP => format!(
            "{} L{}",
            m::JMP,
            (pc as i64 + 1 + sign_extend(word & 0x00FF_FFFF, 24)) as usize
        ),
        crate::instruction::opcode::BRANCH => format!(
            "{}.{} {}, {}, L{}",
            m::BRANCH,
            int_cond_name(i12_type),
            format_gpr(rd),
            format_gpr(ra),
            (pc as i64 + 1 + i12_imm) as usize
        ),
        crate::instruction::opcode::BRANCH_ZERO => format!(
            "{} {}, L{}",
            m::BRANCH_ZERO,
            format_gpr(rd),
            (pc as i64 + 1 + sign_extend(word & 0x000F_FFFF, 20)) as usize
        ),
        crate::instruction::opcode::BRANCH_NONZERO => format!(
            "{} {}, L{}",
            m::BRANCH_NONZERO,
            format_gpr(rd),
            (pc as i64 + 1 + sign_extend(word & 0x000F_FFFF, 20)) as usize
        ),
        crate::instruction::opcode::BRANCH_FLOAT => {
            let width = if i12_type & 8 == 0 { "f32" } else { "f64" };
            format!(
                "{}.f{}.{width} vr{rd}, vr{ra}, L{}",
                m::BRANCH,
                fp_cond_name(i12_type & 7),
                (pc as i64 + 1 + i12_imm) as usize
            )
        }
        crate::instruction::opcode::CALL => format!("{} f{}", m::CALL, word & 0x00FF_FFFF),
        crate::instruction::opcode::CALL_INDIRECT => {
            if rd == 1 {
                format!(
                    "{} {}, s{}",
                    m::CALL_INDIRECT,
                    format_gpr(ra),
                    word & 0xFFFF
                )
            } else {
                format!("{} {}", m::CALL_INDIRECT, format_gpr(ra))
            }
        }
        crate::instruction::opcode::CALL_FFI => {
            let idx = (word & 0x00FF_FFFF) as usize;
            if let Some(name) = import_names.get(idx) {
                format!("{} {name}", m::CALL_FFI)
            } else {
                format!("{} {idx}", m::CALL_FFI)
            }
        }
        crate::instruction::opcode::RETURN => m::RET.to_string(),
        crate::instruction::opcode::SET_CONDITION => format!(
            "{}{}{} {}, {}, {}",
            m::SET_CONDITION,
            int_cond_name(flags & 0xF),
            if type4 == 4 { m::I32_SUFFIX } else { "" },
            format_gpr(rd),
            format_gpr(ra),
            format_gpr(rb)
        ),
        crate::instruction::opcode::SELECT => format!(
            "{} {}, {}, {}, {}",
            m::SELECT,
            format_gpr(rd),
            format_gpr(ra),
            format_gpr(rb),
            format_gpr(type4)
        ),
        crate::instruction::opcode::BRANCH_TABLE => {
            format!(
                "{} {}, {}",
                m::BRANCH_TABLE,
                format_gpr(rd),
                word & 0x000F_FFFF
            )
        }
        crate::instruction::opcode::CALL_TAIL => {
            format!("{} f{}", m::CALL_TAIL, word & 0x00FF_FFFF)
        }
        crate::instruction::opcode::CALL_INDIRECT_TAIL => {
            if rd == 1 {
                format!(
                    "{} {}, s{}",
                    m::CALL_INDIRECT_TAIL,
                    format_gpr(ra),
                    word & 0xFFFF
                )
            } else {
                format!("{} {}", m::CALL_INDIRECT_TAIL, format_gpr(ra))
            }
        }
        crate::instruction::opcode::MOVE => {
            format!("{} {}, {}", m::MOVE, format_gpr(rd), format_gpr(ra))
        }
        crate::instruction::opcode::ADD_IMMEDIATE => format!(
            "{}{} {}, {}, {i12_imm}",
            m::ADD_IMMEDIATE,
            if i12_type == 4 { m::I32_SUFFIX } else { "" },
            format_gpr(rd),
            format_gpr(ra)
        ),
        crate::instruction::opcode::ADD..=crate::instruction::opcode::XOR
        | crate::instruction::opcode::SHIFT_LEFT..=crate::instruction::opcode::SHIFT_RIGHT_SIGNED
        | crate::instruction::opcode::ROTATE_LEFT
        | crate::instruction::opcode::ROTATE_RIGHT => {
            let name = match op {
                crate::instruction::opcode::ADD => m::ADD,
                crate::instruction::opcode::SUBTRACT => m::SUBTRACT,
                crate::instruction::opcode::MULTIPLY => m::MULTIPLY,
                crate::instruction::opcode::MULTIPLY_HIGH_SIGNED => m::MULTIPLY_HIGH_SIGNED,
                crate::instruction::opcode::MULTIPLY_HIGH_UNSIGNED => m::MULTIPLY_HIGH_UNSIGNED,
                crate::instruction::opcode::DIVIDE_SIGNED => m::DIVIDE_SIGNED,
                crate::instruction::opcode::DIVIDE_UNSIGNED => m::DIVIDE_UNSIGNED,
                crate::instruction::opcode::REMAINDER_SIGNED => m::REMAINDER_SIGNED,
                crate::instruction::opcode::REMAINDER_UNSIGNED => m::REMAINDER_UNSIGNED,
                crate::instruction::opcode::AND => m::AND,
                crate::instruction::opcode::OR => m::OR,
                crate::instruction::opcode::XOR => m::XOR,
                crate::instruction::opcode::SHIFT_LEFT => m::SHIFT_LEFT,
                crate::instruction::opcode::SHIFT_RIGHT_UNSIGNED => m::SHIFT_RIGHT_UNSIGNED,
                crate::instruction::opcode::SHIFT_RIGHT_SIGNED => m::SHIFT_RIGHT_SIGNED,
                crate::instruction::opcode::ROTATE_LEFT => m::ROTATE_LEFT,
                crate::instruction::opcode::ROTATE_RIGHT => m::ROTATE_RIGHT,
                _ => unreachable!(),
            };
            format!(
                "{name}{} {}, {}, {}",
                if type4 == 4 { m::I32_SUFFIX } else { "" },
                format_gpr(rd),
                format_gpr(ra),
                format_gpr(rb)
            )
        }
        crate::instruction::opcode::NOT => format!(
            "{}{} {}, {}",
            m::NOT,
            if type4 == 4 { m::I32_SUFFIX } else { "" },
            format_gpr(rd),
            format_gpr(ra)
        ),
        crate::instruction::opcode::SHIFT_LEFT_IMMEDIATE => format!(
            "{}{} {}, {}, {}",
            m::SHIFT_LEFT_IMMEDIATE,
            if i12_type == 4 { m::I32_SUFFIX } else { "" },
            format_gpr(rd),
            format_gpr(ra),
            (word >> 4) & 0xFFF
        ),
        crate::instruction::opcode::SHIFT_RIGHT_IMMEDIATE => {
            let name = match i12_type {
                0 => m::SHIFT_RIGHT_IMMEDIATE_UNSIGNED,
                1 => m::SHIFT_RIGHT_IMMEDIATE_SIGNED,
                4 => m::SHIFT_RIGHT_IMMEDIATE_UNSIGNED_I32,
                _ => m::SHIFT_RIGHT_IMMEDIATE_SIGNED_I32,
            };
            format!(
                "{name} {}, {}, {}",
                format_gpr(rd),
                format_gpr(ra),
                (word >> 4) & 0xFFF
            )
        }
        crate::instruction::opcode::ALU_IMMEDIATE => {
            let name = match i12_type {
                0 => m::AND_IMMEDIATE,
                1 => m::OR_IMMEDIATE,
                2 => m::XOR_IMMEDIATE,
                4 => m::AND_IMMEDIATE_I32,
                5 => m::OR_IMMEDIATE_I32,
                _ => m::XOR_IMMEDIATE_I32,
            };
            format!("{name} {}, {}, {i12_imm}", format_gpr(rd), format_gpr(ra))
        }
        crate::instruction::opcode::BIT_COUNT => {
            let name = match flags {
                0 => m::BIT_COUNT_LEADING_ZERO,
                1 => m::BIT_COUNT_TRAILING_ZERO,
                _ => m::BIT_COUNT_POPULATION,
            };
            let name = if type4 == 4 {
                format!("{name}.i32")
            } else {
                name.to_string()
            };
            format!("{name} {}, {}", format_gpr(rd), format_gpr(ra))
        }
        crate::instruction::opcode::PEXT | crate::instruction::opcode::PDEP => format!(
            "{} {}, {}, {}",
            if op == crate::instruction::opcode::PEXT {
                m::PEXT
            } else {
                m::PDEP
            },
            format_gpr(rd),
            format_gpr(ra),
            format_gpr(rb)
        ),
        crate::instruction::opcode::CRC32C => format!(
            "{}.{} {}, {}, {}",
            m::CRC32C,
            type4_name(type4),
            format_gpr(rd),
            format_gpr(ra),
            format_gpr(rb)
        ),
        crate::instruction::opcode::EXTEND => {
            let name = if flags == 0 {
                m::SIGN_EXTEND
            } else {
                m::ZERO_EXTEND
            };
            format!(
                "{name}.{} {}, {}",
                type4_name(type4),
                format_gpr(rd),
                format_gpr(ra)
            )
        }
        crate::instruction::opcode::BITCAST => {
            if flags == 0 {
                format!(
                    "{}.{} vr{rd}, {}",
                    m::BITCAST_GPR_TO_VECTOR,
                    type4_name(type4),
                    format_gpr(ra)
                )
            } else {
                format!(
                    "{}.{} {}, vr{ra}",
                    m::BITCAST_VECTOR_TO_GPR,
                    type4_name(type4),
                    format_gpr(rd)
                )
            }
        }
        crate::instruction::opcode::LOAD => format!(
            "{}.{} {}, {}",
            m::LOAD,
            type4_name(i12_type),
            format_gpr(rd),
            format_mem_imm(ra, i12_imm)
        ),
        crate::instruction::opcode::STORE => format!(
            "{}.{} {}, {}",
            m::STORE,
            type4_name(i12_type),
            format_gpr(rd),
            format_mem_imm(ra, i12_imm)
        ),
        crate::instruction::opcode::LOAD_CONSTANT => {
            format!(
                "{} {}, {}",
                m::LOAD_CONSTANT,
                format_gpr(rd),
                word & 0x000F_FFFF
            )
        }
        crate::instruction::opcode::LEA => {
            format!(
                "{} {}, {}",
                m::LEA,
                format_gpr(rd),
                format_mem_imm(ra, i12_imm)
            )
        }
        crate::instruction::opcode::VECTOR_LOAD => {
            format!("{} vr{rd}, {}", m::VECTOR_LOAD, format_mem_imm(ra, i12_imm))
        }
        crate::instruction::opcode::VECTOR_LOAD_ALIGNED => {
            format!(
                "{} vr{rd}, {}",
                m::VECTOR_LOAD_ALIGNED,
                format_mem_imm(ra, i12_imm)
            )
        }
        crate::instruction::opcode::VECTOR_STORE => {
            format!(
                "{} vr{rd}, {}",
                m::VECTOR_STORE,
                format_mem_imm(ra, i12_imm)
            )
        }
        crate::instruction::opcode::VECTOR_STORE_ALIGNED => {
            format!(
                "{} vr{rd}, {}",
                m::VECTOR_STORE_ALIGNED,
                format_mem_imm(ra, i12_imm)
            )
        }
        crate::instruction::opcode::VECTOR_LOAD_CONSTANT => {
            format!("{} vr{rd}, {}", m::VECTOR_LOAD_CONSTANT, word & 0x000F_FFFF)
        }
        crate::instruction::opcode::VECTOR_LOAD_MASKED => format!(
            "{}.{} vr{rd}, {}",
            m::VECTOR_LOAD_MASKED,
            type4_name(i12_type),
            format_mem_imm(ra, i12_imm)
        ),
        crate::instruction::opcode::VECTOR_STORE_MASKED => format!(
            "{}.{} vr{rd}, {}",
            m::VECTOR_STORE_MASKED,
            type4_name(i12_type),
            format_mem_imm(ra, i12_imm)
        ),
        crate::instruction::opcode::ATOMIC_LOAD => format!(
            "{}.load.{}.{} {}, [{}]",
            m::ATOMIC,
            atomic_width_name((flags >> 3) & 3),
            atomic_order_name(flags & 7),
            format_gpr(rd),
            format_gpr(ra)
        ),
        crate::instruction::opcode::ATOMIC_STORE => format!(
            "{}.store.{}.{} [{}], {}",
            m::ATOMIC,
            atomic_width_name((flags >> 3) & 3),
            atomic_order_name(flags & 7),
            format_gpr(ra),
            format_gpr(rb)
        ),
        crate::instruction::opcode::ATOMIC_COMPARE_EXCHANGE => format!(
            "{}.cas.{}.{} {}, [{}], {}, {}",
            m::ATOMIC,
            atomic_width_name((flags >> 3) & 3),
            atomic_order_name(flags & 7),
            format_gpr(rd),
            format_gpr(ra),
            format_gpr(rb),
            format_gpr(type4)
        ),
        crate::instruction::opcode::ATOMIC_RMW => {
            let rmw = match flags >> 5 {
                0 => "xchg",
                1 => m::ADD,
                2 => m::SUBTRACT,
                3 => m::AND,
                4 => m::OR,
                _ => m::XOR,
            };
            format!(
                "{}.{rmw}.{}.{} {}, [{}], {}",
                m::ATOMIC,
                atomic_width_name((flags >> 3) & 3),
                atomic_order_name(flags & 7),
                format_gpr(rd),
                format_gpr(ra),
                format_gpr(rb)
            )
        }
        crate::instruction::opcode::ATOMIC_FENCE => {
            format!("{}.fence.{}", m::ATOMIC, atomic_order_name(flags & 7))
        }
        crate::instruction::opcode::FLOAT_ADD..=crate::instruction::opcode::FLOAT_DIVIDE
        | crate::instruction::opcode::FLOAT_COPY_SIGN..=crate::instruction::opcode::FLOAT_MAX => {
            let name = match op {
                crate::instruction::opcode::FLOAT_ADD => m::FLOAT_ADD,
                crate::instruction::opcode::FLOAT_SUBTRACT => m::FLOAT_SUBTRACT,
                crate::instruction::opcode::FLOAT_MULTIPLY => m::FLOAT_MULTIPLY,
                crate::instruction::opcode::FLOAT_DIVIDE => m::FLOAT_DIVIDE,
                crate::instruction::opcode::FLOAT_COPY_SIGN => m::FLOAT_COPY_SIGN,
                crate::instruction::opcode::FLOAT_MIN => m::FLOAT_MIN,
                crate::instruction::opcode::FLOAT_MAX => m::FLOAT_MAX,
                _ => unreachable!(),
            };
            if type4 == 12 {
                format!(
                    "{name}.f32.gpr {}, {}, {}",
                    format_gpr(rd),
                    format_gpr(ra),
                    format_gpr(rb)
                )
            } else {
                format!("{name}.{} vr{rd}, vr{ra}, vr{rb}", type4_name(type4))
            }
        }
        crate::instruction::opcode::FLOAT_FMA | crate::instruction::opcode::VECTOR_FMA => {
            let name = match (op, flags & 3) {
                (crate::instruction::opcode::FLOAT_FMA, 0) => m::FLOAT_MULTIPLY_ADD,
                (crate::instruction::opcode::FLOAT_FMA, 1) => m::FLOAT_MULTIPLY_SUBTRACT,
                (crate::instruction::opcode::FLOAT_FMA, 2) => m::FLOAT_NEGATIVE_MULTIPLY_ADD,
                (crate::instruction::opcode::FLOAT_FMA, _) => m::FLOAT_NEGATIVE_MULTIPLY_SUBTRACT,
                (crate::instruction::opcode::VECTOR_FMA, 0) => m::VECTOR_FLOAT_MULTIPLY_ADD,
                (crate::instruction::opcode::VECTOR_FMA, 1) => m::VECTOR_FLOAT_MULTIPLY_SUBTRACT,
                (crate::instruction::opcode::VECTOR_FMA, 2) => {
                    m::VECTOR_FLOAT_NEGATIVE_MULTIPLY_ADD
                }
                _ => m::VECTOR_FLOAT_NEGATIVE_MULTIPLY_SUBTRACT,
            };
            if op == crate::instruction::opcode::FLOAT_FMA && flags >> 4 == 12 {
                format!(
                    "{name}.f32.gpr {}, {}, {}, {}",
                    format_gpr(rd),
                    format_gpr(ra),
                    format_gpr(rb),
                    format_gpr(type4)
                )
            } else {
                format!(
                    "{name}.{} vr{rd}, vr{ra}, vr{rb}, vr{type4}",
                    type4_name(flags >> 4)
                )
            }
        }
        crate::instruction::opcode::FLOAT_SQRT => {
            if type4 == 12 {
                format!(
                    "{}.f32.gpr {}, {}",
                    m::FLOAT_SQRT,
                    format_gpr(rd),
                    format_gpr(ra)
                )
            } else {
                format!("{}.{} vr{rd}, vr{ra}", m::FLOAT_SQRT, type4_name(type4))
            }
        }
        crate::instruction::opcode::FLOAT_ABS_NEGATE => {
            let name = if flags == 0 {
                m::FLOAT_ABS
            } else {
                m::FLOAT_NEGATE
            };
            if type4 == 12 {
                format!("{name}.f32.gpr {}, {}", format_gpr(rd), format_gpr(ra))
            } else {
                format!("{name}.{} vr{rd}, vr{ra}", type4_name(type4))
            }
        }
        crate::instruction::opcode::FLOAT_ROUND | crate::instruction::opcode::VECTOR_ROUND => {
            let name = if op == crate::instruction::opcode::FLOAT_ROUND {
                m::FLOAT_ROUND
            } else {
                m::VECTOR_FLOAT_ROUND
            };
            if op == crate::instruction::opcode::FLOAT_ROUND && type4 == 12 {
                format!(
                    "{name}.{}.f32.gpr {}, {}",
                    round_mode_name(flags & 3),
                    format_gpr(rd),
                    format_gpr(ra)
                )
            } else {
                format!(
                    "{name}.{}.{} vr{rd}, vr{ra}",
                    round_mode_name(flags & 3),
                    type4_name(type4)
                )
            }
        }
        crate::instruction::opcode::FLOAT_SET_CONDITION => {
            if type4 == 12 {
                format!(
                    "{}.{}.f32.gpr {}, {}, {}",
                    m::FLOAT_SET_CONDITION,
                    fp_cond_name(flags & 0xF),
                    format_gpr(rd),
                    format_gpr(ra),
                    format_gpr(rb)
                )
            } else {
                format!(
                    "{}.{}.{} {}, vr{ra}, vr{rb}",
                    m::FLOAT_SET_CONDITION,
                    fp_cond_name(flags & 0xF),
                    type4_name(type4),
                    format_gpr(rd)
                )
            }
        }
        crate::instruction::opcode::FLOAT_SELECT => {
            if flags >> 4 == 12 {
                format!(
                    "{}.f32.gpr {}, {}, {}, {}",
                    m::FLOAT_SELECT,
                    format_gpr(rd),
                    format_gpr(ra),
                    format_gpr(rb),
                    format_gpr(type4)
                )
            } else {
                format!(
                    "{}.{} vr{rd}, vr{ra}, vr{rb}, {}",
                    m::FLOAT_SELECT,
                    type4_name(flags >> 4),
                    format_gpr(type4)
                )
            }
        }
        crate::instruction::opcode::CONVERT_INT_TO_FLOAT => format!(
            "{}.{}.{} {}, {}",
            m::CONVERT_INT_TO_FLOAT,
            scalar_cvt_int_name(flags),
            type4_name(type4),
            if type4 == 12 {
                format_gpr(rd)
            } else {
                format!("vr{rd}")
            },
            format_gpr(ra)
        ),
        crate::instruction::opcode::CONVERT_FLOAT_TO_INT => format!(
            "{}.{}.{} {}, {}",
            m::CONVERT_FLOAT_TO_INT,
            type4_name(type4),
            scalar_cvt_int_name(flags),
            format_gpr(rd),
            if type4 == 12 {
                format_gpr(ra)
            } else {
                format!("vr{ra}")
            }
        ),
        crate::instruction::opcode::CONVERT_FLOAT_TO_FLOAT => match (type4, flags) {
            (12, 0) => format!(
                "{}.f32.gpr {}, vr{ra}",
                m::CONVERT_FLOAT_TO_FLOAT,
                format_gpr(rd)
            ),
            (9, 1) => format!(
                "{}.gpr.f64 vr{rd}, {}",
                m::CONVERT_FLOAT_TO_FLOAT,
                format_gpr(ra)
            ),
            _ => format!(
                "{}.{} vr{rd}, vr{ra}",
                m::CONVERT_FLOAT_TO_FLOAT,
                type4_name(type4)
            ),
        },
        crate::instruction::opcode::PREFETCH => {
            format!("{} {}", m::PREFETCH, format_mem_imm(ra, i12_imm))
        }
        crate::instruction::opcode::BYTE_SWAP => format!(
            "{}.{} {}, {}",
            m::BYTE_SWAP,
            type4_name(type4),
            format_gpr(rd),
            format_gpr(ra)
        ),
        crate::instruction::opcode::VECTOR_MOVE => format!("{} vr{rd}, vr{ra}", m::VECTOR_MOVE),
        crate::instruction::opcode::VECTOR_ADD..=crate::instruction::opcode::VECTOR_DIVIDE
        | crate::instruction::opcode::VECTOR_MIN
        | crate::instruction::opcode::VECTOR_MAX
        | crate::instruction::opcode::VECTOR_SELECT
        | crate::instruction::opcode::VECTOR_PERMUTE
        | crate::instruction::opcode::VECTOR_AVERAGE => {
            let name = match op {
                crate::instruction::opcode::VECTOR_ADD => m::VECTOR_ADD,
                crate::instruction::opcode::VECTOR_SUBTRACT => m::VECTOR_SUBTRACT,
                crate::instruction::opcode::VECTOR_MULTIPLY => m::VECTOR_MULTIPLY,
                crate::instruction::opcode::VECTOR_DIVIDE => m::VECTOR_FLOAT_DIVIDE,
                crate::instruction::opcode::VECTOR_MIN => m::VECTOR_MIN,
                crate::instruction::opcode::VECTOR_MAX => m::VECTOR_MAX,
                crate::instruction::opcode::VECTOR_SELECT => m::VECTOR_SELECT,
                crate::instruction::opcode::VECTOR_PERMUTE => m::VECTOR_PERMUTE,
                crate::instruction::opcode::VECTOR_AVERAGE => m::VECTOR_AVERAGE,
                _ => unreachable!(),
            };
            format!("{name}.{} vr{rd}, vr{ra}, vr{rb}", type4_name(type4))
        }
        crate::instruction::opcode::VECTOR_SQRT => {
            format!(
                "{}.{} vr{rd}, vr{ra}",
                m::VECTOR_FLOAT_SQRT,
                type4_name(type4)
            )
        }
        crate::instruction::opcode::VECTOR_ABS_NEGATE => {
            let name = if flags == 0 {
                m::VECTOR_ABS
            } else {
                m::VECTOR_NEGATE
            };
            format!("{name}.{} vr{rd}, vr{ra}", type4_name(type4))
        }
        crate::instruction::opcode::VECTOR_BITWISE => match flags {
            0 => format!("{} vr{rd}, vr{ra}, vr{rb}", m::VECTOR_AND),
            1 => format!("{} vr{rd}, vr{ra}, vr{rb}", m::VECTOR_OR),
            2 => format!("{} vr{rd}, vr{ra}, vr{rb}", m::VECTOR_XOR),
            _ => format!("{} vr{rd}, vr{ra}", m::VECTOR_NOT),
        },
        crate::instruction::opcode::VECTOR_SHIFT_GPR
        | crate::instruction::opcode::VECTOR_SHIFT_VECTOR => {
            let kind = if op == crate::instruction::opcode::VECTOR_SHIFT_GPR {
                "gpr"
            } else {
                "vr"
            };
            let dir = match flags {
                0 => "sll",
                1 => "srl",
                _ => "sra",
            };
            let rhs = if op == crate::instruction::opcode::VECTOR_SHIFT_GPR {
                format_gpr(rb)
            } else {
                format!("vr{rb}")
            };
            format!(
                "{}.{kind}.{dir}.{} vr{rd}, vr{ra}, {rhs}",
                m::VECTOR_SHIFT,
                type4_name(type4)
            )
        }
        crate::instruction::opcode::VECTOR_COMPARE => {
            let combine = match (flags >> 4) & 3 {
                1 => m::AND_TYPED,
                2 => m::OR_TYPED,
                3 => m::XOR_TYPED,
                _ => "",
            };
            let cond = if type4 >= 8 {
                fp_cond_name(flags & 0xF)
            } else {
                int_cond_name(flags & 0xF)
            };
            format!(
                "{}.{combine}{cond}.{} vr{rd}, vr{ra}, vr{rb}",
                m::VECTOR_COMPARE,
                type4_name(type4)
            )
        }
        crate::instruction::opcode::VECTOR_TAIL_MASK => format!(
            "{}.{} vr{rd}, {}",
            m::VECTOR_TAIL_MASK,
            type4_name(type4),
            format_gpr(ra)
        ),
        crate::instruction::opcode::VECTOR_MASK_OPERATION => match flags {
            0 => format!(
                "{}.and.{} vr{rd}, vr{ra}, {}",
                m::VECTOR_MASK,
                type4_name(type4),
                format_gpr(rb)
            ),
            1 => format!(
                "{}.or.{} vr{rd}, vr{ra}, {}",
                m::VECTOR_MASK,
                type4_name(type4),
                format_gpr(rb)
            ),
            2 => format!(
                "{}.xor.{} vr{rd}, vr{ra}, {}",
                m::VECTOR_MASK,
                type4_name(type4),
                format_gpr(rb)
            ),
            3 => format!("{} vr{rd}, vr{ra}", m::VECTOR_MASK_NOT),
            _ => format!(
                "{}.from_gpr.{} vr{rd}, {}",
                m::VECTOR_MASK,
                type4_name(type4),
                format_gpr(rb)
            ),
        },
        crate::instruction::opcode::VECTOR_MASK_TEST => {
            let mode = match flags {
                0 => "any",
                1 => "all",
                _ => "to_gpr",
            };
            format!(
                "{}.{mode}.{} {}",
                m::VECTOR_MASK,
                type4_name(type4),
                format_gpr(rd)
            )
        }
        crate::instruction::opcode::VECTOR_BROADCAST => {
            if flags & 0x80 != 0 {
                format!(
                    "{}.{} vr{rd}, vr{ra}[{}]",
                    m::VECTOR_BROADCAST,
                    type4_name(type4),
                    flags & 0x1F
                )
            } else {
                format!(
                    "{}.{} vr{rd}, {}",
                    m::VECTOR_BROADCAST,
                    type4_name(type4),
                    format_gpr(ra)
                )
            }
        }
        crate::instruction::opcode::VECTOR_EXTRACT => {
            let dst = if flags & 0x80 != 0 {
                format!("vr{rd}")
            } else {
                format_gpr(rd)
            };
            format!(
                "{}.{} {dst}, vr{ra}[{}]",
                m::VECTOR_EXTRACT,
                type4_name(type4),
                flags & 0x1F
            )
        }
        crate::instruction::opcode::VECTOR_INSERT => {
            let src = if flags & 0x80 != 0 {
                format!("vr{rb}")
            } else {
                format_gpr(rb)
            };
            format!(
                "{}.{} vr{rd}, vr{ra}, {src}, {}",
                m::VECTOR_INSERT,
                type4_name(type4),
                flags & 0x1F
            )
        }
        crate::instruction::opcode::VECTOR_ZIP | crate::instruction::opcode::VECTOR_UNZIP => {
            let name = if op == crate::instruction::opcode::VECTOR_ZIP {
                m::VECTOR_ZIP
            } else {
                m::VECTOR_UNZIP
            };
            let half = if flags == 0 {
                m::VECTOR_ZIP_LO
            } else {
                m::VECTOR_ZIP_HI
            };
            format!("{name}.{half}.{} vr{rd}, vr{ra}, vr{rb}", type4_name(type4))
        }
        crate::instruction::opcode::VECTOR_REVERSE => {
            format!("{}.{} vr{rd}, vr{ra}", m::VECTOR_REVERSE, type4_name(type4))
        }
        crate::instruction::opcode::VECTOR_SHUFFLE => {
            if flags == 0 {
                format!("{} vr{rd}, vr{ra}, vr{rb}", m::VECTOR_SHUFFLE)
            } else {
                format!("{} vr{rd}, vr{ra}, vr{rb}", m::VECTOR_SHUFFLE_RELAXED)
            }
        }
        crate::instruction::opcode::VECTOR_REDUCE => {
            let rop = match flags {
                0 => m::ADD,
                1 => "min",
                2 => "max",
                3 => m::AND,
                4 => m::OR,
                _ => m::XOR,
            };
            format!(
                "{}.{rop}.{} vr{rd}, vr{ra}",
                m::VECTOR_REDUCE,
                type4_name(type4)
            )
        }
        crate::instruction::opcode::VECTOR_CONVERT_INT_TO_FLOAT
        | crate::instruction::opcode::VECTOR_CONVERT_FLOAT_TO_INT => {
            let name = if op == crate::instruction::opcode::VECTOR_CONVERT_INT_TO_FLOAT {
                m::VECTOR_CONVERT_INT_TO_FLOAT
            } else {
                m::VECTOR_CONVERT_FLOAT_TO_INT
            };
            let sign = if flags == 0 { "s" } else { "u" };
            format!("{name}.{sign}.{} vr{rd}, vr{ra}", type4_name(type4))
        }
        crate::instruction::opcode::VECTOR_WIDEN => {
            let half = if flags == 0 {
                m::VECTOR_ZIP_LO
            } else {
                m::VECTOR_ZIP_HI
            };
            format!(
                "{}.widen.{half}.{} vr{rd}, vr{ra}",
                m::VECTOR_CONVERT,
                type4_name(type4)
            )
        }
        crate::instruction::opcode::VECTOR_EXTENDED_MULTIPLY => {
            let half = if flags == 0 {
                m::VECTOR_ZIP_LO
            } else {
                m::VECTOR_ZIP_HI
            };
            format!(
                "{}.{half}.{} vr{rd}, vr{ra}, vr{rb}",
                m::VECTOR_EXTENDED_MULTIPLY,
                type4_name(type4)
            )
        }
        crate::instruction::opcode::VECTOR_Q15_MULTIPLY => {
            format!("{} vr{rd}, vr{ra}, vr{rb}", m::VECTOR_Q15_MULTIPLY)
        }
        crate::instruction::opcode::VECTOR_DOT2 => {
            format!("{} vr{rd}, vr{ra}, vr{rb}", m::VECTOR_DOT2)
        }
        crate::instruction::opcode::VECTOR_EXTENDED_ADD_PAIR => {
            let (sign, source_type) = match type4 {
                0 => ("s", "i8"),
                1 => ("u", "i8"),
                2 => ("s", "i16"),
                _ => ("u", "i16"),
            };
            format!(
                "{}.{sign}.{source_type} vr{rd}, vr{ra}",
                m::VECTOR_EXTENDED_ADD_PAIR
            )
        }
        crate::instruction::opcode::VECTOR_NARROW => match type4 {
            9 => format!("{}.f64 vr{rd}, vr{ra}, vr{rb}", m::VECTOR_NARROW),
            8 if flags == 0 => format!("{}.f16 vr{rd}, vr{ra}, vr{rb}", m::VECTOR_NARROW),
            8 => format!("{}.bf16 vr{rd}, vr{ra}, vr{rb}", m::VECTOR_NARROW),
            _ => {
                let mode = if flags == 0 { "wrap" } else { "sat" };
                format!(
                    "{}.{mode}.{} vr{rd}, vr{ra}, vr{rb}",
                    m::VECTOR_NARROW,
                    type4_name(type4)
                )
            }
        },
        crate::instruction::opcode::VECTOR_GATHER => {
            let scale = 1u32 << (flags & 3);
            let masked = if flags & 4 != 0 { ".masked" } else { "" };
            let sign = if flags & 8 != 0 { "u" } else { "s" };
            format!(
                "{}.{}.{sign}{masked} vr{rd}, [{} + vr{rb} * {scale}]",
                m::VECTOR_GATHER,
                type4_name(type4),
                format_gpr(ra)
            )
        }
        crate::instruction::opcode::VECTOR_DOT4 => {
            let mode = match flags & 3 {
                0 => "s8s8",
                1 => "u8u8",
                _ => "u8s8",
            };
            let ovf = if flags & 4 != 0 { "sat" } else { "wrap" };
            format!(
                "{}.{mode}.{ovf} vr{rd}, vr{ra}, vr{rb}, vr{type4}",
                m::VECTOR_DOT4
            )
        }
        crate::instruction::opcode::VECTOR_POPCOUNT => {
            format!(
                "{}.{} vr{rd}, vr{ra}",
                m::VECTOR_POPCOUNT,
                type4_name(type4)
            )
        }
        crate::instruction::opcode::LOAD_INDEXED | crate::instruction::opcode::STORE_INDEXED => {
            let name = if op == crate::instruction::opcode::LOAD_INDEXED {
                m::LOAD_INDEXED
            } else {
                m::STORE_INDEXED
            };
            let scale = 1u32 << (flags & 3);
            format!(
                "{name}.{} {}, [{} + {} * {scale}]",
                type4_name(type4),
                format_gpr(rd),
                format_gpr(ra),
                format_gpr(rb)
            )
        }
        crate::instruction::opcode::LEA_GLOBAL => {
            format!(
                "{} {}, {}",
                m::LEA_GLOBAL,
                format_gpr(rd),
                word & 0x000F_FFFF
            )
        }
        crate::instruction::opcode::LEA_FUNCTION => {
            format!(
                "{} {}, f{}",
                m::LEA_FUNCTION,
                format_gpr(rd),
                word & 0x000F_FFFF
            )
        }
        crate::instruction::opcode::TLS_ADDRESS => {
            format!(
                "{} {}, {}",
                m::TLS_ADDRESS,
                format_gpr(rd),
                word & 0x000F_FFFF
            )
        }
        crate::instruction::opcode::ALU_OVERFLOW => {
            let aop = match flags & 3 {
                0 => m::ADD,
                1 => m::SUBTRACT,
                _ => m::MULTIPLY,
            };
            let mode = match (flags >> 2) & 3 {
                0 => "u64",
                1 => "s64",
                2 => "u32",
                _ => "s32",
            };
            format!(
                "{}.{aop}.{mode} {}, {}, {}, {}",
                m::ALU_OVERFLOW,
                format_gpr(rd),
                format_gpr(ra),
                format_gpr(rb),
                format_gpr(type4)
            )
        }
        crate::instruction::opcode::TRAP_CONDITIONAL => format!(
            "{}.{} {}, {}, {}",
            m::TRAP,
            int_cond_name(i12_type),
            format_gpr(rd),
            format_gpr(ra),
            (word >> 4) & 0xFFF
        ),
        crate::instruction::opcode::EXCEPTION_THROW => {
            format!("{} t{}", m::EXCEPTION_THROW, word & 0x000F_FFFF)
        }
        crate::instruction::opcode::EXCEPTION_THROW_REFERENCE => {
            format!("{} {}", m::EXCEPTION_THROW_REFERENCE, format_gpr(ra))
        }
        crate::instruction::opcode::EXCEPTION_DROP => {
            format!("{} {}", m::EXCEPTION_DROP, format_gpr(ra))
        }
        crate::instruction::opcode::PAUSE => m::PAUSE.to_string(),
        _ => format!("; unknown 0x{word:08X}"),
    }
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn read_cstr(strings: &[u8], offset: usize) -> String {
    let rest = &strings[offset..];
    let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
    String::from_utf8_lossy(&rest[..end]).into_owned()
}

fn sign_extend(value: u32, bits: u32) -> i64 {
    ((value << (32 - bits)) as i32 >> (32 - bits)) as i64
}

fn sig_type_name(t: u8) -> &'static str {
    match t {
        0 => "i8",
        1 => "u8",
        2 => "i16",
        3 => "u16",
        4 => "i32",
        5 => "u32",
        6 => "i64",
        7 => "u64",
        8 => "f32",
        9 => "f64",
        0x10 => "ptr",
        0x11 => "v256",
        0x12 => "struct",
        0x13 => "exnref",
        0x14 => m::FLOAT_GPR,
        0x15 => "v128",
        _ => "?",
    }
}

fn type4_name(t: u32) -> &'static str {
    match t {
        0 => "i8",
        1 => "u8",
        2 => "i16",
        3 => "u16",
        4 => "i32",
        5 => "u32",
        6 => "i64",
        7 => "u64",
        8 => "f32",
        9 => "f64",
        0xA => "f16",
        0xB => "bf16",
        12 => m::FLOAT_GPR,
        _ => "?",
    }
}

fn int_cond_name(c: u32) -> &'static str {
    match c {
        0 => "eq",
        1 => "ne",
        2 => "lt.s",
        3 => "ge.s",
        4 => "le.s",
        5 => "gt.s",
        6 => "lt.u",
        7 => "ge.u",
        8 => "le.u",
        _ => "gt.u",
    }
}

fn fp_cond_name(c: u32) -> &'static str {
    match c {
        0 => "eq",
        1 => "ne",
        2 => "lt",
        3 => "ge",
        4 => "le",
        _ => "gt",
    }
}

fn round_mode_name(m: u32) -> &'static str {
    match m {
        0 => "floor",
        1 => "ceil",
        2 => "trunc",
        _ => "roundeven",
    }
}

fn atomic_width_name(w: u32) -> &'static str {
    match w {
        0 => "i8",
        1 => "i16",
        2 => "i32",
        _ => "i64",
    }
}

fn atomic_order_name(o: u32) -> &'static str {
    match o {
        0 => "relaxed",
        1 => "acquire",
        2 => "release",
        3 => "acq_rel",
        _ => "seq_cst",
    }
}

fn scalar_cvt_int_name(flags: u32) -> &'static str {
    match flags {
        0 => "i64",
        1 => "u64",
        2 => "i32",
        3 => "u32",
        4 => "i16",
        5 => "u16",
        6 => "i8",
        _ => "u8",
    }
}
