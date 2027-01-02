use std::collections::HashMap;

use crate::instruction::mnemonic as m;
use crate::{KbcError, VerifiedModule};

const HEADER_SIZE: usize = 64;
const DIRECTORY_ENTRY_SIZE: usize = 16;
const FUNCTION_RECORD_SIZE: usize = 24;
const I32_SELECTOR: u32 = 4;
const GPR_F32_SELECTOR: u32 = 12;

#[derive(Debug, Clone)]
struct SigDef {
    name: Option<String>,
    cc: u8,
    args: Vec<u8>,
    rets: Vec<u8>,
}

#[derive(Debug, Clone)]
struct ImportDef {
    name: String,
    sig_ref: String,
}

#[derive(Debug, Clone)]
struct ExportDef {
    name: String,
    func_ref: String,
}

#[derive(Debug, Clone)]
struct TagDef {
    alias: Option<String>,
    sig_ref: String,
    imported: bool,
    string_name: Option<String>,
}

#[derive(Debug, Clone)]
struct RelocDef {
    target_section: u32,
    target_offset: u32,
    kind: u32,
    source_ref: String,
}

#[derive(Debug, Clone)]
struct EhClauseDef {
    kind: u32,
    tag_ref: Option<String>,
    target_ref: String,
}

#[derive(Debug, Clone)]
struct EhRegionDef {
    func_index: usize,
    start_ref: String,
    end_ref: String,
    parent_index: u32,
    clauses: Vec<EhClauseDef>,
}

#[derive(Debug, Clone)]
struct FuncDef {
    name: String,
    sig_ref: String,
    frame_bytes: u32,
    callee_saved_mask: u32,
    flags: u32,
    labels: HashMap<String, usize>,
    lines: Vec<(usize, String)>,
}

struct PendingBrTable {
    rodata_offset: usize,
    func_index: usize,
    default_label: String,
    targets: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DataSection {
    Rodata,
    Data,
    Tdata,
}

fn err(line: usize, msg: impl Into<String>) -> KbcError {
    if line == 0 {
        KbcError(msg.into())
    } else {
        KbcError(format!("line {line}: {}", msg.into()))
    }
}

pub fn assemble(source: &str) -> Result<Vec<u8>, KbcError> {
    let mut entry_ref: Option<String> = None;
    let mut checksum_enabled = false;

    let mut rodata = Vec::<u8>::new();
    let mut data = Vec::<u8>::new();
    let mut tdata = Vec::<u8>::new();
    let mut bss_size = 0usize;
    let mut tbss_size = 0usize;

    let mut rodata_labels = HashMap::<String, usize>::new();
    let mut data_labels = HashMap::<String, usize>::new();
    let mut tdata_labels = HashMap::<String, usize>::new();
    let mut pending_brtables = Vec::<PendingBrTable>::new();

    let mut sigs = Vec::<SigDef>::new();
    let mut sig_names = HashMap::<String, usize>::new();
    let mut imports = Vec::<ImportDef>::new();
    let mut import_names = HashMap::<String, usize>::new();
    let mut exports = Vec::<ExportDef>::new();
    let mut tags = Vec::<TagDef>::new();
    let mut tag_names = HashMap::<String, usize>::new();
    let mut relocs = Vec::<RelocDef>::new();
    let mut funcs = Vec::<FuncDef>::new();
    let mut func_names = HashMap::<String, usize>::new();
    let mut eh_regions = Vec::<EhRegionDef>::new();

    let mut current_data: Option<DataSection> = None;
    let mut current_func: Option<FuncDef> = None;

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }

        if let Some(func) = current_func.as_mut() {
            if line == ".end" {
                let finished = current_func.take().unwrap();
                let func_index = funcs.len();
                if func_names
                    .insert(finished.name.clone(), func_index)
                    .is_some()
                {
                    return Err(err(
                        line_no,
                        format!("duplicate function {}", finished.name),
                    ));
                }
                funcs.push(finished);
                continue;
            }
            if let Some(rest) = line.strip_prefix(".eh_region") {
                let func_index = funcs.len();
                eh_regions.push(parse_eh_region(rest.trim(), func_index, line_no)?);
                continue;
            }
            if let Some(rest) = line.strip_prefix(".brtable") {
                let parts = split_operands(rest.trim());
                if parts.len() < 2 {
                    return Err(err(
                        line_no,
                        ".brtable requires <label>, <default> [, targets...]",
                    ));
                }
                let table_label = parts[0].to_string();
                let default_label = parts[1].to_string();
                let targets = parts[2..]
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect::<Vec<_>>();
                align_vec(&mut rodata, 4);
                let rodata_offset = rodata.len();
                if rodata_labels
                    .insert(table_label.clone(), rodata_offset)
                    .is_some()
                {
                    return Err(err(
                        line_no,
                        format!("duplicate .rodata label {table_label}"),
                    ));
                }
                let entry_count = targets.len() as u32;
                rodata.extend_from_slice(&entry_count.to_le_bytes());
                rodata.resize(rodata.len() + 4 * (1 + targets.len()), 0);
                pending_brtables.push(PendingBrTable {
                    rodata_offset,
                    func_index: funcs.len(),
                    default_label,
                    targets,
                });
                continue;
            }
            if let Some(label_part) = line.strip_suffix(':') {
                let label = label_part.trim();
                if label.is_empty() || label.contains(char::is_whitespace) {
                    return Err(err(line_no, "invalid label"));
                }
                if func
                    .labels
                    .insert(label.to_string(), func.lines.len())
                    .is_some()
                {
                    return Err(err(line_no, format!("duplicate label {label}")));
                }
                continue;
            }
            // Handle `label: instruction` on a single line.
            if let Some((before, after)) = line.split_once(':')
                && !before.trim().is_empty()
                && !before.trim().contains(char::is_whitespace)
                && !before.trim().starts_with('.')
            {
                let label = before.trim();
                if func
                    .labels
                    .insert(label.to_string(), func.lines.len())
                    .is_some()
                {
                    return Err(err(line_no, format!("duplicate label {label}")));
                }
                let after = after.trim();
                if !after.is_empty() {
                    func.lines.push((line_no, after.to_string()));
                }
                continue;
            }
            func.lines.push((line_no, line.to_string()));
            continue;
        }

        if line == ".rodata" {
            current_data = Some(DataSection::Rodata);
            continue;
        }
        if line == ".data" {
            current_data = Some(DataSection::Data);
            continue;
        }
        if line == ".tdata" {
            current_data = Some(DataSection::Tdata);
            continue;
        }
        if line == ".end" {
            current_data = None;
            continue;
        }

        if let Some(sec) = current_data
            && is_data_item(line)
        {
            let (buf, labels) = match sec {
                DataSection::Rodata => (&mut rodata, &mut rodata_labels),
                DataSection::Data => (&mut data, &mut data_labels),
                DataSection::Tdata => (&mut tdata, &mut tdata_labels),
            };
            parse_data_item(line, buf, labels, line_no)?;
            continue;
        }
        current_data = None;

        if let Some(rest) = line.strip_prefix(".checksum") {
            let val = rest.trim();
            checksum_enabled = val.is_empty() || val == "crc32c" || val == "true";
        } else if let Some(rest) = line.strip_prefix(".entry") {
            entry_ref = Some(rest.trim().to_string());
        } else if let Some(rest) = line.strip_prefix(".bss") {
            bss_size = parse_usize(rest.trim(), line_no)?;
        } else if let Some(rest) = line.strip_prefix(".tbss") {
            tbss_size = parse_usize(rest.trim(), line_no)?;
        } else if let Some(rest) = line.strip_prefix(".sig") {
            let sig = parse_sig_directive(rest.trim(), line_no)?;
            let idx = sigs.len();
            if let Some(name) = &sig.name
                && sig_names.insert(name.clone(), idx).is_some()
            {
                return Err(err(line_no, format!("duplicate signature {name}")));
            }
            sigs.push(sig);
        } else if let Some(rest) = line.strip_prefix(".import") {
            let parts = rest.split_whitespace().collect::<Vec<_>>();
            if parts.len() != 2 {
                return Err(err(line_no, ".import requires <name> <sig>"));
            }
            let name = unquote(parts[0]);
            let idx = imports.len();
            import_names.insert(name.clone(), idx);
            imports.push(ImportDef {
                name,
                sig_ref: parts[1].to_string(),
            });
        } else if let Some(rest) = line.strip_prefix(".export") {
            let parts = rest.split_whitespace().collect::<Vec<_>>();
            if parts.len() != 2 {
                return Err(err(line_no, ".export requires <name> <func>"));
            }
            exports.push(ExportDef {
                name: unquote(parts[0]),
                func_ref: parts[1].to_string(),
            });
        } else if let Some(rest) = line.strip_prefix(".tag") {
            let tag = parse_tag_directive(rest.trim(), line_no)?;
            let idx = tags.len();
            if let Some(alias) = &tag.alias
                && tag_names.insert(alias.clone(), idx).is_some()
            {
                return Err(err(line_no, format!("duplicate tag {alias}")));
            }
            tags.push(tag);
        } else if let Some(rest) = line.strip_prefix(".reloc") {
            relocs.push(parse_reloc_directive(rest.trim(), line_no)?);
        } else if let Some(rest) = line.strip_prefix(".func") {
            current_func = Some(parse_func_header(rest.trim(), line_no)?);
        } else {
            return Err(err(
                line_no,
                format!("unexpected directive or statement: {line}"),
            ));
        }
    }

    if current_func.is_some() {
        return Err(err(0, "unterminated .func block (missing .end)"));
    }
    if funcs.is_empty() {
        return Err(err(0, "module must define at least one .func"));
    }
    if sigs.is_empty() {
        return Err(err(0, "module must define at least one .sig"));
    }

    // Resolve pending branch tables now that all function labels are known.
    for table in &pending_brtables {
        let func = &funcs[table.func_index];
        let default_pc = resolve_label_or_usize(&table.default_label, &func.labels, 0)? as u32;
        let base = table.rodata_offset + 4;
        rodata[base..base + 4].copy_from_slice(&default_pc.to_le_bytes());
        for (i, target) in table.targets.iter().enumerate() {
            let pc = resolve_label_or_usize(target, &func.labels, 0)? as u32;
            let pos = base + 4 + i * 4;
            rodata[pos..pos + 4].copy_from_slice(&pc.to_le_bytes());
        }
    }

    // Build .sigs section.
    let mut sigs_bytes = Vec::new();
    for sig in &sigs {
        sigs_bytes.push(sig.cc);
        sigs_bytes.push(0);
        sigs_bytes.push(
            u8::try_from(sig.args.len()).map_err(|_| err(0, "too many signature arguments"))?,
        );
        sigs_bytes
            .push(u8::try_from(sig.rets.len()).map_err(|_| err(0, "too many signature returns"))?);
        sigs_bytes.extend_from_slice(&sig.args);
        sigs_bytes.extend_from_slice(&sig.rets);
        align_vec(&mut sigs_bytes, 4);
    }

    // String pool (.strings).
    let mut strings_bytes = Vec::<u8>::new();
    let mut intern_string = |s: &str| -> u32 {
        let offset = strings_bytes.len() as u32;
        strings_bytes.extend_from_slice(s.as_bytes());
        strings_bytes.push(0);
        offset
    };

    // Build .imports section.
    let mut imports_bytes = Vec::new();
    for imp in &imports {
        let name_off = intern_string(&imp.name);
        let sig_idx = resolve_named_or_index(&imp.sig_ref, &sig_names, sigs.len(), 0)? as u32;
        imports_bytes.extend_from_slice(&name_off.to_le_bytes());
        imports_bytes.extend_from_slice(&sig_idx.to_le_bytes());
    }

    // Build .exports section.
    let mut exports_bytes = Vec::new();
    for exp in &exports {
        let name_off = intern_string(&exp.name);
        let func_idx = resolve_named_or_index(&exp.func_ref, &func_names, funcs.len(), 0)? as u32;
        exports_bytes.extend_from_slice(&name_off.to_le_bytes());
        exports_bytes.extend_from_slice(&func_idx.to_le_bytes());
    }

    // Build .tags section.
    let mut tags_bytes = Vec::new();
    for tag in &tags {
        let sig_idx = resolve_named_or_index(&tag.sig_ref, &sig_names, sigs.len(), 0)? as u32;
        let attr = u32::from(tag.imported);
        let name_off = match &tag.string_name {
            Some(s) => intern_string(s),
            None => u32::MAX,
        };
        tags_bytes.extend_from_slice(&sig_idx.to_le_bytes());
        tags_bytes.extend_from_slice(&attr.to_le_bytes());
        tags_bytes.extend_from_slice(&name_off.to_le_bytes());
    }

    // Build .reloc section.
    let mut relocs_bytes = Vec::new();
    for reloc in &relocs {
        let source_ref = match reloc.kind {
            0 => resolve_label_or_usize(&reloc.source_ref, &data_labels, 0)? as u32,
            1 => parse_usize(&reloc.source_ref, 0)? as u32,
            2 => resolve_label_or_usize(&reloc.source_ref, &rodata_labels, 0)? as u32,
            3 => resolve_named_or_index(&reloc.source_ref, &func_names, funcs.len(), 0)? as u32,
            _ => return Err(err(0, "invalid relocation kind")),
        };
        relocs_bytes.extend_from_slice(&reloc.target_section.to_le_bytes());
        relocs_bytes.extend_from_slice(&reloc.target_offset.to_le_bytes());
        relocs_bytes.extend_from_slice(&reloc.kind.to_le_bytes());
        relocs_bytes.extend_from_slice(&source_ref.to_le_bytes());
    }

    // Assemble .funcs and .code sections.
    let mut funcs_bytes = Vec::with_capacity(funcs.len() * FUNCTION_RECORD_SIZE);
    let mut code_bytes = Vec::new();
    let mut code_word_cursor = 0u32;

    let ctx = AsmContext {
        rodata_labels: &rodata_labels,
        data_labels: &data_labels,
        tdata_labels: &tdata_labels,
        func_names: &func_names,
        sig_names: &sig_names,
        import_names: &import_names,
        tag_names: &tag_names,
        func_count: funcs.len(),
        sig_count: sigs.len(),
        import_count: imports.len(),
        tag_count: tags.len(),
    };

    for func in &funcs {
        let sig_idx = resolve_named_or_index(&func.sig_ref, &sig_names, sigs.len(), 0)? as u32;
        let insn_count = func.lines.len() as u32;
        funcs_bytes.extend_from_slice(&code_word_cursor.to_le_bytes());
        funcs_bytes.extend_from_slice(&insn_count.to_le_bytes());
        funcs_bytes.extend_from_slice(&sig_idx.to_le_bytes());
        funcs_bytes.extend_from_slice(&func.frame_bytes.to_le_bytes());
        funcs_bytes.extend_from_slice(&func.callee_saved_mask.to_le_bytes());
        funcs_bytes.extend_from_slice(&func.flags.to_le_bytes());
        code_word_cursor += insn_count;

        for (pc, (line_no, insn_text)) in func.lines.iter().enumerate() {
            let word = assemble_instruction(insn_text, pc, &func.labels, &ctx, *line_no)?;
            code_bytes.extend_from_slice(&word.to_le_bytes());
        }
    }

    // Build .eh section.
    let mut eh_bytes = Vec::new();
    if !eh_regions.is_empty() {
        let mut clauses_flat = Vec::<(u32, u32, u32)>::new();
        let mut region_records = Vec::<[u32; 6]>::new();
        for region in &eh_regions {
            let func = &funcs[region.func_index];
            let start_word = resolve_label_or_usize(&region.start_ref, &func.labels, 0)? as u32;
            let end_word = if region.end_ref == "$end" {
                func.lines.len() as u32
            } else {
                resolve_label_or_usize(&region.end_ref, &func.labels, 0)? as u32
            };
            let clause_start = clauses_flat.len() as u32;
            for clause in &region.clauses {
                let tag_idx = match &clause.tag_ref {
                    Some(t) => resolve_named_or_index(t, &tag_names, tags.len(), 0)? as u32,
                    None => u32::MAX,
                };
                let target_word =
                    resolve_label_or_usize(&clause.target_ref, &func.labels, 0)? as u32;
                clauses_flat.push((clause.kind, tag_idx, target_word));
            }
            region_records.push([
                region.func_index as u32,
                start_word,
                end_word,
                region.parent_index,
                clause_start,
                region.clauses.len() as u32,
            ]);
        }
        eh_bytes.extend_from_slice(&(region_records.len() as u32).to_le_bytes());
        eh_bytes.extend_from_slice(&(clauses_flat.len() as u32).to_le_bytes());
        for rec in &region_records {
            for word in rec {
                eh_bytes.extend_from_slice(&word.to_le_bytes());
            }
        }
        for (kind, tag_idx, target_word) in &clauses_flat {
            eh_bytes.extend_from_slice(&kind.to_le_bytes());
            eh_bytes.extend_from_slice(&tag_idx.to_le_bytes());
            eh_bytes.extend_from_slice(&target_word.to_le_bytes());
        }
    }

    let entry_func = match entry_ref.as_deref() {
        None => 0u32,
        Some("none") | Some("0xFFFFFFFF") | Some("0xffffffff") => u32::MAX,
        Some(name) => resolve_named_or_index(name, &func_names, funcs.len(), 0)? as u32,
    };

    // Assemble binary container in canonical hot/cold section order.
    let mut section_list: Vec<(u32, &[u8], usize, usize)> = Vec::new();
    if !rodata.is_empty() {
        section_list.push((1, &rodata, 32, rodata.len()));
    }
    if !data.is_empty() {
        section_list.push((2, &data, 32, data.len()));
    }
    if bss_size != 0 {
        section_list.push((3, &[], 32, bss_size));
    }
    if !tdata.is_empty() {
        section_list.push((12, &tdata, 32, tdata.len()));
    }
    if tbss_size != 0 {
        section_list.push((13, &[], 32, tbss_size));
    }
    if !relocs_bytes.is_empty() {
        section_list.push((4, &relocs_bytes, 4, relocs_bytes.len()));
    }
    section_list.push((5, &sigs_bytes, 4, sigs_bytes.len()));
    if !imports_bytes.is_empty() {
        section_list.push((6, &imports_bytes, 4, imports_bytes.len()));
    }
    if !exports_bytes.is_empty() {
        section_list.push((7, &exports_bytes, 4, exports_bytes.len()));
    }
    section_list.push((8, &funcs_bytes, 8, funcs_bytes.len()));
    section_list.push((9, &code_bytes, 4, code_bytes.len()));
    if !tags_bytes.is_empty() {
        section_list.push((14, &tags_bytes, 4, tags_bytes.len()));
    }
    if !eh_bytes.is_empty() {
        section_list.push((15, &eh_bytes, 4, eh_bytes.len()));
    }
    if !strings_bytes.is_empty() {
        section_list.push((10, &strings_bytes, 1, strings_bytes.len()));
    }

    let mut offsets = Vec::with_capacity(section_list.len());
    let mut file_size = HEADER_SIZE + section_list.len() * DIRECTORY_ENTRY_SIZE;
    for &(kind, bytes_slice, align, _) in &section_list {
        if kind == 3 || kind == 13 {
            offsets.push(0);
            continue;
        }
        file_size = (file_size + align - 1) & !(align - 1);
        offsets.push(file_size);
        file_size += bytes_slice.len();
    }

    let mut out = vec![0u8; file_size];
    out[0..4].copy_from_slice(b"KBC\0");
    out[4..6].copy_from_slice(&1u16.to_le_bytes());
    out[6..8].copy_from_slice(&0u16.to_le_bytes());
    out[24..28].copy_from_slice(&(section_list.len() as u32).to_le_bytes());
    out[28..32].copy_from_slice(&entry_func.to_le_bytes());
    out[32..36].copy_from_slice(&(file_size as u32).to_le_bytes());

    for (index, &(kind, slice, _, size)) in section_list.iter().enumerate() {
        let entry = HEADER_SIZE + index * DIRECTORY_ENTRY_SIZE;
        out[entry..entry + 4].copy_from_slice(&kind.to_le_bytes());
        out[entry + 8..entry + 12].copy_from_slice(&(offsets[index] as u32).to_le_bytes());
        out[entry + 12..entry + 16].copy_from_slice(&(size as u32).to_le_bytes());
        if !slice.is_empty() {
            out[offsets[index]..offsets[index] + slice.len()].copy_from_slice(slice);
        }
    }

    if checksum_enabled {
        let crc = crate::crc32c(&out[40..]);
        out[36..40].copy_from_slice(&crc.to_le_bytes());
    }

    // Run full KBC static verifier before returning assembled bytes.
    VerifiedModule::parse(&out)?;
    Ok(out)
}

