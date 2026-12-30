use std::collections::BTreeSet;
use std::fmt::Write;

use crate::{
    CAP_AI_ML, CAP_AI_TYPES, CAP_ATOMICS, CAP_EH, CAP_FMA_STRICT, CAP_GPR_TYPES, CAP_TLS, CAP_V128,
    CAP_VGATHER, KbcError, Module,
};

const HEADER_SIZE: usize = 64;
const DIRECTORY_ENTRY_SIZE: usize = 16;
const FUNCTION_RECORD_SIZE: usize = 24;

pub fn disassemble(bytes: &[u8]) -> Result<String, KbcError> {
    // Verify the module before disassembling.
    let _module = Module::parse(bytes)?;

    let required_caps = read_u64(bytes, 8);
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

    // Capabilities
    for (bit, name) in [
        (CAP_ATOMICS, "CAP_ATOMICS"),
        (CAP_FMA_STRICT, "CAP_FMA_STRICT"),
        (CAP_AI_TYPES, "CAP_AI_TYPES"),
        (CAP_TLS, "CAP_TLS"),
        (CAP_EH, "CAP_EH"),
        (CAP_VGATHER, "CAP_VGATHER"),
        (CAP_AI_ML, "CAP_AI_ML"),
        (CAP_GPR_TYPES, "CAP_GPR_TYPES"),
        (CAP_V128, "CAP_V128"),
    ] {
        if required_caps & bit != 0 {
            writeln!(out, ".cap {name}").unwrap();
        }
    }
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
        0x02 => sign_extend(word & 0x00FF_FFFF, 24),
        0x03 | 0x06 => sign_extend((word >> 4) & 0xFFF, 12),
        0x04 | 0x05 => sign_extend(word & 0x000F_FFFF, 20),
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
    let opcode = (word >> 24) as u8;
    if let Some((base_opcode, 16)) = crate::decode_vector_opcode(opcode) {
        let base_word = (word & 0x00FF_FFFF) | (u32::from(base_opcode) << 24);
        let decoded = disassemble_instruction_base(base_word, pc, import_names);
        if let Some((mnemonic, operands)) = decoded.split_once(' ') {
            return format!("{mnemonic}.v128 {operands}");
        }
        return format!("{decoded}.v128");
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
        0x00 => "nop".to_string(),
        0x01 => format!("trap {}", word & 0x000F_FFFF),
        0x02 => format!(
            "jmp L{}",
            (pc as i64 + 1 + sign_extend(word & 0x00FF_FFFF, 24)) as usize
        ),
        0x03 => format!(
            "br.{} {}, {}, L{}",
            int_cond_name(i12_type),
            format_gpr(rd),
            format_gpr(ra),
            (pc as i64 + 1 + i12_imm) as usize
        ),
        0x04 => format!(
            "br.z {}, L{}",
            format_gpr(rd),
            (pc as i64 + 1 + sign_extend(word & 0x000F_FFFF, 20)) as usize
        ),
        0x05 => format!(
            "br.nz {}, L{}",
            format_gpr(rd),
            (pc as i64 + 1 + sign_extend(word & 0x000F_FFFF, 20)) as usize
        ),
        0x06 => {
            let width = if i12_type & 8 == 0 { "f32" } else { "f64" };
            format!(
                "br.f{}.{width} vr{rd}, vr{ra}, L{}",
                fp_cond_name(i12_type & 7),
                (pc as i64 + 1 + i12_imm) as usize
            )
        }
        0x07 => format!("call f{}", word & 0x00FF_FFFF),
        0x08 => {
            if rd == 1 {
                format!("call.ind {}, s{}", format_gpr(ra), word & 0xFFFF)
            } else {
                format!("call.ind {}", format_gpr(ra))
            }
        }
        0x09 => {
            let idx = (word & 0x00FF_FFFF) as usize;
            if let Some(name) = import_names.get(idx) {
                format!("call.ffi {name}")
            } else {
                format!("call.ffi {idx}")
            }
        }
        0x0A => "ret".to_string(),
        0x0B => format!(
            "set.{}{} {}, {}, {}",
            int_cond_name(flags & 0xF),
            if type4 == 4 { ".i32" } else { "" },
            format_gpr(rd),
            format_gpr(ra),
            format_gpr(rb)
        ),
        0x0C => format!(
            "select {}, {}, {}, {}",
            format_gpr(rd),
            format_gpr(ra),
            format_gpr(rb),
            format_gpr(type4)
        ),
        0x0D => format!("br.table {}, {}", format_gpr(rd), word & 0x000F_FFFF),
        0x0E => format!("call.tail f{}", word & 0x00FF_FFFF),
        0x0F => {
            if rd == 1 {
                format!("call.ind.tail {}, s{}", format_gpr(ra), word & 0xFFFF)
            } else {
                format!("call.ind.tail {}", format_gpr(ra))
            }
        }
        0x10 => format!("mov {}, {}", format_gpr(rd), format_gpr(ra)),
        0x11 => format!(
            "addi{} {}, {}, {i12_imm}",
            if i12_type == 4 { ".i32" } else { "" },
            format_gpr(rd),
            format_gpr(ra)
        ),
        0x12..=0x1D | 0x1F..=0x21 | 0x4A | 0x4B => {
            let name = match op {
                0x12 => "add",
                0x13 => "sub",
                0x14 => "mul",
                0x15 => "mulh.s",
                0x16 => "mulh.u",
                0x17 => "div.s",
                0x18 => "div.u",
                0x19 => "rem.s",
                0x1A => "rem.u",
                0x1B => "and",
                0x1C => "or",
                0x1D => "xor",
                0x1F => "shl",
                0x20 => "shr.u",
                0x21 => "shr.s",
                0x4A => "rol",
                0x4B => "ror",
                _ => unreachable!(),
            };
            format!(
                "{name}{} {}, {}, {}",
                if type4 == 4 { ".i32" } else { "" },
                format_gpr(rd),
                format_gpr(ra),
                format_gpr(rb)
            )
        }
        0x1E => format!(
            "not{} {}, {}",
            if type4 == 4 { ".i32" } else { "" },
            format_gpr(rd),
            format_gpr(ra)
        ),
        0x22 => format!(
            "shli{} {}, {}, {}",
            if i12_type == 4 { ".i32" } else { "" },
            format_gpr(rd),
            format_gpr(ra),
            (word >> 4) & 0xFFF
        ),
        0x23 => {
            let name = match i12_type {
                0 => "shri.u",
                1 => "shri.s",
                4 => "shri.u.i32",
                _ => "shri.s.i32",
            };
            format!(
                "{name} {}, {}, {}",
                format_gpr(rd),
                format_gpr(ra),
                (word >> 4) & 0xFFF
            )
        }
        0x24 => {
            let name = match i12_type {
                0 => "andi",
                1 => "ori",
                2 => "xori",
                4 => "andi.i32",
                5 => "ori.i32",
                _ => "xori.i32",
            };
            format!("{name} {}, {}, {i12_imm}", format_gpr(rd), format_gpr(ra))
        }
        0x25 => {
            let name = match flags {
                0 => "clz",
                1 => "ctz",
                _ => "popcnt",
            };
            let name = if type4 == 4 {
                format!("{name}.i32")
            } else {
                name.to_string()
            };
            format!("{name} {}, {}", format_gpr(rd), format_gpr(ra))
        }
        0x7B | 0x7C => format!(
            "{} {}, {}, {}",
            if op == 0x7B { "pext" } else { "pdep" },
            format_gpr(rd),
            format_gpr(ra),
            format_gpr(rb)
        ),
        0x7D => format!(
            "crc32c.{} {}, {}, {}",
            type4_name(type4),
            format_gpr(rd),
            format_gpr(ra),
            format_gpr(rb)
        ),
        0x26 => {
            let name = if flags == 0 { "sext" } else { "zext" };
            format!(
                "{name}.{} {}, {}",
                type4_name(type4),
                format_gpr(rd),
                format_gpr(ra)
            )
        }
        0x27 => {
            if flags == 0 {
                format!(
                    "bitcast.g2v.{} vr{rd}, {}",
                    type4_name(type4),
                    format_gpr(ra)
                )
            } else {
                format!(
                    "bitcast.v2g.{} {}, vr{ra}",
                    type4_name(type4),
                    format_gpr(rd)
                )
            }
        }
        0x28 => format!(
            "ld.{} {}, {}",
            type4_name(i12_type),
            format_gpr(rd),
            format_mem_imm(ra, i12_imm)
        ),
        0x29 => format!(
            "st.{} {}, {}",
            type4_name(i12_type),
            format_gpr(rd),
            format_mem_imm(ra, i12_imm)
        ),
        0x2A => format!("ld.const {}, {}", format_gpr(rd), word & 0x000F_FFFF),
        0x2B => format!("lea {}, {}", format_gpr(rd), format_mem_imm(ra, i12_imm)),
        0x2C => format!("vload vr{rd}, {}", format_mem_imm(ra, i12_imm)),
        0x2D => format!("vload.a vr{rd}, {}", format_mem_imm(ra, i12_imm)),
        0x2E => format!("vstore vr{rd}, {}", format_mem_imm(ra, i12_imm)),
        0x2F => format!("vstore.a vr{rd}, {}", format_mem_imm(ra, i12_imm)),
        0x30 => format!("vload.const vr{rd}, {}", word & 0x000F_FFFF),
        0x31 => format!(
            "vload.masked.{} vr{rd}, {}",
            type4_name(i12_type),
            format_mem_imm(ra, i12_imm)
        ),
        0x32 => format!(
            "vstore.masked.{} vr{rd}, {}",
            type4_name(i12_type),
            format_mem_imm(ra, i12_imm)
        ),
        0x33 => format!(
            "atomic.load.{}.{} {}, [{}]",
            atomic_width_name((flags >> 3) & 3),
            atomic_order_name(flags & 7),
            format_gpr(rd),
            format_gpr(ra)
        ),
        0x34 => format!(
            "atomic.store.{}.{} [{}], {}",
            atomic_width_name((flags >> 3) & 3),
            atomic_order_name(flags & 7),
            format_gpr(ra),
            format_gpr(rb)
        ),
        0x35 => format!(
            "atomic.cas.{}.{} {}, [{}], {}, {}",
            atomic_width_name((flags >> 3) & 3),
            atomic_order_name(flags & 7),
            format_gpr(rd),
            format_gpr(ra),
            format_gpr(rb),
            format_gpr(type4)
        ),
        0x36 => {
            let rmw = match flags >> 5 {
                0 => "xchg",
                1 => "add",
                2 => "sub",
                3 => "and",
                4 => "or",
                _ => "xor",
            };
            format!(
                "atomic.{rmw}.{}.{} {}, [{}], {}",
                atomic_width_name((flags >> 3) & 3),
                atomic_order_name(flags & 7),
                format_gpr(rd),
                format_gpr(ra),
                format_gpr(rb)
            )
        }
        0x37 => format!("atomic.fence.{}", atomic_order_name(flags & 7)),
        0x38..=0x3B | 0x3F..=0x41 => {
            let name = match op {
                0x38 => "fadd",
                0x39 => "fsub",
                0x3A => "fmul",
                0x3B => "fdiv",
                0x3F => "fcopysign",
                0x40 => "fmin",
                0x41 => "fmax",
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
        0x3C | 0x51 => {
            let prefix = if op == 0x3C { "" } else { "v" };
            let name = match flags & 3 {
                0 => "fmadd",
                1 => "fmsub",
                2 => "fnmadd",
                _ => "fnmsub",
            };
            if op == 0x3C && flags >> 4 == 12 {
                format!(
                    "{prefix}{name}.f32.gpr {}, {}, {}, {}",
                    format_gpr(rd),
                    format_gpr(ra),
                    format_gpr(rb),
                    format_gpr(type4)
                )
            } else {
                format!(
                    "{prefix}{name}.{} vr{rd}, vr{ra}, vr{rb}, vr{type4}",
                    type4_name(flags >> 4)
                )
            }
        }
        0x3D => {
            if type4 == 12 {
                format!("fsqrt.f32.gpr {}, {}", format_gpr(rd), format_gpr(ra))
            } else {
                format!("fsqrt.{} vr{rd}, vr{ra}", type4_name(type4))
            }
        }
        0x3E => {
            let name = if flags == 0 { "fabs" } else { "fneg" };
            if type4 == 12 {
                format!("{name}.f32.gpr {}, {}", format_gpr(rd), format_gpr(ra))
            } else {
                format!("{name}.{} vr{rd}, vr{ra}", type4_name(type4))
            }
        }
        0x42 | 0x57 => {
            let name = if op == 0x42 { "fround" } else { "vfround" };
            if op == 0x42 && type4 == 12 {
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
        0x43 => {
            if type4 == 12 {
                format!(
                    "fset.{}.f32.gpr {}, {}, {}",
                    fp_cond_name(flags & 0xF),
                    format_gpr(rd),
                    format_gpr(ra),
                    format_gpr(rb)
                )
            } else {
                format!(
                    "fset.{}.{} {}, vr{ra}, vr{rb}",
                    fp_cond_name(flags & 0xF),
                    type4_name(type4),
                    format_gpr(rd)
                )
            }
        }
        0x44 => {
            if flags >> 4 == 12 {
                format!(
                    "fselect.f32.gpr {}, {}, {}, {}",
                    format_gpr(rd),
                    format_gpr(ra),
                    format_gpr(rb),
                    format_gpr(type4)
                )
            } else {
                format!(
                    "fselect.{} vr{rd}, vr{ra}, vr{rb}, {}",
                    type4_name(flags >> 4),
                    format_gpr(type4)
                )
            }
        }
        0x45 => format!(
            "cvt.i2f.{}.{} {}, {}",
            scalar_cvt_int_name(flags),
            type4_name(type4),
            if type4 == 12 {
                format_gpr(rd)
            } else {
                format!("vr{rd}")
            },
            format_gpr(ra)
        ),
        0x46 => format!(
            "cvt.f2i.sat.{}.{} {}, {}",
            type4_name(type4),
            scalar_cvt_int_name(flags),
            format_gpr(rd),
            if type4 == 12 {
                format_gpr(ra)
            } else {
                format!("vr{ra}")
            }
        ),
        0x47 => match (type4, flags) {
            (12, 0) => format!("cvt.f2f.f32.gpr {}, vr{ra}", format_gpr(rd)),
            (9, 1) => format!("cvt.f2f.gpr.f64 vr{rd}, {}", format_gpr(ra)),
            _ => format!("cvt.f2f.{} vr{rd}, vr{ra}", type4_name(type4)),
        },
        0x48 => format!("prefetch {}", format_mem_imm(ra, i12_imm)),
        0x49 => format!(
            "bswap.{} {}, {}",
            type4_name(type4),
            format_gpr(rd),
            format_gpr(ra)
        ),
        0x4C => format!("vmov vr{rd}, vr{ra}"),
        0x4D..=0x50 | 0x55 | 0x56 | 0x5E | 0x65 | 0x6C => {
            let name = match op {
                0x4D => "vadd",
                0x4E => "vsub",
                0x4F => "vmul",
                0x50 => "vfdiv",
                0x55 => "vmin",
                0x56 => "vmax",
                0x5E => "vselect",
                0x65 => "vpermute",
                0x6C => "vavg",
                _ => unreachable!(),
            };
            format!("{name}.{} vr{rd}, vr{ra}, vr{rb}", type4_name(type4))
        }
        0x52 => format!("vfsqrt.{} vr{rd}, vr{ra}", type4_name(type4)),
        0x53 => {
            let name = if flags == 0 { "vabs" } else { "vneg" };
            format!("{name}.{} vr{rd}, vr{ra}", type4_name(type4))
        }
        0x54 => match flags {
            0 => format!("vand vr{rd}, vr{ra}, vr{rb}"),
            1 => format!("vor vr{rd}, vr{ra}, vr{rb}"),
            2 => format!("vxor vr{rd}, vr{ra}, vr{rb}"),
            _ => format!("vnot vr{rd}, vr{ra}"),
        },
        0x58 | 0x59 => {
            let kind = if op == 0x58 { "gpr" } else { "vr" };
            let dir = match flags {
                0 => "sll",
                1 => "srl",
                _ => "sra",
            };
            let rhs = if op == 0x58 {
                format_gpr(rb)
            } else {
                format!("vr{rb}")
            };
            format!(
                "vshift.{kind}.{dir}.{} vr{rd}, vr{ra}, {rhs}",
                type4_name(type4)
            )
        }
        0x5A => {
            let combine = match (flags >> 4) & 3 {
                1 => "and.",
                2 => "or.",
                3 => "xor.",
                _ => "",
            };
            let cond = if type4 >= 8 {
                fp_cond_name(flags & 0xF)
            } else {
                int_cond_name(flags & 0xF)
            };
            format!(
                "vcmp.{combine}{cond}.{} vr{rd}, vr{ra}, vr{rb}",
                type4_name(type4)
            )
        }
        0x5B => format!(
            "vtail.mask.{} vr{rd}, {}",
            type4_name(type4),
            format_gpr(ra)
        ),
        0x5C => match flags {
            0 => format!(
                "vmask.and.{} vr{rd}, vr{ra}, {}",
                type4_name(type4),
                format_gpr(rb)
            ),
            1 => format!(
                "vmask.or.{} vr{rd}, vr{ra}, {}",
                type4_name(type4),
                format_gpr(rb)
            ),
            2 => format!(
                "vmask.xor.{} vr{rd}, vr{ra}, {}",
                type4_name(type4),
                format_gpr(rb)
            ),
            3 => format!("vmask.not vr{rd}, vr{ra}"),
            _ => format!(
                "vmask.from_gpr.{} vr{rd}, {}",
                type4_name(type4),
                format_gpr(rb)
            ),
        },
        0x5D => {
            let mode = match flags {
                0 => "any",
                1 => "all",
                _ => "to_gpr",
            };
            format!("vmask.{mode}.{} {}", type4_name(type4), format_gpr(rd))
        }
        0x5F => {
            if flags & 0x80 != 0 {
                format!(
                    "vbroadcast.{} vr{rd}, vr{ra}[{}]",
                    type4_name(type4),
                    flags & 0x1F
                )
            } else {
                format!(
                    "vbroadcast.{} vr{rd}, {}",
                    type4_name(type4),
                    format_gpr(ra)
                )
            }
        }
        0x60 => {
            let dst = if flags & 0x80 != 0 {
                format!("vr{rd}")
            } else {
                format_gpr(rd)
            };
            format!(
                "vextract.{} {dst}, vr{ra}[{}]",
                type4_name(type4),
                flags & 0x1F
            )
        }
        0x61 => {
            let src = if flags & 0x80 != 0 {
                format!("vr{rb}")
            } else {
                format_gpr(rb)
            };
            format!(
                "vinsert.{} vr{rd}, vr{ra}, {src}, {}",
                type4_name(type4),
                flags & 0x1F
            )
        }
        0x62 | 0x63 => {
            let name = if op == 0x62 { "vzip" } else { "vunzip" };
            let half = if flags == 0 { "lo" } else { "hi" };
            format!("{name}.{half}.{} vr{rd}, vr{ra}, vr{rb}", type4_name(type4))
        }
        0x64 => format!("vreverse.{} vr{rd}, vr{ra}", type4_name(type4)),
        0x66 => {
            if flags == 0 {
                format!("vshuffle128.b vr{rd}, vr{ra}, vr{rb}")
            } else {
                format!("vshuffle128.b.relaxed vr{rd}, vr{ra}, vr{rb}")
            }
        }
        0x67 => {
            let rop = match flags {
                0 => "add",
                1 => "min",
                2 => "max",
                3 => "and",
                4 => "or",
                _ => "xor",
            };
            format!("vreduce.{rop}.{} vr{rd}, vr{ra}", type4_name(type4))
        }
        0x68 | 0x69 => {
            let name = if op == 0x68 {
                "vcvt.i2f"
            } else {
                "vcvt.f2i.sat"
            };
            let sign = if flags == 0 { "s" } else { "u" };
            format!("{name}.{sign}.{} vr{rd}, vr{ra}", type4_name(type4))
        }
        0x6A => {
            let half = if flags == 0 { "lo" } else { "hi" };
            format!("vcvt.widen.{half}.{} vr{rd}, vr{ra}", type4_name(type4))
        }
        0x6B => match type4 {
            9 => format!("vcvt.narrow.f64 vr{rd}, vr{ra}, vr{rb}"),
            8 if flags == 0 => format!("vcvt.narrow.f16 vr{rd}, vr{ra}, vr{rb}"),
            8 => format!("vcvt.narrow.bf16 vr{rd}, vr{ra}, vr{rb}"),
            _ => {
                let mode = if flags == 0 { "wrap" } else { "sat" };
                format!(
                    "vcvt.narrow.{mode}.{} vr{rd}, vr{ra}, vr{rb}",
                    type4_name(type4)
                )
            }
        },
        0x6D => {
            let scale = 1u32 << (flags & 3);
            let masked = if flags & 4 != 0 { ".masked" } else { "" };
            let sign = if flags & 8 != 0 { "u" } else { "s" };
            format!(
                "vgather.{}.{sign}{masked} vr{rd}, [{} + vr{rb} * {scale}]",
                type4_name(type4),
                format_gpr(ra)
            )
        }
        0x6E => {
            let mode = match flags & 3 {
                0 => "s8s8",
                1 => "u8u8",
                _ => "u8s8",
            };
            let ovf = if flags & 4 != 0 { "sat" } else { "wrap" };
            format!("vdot4.{mode}.{ovf} vr{rd}, vr{ra}, vr{rb}, vr{type4}")
        }
        0x6F => format!("vpopcnt.{} vr{rd}, vr{ra}", type4_name(type4)),
        0x70 | 0x71 => {
            let name = if op == 0x70 { "ld.idx" } else { "st.idx" };
            let scale = 1u32 << (flags & 3);
            format!(
                "{name}.{} {}, [{} + {} * {scale}]",
                type4_name(type4),
                format_gpr(rd),
                format_gpr(ra),
                format_gpr(rb)
            )
        }
        0x72 => format!("lea.global {}, {}", format_gpr(rd), word & 0x000F_FFFF),
        0x73 => format!("lea.func {}, f{}", format_gpr(rd), word & 0x000F_FFFF),
        0x74 => format!("tls.addr {}, {}", format_gpr(rd), word & 0x000F_FFFF),
        0x75 => {
            let aop = match flags & 3 {
                0 => "add",
                1 => "sub",
                _ => "mul",
            };
            let mode = match (flags >> 2) & 3 {
                0 => "u64",
                1 => "s64",
                2 => "u32",
                _ => "s32",
            };
            format!(
                "alu.ovf.{aop}.{mode} {}, {}, {}, {}",
                format_gpr(rd),
                format_gpr(ra),
                format_gpr(rb),
                format_gpr(type4)
            )
        }
        0x76 => format!(
            "trap.{} {}, {}, {}",
            int_cond_name(i12_type),
            format_gpr(rd),
            format_gpr(ra),
            (word >> 4) & 0xFFF
        ),
        0x77 => format!("eh.throw t{}", word & 0x000F_FFFF),
        0x78 => format!("eh.throw.ref {}", format_gpr(ra)),
        0x79 => format!("eh.drop {}", format_gpr(ra)),
        0x7A => "pause".to_string(),
        _ => format!("; unknown 0x{word:08X}"),
    }
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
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
        0x14 => "f32.gpr",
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
        12 => "f32.gpr",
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
