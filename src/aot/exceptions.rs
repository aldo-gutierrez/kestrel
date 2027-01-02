use std::fmt::Write as _;

use super::*;

pub(super) fn emit_exception_dispatch(
    output: &mut String,
    module: &Module,
    function_index: usize,
    pc: usize,
    indent: &str,
) -> Result<(), KbcError> {
    writeln!(
        output,
        "{indent}if (*pending == NULL) kbc_fail(\"missing pending KBC exception\");"
    )
    .unwrap();

    let mut region_index = module
        .program
        .eh_regions
        .iter()
        .enumerate()
        .filter(|(_, region)| {
            region.function_index == function_index
                && region.start_word <= pc
                && pc < region.end_word
        })
        .max_by_key(|(_, region)| region.depth)
        .map(|(index, _)| index);

    while let Some(index) = region_index {
        let region = &module.program.eh_regions[index];
        for clause in &module.program.eh_clauses
            [region.clause_start..region.clause_start + region.clause_count]
        {
            let condition = match clause.kind {
                0 | 1 => format!("(*pending)->tag == {}u", clause.tag_index),
                2 | 3 => "true".to_owned(),
                _ => return Err(KbcError("invalid exception clause kind".into())),
            };
            writeln!(output, "{indent}if ({condition}) {{").unwrap();
            writeln!(
                output,
                "{indent}    memset(r, 0, 10u * sizeof(uint64_t));\n\
                 {indent}    memset(vr, 0, 10u * 32u);\n\
                 {indent}    memset(vr[14], 0, 32u);"
            )
            .unwrap();
            if matches!(clause.kind, 0 | 1) {
                let tag = &module.program.tags[clause.tag_index as usize];
                let signature = &module.program.signatures[tag.signature_index];
                let gpr_count = signature
                    .argument_types
                    .iter()
                    .filter(|ty| matches!(**ty, 0..=7 | 0x10 | 0x14))
                    .count();
                let vector_count = signature
                    .argument_types
                    .iter()
                    .filter(|ty| matches!(**ty, 8 | 9 | 0x11 | 0x15))
                    .count();
                if gpr_count != 0 {
                    writeln!(
                        output,
                        "{indent}    memcpy(r, (*pending)->gpr_payload, {gpr_count}u * sizeof(uint64_t));"
                    )
                    .unwrap();
                }
                if vector_count != 0 {
                    writeln!(
                        output,
                        "{indent}    memcpy(vr, (*pending)->vector_payload, {vector_count}u * 32u);"
                    )
                    .unwrap();
                }
                for register in v128_vector_registers(&signature.argument_types, 8) {
                    writeln!(output, "{indent}    memset(vr[{register}] + 16u, 0, 16u);").unwrap();
                }
            }
            if matches!(clause.kind, 1 | 3) {
                writeln!(
                    output,
                    "{indent}    r[8] = kbc_exception_register(*pending);"
                )
                .unwrap();
            } else {
                writeln!(output, "{indent}    kbc_exception_release(*pending);").unwrap();
            }
            writeln!(
                output,
                "{indent}    *pending = NULL;\n\
                 {indent}    goto kbc_L{};\n\
                 {indent}}}",
                clause.target_word
            )
            .unwrap();
        }
        region_index = region.parent_index;
    }

    writeln!(output, "{indent}return false;").unwrap();
    Ok(())
}