struct AsmContext<'a> {
    rodata_labels: &'a HashMap<String, usize>,
    data_labels: &'a HashMap<String, usize>,
    tdata_labels: &'a HashMap<String, usize>,
    func_names: &'a HashMap<String, usize>,
    sig_names: &'a HashMap<String, usize>,
    import_names: &'a HashMap<String, usize>,
    tag_names: &'a HashMap<String, usize>,
    func_count: usize,
    sig_count: usize,
    import_count: usize,
    tag_count: usize,
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => in_quotes = !in_quotes,
            b';' if !in_quotes => return &line[..i],
            b'/' if !in_quotes && i + 1 < bytes.len() && bytes[i + 1] == b'/' => return &line[..i],
            _ => {}
        }
        i += 1;
    }
    line
}

fn align_vec(buf: &mut Vec<u8>, align: usize) {
    let rem = buf.len() % align;
    if rem != 0 {
        buf.resize(buf.len() + (align - rem), 0);
    }
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

fn is_data_item(line: &str) -> bool {
    line.ends_with(':')
        || line.starts_with(".bytes")
        || line.starts_with(".i8")
        || line.starts_with(".u8")
        || line.starts_with(".i16")
        || line.starts_with(".u16")
        || line.starts_with(".i32")
        || line.starts_with(".u32")
        || line.starts_with(".i64")
        || line.starts_with(".u64")
        || line.starts_with(".f32")
        || line.starts_with(".f64")
        || line.starts_with(".f16")
        || line.starts_with(".zero")
        || line.starts_with(".align")
}

fn parse_data_item(
    line: &str,
    buf: &mut Vec<u8>,
    labels: &mut HashMap<String, usize>,
    line_no: usize,
) -> Result<(), KbcError> {
    if let Some(label) = line.strip_suffix(':') {
        let label = label.trim();
        if labels.insert(label.to_string(), buf.len()).is_some() {
            return Err(err(line_no, format!("duplicate data label {label}")));
        }
        return Ok(());
    }
    let (dir, rest) = line
        .split_once(char::is_whitespace)
        .ok_or_else(|| err(line_no, "data directive requires values"))?;
    let rest = rest.trim();
    match dir {
        ".align" => {
            let align = parse_usize(rest, line_no)?;
            if !align.is_power_of_two() {
                return Err(err(line_no, ".align requires a power of two"));
            }
            align_vec(buf, align);
        }
        ".zero" => {
            let count = parse_usize(rest, line_no)?;
            buf.resize(buf.len() + count, 0);
        }
        ".bytes" | ".u8" => {
            for item in split_operands(rest) {
                buf.push(parse_u64(item, line_no)? as u8);
            }
        }
        ".i8" => {
            for item in split_operands(rest) {
                buf.push(parse_i64(item, line_no)? as i8 as u8);
            }
        }
        ".i16" => {
            for item in split_operands(rest) {
                buf.extend_from_slice(&(parse_i64(item, line_no)? as i16).to_le_bytes());
            }
        }
        ".u16" => {
            for item in split_operands(rest) {
                buf.extend_from_slice(&(parse_u64(item, line_no)? as u16).to_le_bytes());
            }
        }
        ".f16" => {
            for item in split_operands(rest) {
                let val: f32 = item
                    .parse()
                    .map_err(|_| err(line_no, format!("invalid f16 literal {item}")))?;
                buf.extend_from_slice(&crate::f32_to_f16_rne(val).to_le_bytes());
            }
        }
        ".i32" => {
            for item in split_operands(rest) {
                buf.extend_from_slice(&(parse_i64(item, line_no)? as i32).to_le_bytes());
            }
        }
        ".u32" => {
            for item in split_operands(rest) {
                buf.extend_from_slice(&(parse_u64(item, line_no)? as u32).to_le_bytes());
            }
        }
        ".i64" => {
            for item in split_operands(rest) {
                buf.extend_from_slice(&parse_i64(item, line_no)?.to_le_bytes());
            }
        }
        ".u64" => {
            for item in split_operands(rest) {
                buf.extend_from_slice(&parse_u64(item, line_no)?.to_le_bytes());
            }
        }
        ".f32" => {
            for item in split_operands(rest) {
                let val: f32 = item
                    .parse()
                    .map_err(|_| err(line_no, format!("invalid f32 literal {item}")))?;
                buf.extend_from_slice(&val.to_le_bytes());
            }
        }
        ".f64" => {
            for item in split_operands(rest) {
                let val: f64 = item
                    .parse()
                    .map_err(|_| err(line_no, format!("invalid f64 literal {item}")))?;
                buf.extend_from_slice(&val.to_le_bytes());
            }
        }
        _ => return Err(err(line_no, format!("unknown data directive {dir}"))),
    }
    Ok(())
}

fn parse_sig_type(token: &str, line_no: usize) -> Result<u8, KbcError> {
    match token {
        "i8" => Ok(0),
        "u8" => Ok(1),
        "i16" => Ok(2),
        "u16" => Ok(3),
        "i32" => Ok(4),
        "u32" => Ok(5),
        "i64" => Ok(6),
        "u64" => Ok(7),
        "f32" => Ok(8),
        "f32.gpr" => Ok(0x14),
        "f64" => Ok(9),
        "ptr" => Ok(0x10),
        "v256" => Ok(0x11),
        "v128" => Ok(0x15),
        "struct" => Ok(0x12),
        "exnref" => Ok(0x13),
        _ => Err(err(line_no, format!("unknown signature type {token}"))),
    }
}

fn parse_sig_directive(rest: &str, line_no: usize) -> Result<SigDef, KbcError> {
    // Format: <name> [extern_c] (arg1, arg2) -> (ret1)
    let open = rest
        .find('(')
        .ok_or_else(|| err(line_no, ".sig requires (args) -> (rets)"))?;
    let header_tokens = rest[..open].split_whitespace().collect::<Vec<_>>();
    let mut name = None;
    let mut cc = 0u8;
    for token in header_tokens {
        if token == "extern_c" || token == "extern" {
            cc = 1;
        } else if token == "fastcall" {
            cc = 0;
        } else if name.is_none() {
            name = Some(token.to_string());
        } else {
            return Err(err(line_no, format!("unexpected token in .sig: {token}")));
        }
    }
    let after_open = &rest[open + 1..];
    let close = after_open
        .find(')')
        .ok_or_else(|| err(line_no, "unclosed argument list in .sig"))?;
    let args_str = after_open[..close].trim();
    let mut args = Vec::new();
    if !args_str.is_empty() {
        for ty in split_operands(args_str) {
            args.push(parse_sig_type(ty, line_no)?);
        }
    }
    let arrow_rest = after_open[close + 1..].trim();
    let ret_rest = arrow_rest
        .strip_prefix("->")
        .ok_or_else(|| err(line_no, ".sig requires '->' before return list"))?
        .trim();
    let ret_inner = ret_rest
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .ok_or_else(|| err(line_no, ".sig return types must be enclosed in (...)"))?
        .trim();
    let mut rets = Vec::new();
    if !ret_inner.is_empty() {
        for ty in split_operands(ret_inner) {
            rets.push(parse_sig_type(ty, line_no)?);
        }
    }
    Ok(SigDef {
        name,
        cc,
        args,
        rets,
    })
}

fn parse_tag_directive(rest: &str, line_no: usize) -> Result<TagDef, KbcError> {
    // Format: <alias> <sig> [imported "<name>" | local ["<name>"]]
    let parts = rest.split_whitespace().collect::<Vec<_>>();
    if parts.len() < 2 {
        return Err(err(
            line_no,
            ".tag requires <alias> <sig> [local|imported [name]]",
        ));
    }
    let alias = Some(parts[0].to_string());
    let sig_ref = parts[1].to_string();
    let mut imported = false;
    let mut string_name = None;
    if parts.len() >= 3 {
        match parts[2] {
            "local" => {
                if parts.len() >= 4 {
                    string_name = Some(unquote(parts[3]));
                }
            }
            "imported" => {
                imported = true;
                if parts.len() < 4 {
                    return Err(err(line_no, "imported .tag requires a string name"));
                }
                string_name = Some(unquote(parts[3]));
            }
            other => return Err(err(line_no, format!("unknown .tag attribute {other}"))),
        }
    }
    Ok(TagDef {
        alias,
        sig_ref,
        imported,
        string_name,
    })
}

fn parse_reloc_directive(rest: &str, line_no: usize) -> Result<RelocDef, KbcError> {
    // Format: <.rodata|.data|.tdata> <target_offset> <addr_data|addr_bss|addr_rodata|addr_func> <source>
    let parts = rest.split_whitespace().collect::<Vec<_>>();
    if parts.len() != 4 {
        return Err(err(
            line_no,
            ".reloc requires <target_sec> <target_offset> <kind> <source>",
        ));
    }
    let target_section = match parts[0] {
        ".rodata" | "1" => 1,
        ".data" | "2" => 2,
        ".tdata" | "12" => 12,
        other => return Err(err(line_no, format!("unsupported .reloc section {other}"))),
    };
    let target_offset = parse_u64(parts[1], line_no)? as u32;
    let kind = match parts[2] {
        "addr_data" | "0" => 0,
        "addr_bss" | "1" => 1,
        "addr_rodata" | "2" => 2,
        "addr_func" | "3" => 3,
        other => return Err(err(line_no, format!("unknown .reloc kind {other}"))),
    };
    Ok(RelocDef {
        target_section,
        target_offset,
        kind,
        source_ref: parts[3].to_string(),
    })
}

fn parse_func_header(rest: &str, line_no: usize) -> Result<FuncDef, KbcError> {
    // Format: <name> <sig> [frame=N] [saved=r10,vr10] [extern_c]
    let parts = rest.split_whitespace().collect::<Vec<_>>();
    if parts.len() < 2 {
        return Err(err(line_no, ".func requires <name> <sig>"));
    }
    let name = parts[0].to_string();
    let sig_ref = parts[1].to_string();
    let mut frame_bytes = 0u32;
    let mut callee_saved_mask = 0u32;
    let mut flags = 0u32;
    for part in &parts[2..] {
        if let Some(v) = part.strip_prefix("frame=") {
            frame_bytes = parse_u64(v, line_no)? as u32;
        } else if let Some(v) = part.strip_prefix("saved=") {
            for reg in v.split(',') {
                let reg = reg.trim();
                if reg.is_empty() {
                    continue;
                }
                if let Some(n) = reg.strip_prefix("vr") {
                    let idx: u32 = n.parse().map_err(|_| err(line_no, "invalid saved vr"))?;
                    if !(10..=13).contains(&idx) {
                        return Err(err(line_no, "saved vector register must be vr10..vr13"));
                    }
                    callee_saved_mask |= 1 << (idx + 16);
                } else if let Some(n) = reg.strip_prefix('r') {
                    let idx: u32 = n.parse().map_err(|_| err(line_no, "invalid saved gpr"))?;
                    if !(10..=13).contains(&idx) {
                        return Err(err(line_no, "saved GPR must be r10..r13"));
                    }
                    callee_saved_mask |= 1 << idx;
                } else {
                    return Err(err(line_no, format!("invalid saved register {reg}")));
                }
            }
        } else if *part == "extern_c" {
            flags |= 1;
        } else {
            return Err(err(line_no, format!("unknown .func attribute {part}")));
        }
    }
    Ok(FuncDef {
        name,
        sig_ref,
        frame_bytes,
        callee_saved_mask,
        flags,
        labels: HashMap::new(),
        lines: Vec::new(),
    })
}

fn parse_eh_region(rest: &str, func_index: usize, line_no: usize) -> Result<EhRegionDef, KbcError> {
    // Format: <start> <end> [parent=N] { catch <tag> -> <target>; catch.all -> <target> }
    let open = rest
        .find('{')
        .ok_or_else(|| err(line_no, ".eh_region requires '{ clauses }'"))?;
    let close = rest
        .rfind('}')
        .ok_or_else(|| err(line_no, "unclosed '{' in .eh_region"))?;
    let header_parts = rest[..open].split_whitespace().collect::<Vec<_>>();
    if header_parts.len() < 2 {
        return Err(err(line_no, ".eh_region requires <start> <end>"));
    }
    let start_ref = header_parts[0].to_string();
    let end_ref = header_parts[1].to_string();
    let mut parent_index = u32::MAX;
    for part in &header_parts[2..] {
        if let Some(p) = part.strip_prefix("parent=") {
            parent_index = if p == "none" {
                u32::MAX
            } else {
                parse_u64(p, line_no)? as u32
            };
        } else {
            return Err(err(line_no, format!("unknown .eh_region option {part}")));
        }
    }
    let mut clauses = Vec::new();
    for raw_clause in rest[open + 1..close].split(';') {
        let clause = raw_clause.trim();
        if clause.is_empty() {
            continue;
        }
        let (lhs, rhs) = clause
            .split_once("->")
            .ok_or_else(|| err(line_no, "EH clause requires '-> <target>'"))?;
        let lhs_parts = lhs.split_whitespace().collect::<Vec<_>>();
        let target_ref = rhs.trim().to_string();
        let (kind, tag_ref) = match lhs_parts.as_slice() {
            ["catch", tag] => (0, Some((*tag).to_string())),
            ["catch.ref", tag] => (1, Some((*tag).to_string())),
            ["catch.all"] => (2, None),
            ["catch.all.ref"] => (3, None),
            _ => return Err(err(line_no, format!("invalid EH clause: {clause}"))),
        };
        clauses.push(EhClauseDef {
            kind,
            tag_ref,
            target_ref,
        });
    }
    Ok(EhRegionDef {
        func_index,
        start_ref,
        end_ref,
        parent_index,
        clauses,
    })
}

fn split_operands(s: &str) -> Vec<&str> {
    s.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect()
}

fn parse_gpr(token: &str, line_no: usize) -> Result<u32, KbcError> {
    let token = token.trim();
    if token == "sp" {
        return Ok(15);
    }
    if token == "fp" {
        return Ok(14);
    }
    let rest = token
        .strip_prefix('r')
        .ok_or_else(|| err(line_no, format!("expected GPR (r0..r15/sp), got {token}")))?;
    let idx: u32 = rest
        .parse()
        .map_err(|_| err(line_no, format!("invalid GPR {token}")))?;
    if idx > 15 {
        return Err(err(line_no, format!("GPR out of range: {token}")));
    }
    Ok(idx)
}

fn parse_vr(token: &str, line_no: usize) -> Result<u32, KbcError> {
    let token = token.trim();
    let rest = token.strip_prefix("vr").ok_or_else(|| {
        err(
            line_no,
            format!("expected vector register (vr0..vr14), got {token}"),
        )
    })?;
    let idx: u32 = rest
        .parse()
        .map_err(|_| err(line_no, format!("invalid vector register {token}")))?;
    if idx > 15 {
        return Err(err(
            line_no,
            format!("vector register out of range: {token}"),
        ));
    }
    Ok(idx)
}

fn parse_vr_lane(token: &str, line_no: usize) -> Result<(u32, u32), KbcError> {
    let open = token
        .find('[')
        .ok_or_else(|| err(line_no, format!("expected vrN[lane], got {token}")))?;
    let close = token
        .strip_suffix(']')
        .ok_or_else(|| err(line_no, format!("expected closing ']' in {token}")))?;
    let vr = parse_vr(&token[..open], line_no)?;
    let lane = parse_u64(&close[open + 1..], line_no)? as u32;
    Ok((vr, lane))
}

fn parse_mem_imm(token: &str, line_no: usize) -> Result<(u32, i32), KbcError> {
    let inner = token
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| err(line_no, format!("expected [ra + imm12], got {token}")))?
        .trim();
    if let Some((ra_s, imm_s)) = inner.split_once('+') {
        let ra = parse_gpr(ra_s, line_no)?;
        let imm = parse_i64(imm_s.trim(), line_no)? as i32;
        Ok((ra, imm))
    } else if let Some((ra_s, imm_s)) = inner.split_once('-') {
        let ra = parse_gpr(ra_s, line_no)?;
        let imm = -(parse_i64(imm_s.trim(), line_no)? as i32);
        Ok((ra, imm))
    } else {
        Ok((parse_gpr(inner, line_no)?, 0))
    }
}

