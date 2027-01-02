use std::fmt::Write as _;

use super::*;

pub(super) fn emit(
    output: &mut String,
    _module: &Module,
    function: &Function,
    function_index: usize,
    pc: usize,
    _cpu: AotCpu,
    instruction: Instruction,
) -> Result<bool, KbcError> {
    let word = instruction.canonical_word();
    let rd = instruction.rd();
    let ra = instruction.ra();
    let rb = instruction.rb();
    let opcode = instruction.opcode;
    match opcode {
        crate::instruction::opcode::MOVE => writeln!(output, "    r[{rd}] = r[{ra}];").unwrap(),
        crate::instruction::opcode::ADD_IMMEDIATE => {
            let immediate = sign_extend((word >> 4) & 0xFFF, 12);
            if rd == 15 {
                writeln!(
                    output,
                    "    r[15] = kbc_addr_add(r[{ra}], ({immediate}LL));\n\
                         \x20   if (r[15] > entry_sp || entry_sp - r[15] > {}u) kbc_fail(\"stack overflow or frame exceeds .funcs metadata\");",
                    function.frame_bytes
                )
                .unwrap();
            } else if word & 0xF == 4 {
                let bits = immediate as u32;
                writeln!(
                    output,
                    "    r[{rd}] = (uint32_t)r[{ra}] + UINT32_C(0x{bits:08X});"
                )
                .unwrap();
            } else {
                writeln!(
                    output,
                    "    r[{rd}] = r[{ra}] + UINT64_C(0x{:016X});",
                    immediate as u64
                )
                .unwrap();
            }
        }
        crate::instruction::opcode::ADD..=crate::instruction::opcode::MULTIPLY_HIGH_UNSIGNED => {
            let i32_mode = (word >> 8) & 0xF == 4;
            let expression = if i32_mode {
                match opcode {
                    crate::instruction::opcode::ADD => {
                        format!("(uint32_t)((uint32_t)r[{ra}] + (uint32_t)r[{rb}])")
                    }
                    crate::instruction::opcode::SUBTRACT => {
                        format!("(uint32_t)((uint32_t)r[{ra}] - (uint32_t)r[{rb}])")
                    }
                    crate::instruction::opcode::MULTIPLY => {
                        format!("(uint32_t)((uint32_t)r[{ra}] * (uint32_t)r[{rb}])")
                    }
                    crate::instruction::opcode::MULTIPLY_HIGH_SIGNED => format!(
                        "(uint32_t)(((int64_t)(int32_t)(uint32_t)r[{ra}] * (int64_t)(int32_t)(uint32_t)r[{rb}]) >> 32)"
                    ),
                    crate::instruction::opcode::MULTIPLY_HIGH_UNSIGNED => format!(
                        "(uint32_t)(((uint64_t)(uint32_t)r[{ra}] * (uint64_t)(uint32_t)r[{rb}]) >> 32)"
                    ),
                    _ => unreachable!(),
                }
            } else {
                match opcode {
                    crate::instruction::opcode::ADD => format!("r[{ra}] + r[{rb}]"),
                    crate::instruction::opcode::SUBTRACT => format!("r[{ra}] - r[{rb}]"),
                    crate::instruction::opcode::MULTIPLY => format!("r[{ra}] * r[{rb}]"),
                    crate::instruction::opcode::MULTIPLY_HIGH_SIGNED => {
                        format!("kbc_mulh_s64(r[{ra}], r[{rb}])")
                    }
                    crate::instruction::opcode::MULTIPLY_HIGH_UNSIGNED => {
                        format!("kbc_mulh_u64(r[{ra}], r[{rb}])")
                    }
                    _ => unreachable!(),
                }
            };
            writeln!(output, "    r[{rd}] = {expression};").unwrap();
        }
        crate::instruction::opcode::DIVIDE_SIGNED
            ..=crate::instruction::opcode::REMAINDER_UNSIGNED => {
            let i32_mode = (word >> 8) & 0xF == 4;
            if i32_mode {
                writeln!(
                    output,
                    "    if ((uint32_t)r[{rb}] == 0) kbc_fail(\"integer division by zero\");"
                )
                .unwrap();
                if opcode == crate::instruction::opcode::DIVIDE_SIGNED {
                    writeln!(
                        output,
                        "    if ((int32_t)(uint32_t)r[{ra}] == INT32_MIN && (int32_t)(uint32_t)r[{rb}] == -1) kbc_fail(\"signed integer division overflow\");"
                    )
                    .unwrap();
                }
            } else if opcode == crate::instruction::opcode::DIVIDE_UNSIGNED
                || opcode == crate::instruction::opcode::REMAINDER_UNSIGNED
            {
                writeln!(
                    output,
                    "    if (r[{rb}] == 0) kbc_fail(\"integer division by zero\");"
                )
                .unwrap();
            } else {
                writeln!(
                    output,
                    "    if ((int64_t)r[{ra}] == INT64_MIN && (int64_t)r[{rb}] == -1) kbc_fail(\"signed integer division overflow\");"
                )
                .unwrap();
            }
            let expression = if i32_mode {
                match opcode {
                    crate::instruction::opcode::DIVIDE_SIGNED => format!(
                        "(uint32_t)((int32_t)(uint32_t)r[{ra}] / (int32_t)(uint32_t)r[{rb}])"
                    ),
                    crate::instruction::opcode::DIVIDE_UNSIGNED => {
                        format!("(uint32_t)r[{ra}] / (uint32_t)r[{rb}]")
                    }
                    crate::instruction::opcode::REMAINDER_SIGNED => format!(
                        "((int32_t)(uint32_t)r[{ra}] == INT32_MIN && (int32_t)(uint32_t)r[{rb}] == -1) ? 0u : (uint32_t)((int32_t)(uint32_t)r[{ra}] % (int32_t)(uint32_t)r[{rb}])"
                    ),
                    crate::instruction::opcode::REMAINDER_UNSIGNED => {
                        format!("(uint32_t)r[{ra}] % (uint32_t)r[{rb}]")
                    }
                    _ => unreachable!(),
                }
            } else {
                match opcode {
                    crate::instruction::opcode::DIVIDE_SIGNED => {
                        format!("(uint64_t)((int64_t)r[{ra}] / (int64_t)r[{rb}])")
                    }
                    crate::instruction::opcode::DIVIDE_UNSIGNED => format!("r[{ra}] / r[{rb}]"),
                    crate::instruction::opcode::REMAINDER_SIGNED => {
                        format!("(uint64_t)((int64_t)r[{ra}] % (int64_t)r[{rb}])")
                    }
                    crate::instruction::opcode::REMAINDER_UNSIGNED => format!("r[{ra}] % r[{rb}]"),
                    _ => unreachable!(),
                }
            };
            writeln!(output, "    r[{rd}] = {expression};").unwrap();
        }
        crate::instruction::opcode::AND..=crate::instruction::opcode::XOR => {
            if (word >> 8) & 0xF == 4 {
                let operator = match opcode {
                    crate::instruction::opcode::AND => "&",
                    crate::instruction::opcode::OR => "|",
                    _ => "^",
                };
                writeln!(
                    output,
                    "    r[{rd}] = (uint32_t)r[{ra}] {operator} (uint32_t)r[{rb}];"
                )
                .unwrap();
                return Ok(true);
            }
            let operator = match opcode {
                crate::instruction::opcode::AND => "&",
                crate::instruction::opcode::OR => "|",
                _ => "^",
            };
            writeln!(output, "    r[{rd}] = r[{ra}] {operator} r[{rb}];").unwrap();
        }
        crate::instruction::opcode::NOT if (word >> 8) & 0xF == 4 => {
            writeln!(output, "    r[{rd}] = (uint32_t)~(uint32_t)r[{ra}];").unwrap()
        }
        crate::instruction::opcode::NOT => writeln!(output, "    r[{rd}] = ~r[{ra}];").unwrap(),
        crate::instruction::opcode::SHIFT_LEFT..=crate::instruction::opcode::SHIFT_RIGHT_SIGNED => {
            let i32_mode = (word >> 8) & 0xF == 4;
            let count = if i32_mode {
                format!("((uint32_t)r[{rb}] & 31u)")
            } else {
                format!("(r[{rb}] & 63u)")
            };
            let expression = if i32_mode {
                match opcode {
                    crate::instruction::opcode::SHIFT_LEFT => {
                        format!("(uint32_t)((uint32_t)r[{ra}] << {count})")
                    }
                    crate::instruction::opcode::SHIFT_RIGHT_UNSIGNED => {
                        format!("(uint32_t)r[{ra}] >> {count}")
                    }
                    crate::instruction::opcode::SHIFT_RIGHT_SIGNED => {
                        format!("(uint32_t)((int32_t)(uint32_t)r[{ra}] >> {count})")
                    }
                    _ => unreachable!(),
                }
            } else {
                match opcode {
                    crate::instruction::opcode::SHIFT_LEFT => format!("r[{ra}] << {count}"),
                    crate::instruction::opcode::SHIFT_RIGHT_UNSIGNED => {
                        format!("r[{ra}] >> {count}")
                    }
                    crate::instruction::opcode::SHIFT_RIGHT_SIGNED => {
                        format!("(uint64_t)((int64_t)r[{ra}] >> {count})")
                    }
                    _ => unreachable!(),
                }
            };
            writeln!(output, "    r[{rd}] = {expression};").unwrap();
        }
        crate::instruction::opcode::SHIFT_LEFT_IMMEDIATE => {
            if word & 0xF == 4 {
                let shift = ((word >> 4) & 0xFFF) & 31;
                writeln!(
                    output,
                    "    r[{rd}] = (uint32_t)((uint32_t)r[{ra}] << {shift});"
                )
                .unwrap();
            } else {
                let shift = ((word >> 4) & 0xFFF) & 63;
                writeln!(output, "    r[{rd}] = r[{ra}] << {shift};").unwrap();
            }
        }
        crate::instruction::opcode::SHIFT_RIGHT_IMMEDIATE => {
            let i32_mode = matches!(word & 0xF, 4 | 5);
            let shift = ((word >> 4) & 0xFFF) & if i32_mode { 31 } else { 63 };
            if word & 0xF == 0 {
                writeln!(output, "    r[{rd}] = r[{ra}] >> {shift};").unwrap();
            } else if word & 0xF == 4 {
                writeln!(output, "    r[{rd}] = (uint32_t)r[{ra}] >> {shift};").unwrap();
            } else if word & 0xF == 5 {
                writeln!(
                    output,
                    "    r[{rd}] = (uint32_t)((int32_t)(uint32_t)r[{ra}] >> {shift});"
                )
                .unwrap();
            } else {
                writeln!(
                    output,
                    "    r[{rd}] = (uint64_t)((int64_t)r[{ra}] >> {shift});"
                )
                .unwrap();
            }
        }
        crate::instruction::opcode::ALU_IMMEDIATE => {
            let i32_mode = matches!(word & 0xF, 4 | 5 | 6);
            let immediate = sign_extend((word >> 4) & 0xFFF, 12) as u64;
            let operator = match word & 0xF {
                0 => "&",
                1 => "|",
                2 => "^",
                4 => "&",
                5 => "|",
                6 => "^",
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid immediate ALU op",
                    ));
                }
            };
            if i32_mode {
                writeln!(
                    output,
                    "    r[{rd}] = (uint32_t)r[{ra}] {operator} (uint32_t)UINT64_C(0x{immediate:016X});"
                )
                .unwrap();
            } else {
                writeln!(
                    output,
                    "    r[{rd}] = r[{ra}] {operator} UINT64_C(0x{immediate:016X});"
                )
                .unwrap();
            }
        }
        crate::instruction::opcode::BIT_COUNT => {
            let i32_mode = (word >> 8) & 0xF == 4;
            let operation = match (word & 0xFF, i32_mode) {
                (0, false) => "kbc_clz64",
                (1, false) => "kbc_ctz64",
                (2, false) => "kbc_popcnt64",
                (0, true) => "kbc_clz32",
                (1, true) => "kbc_ctz32",
                (2, true) => "kbc_popcnt32",
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid bit-count op",
                    ));
                }
            };
            if i32_mode {
                writeln!(output, "    r[{rd}] = {operation}((uint32_t)r[{ra}]);").unwrap();
            } else {
                writeln!(output, "    r[{rd}] = {operation}(r[{ra}]);").unwrap();
            }
        }
        crate::instruction::opcode::EXTEND => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let is_signed = word & 1 == 0;
            let cast = match (type4, is_signed) {
                (0 | 1, true) => "int8_t",
                (0 | 1, false) => "uint8_t",
                (2 | 3, true) => "int16_t",
                (2 | 3, false) => "uint16_t",
                (4 | 5, true) => "int32_t",
                (4 | 5, false) => "uint32_t",
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid extension type",
                    ));
                }
            };
            let expression = if is_signed {
                format!("(uint64_t)(int64_t)({cast})r[{ra}]")
            } else {
                format!("(uint64_t)({cast})r[{ra}]")
            };
            writeln!(output, "    r[{rd}] = {expression};").unwrap();
        }
        crate::instruction::opcode::BITCAST => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let width = match type4 {
                4 | 8 => 4,
                6 | 9 => 8,
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid bitcast type",
                    ));
                }
            };
            if word & 1 == 0 {
                writeln!(output, "    memcpy(vr[{rd}], &r[{ra}], {width}u);").unwrap();
            } else {
                writeln!(output, "    r[{rd}] = 0;").unwrap();
                writeln!(output, "    memcpy(&r[{rd}], vr[{ra}], {width}u);").unwrap();
            }
        }
        crate::instruction::opcode::FLOAT_ADD..=crate::instruction::opcode::FLOAT_DIVIDE => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let operator = match opcode {
                crate::instruction::opcode::FLOAT_ADD => "+",
                crate::instruction::opcode::FLOAT_SUBTRACT => "-",
                crate::instruction::opcode::FLOAT_MULTIPLY => "*",
                _ => "/",
            };
            if type4 == 12 {
                writeln!(
                    output,
                    "    kbc_set_r_f32(r, {rd}, kbc_get_r_f32(r, {ra}) {operator} kbc_get_r_f32(r, {rb}));"
                )
                .unwrap();
            } else {
                match type4 {
                8 => writeln!(
                    output,
                    "    kbc_set_f32(vr, {rd}, kbc_get_f32(vr, {ra}) {operator} kbc_get_f32(vr, {rb}));"
                )
                .unwrap(),
                9 => writeln!(
                    output,
                    "    kbc_set_f64(vr, {rd}, kbc_get_f64(vr, {ra}) {operator} kbc_get_f64(vr, {rb}));"
                )
                .unwrap(),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid floating-point type",
                    ));
                }
                }
            }
        }
        crate::instruction::opcode::FLOAT_FMA => {
            let type4 = ((word >> 4) & 0xF) as u8;
            let rc = ((word >> 8) & 0xF) as usize;
            let (get, set, fma, gpr) = match type4 {
                8 => ("kbc_get_f32", "kbc_set_f32", "fmaf", false),
                9 => ("kbc_get_f64", "kbc_set_f64", "fma", false),
                12 => ("kbc_get_r_f32", "kbc_set_r_f32", "fmaf", true),
                _ => {
                    return Err(unsupported(function_index, pc, opcode, "invalid FMA type"));
                }
            };
            let args = if gpr { "r" } else { "vr" };
            let mut a = format!("{get}({args}, {ra})");
            let b = format!("{get}({args}, {rb})");
            let mut c = format!("{get}({args}, {rc})");
            match word & 0x3 {
                0 => {}
                1 => c = format!("-{c}"),
                2 => a = format!("-{a}"),
                3 => {
                    a = format!("-{a}");
                    c = format!("-{c}");
                }
                _ => unreachable!(),
            }
            writeln!(output, "    {set}({args}, {rd}, {fma}({a}, {b}, {c}));").unwrap();
        }
        crate::instruction::opcode::FLOAT_SQRT | crate::instruction::opcode::FLOAT_ABS_NEGATE => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let negate = opcode == crate::instruction::opcode::FLOAT_ABS_NEGATE && word & 1 != 0;
            match type4 {
                12 => {
                    let expression = match (opcode, negate) {
                        (0x3D, _) => format!("sqrtf(kbc_get_r_f32(r, {ra}))"),
                        (0x3E, true) => format!("-kbc_get_r_f32(r, {ra})"),
                        _ => format!("fabsf(kbc_get_r_f32(r, {ra}))"),
                    };
                    writeln!(output, "    kbc_set_r_f32(r, {rd}, {expression});").unwrap();
                }
                8 => {
                    let expression = match (opcode, negate) {
                        (0x3D, _) => format!("sqrtf(kbc_get_f32(vr, {ra}))"),
                        (0x3E, true) => format!("-kbc_get_f32(vr, {ra})"),
                        _ => format!("fabsf(kbc_get_f32(vr, {ra}))"),
                    };
                    writeln!(output, "    kbc_set_f32(vr, {rd}, {expression});").unwrap();
                }
                9 => {
                    let expression = match (opcode, negate) {
                        (0x3D, _) => format!("sqrt(kbc_get_f64(vr, {ra}))"),
                        (0x3E, true) => format!("-kbc_get_f64(vr, {ra})"),
                        _ => format!("fabs(kbc_get_f64(vr, {ra}))"),
                    };
                    writeln!(output, "    kbc_set_f64(vr, {rd}, {expression});").unwrap();
                }
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid floating-point type",
                    ));
                }
            }
        }
        crate::instruction::opcode::FLOAT_COPY_SIGN..=crate::instruction::opcode::FLOAT_MAX => {
            let type4 = ((word >> 8) & 0xF) as u8;
            if type4 == 12 {
                let operation = match opcode {
                    crate::instruction::opcode::FLOAT_COPY_SIGN => "copysignf",
                    crate::instruction::opcode::FLOAT_MIN => "kbc_min_f32",
                    _ => "kbc_max_f32",
                };
                writeln!(
                    output,
                    "    kbc_set_r_f32(r, {rd}, {operation}(kbc_get_r_f32(r, {ra}), kbc_get_r_f32(r, {rb})));"
                )
                .unwrap();
                return Ok(true);
            }
            let (get, set, operation) = match (type4, opcode) {
                (8, 0x3F) => ("kbc_get_f32", "kbc_set_f32", "copysignf"),
                (9, 0x3F) => ("kbc_get_f64", "kbc_set_f64", "copysign"),
                (8, 0x40) => ("kbc_get_f32", "kbc_set_f32", "kbc_min_f32"),
                (9, 0x40) => ("kbc_get_f64", "kbc_set_f64", "kbc_min_f64"),
                (8, 0x41) => ("kbc_get_f32", "kbc_set_f32", "kbc_max_f32"),
                (9, 0x41) => ("kbc_get_f64", "kbc_set_f64", "kbc_max_f64"),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid floating-point type",
                    ));
                }
            };
            writeln!(
                output,
                "    {set}(vr, {rd}, {operation}({get}(vr, {ra}), {get}(vr, {rb})));"
            )
            .unwrap();
        }
        crate::instruction::opcode::FLOAT_ROUND => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let mode = word & 0x3;
            if type4 == 12 {
                let round = match mode {
                    0 => "floorf",
                    1 => "ceilf",
                    2 => "truncf",
                    _ => "nearbyintf",
                };
                writeln!(
                    output,
                    "    kbc_set_r_f32(r, {rd}, {round}(kbc_get_r_f32(r, {ra})));"
                )
                .unwrap();
                return Ok(true);
            }
            let (get, set, round) = match (type4, mode) {
                (8, 0) => ("kbc_get_f32", "kbc_set_f32", "floorf"),
                (8, 1) => ("kbc_get_f32", "kbc_set_f32", "ceilf"),
                (8, 2) => ("kbc_get_f32", "kbc_set_f32", "truncf"),
                (8, 3) => ("kbc_get_f32", "kbc_set_f32", "nearbyintf"),
                (9, 0) => ("kbc_get_f64", "kbc_set_f64", "floor"),
                (9, 1) => ("kbc_get_f64", "kbc_set_f64", "ceil"),
                (9, 2) => ("kbc_get_f64", "kbc_set_f64", "trunc"),
                (9, 3) => ("kbc_get_f64", "kbc_set_f64", "nearbyint"),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid floating-point rounding mode",
                    ));
                }
            };
            writeln!(output, "    {set}(vr, {rd}, {round}({get}(vr, {ra})));").unwrap();
        }
        crate::instruction::opcode::FLOAT_SET_CONDITION => {
            let condition = word as u8 & 0xF;
            let type4 = ((word >> 8) & 0xF) as u8;
            if type4 == 12 {
                let operator = match condition {
                    0 => "==",
                    1 => "!=",
                    2 => "<",
                    3 => ">=",
                    4 => "<=",
                    5 => ">",
                    _ => {
                        return Err(unsupported(
                            function_index,
                            pc,
                            opcode,
                            "invalid floating-point comparison",
                        ));
                    }
                };
                writeln!(
                    output,
                    "    r[{rd}] = (uint64_t)(kbc_get_r_f32(r, {ra}) {operator} kbc_get_r_f32(r, {rb}));"
                )
                .unwrap();
                return Ok(true);
            }
            let operator = match (type4, condition) {
                (8 | 9, 0) => "==",
                (8 | 9, 1) => "!=",
                (8 | 9, 2) => "<",
                (8 | 9, 3) => ">=",
                (8 | 9, 4) => "<=",
                (8 | 9, 5) => ">",
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid floating-point comparison",
                    ));
                }
            };
            let getter = if type4 == 8 {
                "kbc_get_f32"
            } else {
                "kbc_get_f64"
            };
            writeln!(
                output,
                "    r[{rd}] = (uint64_t)({getter}(vr, {ra}) {operator} {getter}(vr, {rb}));"
            )
            .unwrap();
        }
        crate::instruction::opcode::FLOAT_SELECT => {
            let rc = ((word >> 8) & 0xF) as usize;
            let type4 = ((word >> 4) & 0xF) as u8;
            if type4 == 12 {
                writeln!(
                    output,
                    "    r[{rd}] = (uint32_t)r[r[{rc}] != 0 ? {ra} : {rb}];"
                )
                .unwrap();
                return Ok(true);
            }
            let width = match type4 {
                8 => 4,
                9 => 8,
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid fselect type",
                    ));
                }
            };
            writeln!(
                output,
                "    memcpy(vr[{rd}], vr[r[{rc}] != 0 ? {ra} : {rb}], {width}u);"
            )
            .unwrap();
        }
        crate::instruction::opcode::CONVERT_INT_TO_FLOAT => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let flags = word as u8;
            let source = match (flags >> 1) & 0x3 {
                0 if flags & 1 == 0 => format!("(int64_t)r[{ra}]"),
                0 => format!("r[{ra}]"),
                1 if flags & 1 == 0 => format!("(int32_t)r[{ra}]"),
                1 => format!("(uint32_t)r[{ra}]"),
                2 if flags & 1 == 0 => format!("(int16_t)r[{ra}]"),
                2 => format!("(uint16_t)r[{ra}]"),
                3 if flags & 1 == 0 => format!("(int8_t)r[{ra}]"),
                _ => format!("(uint8_t)r[{ra}]"),
            };
            match type4 {
                8 => writeln!(output, "    kbc_set_f32(vr, {rd}, (float)({source}));").unwrap(),
                9 => writeln!(output, "    kbc_set_f64(vr, {rd}, (double)({source}));").unwrap(),
                12 => writeln!(output, "    kbc_set_r_f32(r, {rd}, (float)({source}));").unwrap(),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid integer-to-float target",
                    ));
                }
            }
        }
        crate::instruction::opcode::CONVERT_FLOAT_TO_INT => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let flags = word as u8;
            let source = match type4 {
                8 => format!("(double)kbc_get_f32(vr, {ra})"),
                9 => format!("kbc_get_f64(vr, {ra})"),
                12 => format!("(double)kbc_get_r_f32(r, {ra})"),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid float-to-integer source",
                    ));
                }
            };
            let width = match (flags >> 1) & 0x3 {
                0 => 64,
                1 => 32,
                2 => 16,
                _ => 8,
            };
            let is_signed = flags & 1 == 0;
            if type4 == 12 && width == 32 {
                writeln!(
                    output,
                    "    r[{rd}] = (uint32_t)kbc_f2i_sat({source}, {width}u, {is_signed});"
                )
                .unwrap();
            } else {
                writeln!(
                    output,
                    "    r[{rd}] = kbc_f2i_sat({source}, {width}u, {is_signed});"
                )
                .unwrap();
            }
        }
        crate::instruction::opcode::CONVERT_FLOAT_TO_FLOAT => {
            let type4 = ((word >> 8) & 0xF) as u8;
            match (type4, word as u8) {
                (12, 0) => writeln!(
                    output,
                    "    kbc_set_r_f32(r, {rd}, (float)kbc_get_f64(vr, {ra}));"
                )
                .unwrap(),
                (9, 1) => writeln!(
                    output,
                    "    kbc_set_f64(vr, {rd}, (double)kbc_get_r_f32(r, {ra}));"
                )
                .unwrap(),
                (8, 0) => writeln!(
                    output,
                    "    kbc_set_f32(vr, {rd}, (float)kbc_get_f64(vr, {ra}));"
                )
                .unwrap(),
                (9, 0) => writeln!(
                    output,
                    "    kbc_set_f64(vr, {rd}, (double)kbc_get_f32(vr, {ra}));"
                )
                .unwrap(),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid floating-point conversion type",
                    ));
                }
            }
        }
        crate::instruction::opcode::PREFETCH => writeln!(output, "    ;").unwrap(),
        crate::instruction::opcode::BYTE_SWAP => {
            let width = match (word >> 8) & 0xF {
                4 | 5 => 4,
                6 | 7 => 8,
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid byte-swap width",
                    ));
                }
            };
            writeln!(output, "    r[{rd}] = kbc_bswap(r[{ra}], {width}u);").unwrap();
        }
        crate::instruction::opcode::ROTATE_LEFT | crate::instruction::opcode::ROTATE_RIGHT => {
            if (word >> 8) & 0xF == 4 {
                let rotate = if opcode == crate::instruction::opcode::ROTATE_LEFT {
                    format!(
                        "((kbc_i32_value_{pc} << kbc_i32_shift_{pc}) | (kbc_i32_value_{pc} >> ((32u - kbc_i32_shift_{pc}) & 31u)))"
                    )
                } else {
                    format!(
                        "((kbc_i32_value_{pc} >> kbc_i32_shift_{pc}) | (kbc_i32_value_{pc} << ((32u - kbc_i32_shift_{pc}) & 31u)))"
                    )
                };
                writeln!(
                    output,
                    "    const uint32_t kbc_i32_value_{pc} = (uint32_t)r[{ra}];\n\
                     \x20   const uint32_t kbc_i32_shift_{pc} = (uint32_t)r[{rb}] & 31u;\n\
                     \x20   r[{rd}] = (uint32_t)(kbc_i32_shift_{pc} == 0 ? kbc_i32_value_{pc} : {rotate});"
                )
                .unwrap();
            } else {
                writeln!(
                    output,
                    "    uint64_t kbc_shift_{pc} = r[{rb}] & 63u;\n\
                         \x20   r[{rd}] = kbc_shift_{pc} == 0 ? r[{ra}] : {};",
                    if opcode == crate::instruction::opcode::ROTATE_LEFT {
                        format!("(r[{ra}] << kbc_shift_{pc}) | (r[{ra}] >> (64u - kbc_shift_{pc}))")
                    } else {
                        format!("(r[{ra}] >> kbc_shift_{pc}) | (r[{ra}] << (64u - kbc_shift_{pc}))")
                    }
                )
                .unwrap();
            }
        }
        crate::instruction::opcode::ALU_OVERFLOW => {
            let rc = ((word >> 8) & 0xF) as usize;
            let operation = word & 0x3;
            let is_signed = word & 0x4 != 0;
            let width32 = word & 0x8 != 0;
            writeln!(
                output,
                "    kbc_alu_result kbc_alu_{pc} = kbc_alu_ovf(r[{ra}], r[{rb}], {operation}u, {is_signed}, {width32});\n\
                     \x20   r[{rd}] = kbc_alu_{pc}.value;\n\
                     \x20   r[{rc}] = (uint64_t)kbc_alu_{pc}.overflow;"
            )
            .unwrap();
        }
        crate::instruction::opcode::PAUSE => crate::aot_vector::emit_pause(output),
        crate::instruction::opcode::PEXT | crate::instruction::opcode::PDEP => writeln!(
            output,
            "    r[{rd}] = {}(r[{ra}], r[{rb}]);",
            if opcode == crate::instruction::opcode::PEXT {
                "kbc_pext"
            } else {
                "kbc_pdep"
            }
        )
        .unwrap(),
        crate::instruction::opcode::CRC32C => {
            let type4 = ((word >> 8) & 0xF) as u8;
            if type4 > 7 {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid crc32c width",
                ));
            }
            let width = 1u32 << (type4 >> 1);
            writeln!(
                output,
                "    r[{rd}] = (uint64_t)kbc_crc32c((uint32_t)r[{ra}], r[{rb}], {width}u);"
            )
            .unwrap();
        }
        _ => unreachable!("unexpected instruction family"),
    }
    Ok(false)
}
