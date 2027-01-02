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
        0x10 => writeln!(output, "    r[{rd}] = r[{ra}];").unwrap(),
        0x11 => {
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
        0x12..=0x16 => {
            let i32_mode = (word >> 8) & 0xF == 4;
            let expression = if i32_mode {
                match opcode {
                    0x12 => format!("(uint32_t)((uint32_t)r[{ra}] + (uint32_t)r[{rb}])"),
                    0x13 => format!("(uint32_t)((uint32_t)r[{ra}] - (uint32_t)r[{rb}])"),
                    0x14 => format!("(uint32_t)((uint32_t)r[{ra}] * (uint32_t)r[{rb}])"),
                    0x15 => format!(
                        "(uint32_t)(((int64_t)(int32_t)(uint32_t)r[{ra}] * (int64_t)(int32_t)(uint32_t)r[{rb}]) >> 32)"
                    ),
                    0x16 => format!(
                        "(uint32_t)(((uint64_t)(uint32_t)r[{ra}] * (uint64_t)(uint32_t)r[{rb}]) >> 32)"
                    ),
                    _ => unreachable!(),
                }
            } else {
                match opcode {
                    0x12 => format!("r[{ra}] + r[{rb}]"),
                    0x13 => format!("r[{ra}] - r[{rb}]"),
                    0x14 => format!("r[{ra}] * r[{rb}]"),
                    0x15 => format!("kbc_mulh_s64(r[{ra}], r[{rb}])"),
                    0x16 => format!("kbc_mulh_u64(r[{ra}], r[{rb}])"),
                    _ => unreachable!(),
                }
            };
            writeln!(output, "    r[{rd}] = {expression};").unwrap();
        }
        0x17..=0x1A => {
            let i32_mode = (word >> 8) & 0xF == 4;
            if i32_mode {
                writeln!(
                    output,
                    "    if ((uint32_t)r[{rb}] == 0) kbc_fail(\"integer division by zero\");"
                )
                .unwrap();
                if opcode == 0x17 {
                    writeln!(
                        output,
                        "    if ((int32_t)(uint32_t)r[{ra}] == INT32_MIN && (int32_t)(uint32_t)r[{rb}] == -1) kbc_fail(\"signed integer division overflow\");"
                    )
                    .unwrap();
                }
            } else if opcode == 0x18 || opcode == 0x1A {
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
                    0x17 => format!(
                        "(uint32_t)((int32_t)(uint32_t)r[{ra}] / (int32_t)(uint32_t)r[{rb}])"
                    ),
                    0x18 => format!("(uint32_t)r[{ra}] / (uint32_t)r[{rb}]"),
                    0x19 => format!(
                        "((int32_t)(uint32_t)r[{ra}] == INT32_MIN && (int32_t)(uint32_t)r[{rb}] == -1) ? 0u : (uint32_t)((int32_t)(uint32_t)r[{ra}] % (int32_t)(uint32_t)r[{rb}])"
                    ),
                    0x1A => format!("(uint32_t)r[{ra}] % (uint32_t)r[{rb}]"),
                    _ => unreachable!(),
                }
            } else {
                match opcode {
                    0x17 => format!("(uint64_t)((int64_t)r[{ra}] / (int64_t)r[{rb}])"),
                    0x18 => format!("r[{ra}] / r[{rb}]"),
                    0x19 => format!("(uint64_t)((int64_t)r[{ra}] % (int64_t)r[{rb}])"),
                    0x1A => format!("r[{ra}] % r[{rb}]"),
                    _ => unreachable!(),
                }
            };
            writeln!(output, "    r[{rd}] = {expression};").unwrap();
        }
        0x1B..=0x1D => {
            if (word >> 8) & 0xF == 4 {
                let operator = match opcode {
                    0x1B => "&",
                    0x1C => "|",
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
                0x1B => "&",
                0x1C => "|",
                _ => "^",
            };
            writeln!(output, "    r[{rd}] = r[{ra}] {operator} r[{rb}];").unwrap();
        }
        0x1E if (word >> 8) & 0xF == 4 => {
            writeln!(output, "    r[{rd}] = (uint32_t)~(uint32_t)r[{ra}];").unwrap()
        }
        0x1E => writeln!(output, "    r[{rd}] = ~r[{ra}];").unwrap(),
        0x1F..=0x21 => {
            let i32_mode = (word >> 8) & 0xF == 4;
            let count = if i32_mode {
                format!("((uint32_t)r[{rb}] & 31u)")
            } else {
                format!("(r[{rb}] & 63u)")
            };
            let expression = if i32_mode {
                match opcode {
                    0x1F => format!("(uint32_t)((uint32_t)r[{ra}] << {count})"),
                    0x20 => format!("(uint32_t)r[{ra}] >> {count}"),
                    0x21 => format!("(uint32_t)((int32_t)(uint32_t)r[{ra}] >> {count})"),
                    _ => unreachable!(),
                }
            } else {
                match opcode {
                    0x1F => format!("r[{ra}] << {count}"),
                    0x20 => format!("r[{ra}] >> {count}"),
                    0x21 => format!("(uint64_t)((int64_t)r[{ra}] >> {count})"),
                    _ => unreachable!(),
                }
            };
            writeln!(output, "    r[{rd}] = {expression};").unwrap();
        }
        0x22 => {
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
        0x23 => {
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
        0x24 => {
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
        0x25 => {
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
        0x26 => {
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
        0x27 => {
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
        0x38..=0x3B => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let operator = match opcode {
                0x38 => "+",
                0x39 => "-",
                0x3A => "*",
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
        0x3C => {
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
        0x3D | 0x3E => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let negate = opcode == 0x3E && word & 1 != 0;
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
        0x3F..=0x41 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            if type4 == 12 {
                let operation = match opcode {
                    0x3F => "copysignf",
                    0x40 => "kbc_min_f32",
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
        0x42 => {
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
        0x43 => {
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
        0x44 => {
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
        0x45 => {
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
        0x46 => {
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
        0x47 => {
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
        0x48 => writeln!(output, "    ;").unwrap(),
        0x49 => {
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
        0x4A | 0x4B => {
            if (word >> 8) & 0xF == 4 {
                let rotate = if opcode == 0x4A {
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
                    if opcode == 0x4A {
                        format!("(r[{ra}] << kbc_shift_{pc}) | (r[{ra}] >> (64u - kbc_shift_{pc}))")
                    } else {
                        format!("(r[{ra}] >> kbc_shift_{pc}) | (r[{ra}] << (64u - kbc_shift_{pc}))")
                    }
                )
                .unwrap();
            }
        }
        0x75 => {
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
        0x7A => crate::aot_vector::emit_pause(output),
        0x7B | 0x7C => writeln!(
            output,
            "    r[{rd}] = {}(r[{ra}], r[{rb}]);",
            if opcode == 0x7B {
                "kbc_pext"
            } else {
                "kbc_pdep"
            }
        )
        .unwrap(),
        0x7D => {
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