fn parse_mem_idx(token: &str, line_no: usize) -> Result<(u32, u32, u32), KbcError> {
    // [ra + rb * scale] or [ra + rb]
    let inner = token
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| err(line_no, format!("expected [ra + rb * scale], got {token}")))?
        .trim();
    let (ra_s, rest) = inner
        .split_once('+')
        .ok_or_else(|| err(line_no, format!("expected '+' in {token}")))?;
    let ra = parse_gpr(ra_s, line_no)?;
    let (rb_s, scale_val) = if let Some((b, s)) = rest.split_once('*') {
        (b.trim(), parse_u64(s.trim(), line_no)?)
    } else {
        (rest.trim(), 1)
    };
    let scale = match scale_val {
        1 => 0,
        2 => 1,
        4 => 2,
        8 => 3,
        _ => {
            return Err(err(
                line_no,
                format!("invalid scale {scale_val} (must be 1, 2, 4, or 8)"),
            ));
        }
    };
    Ok((ra, parse_gpr(rb_s, line_no)?, scale))
}

fn parse_mem_vidx(token: &str, line_no: usize) -> Result<(u32, u32, u32), KbcError> {
    // [ra + vr[rb] * scale]
    let inner = token
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| err(line_no, format!("expected [ra + vrN * scale], got {token}")))?
        .trim();
    let (ra_s, rest) = inner
        .split_once('+')
        .ok_or_else(|| err(line_no, format!("expected '+' in {token}")))?;
    let ra = parse_gpr(ra_s, line_no)?;
    let (rb_s, scale_val) = if let Some((b, s)) = rest.split_once('*') {
        (b.trim(), parse_u64(s.trim(), line_no)?)
    } else {
        (rest.trim(), 1)
    };
    let scale = match scale_val {
        1 => 0,
        2 => 1,
        4 => 2,
        8 => 3,
        _ => {
            return Err(err(
                line_no,
                format!("invalid scale {scale_val} (must be 1, 2, 4, or 8)"),
            ));
        }
    };
    Ok((ra, parse_vr(rb_s, line_no)?, scale))
}

fn parse_type4(s: &str, line_no: usize) -> Result<u32, KbcError> {
    match s {
        "i8" => Ok(0),
        "u8" => Ok(1),
        "i16" => Ok(2),
        "u16" => Ok(3),
        "i32" => Ok(4),
        "u32" => Ok(5),
        "i64" => Ok(6),
        "u64" => Ok(7),
        "f32" => Ok(8),
        "f64" => Ok(9),
        "f16" => Ok(0xA),
        "bf16" => Ok(0xB),
        "f32.gpr" => Ok(12),
        _ => Err(err(line_no, format!("unknown type {s}"))),
    }
}

fn parse_int_cond(s: &str, line_no: usize) -> Result<u32, KbcError> {
    match s {
        "eq" => Ok(0),
        "ne" => Ok(1),
        "lt.s" => Ok(2),
        "ge.s" => Ok(3),
        "le.s" => Ok(4),
        "gt.s" => Ok(5),
        "lt.u" => Ok(6),
        "ge.u" => Ok(7),
        "le.u" => Ok(8),
        "gt.u" => Ok(9),
        _ => Err(err(line_no, format!("unknown integer condition {s}"))),
    }
}

fn parse_fp_cond(s: &str, line_no: usize) -> Result<u32, KbcError> {
    match s {
        "eq" => Ok(0),
        "ne" => Ok(1),
        "lt" => Ok(2),
        "ge" => Ok(3),
        "le" => Ok(4),
        "gt" => Ok(5),
        _ => Err(err(line_no, format!("unknown FP condition {s}"))),
    }
}

fn parse_round_mode(s: &str, line_no: usize) -> Result<u32, KbcError> {
    match s {
        "floor" => Ok(0),
        "ceil" => Ok(1),
        "trunc" => Ok(2),
        "roundeven" => Ok(3),
        _ => Err(err(line_no, format!("unknown rounding mode {s}"))),
    }
}

fn parse_atomic_width(s: &str, line_no: usize) -> Result<u32, KbcError> {
    match s {
        "i8" | "u8" => Ok(0),
        "i16" | "u16" => Ok(1),
        "i32" | "u32" => Ok(2),
        "i64" | "u64" => Ok(3),
        _ => Err(err(line_no, format!("invalid atomic width {s}"))),
    }
}

fn parse_atomic_order(s: &str, line_no: usize) -> Result<u32, KbcError> {
    match s {
        "relaxed" => Ok(0),
        "acquire" => Ok(1),
        "release" => Ok(2),
        "acq_rel" => Ok(3),
        "seq_cst" => Ok(4),
        _ => Err(err(line_no, format!("invalid atomic ordering {s}"))),
    }
}

fn parse_i64(s: &str, line_no: usize) -> Result<i64, KbcError> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("-0x").or_else(|| s.strip_prefix("-0X")) {
        i64::from_str_radix(hex, 16)
            .map(|v| -v)
            .map_err(|_| err(line_no, format!("invalid integer {s}")))
    } else if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).map_err(|_| err(line_no, format!("invalid integer {s}")))
    } else {
        s.parse::<i64>()
            .map_err(|_| err(line_no, format!("invalid integer {s}")))
    }
}

fn parse_u64(s: &str, line_no: usize) -> Result<u64, KbcError> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).map_err(|_| err(line_no, format!("invalid unsigned {s}")))
    } else {
        s.parse::<u64>()
            .map_err(|_| err(line_no, format!("invalid unsigned {s}")))
    }
}

fn parse_usize(s: &str, line_no: usize) -> Result<usize, KbcError> {
    usize::try_from(parse_u64(s, line_no)?).map_err(|_| err(line_no, "integer overflows usize"))
}

fn resolve_label_or_usize(
    token: &str,
    labels: &HashMap<String, usize>,
    line_no: usize,
) -> Result<usize, KbcError> {
    if let Some(&v) = labels.get(token) {
        Ok(v)
    } else {
        parse_usize(token, line_no)
    }
}

fn resolve_named_or_index(
    token: &str,
    map: &HashMap<String, usize>,
    limit: usize,
    line_no: usize,
) -> Result<usize, KbcError> {
    if let Some(&idx) = map.get(token) {
        return Ok(idx);
    }
    let idx = parse_usize(token, line_no)?;
    if idx >= limit {
        return Err(err(line_no, format!("index {token} is out of bounds")));
    }
    Ok(idx)
}

fn resolve_branch_offset(
    token: &str,
    pc: usize,
    labels: &HashMap<String, usize>,
    bits: u32,
    line_no: usize,
) -> Result<u32, KbcError> {
    let offset: i64 = if let Some(&target_pc) = labels.get(token) {
        target_pc as i64 - (pc as i64 + 1)
    } else {
        parse_i64(token, line_no)?
    };
    let min = -(1i64 << (bits - 1));
    let max = (1i64 << (bits - 1)) - 1;
    if offset < min || offset > max {
        return Err(err(
            line_no,
            format!("branch offset {offset} out of {bits}-bit range"),
        ));
    }
    let mask = (1u32 << bits) - 1;
    Ok((offset as i32 as u32) & mask)
}

fn encode_imm12(val: i32, line_no: usize) -> Result<u32, KbcError> {
    if !(-2048..=2047).contains(&val) {
        return Err(err(
            line_no,
            format!("imm12 {val} out of signed 12-bit range"),
        ));
    }
    Ok((val as u32) & 0xFFF)
}

fn encode_r3(op: u8, rd: u32, ra: u32, rb: u32, type4: u32, flags: u32) -> u32 {
    (u32::from(op) << 24) | (rd << 20) | (ra << 16) | (rb << 12) | (type4 << 8) | flags
}

fn encode_r4(op: u8, rd: u32, ra: u32, rb: u32, rc: u32, flags: u32) -> u32 {
    (u32::from(op) << 24) | (rd << 20) | (ra << 16) | (rb << 12) | (rc << 8) | flags
}

fn encode_i12(op: u8, rd: u32, ra: u32, imm12: u32, type4: u32) -> u32 {
    (u32::from(op) << 24) | (rd << 20) | (ra << 16) | ((imm12 & 0xFFF) << 4) | (type4 & 0xF)
}

fn encode_k20(op: u8, rd: u32, imm20: u32) -> u32 {
    (u32::from(op) << 24) | (rd << 20) | (imm20 & 0x000F_FFFF)
}

fn encode_j24(op: u8, off24: u32) -> u32 {
    (u32::from(op) << 24) | (off24 & 0x00FF_FFFF)
}

fn require_ops<'a>(
    ops: &'a [&'a str],
    expected: usize,
    line_no: usize,
) -> Result<&'a [&'a str], KbcError> {
    if ops.len() != expected {
        return Err(err(
            line_no,
            format!("expected {expected} operand(s), got {}", ops.len()),
        ));
    }
    Ok(ops)
}

fn assemble_instruction(
    text: &str,
    pc: usize,
    labels: &HashMap<String, usize>,
    ctx: &AsmContext<'_>,
    line_no: usize,
) -> Result<u32, KbcError> {
    let (mnemonic, operands) = match text.split_once(char::is_whitespace) {
        Some((mnemonic, rest)) => (mnemonic.trim(), rest.trim()),
        None => (text.trim(), ""),
    };
    let Some(base_mnemonic) = mnemonic.strip_suffix(m::VECTOR_128_SUFFIX) else {
        return assemble_instruction_base(text, pc, labels, ctx, line_no);
    };
    let base_text = if operands.is_empty() {
        base_mnemonic.to_owned()
    } else {
        format!("{base_mnemonic} {operands}")
    };
    let word = assemble_instruction_base(&base_text, pc, labels, ctx, line_no)?;
    let opcode = (word >> 24) as u8;
    let Some((base_opcode, 32)) = crate::decode_vector_opcode(opcode) else {
        return Err(err(
            line_no,
            format!(
                "{base_mnemonic}{} is not a vector instruction",
                m::VECTOR_128_SUFFIX
            ),
        ));
    };
    let v128_opcode = match base_opcode {
        crate::instruction::opcode::VECTOR_EXTENDED_MULTIPLY => {
            crate::instruction::opcode::VECTOR_EXTENDED_MULTIPLY_V128
        }
        crate::instruction::opcode::VECTOR_Q15_MULTIPLY => {
            crate::instruction::opcode::VECTOR_Q15_MULTIPLY_V128
        }
        crate::instruction::opcode::VECTOR_DOT2 => crate::instruction::opcode::VECTOR_DOT2_V128,
        crate::instruction::opcode::VECTOR_EXTENDED_ADD_PAIR => {
            crate::instruction::opcode::VECTOR_EXTENDED_ADD_PAIR_V128
        }
        _ => base_opcode | 0x80,
    };
    Ok((word & 0x00FF_FFFF) | (u32::from(v128_opcode) << 24))
}

fn assemble_instruction_base(
    text: &str,
    pc: usize,
    labels: &HashMap<String, usize>,
    ctx: &AsmContext<'_>,
    line_no: usize,
) -> Result<u32, KbcError> {
    let (mnemonic, rest) = match text.split_once(char::is_whitespace) {
        Some((m, r)) => (m.trim(), r.trim()),
        None => (text.trim(), ""),
    };
    let ops = split_operands(rest);
    if let Some(word) = assemble_i32_instruction(mnemonic, &ops, line_no)? {
        return Ok(word);
    }

    match mnemonic {
        m::NOP => {
            require_ops(&ops, 0, line_no)?;
            Ok(0)
        }
        m::RET => {
            require_ops(&ops, 0, line_no)?;
            Ok(encode_j24(crate::instruction::opcode::RETURN, 0))
        }
        m::PAUSE => {
            require_ops(&ops, 0, line_no)?;
            Ok(encode_j24(crate::instruction::opcode::PAUSE, 0))
        }
        m::TRAP => {
            require_ops(&ops, 1, line_no)?;
            let code = parse_u64(ops[0], line_no)? as u32;
            Ok(encode_k20(crate::instruction::opcode::TRAP, 0, code))
        }
        m::JMP => {
            require_ops(&ops, 1, line_no)?;
            let off = resolve_branch_offset(ops[0], pc, labels, 24, line_no)?;
            Ok(encode_j24(crate::instruction::opcode::JMP, off))
        }
        m::BRANCH_ZERO | m::BRANCH_NONZERO => {
            require_ops(&ops, 2, line_no)?;
            let rd = parse_gpr(ops[0], line_no)?;
            let off = resolve_branch_offset(ops[1], pc, labels, 20, line_no)?;
            let op = if mnemonic == m::BRANCH_ZERO {
                crate::instruction::opcode::BRANCH_ZERO
            } else {
                crate::instruction::opcode::BRANCH_NONZERO
            };
            Ok(encode_k20(op, rd, off))
        }
        m::CALL | m::CALL_TAIL => {
            require_ops(&ops, 1, line_no)?;
            let target =
                resolve_named_or_index(ops[0], ctx.func_names, ctx.func_count, line_no)? as u32;
            let op = if mnemonic == m::CALL {
                crate::instruction::opcode::CALL
            } else {
                crate::instruction::opcode::CALL_TAIL
            };
            Ok(encode_j24(op, target))
        }
        m::CALL_INDIRECT | m::CALL_INDIRECT_TAIL => {
            let op = if mnemonic == m::CALL_INDIRECT {
                crate::instruction::opcode::CALL_INDIRECT
            } else {
                crate::instruction::opcode::CALL_INDIRECT_TAIL
            };
            match ops.len() {
                1 => {
                    let ra = parse_gpr(ops[0], line_no)?;
                    Ok((u32::from(op) << 24) | (ra << 16))
                }
                2 => {
                    let ra = parse_gpr(ops[0], line_no)?;
                    let sig = resolve_named_or_index(ops[1], ctx.sig_names, ctx.sig_count, line_no)?
                        as u32;
                    Ok((u32::from(op) << 24) | (1 << 20) | (ra << 16) | (sig & 0xFFFF))
                }
                _ => Err(err(line_no, format!("{mnemonic} expects 1 or 2 operands"))),
            }
        }
        m::CALL_FFI => {
            require_ops(&ops, 1, line_no)?;
            let idx =
                resolve_named_or_index(ops[0], ctx.import_names, ctx.import_count, line_no)? as u32;
            Ok(encode_j24(crate::instruction::opcode::CALL_FFI, idx))
        }
        m::SELECT => {
            require_ops(&ops, 4, line_no)?;
            Ok(encode_r4(
                crate::instruction::opcode::SELECT,
                parse_gpr(ops[0], line_no)?,
                parse_gpr(ops[1], line_no)?,
                parse_gpr(ops[2], line_no)?,
                parse_gpr(ops[3], line_no)?,
                0,
            ))
        }
        m::BRANCH_TABLE => {
            require_ops(&ops, 2, line_no)?;
            let rd = parse_gpr(ops[0], line_no)?;
            let off = resolve_label_or_usize(ops[1], ctx.rodata_labels, line_no)? as u32;
            Ok(encode_k20(
                crate::instruction::opcode::BRANCH_TABLE,
                rd,
                off,
            ))
        }
        m::MOVE => {
            require_ops(&ops, 2, line_no)?;
            Ok(encode_r3(
                crate::instruction::opcode::MOVE,
                parse_gpr(ops[0], line_no)?,
                parse_gpr(ops[1], line_no)?,
                0,
                0,
                0,
            ))
        }
        m::ADD_IMMEDIATE => {
            require_ops(&ops, 3, line_no)?;
            let imm = encode_imm12(parse_i64(ops[2], line_no)? as i32, line_no)?;
            Ok(encode_i12(
                crate::instruction::opcode::ADD_IMMEDIATE,
                parse_gpr(ops[0], line_no)?,
                parse_gpr(ops[1], line_no)?,
                imm,
                0,
            ))
        }
        m::ADD
        | m::SUBTRACT
        | m::MULTIPLY
        | m::MULTIPLY_HIGH_SIGNED
        | m::MULTIPLY_HIGH_UNSIGNED
        | m::DIVIDE_SIGNED
        | m::DIVIDE_UNSIGNED
        | m::REMAINDER_SIGNED
        | m::REMAINDER_UNSIGNED
        | m::AND
        | m::OR
        | m::XOR
        | m::SHIFT_LEFT
        | m::SHIFT_RIGHT_UNSIGNED
        | m::SHIFT_RIGHT_SIGNED
        | m::ROTATE_LEFT
        | m::ROTATE_RIGHT => {
            require_ops(&ops, 3, line_no)?;
            let op = match mnemonic {
                m::ADD => crate::instruction::opcode::ADD,
                m::SUBTRACT => crate::instruction::opcode::SUBTRACT,
                m::MULTIPLY => crate::instruction::opcode::MULTIPLY,
                m::MULTIPLY_HIGH_SIGNED => crate::instruction::opcode::MULTIPLY_HIGH_SIGNED,
                m::MULTIPLY_HIGH_UNSIGNED => crate::instruction::opcode::MULTIPLY_HIGH_UNSIGNED,
                m::DIVIDE_SIGNED => crate::instruction::opcode::DIVIDE_SIGNED,
                m::DIVIDE_UNSIGNED => crate::instruction::opcode::DIVIDE_UNSIGNED,
                m::REMAINDER_SIGNED => crate::instruction::opcode::REMAINDER_SIGNED,
                m::REMAINDER_UNSIGNED => crate::instruction::opcode::REMAINDER_UNSIGNED,
                m::AND => crate::instruction::opcode::AND,
                m::OR => crate::instruction::opcode::OR,
                m::XOR => crate::instruction::opcode::XOR,
                m::SHIFT_LEFT => crate::instruction::opcode::SHIFT_LEFT,
                m::SHIFT_RIGHT_UNSIGNED => crate::instruction::opcode::SHIFT_RIGHT_UNSIGNED,
                m::SHIFT_RIGHT_SIGNED => crate::instruction::opcode::SHIFT_RIGHT_SIGNED,
                m::ROTATE_LEFT => crate::instruction::opcode::ROTATE_LEFT,
                m::ROTATE_RIGHT => crate::instruction::opcode::ROTATE_RIGHT,
                _ => unreachable!(),
            };
            Ok(encode_r3(
                op,
                parse_gpr(ops[0], line_no)?,
                parse_gpr(ops[1], line_no)?,
                parse_gpr(ops[2], line_no)?,
                0,
                0,
            ))
        }
        m::NOT => {
            require_ops(&ops, 2, line_no)?;
            Ok(encode_r3(
                crate::instruction::opcode::NOT,
                parse_gpr(ops[0], line_no)?,
                parse_gpr(ops[1], line_no)?,
                0,
                0,
                0,
            ))
        }
        m::SHIFT_LEFT_IMMEDIATE
        | m::SHIFT_RIGHT_IMMEDIATE_UNSIGNED
        | m::SHIFT_RIGHT_IMMEDIATE_SIGNED
        | m::AND_IMMEDIATE
        | m::OR_IMMEDIATE
        | m::XOR_IMMEDIATE => {
            require_ops(&ops, 3, line_no)?;
            let (op, type4) = match mnemonic {
                m::SHIFT_LEFT_IMMEDIATE => (crate::instruction::opcode::SHIFT_LEFT_IMMEDIATE, 0),
                m::SHIFT_RIGHT_IMMEDIATE_UNSIGNED => {
                    (crate::instruction::opcode::SHIFT_RIGHT_IMMEDIATE, 0)
                }
                m::SHIFT_RIGHT_IMMEDIATE_SIGNED => {
                    (crate::instruction::opcode::SHIFT_RIGHT_IMMEDIATE, 1)
                }
                m::AND_IMMEDIATE => (crate::instruction::opcode::ALU_IMMEDIATE, 0),
                m::OR_IMMEDIATE => (crate::instruction::opcode::ALU_IMMEDIATE, 1),
                m::XOR_IMMEDIATE => (crate::instruction::opcode::ALU_IMMEDIATE, 2),
                _ => unreachable!(),
            };
            let imm = if op == crate::instruction::opcode::ALU_IMMEDIATE {
                encode_imm12(parse_i64(ops[2], line_no)? as i32, line_no)?
            } else {
                (parse_u64(ops[2], line_no)? as u32) & 0xFFF
            };
            Ok(encode_i12(
                op,
                parse_gpr(ops[0], line_no)?,
                parse_gpr(ops[1], line_no)?,
                imm,
                type4,
            ))
        }
        m::BIT_COUNT_LEADING_ZERO | m::BIT_COUNT_TRAILING_ZERO | m::BIT_COUNT_POPULATION => {
            require_ops(&ops, 2, line_no)?;
            let flags = match mnemonic {
                m::BIT_COUNT_LEADING_ZERO => 0,
                m::BIT_COUNT_TRAILING_ZERO => 1,
                m::BIT_COUNT_POPULATION => 2,
                _ => unreachable!(),
            };
            Ok(encode_r3(
                crate::instruction::opcode::BIT_COUNT,
                parse_gpr(ops[0], line_no)?,
                parse_gpr(ops[1], line_no)?,
                0,
                0,
                flags,
            ))
        }
        m::PEXT | m::PDEP => {
            require_ops(&ops, 3, line_no)?;
            Ok(encode_r3(
                if mnemonic == m::PEXT {
                    crate::instruction::opcode::PEXT
                } else {
                    crate::instruction::opcode::PDEP
                },
                parse_gpr(ops[0], line_no)?,
                parse_gpr(ops[1], line_no)?,
                parse_gpr(ops[2], line_no)?,
                0,
                0,
            ))
        }
        m::LOAD_CONSTANT => {
            require_ops(&ops, 2, line_no)?;
            let rd = parse_gpr(ops[0], line_no)?;
            let off = resolve_label_or_usize(ops[1], ctx.rodata_labels, line_no)? as u32;
            Ok(encode_k20(
                crate::instruction::opcode::LOAD_CONSTANT,
                rd,
                off,
            ))
        }
        m::LEA => {
            if ops.len() == 2 {
                let rd = parse_gpr(ops[0], line_no)?;
                let (ra, imm) = parse_mem_imm(ops[1], line_no)?;
                Ok(encode_i12(
                    crate::instruction::opcode::LEA,
                    rd,
                    ra,
                    encode_imm12(imm, line_no)?,
                    0,
                ))
            } else if ops.len() == 3 {
                let rd = parse_gpr(ops[0], line_no)?;
                let ra = parse_gpr(ops[1], line_no)?;
                let imm = encode_imm12(parse_i64(ops[2], line_no)? as i32, line_no)?;
                Ok(encode_i12(crate::instruction::opcode::LEA, rd, ra, imm, 0))
            } else {
                Err(err(
                    line_no,
                    "lea expects rd, [ra + imm12] or rd, ra, imm12",
                ))
            }
        }
        m::VECTOR_LOAD | m::VECTOR_LOAD_ALIGNED | m::VECTOR_STORE | m::VECTOR_STORE_ALIGNED => {
            require_ops(&ops, 2, line_no)?;
            let op = match mnemonic {
                m::VECTOR_LOAD => crate::instruction::opcode::VECTOR_LOAD,
                m::VECTOR_LOAD_ALIGNED => crate::instruction::opcode::VECTOR_LOAD_ALIGNED,
                m::VECTOR_STORE => crate::instruction::opcode::VECTOR_STORE,
                m::VECTOR_STORE_ALIGNED => crate::instruction::opcode::VECTOR_STORE_ALIGNED,
                _ => unreachable!(),
            };
            let rd = parse_vr(ops[0], line_no)?;
            let (ra, imm) = parse_mem_imm(ops[1], line_no)?;
            Ok(encode_i12(op, rd, ra, encode_imm12(imm, line_no)?, 0))
        }
        m::VECTOR_LOAD_CONSTANT => {
            require_ops(&ops, 2, line_no)?;
            let rd = parse_vr(ops[0], line_no)?;
            let off = resolve_label_or_usize(ops[1], ctx.rodata_labels, line_no)? as u32;
            Ok(encode_k20(
                crate::instruction::opcode::VECTOR_LOAD_CONSTANT,
                rd,
                off,
            ))
        }
        m::PREFETCH => {
            require_ops(&ops, 1, line_no)?;
            let (ra, imm) = parse_mem_imm(ops[0], line_no)?;
            Ok(encode_i12(
                crate::instruction::opcode::PREFETCH,
                0,
                ra,
                encode_imm12(imm, line_no)?,
                0,
            ))
        }
        m::VECTOR_MOVE => {
            require_ops(&ops, 2, line_no)?;
            Ok(encode_r3(
                crate::instruction::opcode::VECTOR_MOVE,
                parse_vr(ops[0], line_no)?,
                parse_vr(ops[1], line_no)?,
                0,
                0,
                0,
            ))
        }
        m::VECTOR_AND | m::VECTOR_OR | m::VECTOR_XOR => {
            require_ops(&ops, 3, line_no)?;
            let flags = match mnemonic {
                m::VECTOR_AND => 0,
                m::VECTOR_OR => 1,
                m::VECTOR_XOR => 2,
                _ => unreachable!(),
            };
            Ok(encode_r3(
                crate::instruction::opcode::VECTOR_BITWISE,
                parse_vr(ops[0], line_no)?,
                parse_vr(ops[1], line_no)?,
                parse_vr(ops[2], line_no)?,
                0,
                flags,
            ))
        }
        m::VECTOR_NOT => {
            require_ops(&ops, 2, line_no)?;
            Ok(encode_r3(
                crate::instruction::opcode::VECTOR_BITWISE,
                parse_vr(ops[0], line_no)?,
                parse_vr(ops[1], line_no)?,
                0,
                0,
                3,
            ))
        }
        m::VECTOR_MASK_NOT => {
            require_ops(&ops, 2, line_no)?;
            Ok(encode_r3(
                crate::instruction::opcode::VECTOR_MASK_OPERATION,
                parse_vr(ops[0], line_no)?,
                parse_vr(ops[1], line_no)?,
                0,
                0,
                3,
            ))
        }
        m::VECTOR_SHUFFLE | m::VECTOR_SHUFFLE_STRICT | m::VECTOR_SHUFFLE_RELAXED => {
            require_ops(&ops, 3, line_no)?;
            let flags = u32::from(mnemonic == m::VECTOR_SHUFFLE_RELAXED);
            Ok(encode_r3(
                crate::instruction::opcode::VECTOR_SHUFFLE,
                parse_vr(ops[0], line_no)?,
                parse_vr(ops[1], line_no)?,
                parse_vr(ops[2], line_no)?,
                0,
                flags,
            ))
        }
        m::LEA_GLOBAL => {
            require_ops(&ops, 2, line_no)?;
            let rd = parse_gpr(ops[0], line_no)?;
            let off = resolve_label_or_usize(ops[1], ctx.data_labels, line_no)? as u32;
            Ok(encode_k20(crate::instruction::opcode::LEA_GLOBAL, rd, off))
        }
        m::LEA_FUNCTION => {
            require_ops(&ops, 2, line_no)?;
            let rd = parse_gpr(ops[0], line_no)?;
            let idx =
                resolve_named_or_index(ops[1], ctx.func_names, ctx.func_count, line_no)? as u32;
            Ok(encode_k20(
                crate::instruction::opcode::LEA_FUNCTION,
                rd,
                idx,
            ))
        }
        m::TLS_ADDRESS => {
            require_ops(&ops, 2, line_no)?;
            let rd = parse_gpr(ops[0], line_no)?;
            let off = resolve_label_or_usize(ops[1], ctx.tdata_labels, line_no)? as u32;
            Ok(encode_k20(crate::instruction::opcode::TLS_ADDRESS, rd, off))
        }
        m::EXCEPTION_THROW => {
            require_ops(&ops, 1, line_no)?;
            let idx = resolve_named_or_index(ops[0], ctx.tag_names, ctx.tag_count, line_no)? as u32;
            Ok(encode_k20(
                crate::instruction::opcode::EXCEPTION_THROW,
                0,
                idx,
            ))
        }
        m::EXCEPTION_THROW_REFERENCE | m::EXCEPTION_DROP => {
            require_ops(&ops, 1, line_no)?;
            let op = if mnemonic == m::EXCEPTION_THROW_REFERENCE {
                crate::instruction::opcode::EXCEPTION_THROW_REFERENCE
            } else {
                crate::instruction::opcode::EXCEPTION_DROP
            };
            Ok(encode_r3(op, 0, parse_gpr(ops[0], line_no)?, 0, 0, 0))
        }
        _ => assemble_suffixed_instruction(mnemonic, &ops, pc, labels, line_no),
    }
}

fn assemble_i32_instruction(
    mnemonic: &str,
    ops: &[&str],
    line_no: usize,
) -> Result<Option<u32>, KbcError> {
    let Some(base) = mnemonic.strip_suffix(m::I32_SUFFIX) else {
        return Ok(None);
    };
    let word = match base {
        m::ADD
        | m::SUBTRACT
        | m::MULTIPLY
        | m::MULTIPLY_HIGH_SIGNED
        | m::MULTIPLY_HIGH_UNSIGNED
        | m::DIVIDE_SIGNED
        | m::DIVIDE_UNSIGNED
        | m::REMAINDER_SIGNED
        | m::REMAINDER_UNSIGNED
        | m::AND
        | m::OR
        | m::XOR
        | m::SHIFT_LEFT
        | m::SHIFT_RIGHT_UNSIGNED
        | m::SHIFT_RIGHT_SIGNED
        | m::ROTATE_LEFT
        | m::ROTATE_RIGHT => {
            require_ops(ops, 3, line_no)?;
            let opcode = match base {
                m::ADD => crate::instruction::opcode::ADD,
                m::SUBTRACT => crate::instruction::opcode::SUBTRACT,
                m::MULTIPLY => crate::instruction::opcode::MULTIPLY,
                m::MULTIPLY_HIGH_SIGNED => crate::instruction::opcode::MULTIPLY_HIGH_SIGNED,
                m::MULTIPLY_HIGH_UNSIGNED => crate::instruction::opcode::MULTIPLY_HIGH_UNSIGNED,
                m::DIVIDE_SIGNED => crate::instruction::opcode::DIVIDE_SIGNED,
                m::DIVIDE_UNSIGNED => crate::instruction::opcode::DIVIDE_UNSIGNED,
                m::REMAINDER_SIGNED => crate::instruction::opcode::REMAINDER_SIGNED,
                m::REMAINDER_UNSIGNED => crate::instruction::opcode::REMAINDER_UNSIGNED,
                m::AND => crate::instruction::opcode::AND,
                m::OR => crate::instruction::opcode::OR,
                m::XOR => crate::instruction::opcode::XOR,
                m::SHIFT_LEFT => crate::instruction::opcode::SHIFT_LEFT,
                m::SHIFT_RIGHT_UNSIGNED => crate::instruction::opcode::SHIFT_RIGHT_UNSIGNED,
                m::SHIFT_RIGHT_SIGNED => crate::instruction::opcode::SHIFT_RIGHT_SIGNED,
                m::ROTATE_LEFT => crate::instruction::opcode::ROTATE_LEFT,
                m::ROTATE_RIGHT => crate::instruction::opcode::ROTATE_RIGHT,
                _ => unreachable!(),
            };
            encode_r3(
                opcode,
                parse_gpr(ops[0], line_no)?,
                parse_gpr(ops[1], line_no)?,
                parse_gpr(ops[2], line_no)?,
                I32_SELECTOR,
                0,
            )
        }
        m::NOT => {
            require_ops(ops, 2, line_no)?;
            encode_r3(
                crate::instruction::opcode::NOT,
                parse_gpr(ops[0], line_no)?,
                parse_gpr(ops[1], line_no)?,
                0,
                I32_SELECTOR,
                0,
            )
        }
        m::ADD_IMMEDIATE => {
            require_ops(ops, 3, line_no)?;
            encode_i12(
                crate::instruction::opcode::ADD_IMMEDIATE,
                parse_gpr(ops[0], line_no)?,
                parse_gpr(ops[1], line_no)?,
                encode_imm12(parse_i64(ops[2], line_no)? as i32, line_no)?,
                I32_SELECTOR,
            )
        }
        m::SHIFT_LEFT_IMMEDIATE
        | m::SHIFT_RIGHT_IMMEDIATE_UNSIGNED
        | m::SHIFT_RIGHT_IMMEDIATE_SIGNED
        | m::AND_IMMEDIATE
        | m::OR_IMMEDIATE
        | m::XOR_IMMEDIATE => {
            require_ops(ops, 3, line_no)?;
            let (opcode, selector) = match base {
                m::SHIFT_LEFT_IMMEDIATE => (
                    crate::instruction::opcode::SHIFT_LEFT_IMMEDIATE,
                    I32_SELECTOR,
                ),
                m::SHIFT_RIGHT_IMMEDIATE_UNSIGNED => (
                    crate::instruction::opcode::SHIFT_RIGHT_IMMEDIATE,
                    I32_SELECTOR,
                ),
                m::SHIFT_RIGHT_IMMEDIATE_SIGNED => (
                    crate::instruction::opcode::SHIFT_RIGHT_IMMEDIATE,
                    I32_SELECTOR + 1,
                ),
                m::AND_IMMEDIATE => (crate::instruction::opcode::ALU_IMMEDIATE, I32_SELECTOR),
                m::OR_IMMEDIATE => (crate::instruction::opcode::ALU_IMMEDIATE, I32_SELECTOR + 1),
                m::XOR_IMMEDIATE => (crate::instruction::opcode::ALU_IMMEDIATE, I32_SELECTOR + 2),
                _ => unreachable!(),
            };
            let immediate = if opcode == crate::instruction::opcode::ALU_IMMEDIATE {
                encode_imm12(parse_i64(ops[2], line_no)? as i32, line_no)?
            } else {
                (parse_u64(ops[2], line_no)? as u32) & 0xFFF
            };
            encode_i12(
                opcode,
                parse_gpr(ops[0], line_no)?,
                parse_gpr(ops[1], line_no)?,
                immediate,
                selector,
            )
        }
        m::BIT_COUNT_LEADING_ZERO | m::BIT_COUNT_TRAILING_ZERO | m::BIT_COUNT_POPULATION => {
            require_ops(ops, 2, line_no)?;
            let operation = match base {
                m::BIT_COUNT_LEADING_ZERO => 0,
                m::BIT_COUNT_TRAILING_ZERO => 1,
                _ => 2,
            };
            encode_r3(
                crate::instruction::opcode::BIT_COUNT,
                parse_gpr(ops[0], line_no)?,
                parse_gpr(ops[1], line_no)?,
                0,
                I32_SELECTOR,
                operation,
            )
        }
        typed_set if typed_set.starts_with(m::SET_CONDITION) => {
            require_ops(ops, 3, line_no)?;
            let cond = parse_int_cond(&typed_set[4..], line_no)?;
            encode_r3(
                crate::instruction::opcode::SET_CONDITION,
                parse_gpr(ops[0], line_no)?,
                parse_gpr(ops[1], line_no)?,
                parse_gpr(ops[2], line_no)?,
                I32_SELECTOR,
                cond,
            )
        }
        _ => return Ok(None),
    };
    Ok(Some(word))
}

fn assemble_suffixed_instruction(
    mnemonic: &str,
    ops: &[&str],
    pc: usize,
    labels: &HashMap<String, usize>,
    line_no: usize,
) -> Result<u32, KbcError> {
    // br.f<cond>.<f32|f64>
    if let Some(rest) = mnemonic.strip_prefix(m::BRANCH_FLOAT) {
        require_ops(ops, 3, line_no)?;
        let (cond_s, ty_s) = rest.rsplit_once('.').ok_or_else(|| {
            err(
                line_no,
                format!("invalid {}cond mnemonic {mnemonic}", m::BRANCH_FLOAT),
            )
        })?;
        let cond = parse_fp_cond(cond_s, line_no)?;
        let width_bit = match ty_s {
            "f32" => 0,
            "f64" => 8,
            _ => return Err(err(line_no, format!("invalid FP width {ty_s}"))),
        };
        let off = resolve_branch_offset(ops[2], pc, labels, 12, line_no)?;
        return Ok(encode_i12(
            crate::instruction::opcode::BRANCH_FLOAT,
            parse_vr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            off,
            width_bit | cond,
        ));
    }
    // br.<int_cond>
    if let Some(cond_s) = mnemonic.strip_prefix(m::BRANCH_CONDITION) {
        require_ops(ops, 3, line_no)?;
        let cond = parse_int_cond(cond_s, line_no)?;
        let off = resolve_branch_offset(ops[2], pc, labels, 12, line_no)?;
        return Ok(encode_i12(
            crate::instruction::opcode::BRANCH,
            parse_gpr(ops[0], line_no)?,
            parse_gpr(ops[1], line_no)?,
            off,
            cond,
        ));
    }
    // trap.<int_cond>
    if let Some(cond_s) = mnemonic.strip_prefix(m::TRAP_CONDITION_TYPED) {
        require_ops(ops, 3, line_no)?;
        let cond = parse_int_cond(cond_s, line_no)?;
        let code = parse_u64(ops[2], line_no)? as u32;
        if code > 0xFFF {
            return Err(err(
                line_no,
                format!("{}cond code exceeds 12 bits", m::TRAP_CONDITION_TYPED),
            ));
        }
        return Ok(encode_i12(
            crate::instruction::opcode::TRAP_CONDITIONAL,
            parse_gpr(ops[0], line_no)?,
            parse_gpr(ops[1], line_no)?,
            code,
            cond,
        ));
    }
    // set.<int_cond>
    if let Some(cond_s) = mnemonic.strip_prefix(m::SET_CONDITION) {
        require_ops(ops, 3, line_no)?;
        let cond = parse_int_cond(cond_s, line_no)?;
        return Ok(encode_r3(
            crate::instruction::opcode::SET_CONDITION,
            parse_gpr(ops[0], line_no)?,
            parse_gpr(ops[1], line_no)?,
            parse_gpr(ops[2], line_no)?,
            0,
            cond,
        ));
    }
    // sext.<type> / zext.<type>
    if let Some(ty_s) = mnemonic
        .strip_prefix(m::SIGN_EXTEND_TYPED)
        .or_else(|| mnemonic.strip_prefix(m::ZERO_EXTEND_TYPED))
    {
        require_ops(ops, 2, line_no)?;
        let flags = u32::from(mnemonic.starts_with(m::ZERO_EXTEND_TYPED));
        return Ok(encode_r3(
            crate::instruction::opcode::EXTEND,
            parse_gpr(ops[0], line_no)?,
            parse_gpr(ops[1], line_no)?,
            0,
            parse_type4(ty_s, line_no)?,
            flags,
        ));
    }
    // bitcast.g2v.<type> / bitcast.v2g.<type>
    if let Some(ty_s) = mnemonic.strip_prefix(m::BITCAST_GPR_TO_VECTOR_TYPED) {
        require_ops(ops, 2, line_no)?;
        return Ok(encode_r3(
            crate::instruction::opcode::BITCAST,
            parse_vr(ops[0], line_no)?,
            parse_gpr(ops[1], line_no)?,
            0,
            parse_type4(ty_s, line_no)?,
            0,
        ));
    }
    if let Some(ty_s) = mnemonic.strip_prefix(m::BITCAST_VECTOR_TO_GPR_TYPED) {
        require_ops(ops, 2, line_no)?;
        return Ok(encode_r3(
            crate::instruction::opcode::BITCAST,
            parse_gpr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            0,
            parse_type4(ty_s, line_no)?,
            1,
        ));
    }
    // ld.idx.<type> / st.idx.<type>
    if let Some(ty_s) = mnemonic
        .strip_prefix(m::LOAD_INDEXED_TYPED)
        .or_else(|| mnemonic.strip_prefix(m::STORE_INDEXED_TYPED))
    {
        require_ops(ops, 2, line_no)?;
        let op = if mnemonic.starts_with(m::LOAD_TYPED) {
            crate::instruction::opcode::LOAD_INDEXED
        } else {
            crate::instruction::opcode::STORE_INDEXED
        };
        let rd = parse_gpr(ops[0], line_no)?;
        let (ra, rb, scale) = parse_mem_idx(ops[1], line_no)?;
        return Ok(encode_r3(
            op,
            rd,
            ra,
            rb,
            parse_type4(ty_s, line_no)?,
            scale,
        ));
    }
    // ld.<type> / st.<type>
    if let Some(ty_s) = mnemonic
        .strip_prefix(m::LOAD_TYPED)
        .or_else(|| mnemonic.strip_prefix(m::STORE_TYPED))
    {
        require_ops(ops, 2, line_no)?;
        let op = if mnemonic.starts_with(m::LOAD_TYPED) {
            0x28
        } else {
            0x29
        };
        let rd = parse_gpr(ops[0], line_no)?;
        let (ra, imm) = parse_mem_imm(ops[1], line_no)?;
        return Ok(encode_i12(
            op,
            rd,
            ra,
            encode_imm12(imm, line_no)?,
            parse_type4(ty_s, line_no)?,
        ));
    }
    // vload.masked.<type> / vstore.masked.<type>
    if let Some(ty_s) = mnemonic
        .strip_prefix(m::VECTOR_LOAD_MASKED_TYPED)
        .or_else(|| mnemonic.strip_prefix(m::VECTOR_STORE_MASKED_TYPED))
    {
        require_ops(ops, 2, line_no)?;
        let op = if mnemonic.starts_with(m::VECTOR_LOAD_TYPED) {
            0x31
        } else {
            0x32
        };
        let rd = parse_vr(ops[0], line_no)?;
        let (ra, imm) = parse_mem_imm(ops[1], line_no)?;
        return Ok(encode_i12(
            op,
            rd,
            ra,
            encode_imm12(imm, line_no)?,
            parse_type4(ty_s, line_no)?,
        ));
    }
    // atomic.*
    if let Some(rest) = mnemonic.strip_prefix(m::ATOMIC_TYPED) {
        if let Some(ord_s) = rest.strip_prefix(m::ATOMIC_FENCE) {
            require_ops(ops, 0, line_no)?;
            return Ok(encode_r3(
                crate::instruction::opcode::ATOMIC_FENCE,
                0,
                0,
                0,
                0,
                parse_atomic_order(ord_s, line_no)?,
            ));
        }
        let parts = rest.split('.').collect::<Vec<_>>();
        if parts.len() != 3 {
            return Err(err(
                line_no,
                format!("invalid {} mnemonic {mnemonic}", m::ATOMIC),
            ));
        }
        let width = parse_atomic_width(parts[1], line_no)?;
        let order = parse_atomic_order(parts[2], line_no)?;
        let base_flags = (width << 3) | order;
        return match parts[0] {
            "load" => {
                require_ops(ops, 2, line_no)?;
                let (ra, imm) = parse_mem_imm(ops[1], line_no)?;
                if imm != 0 {
                    return Err(err(
                        line_no,
                        format!("{}.load does not take an immediate offset", m::ATOMIC),
                    ));
                }
                Ok(encode_r3(
                    crate::instruction::opcode::ATOMIC_LOAD,
                    parse_gpr(ops[0], line_no)?,
                    ra,
                    0,
                    0,
                    base_flags,
                ))
            }
            "store" => {
                require_ops(ops, 2, line_no)?;
                let (ra, imm) = parse_mem_imm(ops[0], line_no)?;
                if imm != 0 {
                    return Err(err(
                        line_no,
                        format!("{}.store does not take an immediate offset", m::ATOMIC),
                    ));
                }
                Ok(encode_r3(
                    crate::instruction::opcode::ATOMIC_STORE,
                    0,
                    ra,
                    parse_gpr(ops[1], line_no)?,
                    0,
                    base_flags,
                ))
            }
            "cas" => {
                require_ops(ops, 4, line_no)?;
                let (ra, imm) = parse_mem_imm(ops[1], line_no)?;
                if imm != 0 {
                    return Err(err(
                        line_no,
                        format!("{}.cas does not take an immediate offset", m::ATOMIC),
                    ));
                }
                Ok(encode_r4(
                    crate::instruction::opcode::ATOMIC_COMPARE_EXCHANGE,
                    parse_gpr(ops[0], line_no)?,
                    ra,
                    parse_gpr(ops[2], line_no)?,
                    parse_gpr(ops[3], line_no)?,
                    base_flags,
                ))
            }
            rmw => {
                require_ops(ops, 3, line_no)?;
                let rmw_op = match rmw {
                    "xchg" => 0,
                    m::ADD => 1,
                    m::SUBTRACT => 2,
                    m::AND => 3,
                    m::OR => 4,
                    m::XOR => 5,
                    _ => return Err(err(line_no, format!("unknown atomic RMW op {rmw}"))),
                };
                let (ra, imm) = parse_mem_imm(ops[1], line_no)?;
                if imm != 0 {
                    return Err(err(line_no, "atomic RMW does not take an immediate offset"));
                }
                Ok(encode_r3(
                    crate::instruction::opcode::ATOMIC_RMW,
                    parse_gpr(ops[0], line_no)?,
                    ra,
                    parse_gpr(ops[2], line_no)?,
                    0,
                    (rmw_op << 5) | base_flags,
                ))
            }
        };
    }
    // bswap.<type>
    if let Some(ty_s) = mnemonic.strip_prefix(m::BYTE_SWAP_TYPED) {
        require_ops(ops, 2, line_no)?;
        return Ok(encode_r3(
            crate::instruction::opcode::BYTE_SWAP,
            parse_gpr(ops[0], line_no)?,
            parse_gpr(ops[1], line_no)?,
            0,
            parse_type4(ty_s, line_no)?,
            0,
        ));
    }
    // alu.ovf.<add|sub|mul>.<s|u><32|64>
    if let Some(rest) = mnemonic.strip_prefix(m::ALU_OVERFLOW_TYPED) {
        require_ops(ops, 4, line_no)?;
        let (op_s, mode_s) = rest.split_once('.').ok_or_else(|| {
            err(
                line_no,
                format!("invalid {} mnemonic {mnemonic}", m::ALU_OVERFLOW),
            )
        })?;
        let op_bits = match op_s {
            m::ADD => 0,
            m::SUBTRACT => 1,
            m::MULTIPLY => 2,
            _ => return Err(err(line_no, format!("invalid alu.ovf op {op_s}"))),
        };
        let mode_bits = match mode_s {
            "u64" => 0,
            "s64" => 4,
            "u32" => 8,
            "s32" => 12,
            _ => return Err(err(line_no, format!("invalid alu.ovf mode {mode_s}"))),
        };
        return Ok(encode_r4(
            crate::instruction::opcode::ALU_OVERFLOW,
            parse_gpr(ops[0], line_no)?,
            parse_gpr(ops[1], line_no)?,
            parse_gpr(ops[2], line_no)?,
            parse_gpr(ops[3], line_no)?,
            mode_bits | op_bits,
        ));
    }
    // Scalar FP binary: fadd/fsub/fmul/fdiv/fcopysign/fmin/fmax.<f32|f64>
    for (prefix, op) in [
        (m::FLOAT_ADD_TYPED, crate::instruction::opcode::FLOAT_ADD),
        (
            m::FLOAT_SUBTRACT_TYPED,
            crate::instruction::opcode::FLOAT_SUBTRACT,
        ),
        (
            m::FLOAT_MULTIPLY_TYPED,
            crate::instruction::opcode::FLOAT_MULTIPLY,
        ),
        (
            m::FLOAT_DIVIDE_TYPED,
            crate::instruction::opcode::FLOAT_DIVIDE,
        ),
        (
            m::FLOAT_COPY_SIGN_TYPED,
            crate::instruction::opcode::FLOAT_COPY_SIGN,
        ),
        (m::FLOAT_MIN_TYPED, crate::instruction::opcode::FLOAT_MIN),
        (m::FLOAT_MAX_TYPED, crate::instruction::opcode::FLOAT_MAX),
    ] {
        if let Some(ty_s) = mnemonic.strip_prefix(prefix) {
            require_ops(ops, 3, line_no)?;
            let ty = parse_type4(ty_s, line_no)?;
            let (rd, ra, rb) = if ty == u32::from(GPR_F32_SELECTOR) {
                (
                    parse_gpr(ops[0], line_no)?,
                    parse_gpr(ops[1], line_no)?,
                    parse_gpr(ops[2], line_no)?,
                )
            } else {
                (
                    parse_vr(ops[0], line_no)?,
                    parse_vr(ops[1], line_no)?,
                    parse_vr(ops[2], line_no)?,
                )
            };
            return Ok(encode_r3(op, rd, ra, rb, ty, 0));
        }
    }
    if let Some(ty_s) = mnemonic.strip_prefix(m::VECTOR_POPCOUNT_TYPED) {
        require_ops(ops, 2, line_no)?;
        return Ok(encode_r3(
            crate::instruction::opcode::VECTOR_POPCOUNT,
            parse_vr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            0,
            parse_type4(ty_s, line_no)?,
            0,
        ));
    }
    if let Some(ty_s) = mnemonic.strip_prefix(m::CRC32C_TYPED) {
        require_ops(ops, 3, line_no)?;
        let ty = parse_type4(ty_s, line_no)?;
        if ty > 7 {
            return Err(err(line_no, "crc32c requires an integer width"));
        }
        return Ok(encode_r3(
            crate::instruction::opcode::CRC32C,
            parse_gpr(ops[0], line_no)?,
            parse_gpr(ops[1], line_no)?,
            parse_gpr(ops[2], line_no)?,
            ty,
            0,
        ));
    }
    // Scalar & Vector FMA: fmadd/fmsub/fnmadd/fnmsub.<f32|f64>, vfmadd/...
    for (prefix, op, mode) in [
        (
            m::FLOAT_MULTIPLY_ADD_TYPED,
            crate::instruction::opcode::FLOAT_FMA,
            0u32,
        ),
        (
            m::FLOAT_MULTIPLY_SUBTRACT_TYPED,
            crate::instruction::opcode::FLOAT_FMA,
            1,
        ),
        (
            m::FLOAT_NEGATIVE_MULTIPLY_ADD_TYPED,
            crate::instruction::opcode::FLOAT_FMA,
            2,
        ),
        (
            m::FLOAT_NEGATIVE_MULTIPLY_SUBTRACT_TYPED,
            crate::instruction::opcode::FLOAT_FMA,
            3,
        ),
        (
            m::VECTOR_FLOAT_MULTIPLY_ADD_TYPED,
            crate::instruction::opcode::VECTOR_FMA,
            0,
        ),
        (
            m::VECTOR_FLOAT_MULTIPLY_SUBTRACT_TYPED,
            crate::instruction::opcode::VECTOR_FMA,
            1,
        ),
        (
            m::VECTOR_FLOAT_NEGATIVE_MULTIPLY_ADD_TYPED,
            crate::instruction::opcode::VECTOR_FMA,
            2,
        ),
        (
            m::VECTOR_FLOAT_NEGATIVE_MULTIPLY_SUBTRACT_TYPED,
            crate::instruction::opcode::VECTOR_FMA,
            3,
        ),
    ] {
        if let Some(ty_s) = mnemonic.strip_prefix(prefix) {
            require_ops(ops, 4, line_no)?;
            let ty = parse_type4(ty_s, line_no)?;
            let (rd, ra, rb, rc) =
                if op == crate::instruction::opcode::FLOAT_FMA && ty == GPR_F32_SELECTOR {
                    (
                        parse_gpr(ops[0], line_no)?,
                        parse_gpr(ops[1], line_no)?,
                        parse_gpr(ops[2], line_no)?,
                        parse_gpr(ops[3], line_no)?,
                    )
                } else {
                    (
                        parse_vr(ops[0], line_no)?,
                        parse_vr(ops[1], line_no)?,
                        parse_vr(ops[2], line_no)?,
                        parse_vr(ops[3], line_no)?,
                    )
                };
            return Ok(encode_r4(op, rd, ra, rb, rc, (ty << 4) | mode));
        }
    }
    // Scalar FP unary: fsqrt/fabs/fneg.<f32|f64>
    for (prefix, op, flags) in [
        (
            m::FLOAT_SQRT_TYPED,
            crate::instruction::opcode::FLOAT_SQRT,
            0u32,
        ),
        (
            m::FLOAT_ABS_TYPED,
            crate::instruction::opcode::FLOAT_ABS_NEGATE,
            0,
        ),
        (
            m::FLOAT_NEGATE_TYPED,
            crate::instruction::opcode::FLOAT_ABS_NEGATE,
            1,
        ),
        (
            m::VECTOR_FLOAT_SQRT_TYPED,
            crate::instruction::opcode::VECTOR_SQRT,
            0,
        ),
        (
            m::VECTOR_ABS_TYPED,
            crate::instruction::opcode::VECTOR_ABS_NEGATE,
            0,
        ),
        (
            m::VECTOR_NEGATE_TYPED,
            crate::instruction::opcode::VECTOR_ABS_NEGATE,
            1,
        ),
    ] {
        if let Some(ty_s) = mnemonic.strip_prefix(prefix) {
            require_ops(ops, 2, line_no)?;
            let ty = parse_type4(ty_s, line_no)?;
            let (rd, ra) = if op <= 0x3E && ty == GPR_F32_SELECTOR {
                (parse_gpr(ops[0], line_no)?, parse_gpr(ops[1], line_no)?)
            } else {
                (parse_vr(ops[0], line_no)?, parse_vr(ops[1], line_no)?)
            };
            return Ok(encode_r3(op, rd, ra, 0, ty, flags));
        }
    }
    // fround/vfround.<mode>.<f32|f64>
    if let Some(rest) = mnemonic
        .strip_prefix(m::FLOAT_ROUND_TYPED)
        .or_else(|| mnemonic.strip_prefix(m::VECTOR_FLOAT_ROUND_TYPED))
    {
        require_ops(ops, 2, line_no)?;
        let op = if mnemonic.starts_with('v') {
            0x57
        } else {
            crate::instruction::opcode::FLOAT_ROUND
        };
        let (mode_s, ty_s) = rest.split_once('.').ok_or_else(|| {
            err(
                line_no,
                format!("invalid {} mnemonic {mnemonic}", m::FLOAT_ROUND),
            )
        })?;
        return Ok(encode_r3(
            op,
            if op == crate::instruction::opcode::FLOAT_ROUND
                && parse_type4(ty_s, line_no)? == GPR_F32_SELECTOR
            {
                parse_gpr(ops[0], line_no)?
            } else {
                parse_vr(ops[0], line_no)?
            },
            if op == crate::instruction::opcode::FLOAT_ROUND
                && parse_type4(ty_s, line_no)? == GPR_F32_SELECTOR
            {
                parse_gpr(ops[1], line_no)?
            } else {
                parse_vr(ops[1], line_no)?
            },
            0,
            parse_type4(ty_s, line_no)?,
            parse_round_mode(mode_s, line_no)?,
        ));
    }
    // fset.<cond>.<f32|f64>
    if let Some(rest) = mnemonic.strip_prefix(m::FLOAT_SET_CONDITION_TYPED) {
        require_ops(ops, 3, line_no)?;
        let (cond_s, ty_s) = rest.split_once('.').ok_or_else(|| {
            err(
                line_no,
                format!("invalid {} mnemonic {mnemonic}", m::FLOAT_SET_CONDITION),
            )
        })?;
        return Ok(encode_r3(
            crate::instruction::opcode::FLOAT_SET_CONDITION,
            parse_gpr(ops[0], line_no)?,
            if parse_type4(ty_s, line_no)? == GPR_F32_SELECTOR {
                parse_gpr(ops[1], line_no)?
            } else {
                parse_vr(ops[1], line_no)?
            },
            if parse_type4(ty_s, line_no)? == GPR_F32_SELECTOR {
                parse_gpr(ops[2], line_no)?
            } else {
                parse_vr(ops[2], line_no)?
            },
            parse_type4(ty_s, line_no)?,
            parse_fp_cond(cond_s, line_no)?,
        ));
    }
    // fselect.<f32|f64>
    if let Some(ty_s) = mnemonic.strip_prefix(m::FLOAT_SELECT_TYPED) {
        require_ops(ops, 4, line_no)?;
        let ty = parse_type4(ty_s, line_no)?;
        return Ok(encode_r4(
            crate::instruction::opcode::FLOAT_SELECT,
            if ty == GPR_F32_SELECTOR {
                parse_gpr(ops[0], line_no)?
            } else {
                parse_vr(ops[0], line_no)?
            },
            if ty == GPR_F32_SELECTOR {
                parse_gpr(ops[1], line_no)?
            } else {
                parse_vr(ops[1], line_no)?
            },
            if ty == GPR_F32_SELECTOR {
                parse_gpr(ops[2], line_no)?
            } else {
                parse_vr(ops[2], line_no)?
            },
            parse_gpr(ops[3], line_no)?,
            ty << 4,
        ));
    }
    // cvt.i2f.<int>.<fp> / cvt.f2i.sat.<fp>.<int> / cvt.f2f.<fp>
    if let Some(rest) = mnemonic.strip_prefix(m::CONVERT_INT_TO_FLOAT_TYPED) {
        require_ops(ops, 2, line_no)?;
        let (int_s, fp_s) = rest.split_once('.').ok_or_else(|| {
            err(
                line_no,
                format!("invalid {} mnemonic {mnemonic}", m::CONVERT_INT_TO_FLOAT),
            )
        })?;
        let flags = parse_scalar_cvt_int_flags(int_s, line_no)?;
        return Ok(encode_r3(
            crate::instruction::opcode::CONVERT_INT_TO_FLOAT,
            if parse_type4(fp_s, line_no)? == GPR_F32_SELECTOR {
                parse_gpr(ops[0], line_no)?
            } else {
                parse_vr(ops[0], line_no)?
            },
            parse_gpr(ops[1], line_no)?,
            0,
            parse_type4(fp_s, line_no)?,
            flags,
        ));
    }
    if let Some(rest) = mnemonic.strip_prefix(m::CONVERT_FLOAT_TO_INT_TYPED) {
        require_ops(ops, 2, line_no)?;
        let (fp_s, int_s) = rest.rsplit_once('.').ok_or_else(|| {
            err(
                line_no,
                format!("invalid {} mnemonic {mnemonic}", m::CONVERT_FLOAT_TO_INT),
            )
        })?;
        let flags = parse_scalar_cvt_int_flags(int_s, line_no)?;
        return Ok(encode_r3(
            crate::instruction::opcode::CONVERT_FLOAT_TO_INT,
            parse_gpr(ops[0], line_no)?,
            if parse_type4(fp_s, line_no)? == GPR_F32_SELECTOR {
                parse_gpr(ops[1], line_no)?
            } else {
                parse_vr(ops[1], line_no)?
            },
            0,
            parse_type4(fp_s, line_no)?,
            flags,
        ));
    }
    if let Some(fp_s) = mnemonic.strip_prefix(m::CONVERT_FLOAT_TO_FLOAT_TYPED) {
        require_ops(ops, 2, line_no)?;
        return match fp_s {
            m::FLOAT_GPR => Ok(encode_r3(
                crate::instruction::opcode::CONVERT_FLOAT_TO_FLOAT,
                parse_gpr(ops[0], line_no)?,
                parse_vr(ops[1], line_no)?,
                0,
                GPR_F32_SELECTOR,
                0,
            )),
            m::CONVERT_FLOAT_TO_GPR => Ok(encode_r3(
                crate::instruction::opcode::CONVERT_FLOAT_TO_FLOAT,
                parse_vr(ops[0], line_no)?,
                parse_gpr(ops[1], line_no)?,
                0,
                9,
                1,
            )),
            _ => Ok(encode_r3(
                crate::instruction::opcode::CONVERT_FLOAT_TO_FLOAT,
                parse_vr(ops[0], line_no)?,
                parse_vr(ops[1], line_no)?,
                0,
                parse_type4(fp_s, line_no)?,
                0,
            )),
        };
    }
    // Vector binary: vadd/vsub/vmul/vfdiv/vmin/vmax/vselect/vpermute/vavg.<type>
    for (prefix, op) in [
        (m::VECTOR_ADD_TYPED, crate::instruction::opcode::VECTOR_ADD),
        (
            m::VECTOR_SUBTRACT_TYPED,
            crate::instruction::opcode::VECTOR_SUBTRACT,
        ),
        (
            m::VECTOR_MULTIPLY_TYPED,
            crate::instruction::opcode::VECTOR_MULTIPLY,
        ),
        (
            m::VECTOR_FLOAT_DIVIDE_TYPED,
            crate::instruction::opcode::VECTOR_DIVIDE,
        ),
        (m::VECTOR_MIN_TYPED, crate::instruction::opcode::VECTOR_MIN),
        (m::VECTOR_MAX_TYPED, crate::instruction::opcode::VECTOR_MAX),
        (
            m::VECTOR_SELECT_TYPED,
            crate::instruction::opcode::VECTOR_SELECT,
        ),
        (
            m::VECTOR_PERMUTE_TYPED,
            crate::instruction::opcode::VECTOR_PERMUTE,
        ),
        (
            m::VECTOR_AVERAGE_TYPED,
            crate::instruction::opcode::VECTOR_AVERAGE,
        ),
    ] {
        if let Some(ty_s) = mnemonic.strip_prefix(prefix) {
            require_ops(ops, 3, line_no)?;
            return Ok(encode_r3(
                op,
                parse_vr(ops[0], line_no)?,
                parse_vr(ops[1], line_no)?,
                parse_vr(ops[2], line_no)?,
                parse_type4(ty_s, line_no)?,
                0,
            ));
        }
    }
    // vshift.gpr.<sll|srl|sra>.<type> / vshift.vr.<sll|srl|sra>.<type>
    if let Some(rest) = mnemonic
        .strip_prefix(m::VECTOR_SHIFT_GPR_TYPED)
        .or_else(|| mnemonic.strip_prefix(m::VECTOR_SHIFT_VECTOR_TYPED))
    {
        require_ops(ops, 3, line_no)?;
        let is_gpr = mnemonic.starts_with(m::VECTOR_SHIFT_GPR_TYPED);
        let (dir_s, ty_s) = rest.split_once('.').ok_or_else(|| {
            err(
                line_no,
                format!("invalid {} mnemonic {mnemonic}", m::VECTOR_SHIFT),
            )
        })?;
        let flags = match dir_s {
            "sll" => 0,
            "srl" => 1,
            "sra" => 2,
            _ => return Err(err(line_no, format!("invalid shift direction {dir_s}"))),
        };
        let rb = if is_gpr {
            parse_gpr(ops[2], line_no)?
        } else {
            parse_vr(ops[2], line_no)?
        };
        return Ok(encode_r3(
            if is_gpr {
                crate::instruction::opcode::VECTOR_SHIFT_GPR
            } else {
                crate::instruction::opcode::VECTOR_SHIFT_VECTOR
            },
            parse_vr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            rb,
            parse_type4(ty_s, line_no)?,
            flags,
        ));
    }
    // vcmp[.<and|or|xor>].<cond>.<type>
    if let Some(rest) = mnemonic.strip_prefix(m::VECTOR_COMPARE_TYPED) {
        require_ops(ops, 3, line_no)?;
        let (combine, rest) = if let Some(r) = rest.strip_prefix(m::AND_TYPED) {
            (1u32, r)
        } else if let Some(r) = rest.strip_prefix(m::OR_TYPED) {
            (2u32, r)
        } else if let Some(r) = rest.strip_prefix(m::XOR_TYPED) {
            (3u32, r)
        } else {
            (0u32, rest)
        };
        let (cond_s, ty_s) = rest.rsplit_once('.').ok_or_else(|| {
            err(
                line_no,
                format!("invalid {} mnemonic {mnemonic}", m::VECTOR_COMPARE),
            )
        })?;
        let ty = parse_type4(ty_s, line_no)?;
        let cond = if ty >= 8 {
            parse_fp_cond(cond_s, line_no)?
        } else {
            parse_int_cond(cond_s, line_no)?
        };
        return Ok(encode_r3(
            crate::instruction::opcode::VECTOR_COMPARE,
            parse_vr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            parse_vr(ops[2], line_no)?,
            ty,
            (combine << 4) | cond,
        ));
    }
    // vtail.mask.<type>
    if let Some(ty_s) = mnemonic.strip_prefix(m::VECTOR_TAIL_MASK_TYPED) {
        require_ops(ops, 2, line_no)?;
        return Ok(encode_r3(
            crate::instruction::opcode::VECTOR_TAIL_MASK,
            parse_vr(ops[0], line_no)?,
            parse_gpr(ops[1], line_no)?,
            0,
            parse_type4(ty_s, line_no)?,
            0,
        ));
    }
    // vmask.<and|or|xor|from_gpr|any|all|to_gpr>.<type>
    if let Some(rest) = mnemonic.strip_prefix(m::VECTOR_MASK_TYPED) {
        let (op_s, ty_s) = rest.split_once('.').ok_or_else(|| {
            err(
                line_no,
                format!("invalid {} mnemonic {mnemonic}", m::VECTOR_MASK),
            )
        })?;
        let ty = parse_type4(ty_s, line_no)?;
        return match op_s {
            m::AND | m::OR | m::XOR => {
                require_ops(ops, 3, line_no)?;
                let mode = match op_s {
                    m::AND => 0,
                    m::OR => 1,
                    m::XOR => 2,
                    _ => unreachable!(),
                };
                Ok(encode_r3(
                    crate::instruction::opcode::VECTOR_MASK_OPERATION,
                    parse_vr(ops[0], line_no)?,
                    parse_vr(ops[1], line_no)?,
                    parse_gpr(ops[2], line_no)?,
                    ty,
                    mode,
                ))
            }
            "from_gpr" => {
                require_ops(ops, 2, line_no)?;
                Ok(encode_r3(
                    crate::instruction::opcode::VECTOR_MASK_OPERATION,
                    parse_vr(ops[0], line_no)?,
                    0,
                    parse_gpr(ops[1], line_no)?,
                    ty,
                    4,
                ))
            }
            "any" | "all" | "to_gpr" => {
                require_ops(ops, 1, line_no)?;
                let mode = match op_s {
                    "any" => 0,
                    "all" => 1,
                    "to_gpr" => 2,
                    _ => unreachable!(),
                };
                Ok(encode_r3(
                    crate::instruction::opcode::VECTOR_MASK_TEST,
                    parse_gpr(ops[0], line_no)?,
                    0,
                    0,
                    ty,
                    mode,
                ))
            }
            _ => Err(err(line_no, format!("unknown vmask operation {op_s}"))),
        };
    }
    // vbroadcast.<type> vr[rd], ra  OR  vr[rd], vr[ra][lane]
    if let Some(ty_s) = mnemonic.strip_prefix(m::VECTOR_BROADCAST_TYPED) {
        require_ops(ops, 2, line_no)?;
        let ty = parse_type4(ty_s, line_no)?;
        let rd = parse_vr(ops[0], line_no)?;
        return if ops[1].contains('[') {
            let (ra, lane) = parse_vr_lane(ops[1], line_no)?;
            Ok(encode_r3(
                crate::instruction::opcode::VECTOR_BROADCAST,
                rd,
                ra,
                0,
                ty,
                0x80 | (lane & 0x1F),
            ))
        } else {
            Ok(encode_r3(
                crate::instruction::opcode::VECTOR_BROADCAST,
                rd,
                parse_gpr(ops[1], line_no)?,
                0,
                ty,
                0,
            ))
        };
    }
    // vextract.<type> rd|vr[rd], vr[ra][lane]
    if let Some(ty_s) = mnemonic.strip_prefix(m::VECTOR_EXTRACT_TYPED) {
        require_ops(ops, 2, line_no)?;
        let ty = parse_type4(ty_s, line_no)?;
        let (ra, lane) = parse_vr_lane(ops[1], line_no)?;
        return if ops[0].starts_with("vr") {
            Ok(encode_r3(
                crate::instruction::opcode::VECTOR_EXTRACT,
                parse_vr(ops[0], line_no)?,
                ra,
                0,
                ty,
                0x80 | (lane & 0x1F),
            ))
        } else {
            Ok(encode_r3(
                crate::instruction::opcode::VECTOR_EXTRACT,
                parse_gpr(ops[0], line_no)?,
                ra,
                0,
                ty,
                lane & 0x1F,
            ))
        };
    }
    // vinsert.<type> vr[rd], vr[ra], rb|vr[rb], lane
    if let Some(ty_s) = mnemonic.strip_prefix(m::VECTOR_INSERT_TYPED) {
        require_ops(ops, 4, line_no)?;
        let ty = parse_type4(ty_s, line_no)?;
        let rd = parse_vr(ops[0], line_no)?;
        let ra = parse_vr(ops[1], line_no)?;
        let lane = (parse_u64(ops[3], line_no)? as u32) & 0x1F;
        return if ops[2].starts_with("vr") {
            Ok(encode_r3(
                crate::instruction::opcode::VECTOR_INSERT,
                rd,
                ra,
                parse_vr(ops[2], line_no)?,
                ty,
                0x80 | lane,
            ))
        } else {
            Ok(encode_r3(
                crate::instruction::opcode::VECTOR_INSERT,
                rd,
                ra,
                parse_gpr(ops[2], line_no)?,
                ty,
                lane,
            ))
        };
    }
    // vzip.<lo|hi>.<type> / vunzip.<lo|hi>.<type>
    if let Some(rest) = mnemonic
        .strip_prefix(m::VECTOR_ZIP_TYPED)
        .or_else(|| mnemonic.strip_prefix(m::VECTOR_UNZIP_TYPED))
    {
        require_ops(ops, 3, line_no)?;
        let op = if mnemonic.starts_with(m::VECTOR_ZIP_TYPED) {
            crate::instruction::opcode::VECTOR_ZIP
        } else {
            crate::instruction::opcode::VECTOR_UNZIP
        };
        let (half_s, ty_s) = rest.split_once('.').ok_or_else(|| {
            err(
                line_no,
                format!(
                    "invalid {}/{} mnemonic {mnemonic}",
                    m::VECTOR_ZIP,
                    m::VECTOR_UNZIP
                ),
            )
        })?;
        let half = match half_s {
            m::VECTOR_ZIP_LO => 0,
            m::VECTOR_ZIP_HI => 1,
            _ => return Err(err(line_no, format!("expected lo or hi, got {half_s}"))),
        };
        return Ok(encode_r3(
            op,
            parse_vr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            parse_vr(ops[2], line_no)?,
            parse_type4(ty_s, line_no)?,
            half,
        ));
    }
    // vreverse.<type>
    if let Some(ty_s) = mnemonic.strip_prefix(m::VECTOR_REVERSE_TYPED) {
        require_ops(ops, 2, line_no)?;
        return Ok(encode_r3(
            crate::instruction::opcode::VECTOR_REVERSE,
            parse_vr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            0,
            parse_type4(ty_s, line_no)?,
            0,
        ));
    }
    // vreduce.<op>.<type>
    if let Some(rest) = mnemonic.strip_prefix(m::VECTOR_REDUCE_TYPED) {
        require_ops(ops, 2, line_no)?;
        let (op_s, ty_s) = rest.split_once('.').ok_or_else(|| {
            err(
                line_no,
                format!("invalid {} mnemonic {mnemonic}", m::VECTOR_REDUCE),
            )
        })?;
        let flags = match op_s {
            m::ADD => 0,
            "min" => 1,
            "max" => 2,
            m::AND => 3,
            m::OR => 4,
            m::XOR => 5,
            _ => return Err(err(line_no, format!("unknown vreduce op {op_s}"))),
        };
        return Ok(encode_r3(
            crate::instruction::opcode::VECTOR_REDUCE,
            parse_vr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            0,
            parse_type4(ty_s, line_no)?,
            flags,
        ));
    }
    // vcvt.i2f.<s|u>.<f32|f64> / vcvt.f2i.sat.<s|u>.<f32|f64>
    if let Some(rest) = mnemonic
        .strip_prefix(m::VECTOR_CONVERT_INT_TO_FLOAT_TYPED)
        .or_else(|| mnemonic.strip_prefix(m::VECTOR_CONVERT_FLOAT_TO_INT_TYPED))
    {
        require_ops(ops, 2, line_no)?;
        let op = if mnemonic.starts_with(m::VECTOR_CONVERT_INT_TO_FLOAT_TYPED) {
            crate::instruction::opcode::VECTOR_CONVERT_INT_TO_FLOAT
        } else {
            crate::instruction::opcode::VECTOR_CONVERT_FLOAT_TO_INT
        };
        let (sign_s, fp_s) = rest.split_once('.').ok_or_else(|| {
            err(
                line_no,
                format!("invalid {} mnemonic {mnemonic}", m::VECTOR_CONVERT),
            )
        })?;
        let flags = match sign_s {
            "s" => 0,
            "u" => 1,
            _ => return Err(err(line_no, format!("expected s or u, got {sign_s}"))),
        };
        return Ok(encode_r3(
            op,
            parse_vr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            0,
            parse_type4(fp_s, line_no)?,
            flags,
        ));
    }
    // vcvt.widen.<lo|hi>.<type>
    if let Some(rest) = mnemonic.strip_prefix(m::VECTOR_CONVERT_WIDEN_TYPED) {
        require_ops(ops, 2, line_no)?;
        let (half_s, ty_s) = rest.split_once('.').ok_or_else(|| {
            err(
                line_no,
                format!("invalid {} mnemonic {mnemonic}", m::VECTOR_CONVERT_WIDEN),
            )
        })?;
        let half = match half_s {
            m::VECTOR_ZIP_LO => 0,
            m::VECTOR_ZIP_HI => 1,
            _ => return Err(err(line_no, format!("expected lo or hi, got {half_s}"))),
        };
        return Ok(encode_r3(
            crate::instruction::opcode::VECTOR_WIDEN,
            parse_vr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            0,
            parse_type4(ty_s, line_no)?,
            half,
        ));
    }
    if mnemonic == m::VECTOR_Q15_MULTIPLY {
        require_ops(ops, 3, line_no)?;
        return Ok(encode_r3(
            crate::instruction::opcode::VECTOR_Q15_MULTIPLY,
            parse_vr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            parse_vr(ops[2], line_no)?,
            0,
            0,
        ));
    }
    if mnemonic == m::VECTOR_DOT2 {
        require_ops(ops, 3, line_no)?;
        return Ok(encode_r3(
            crate::instruction::opcode::VECTOR_DOT2,
            parse_vr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            parse_vr(ops[2], line_no)?,
            0,
            0,
        ));
    }
    if let Some(rest) = mnemonic.strip_prefix(m::VECTOR_EXTENDED_ADD_PAIR_TYPED) {
        require_ops(ops, 2, line_no)?;
        let (sign, ty) = rest.split_once('.').ok_or_else(|| {
            err(
                line_no,
                format!(
                    "invalid {} mnemonic {mnemonic}",
                    m::VECTOR_EXTENDED_ADD_PAIR
                ),
            )
        })?;
        let type4 = match (sign, ty) {
            ("s", "i8") => 0,
            ("u", "i8") => 1,
            ("s", "i16") => 2,
            ("u", "i16") => 3,
            _ => {
                return Err(err(
                    line_no,
                    format!(
                        "{} supports signed/unsigned i8 and i16 inputs",
                        m::VECTOR_EXTENDED_ADD_PAIR
                    ),
                ));
            }
        };
        return Ok(encode_r3(
            crate::instruction::opcode::VECTOR_EXTENDED_ADD_PAIR,
            parse_vr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            0,
            type4,
            0,
        ));
    }
    // vextmul.<lo|hi>.<signed|unsigned source type>
    if let Some(rest) = mnemonic.strip_prefix(m::VECTOR_EXTENDED_MULTIPLY_TYPED) {
        require_ops(ops, 3, line_no)?;
        let (half_s, ty_s) = rest.split_once('.').ok_or_else(|| {
            err(
                line_no,
                format!(
                    "invalid {} mnemonic {mnemonic}",
                    m::VECTOR_EXTENDED_MULTIPLY
                ),
            )
        })?;
        let half = match half_s {
            m::VECTOR_ZIP_LO => 0,
            m::VECTOR_ZIP_HI => 1,
            _ => return Err(err(line_no, format!("expected lo or hi, got {half_s}"))),
        };
        let type4 = parse_type4(ty_s, line_no)?;
        if type4 > 5 {
            return Err(err(
                line_no,
                format!(
                    "{} supports only i8/u8, i16/u16, and i32/u32",
                    m::VECTOR_EXTENDED_MULTIPLY
                ),
            ));
        }
        return Ok(encode_r3(
            crate::instruction::opcode::VECTOR_EXTENDED_MULTIPLY,
            parse_vr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            parse_vr(ops[2], line_no)?,
            type4,
            half,
        ));
    }
    // vcvt.narrow.<wrap|sat>.<int> / vcvt.narrow.<f64|f16|bf16>
    if let Some(rest) = mnemonic.strip_prefix(m::VECTOR_NARROW_TYPED) {
        require_ops(ops, 3, line_no)?;
        let (ty, flags) = match rest {
            "f64" => (9, 0),
            "f16" => (8, 0),
            "bf16" => (8, 1),
            _ => {
                let (mode_s, ty_s) = rest.split_once('.').ok_or_else(|| {
                    err(
                        line_no,
                        format!("invalid {} mnemonic {mnemonic}", m::VECTOR_NARROW),
                    )
                })?;
                let flags = match mode_s {
                    "wrap" => 0,
                    "sat" => 1,
                    _ => return Err(err(line_no, format!("expected wrap or sat, got {mode_s}"))),
                };
                (parse_type4(ty_s, line_no)?, flags)
            }
        };
        return Ok(encode_r3(
            crate::instruction::opcode::VECTOR_NARROW,
            parse_vr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            parse_vr(ops[2], line_no)?,
            ty,
            flags,
        ));
    }
    // vgather.<type>.<s|u>[.masked] vr[rd], [ra + vr[rb] * scale]
    if let Some(rest) = mnemonic.strip_prefix(m::VECTOR_GATHER_TYPED) {
        require_ops(ops, 2, line_no)?;
        let (masked, rest) = if let Some(r) = rest.strip_suffix(".masked") {
            (4u32, r)
        } else {
            (0u32, rest)
        };
        let (ty_s, sign_s) = rest.split_once('.').ok_or_else(|| {
            err(
                line_no,
                format!("invalid {} mnemonic {mnemonic}", m::VECTOR_GATHER),
            )
        })?;
        let unsigned = match sign_s {
            "s" => 0u32,
            "u" => 8u32,
            _ => {
                return Err(err(
                    line_no,
                    format!("expected s or u in vgather, got {sign_s}"),
                ));
            }
        };
        let rd = parse_vr(ops[0], line_no)?;
        let (ra, rb, scale) = parse_mem_vidx(ops[1], line_no)?;
        return Ok(encode_r3(
            crate::instruction::opcode::VECTOR_GATHER,
            rd,
            ra,
            rb,
            parse_type4(ty_s, line_no)?,
            unsigned | masked | scale,
        ));
    }
    // vdot4.<s8s8|u8u8|u8s8>.<wrap|sat> vr[rd], vr[ra], vr[rb], vr[rc]
    if let Some(rest) = mnemonic.strip_prefix(m::VECTOR_DOT4_TYPED) {
        require_ops(ops, 4, line_no)?;
        let (mode_s, ovf_s) = rest.split_once('.').ok_or_else(|| {
            err(
                line_no,
                format!("invalid {} mnemonic {mnemonic}", m::VECTOR_DOT4),
            )
        })?;
        let mode = match mode_s {
            "s8s8" => 0u32,
            "u8u8" => 1u32,
            "u8s8" => 2u32,
            _ => return Err(err(line_no, format!("invalid vdot4 mode {mode_s}"))),
        };
        let sat = match ovf_s {
            "wrap" => 0u32,
            "sat" => 4u32,
            _ => return Err(err(line_no, format!("invalid vdot4 overflow {ovf_s}"))),
        };
        return Ok(encode_r4(
            crate::instruction::opcode::VECTOR_DOT4,
            parse_vr(ops[0], line_no)?,
            parse_vr(ops[1], line_no)?,
            parse_vr(ops[2], line_no)?,
            parse_vr(ops[3], line_no)?,
            sat | mode,
        ));
    }

    Err(err(
        line_no,
        format!("unknown instruction mnemonic {mnemonic}"),
    ))
}

fn parse_scalar_cvt_int_flags(s: &str, line_no: usize) -> Result<u32, KbcError> {
    match s {
        "i64" => Ok(0),
        "u64" => Ok(1),
        "i32" => Ok(2),
        "u32" => Ok(3),
        "i16" => Ok(4),
        "u16" => Ok(5),
        "i8" => Ok(6),
        "u8" => Ok(7),
        _ => Err(err(line_no, format!("invalid integer conversion type {s}"))),
    }
}
