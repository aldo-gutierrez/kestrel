use super::*;

fn module_with_code(code: &[u32]) -> Vec<u8> {
    module_with_memory(code, &[], &[], 0)
}

fn run_gpr_type_program(body: &str, registers: GuestRegisters) -> Result<GuestRegisters, KbcError> {
    let source = format!(
        ".sig main_sig () -> (u64)\n\
         .entry main\n\
         .func main main_sig\n\
         {body}\n\
         ret\n\
         .end\n"
    );
    let mut module = Module::parse(&assemble(&source)?)?;
    module.run_with_registers(registers)
}

fn module_with_import(code: &[u32]) -> Vec<u8> {
    let sigs = [0, 0, 0, 1, 7, 0, 0, 0, 1, 0, 1, 1, 7, 7, 0, 0];
    let imports = [0, 0, 0, 0, 1, 0, 0, 0];
    let strings = b"host_fn\0";
    let funcs = {
        let mut record = [0; FUNCTION_RECORD_SIZE];
        record[4..8].copy_from_slice(&(code.len() as u32).to_le_bytes());
        record
    };
    let mut code_bytes = Vec::with_capacity(code.len() * 4);
    for word in code {
        code_bytes.extend_from_slice(&word.to_le_bytes());
    }
    let sections: [(u32, &[u8], usize); 5] = [
        (5, &sigs, 4),
        (6, &imports, 4),
        (8, &funcs, 8),
        (9, &code_bytes, 4),
        (10, strings, 1),
    ];
    let mut offsets = Vec::new();
    let mut file_size = HEADER_SIZE + sections.len() * DIRECTORY_ENTRY_SIZE;
    for (_, data, alignment) in sections {
        file_size = (file_size + alignment - 1) & !(alignment - 1);
        offsets.push(file_size);
        file_size += data.len();
    }
    let mut bytes = vec![0; file_size];
    bytes[..4].copy_from_slice(b"KBC\0");
    bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
    bytes[24..28].copy_from_slice(&(sections.len() as u32).to_le_bytes());
    bytes[28..32].copy_from_slice(&0u32.to_le_bytes());
    bytes[32..36].copy_from_slice(&(file_size as u32).to_le_bytes());
    for (index, (kind, data, _)) in sections.iter().enumerate() {
        write_section(&mut bytes, index, *kind, offsets[index], data.len());
        bytes[offsets[index]..offsets[index] + data.len()].copy_from_slice(data);
    }
    bytes
}

fn module_with_export() -> Vec<u8> {
    let sigs = [0, 0, 0, 1, 7, 0, 0, 0, 1, 0, 1, 1, 7, 7, 0, 0];
    let exports = [0, 0, 0, 0, 1, 0, 0, 0];
    let strings = b"callback\0";
    let mut funcs = [0; 2 * FUNCTION_RECORD_SIZE];
    funcs[4..8].copy_from_slice(&1u32.to_le_bytes());
    let callback = FUNCTION_RECORD_SIZE;
    funcs[callback..callback + 4].copy_from_slice(&1u32.to_le_bytes());
    funcs[callback + 4..callback + 8].copy_from_slice(&2u32.to_le_bytes());
    funcs[callback + 8..callback + 12].copy_from_slice(&1u32.to_le_bytes());
    funcs[callback + 20..callback + 24].copy_from_slice(&1u32.to_le_bytes());
    let code = [0x0A00_0000, addi(0, 0, 1), 0x0A00_0000];
    let mut code_bytes = Vec::new();
    for word in code {
        code_bytes.extend_from_slice(&word.to_le_bytes());
    }
    let sections: [(u32, &[u8], usize); 5] = [
        (5, &sigs, 4),
        (7, &exports, 4),
        (8, &funcs, 8),
        (9, &code_bytes, 4),
        (10, strings, 1),
    ];
    let mut offsets = Vec::new();
    let mut file_size = HEADER_SIZE + sections.len() * DIRECTORY_ENTRY_SIZE;
    for (_, data, alignment) in sections {
        file_size = (file_size + alignment - 1) & !(alignment - 1);
        offsets.push(file_size);
        file_size += data.len();
    }
    let mut bytes = vec![0; file_size];
    bytes[..4].copy_from_slice(b"KBC\0");
    bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
    bytes[24..28].copy_from_slice(&(sections.len() as u32).to_le_bytes());
    bytes[28..32].copy_from_slice(&0u32.to_le_bytes());
    bytes[32..36].copy_from_slice(&(file_size as u32).to_le_bytes());
    for (index, (kind, data, _)) in sections.iter().enumerate() {
        write_section(&mut bytes, index, *kind, offsets[index], data.len());
        bytes[offsets[index]..offsets[index] + data.len()].copy_from_slice(data);
    }
    bytes
}

fn module_with_callee(entry_code: &[u32], callee_code: &[u32]) -> Vec<u8> {
    let sigs_offset = HEADER_SIZE + 3 * DIRECTORY_ENTRY_SIZE;
    let funcs_offset = sigs_offset + 16;
    let code_offset = funcs_offset + 2 * FUNCTION_RECORD_SIZE;
    let file_size = code_offset + (entry_code.len() + callee_code.len()) * 4;
    let mut bytes = vec![0; file_size];

    bytes[0..4].copy_from_slice(b"KBC\0");
    bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
    bytes[24..28].copy_from_slice(&3u32.to_le_bytes());
    bytes[28..32].copy_from_slice(&0u32.to_le_bytes());
    bytes[32..36].copy_from_slice(&(file_size as u32).to_le_bytes());
    write_section(&mut bytes, 0, 5, sigs_offset, 16);
    write_section(&mut bytes, 1, 8, funcs_offset, 2 * FUNCTION_RECORD_SIZE);
    write_section(
        &mut bytes,
        2,
        9,
        code_offset,
        (entry_code.len() + callee_code.len()) * 4,
    );
    bytes[sigs_offset..sigs_offset + 16]
        .copy_from_slice(&[0, 0, 0, 1, 7, 0, 0, 0, 0, 0, 1, 1, 7, 7, 0, 0]);

    let first_function = funcs_offset;
    bytes[first_function + 4..first_function + 8]
        .copy_from_slice(&(entry_code.len() as u32).to_le_bytes());
    bytes[first_function + 8..first_function + 12].copy_from_slice(&0u32.to_le_bytes());

    let second_function = funcs_offset + FUNCTION_RECORD_SIZE;
    bytes[second_function..second_function + 4]
        .copy_from_slice(&(entry_code.len() as u32).to_le_bytes());
    bytes[second_function + 4..second_function + 8]
        .copy_from_slice(&(callee_code.len() as u32).to_le_bytes());
    bytes[second_function + 8..second_function + 12].copy_from_slice(&1u32.to_le_bytes());

    for (index, word) in entry_code.iter().chain(callee_code).enumerate() {
        let offset = code_offset + index * 4;
        bytes[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
    }
    bytes
}

fn module_with_memory(code: &[u32], rodata: &[u8], data: &[u8], bss_size: usize) -> Vec<u8> {
    let mut sections = Vec::new();
    if !rodata.is_empty() {
        sections.push((1, rodata.to_vec(), 32));
    }
    if !data.is_empty() {
        sections.push((2, data.to_vec(), 32));
    }
    if bss_size != 0 {
        sections.push((3, Vec::new(), bss_size));
    }
    sections.push((5, vec![0, 0, 0, 1, 7, 0, 0, 0], 4));
    let mut function_record = vec![0; FUNCTION_RECORD_SIZE];
    function_record[4..8].copy_from_slice(&(code.len() as u32).to_le_bytes());
    sections.push((8, function_record, 8));
    let mut code_bytes = Vec::with_capacity(code.len() * 4);
    for word in code {
        code_bytes.extend_from_slice(&word.to_le_bytes());
    }
    sections.push((9, code_bytes, 4));

    let directory_end = HEADER_SIZE + sections.len() * DIRECTORY_ENTRY_SIZE;
    let mut offsets = Vec::with_capacity(sections.len());
    let mut file_size = directory_end;
    for (kind, contents, alignment) in &sections {
        if *kind == 3 {
            offsets.push(0);
            continue;
        }
        file_size = (file_size + alignment - 1) & !(alignment - 1);
        offsets.push(file_size);
        file_size += contents.len();
    }

    let mut bytes = vec![0; file_size];

    bytes[0..4].copy_from_slice(b"KBC\0");
    bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
    bytes[6..8].copy_from_slice(&0u16.to_le_bytes());
    bytes[24..28].copy_from_slice(&(sections.len() as u32).to_le_bytes());
    bytes[28..32].copy_from_slice(&0u32.to_le_bytes());
    bytes[32..36].copy_from_slice(&(file_size as u32).to_le_bytes());

    for (index, (kind, contents, _)) in sections.iter().enumerate() {
        let offset = offsets[index];
        let size = if *kind == 3 { bss_size } else { contents.len() };
        write_section(&mut bytes, index, *kind, offset, size);
        if !contents.is_empty() {
            bytes[offset..offset + contents.len()].copy_from_slice(contents);
        }
    }
    bytes
}

fn write_section(bytes: &mut [u8], index: usize, kind: u32, offset: usize, size: usize) {
    let entry = HEADER_SIZE + index * DIRECTORY_ENTRY_SIZE;
    bytes[entry..entry + 4].copy_from_slice(&kind.to_le_bytes());
    bytes[entry + 8..entry + 12].copy_from_slice(&(offset as u32).to_le_bytes());
    bytes[entry + 12..entry + 16].copy_from_slice(&(size as u32).to_le_bytes());
}

fn addi(rd: u32, ra: u32, imm: u32) -> u32 {
    (0x11 << 24) | (rd << 20) | (ra << 16) | ((imm & 0xFFF) << 4)
}

fn vector_r3(opcode: u32, rd: u32, ra: u32, rb: u32, type4: u32) -> u32 {
    (opcode << 24) | (rd << 20) | (ra << 16) | (rb << 12) | (type4 << 8)
}

fn vector_memory(opcode: u32, rd: u32, ra: u32, displacement: u32) -> u32 {
    (opcode << 24) | (rd << 20) | (ra << 16) | ((displacement & 0xFFF) << 4)
}

fn masked_vector_memory(opcode: u32, rd: u32, ra: u32, displacement: u32, type4: u32) -> u32 {
    (opcode << 24) | (rd << 20) | (ra << 16) | ((displacement & 0xFFF) << 4) | type4
}

fn vector_constant(rd: u32, offset: u32) -> u32 {
    (0x30 << 24) | (rd << 20) | (offset & 0x000F_FFFF)
}

fn vector_lane_op(opcode: u32, rd: u32, ra: u32, rb: u32, type4: u32, flags: u32) -> u32 {
    (opcode << 24) | (rd << 20) | (ra << 16) | (rb << 12) | (type4 << 8) | flags
}

fn set_section(bytes: &mut [u8], index: usize, offset: usize, size: usize) {
    let entry = HEADER_SIZE + index * DIRECTORY_ENTRY_SIZE;
    bytes[entry + 8..entry + 12].copy_from_slice(&(offset as u32).to_le_bytes());
    bytes[entry + 12..entry + 16].copy_from_slice(&(size as u32).to_le_bytes());
}

#[test]
fn runs_scalar_program_and_returns_r0() {
    let bytes = module_with_code(&[addi(0, 0, 42), 0x0A00_0000]);
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 42);
}

#[test]
fn executes_vector_constants_addition_and_store() {
    let mut constants = Vec::new();
    for value in 1u32..=8 {
        constants.extend_from_slice(&value.to_le_bytes());
    }
    for value in [10u32, 20, 30, 40, 50, 60, 70, 80] {
        constants.extend_from_slice(&value.to_le_bytes());
    }
    let code = [
        vector_constant(0, 0),
        vector_constant(1, 32),
        vector_r3(0x4D, 0, 0, 1, 4),
        (0x72 << 24) | (1 << 20),
        vector_memory(0x2E, 0, 1, 0),
        (0x28 << 24) | (1 << 16) | (28 << 4) | 5,
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[0; 32], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 88);
}

#[test]
fn executes_unaligned_vector_load_and_store() {
    let code = [
        (0x72 << 24) | (1 << 20),
        addi(1, 1, 1),
        vector_memory(0x2C, 0, 1, 0),
        (0x72 << 24) | (2 << 20),
        addi(2, 2, 32),
        vector_memory(0x2E, 0, 2, 0),
        (0x28 << 24) | (2 << 16) | 5,
        0x0A00_0000,
    ];
    let initial_data = (0u8..64).collect::<Vec<_>>();
    let mut module = Module::parse(&module_with_memory(&code, &[], &initial_data, 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 0x0403_0201);
}

#[test]
fn v128_loads_stores_and_round_trips_with_zeroed_upper_halves() {
    let source = r#"
        .sig main_sig () -> (u64)
        .entry main
        .data
        .align 16
        buffer:
          .u8 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
          .u8 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
        .end
        .func main main_sig
          lea.global r1, buffer
          vload.v128 vr0, [r1]
          vstore.v128 vr0, [r1 + 16]
          vextract.u8.v128 r0, vr0[15]
          ret
        .end
    "#;
    let binary = assemble(source).unwrap();
    let disassembly = disassemble(&binary).unwrap();
    assert!(disassembly.contains("vload.v128"));
    assert_eq!(binary, assemble(&disassembly).unwrap());

    let mut module = Module::parse(&binary).unwrap();
    let result = module
        .run_with_registers(GuestRegisters::default())
        .unwrap();
    assert_eq!(result.gpr[0], 15);
    assert_eq!(&module.globals[..16], &(0u8..16).collect::<Vec<_>>());
    assert_eq!(&module.globals[16..32], &(0u8..16).collect::<Vec<_>>());
    assert!(result.vector[0][16..].iter().all(|byte| *byte == 0));
}

#[test]
fn vshuffle_strict_alias_keeps_canonical_disassembly() {
    let source = r#"
        .sig main_sig () -> ()
        .entry main
        .func main main_sig
          vshuffle128.b.strict vr0, vr1, vr2
          ret
        .end
    "#;
    let binary = assemble(source).unwrap();
    let disassembly = disassemble(&binary).unwrap();
    assert!(disassembly.contains("vshuffle128.b vr0, vr1, vr2"));
    assert_eq!(binary, assemble(&disassembly).unwrap());
}

#[test]
fn v128_masked_load_skips_inactive_lanes_and_aligned_access_requires_16_bytes() {
    let masked_source = r#"
        .sig main_sig () -> (u64)
        .entry main
        .data
        buffer:
          .u32 0x11223344, 0x55667788
        .end
        .func main main_sig
          lea.global r1, buffer
          addi r0, r0, 3
          vmask.from_gpr.i32.v128 vr14, r0
          vload.masked.i32.v128 vr1, [r1]
          vextract.i32.v128 r0, vr1[1]
          ret
        .end
    "#;
    let mut module = Module::parse(&assemble(masked_source).unwrap()).unwrap();
    let result = module
        .run_with_registers(GuestRegisters::default())
        .unwrap();
    assert_eq!(result.gpr[0], 0x5566_7788);
    assert_eq!(vector_read_lane(&result.vector, 1, 2, 4), 0);
    assert_eq!(vector_read_lane(&result.vector, 1, 3, 4), 0);
    assert!(result.vector[1][16..].iter().all(|byte| *byte == 0));

    let misaligned_source = r#"
        .sig main_sig () -> (u64)
        .entry main
        .data
        .align 16
        buffer:
          .zero 32
        .end
        .func main main_sig
          lea.global r1, buffer
          addi r1, r1, 1
          vload.a.v128 vr0, [r1]
          ret
        .end
    "#;
    let mut module = Module::parse(&assemble(misaligned_source).unwrap()).unwrap();
    assert!(
        module
            .run()
            .unwrap_err()
            .0
            .contains("aligned v128 load address is not 16-byte aligned")
    );

    let misaligned_store = misaligned_source.replace("vload.a.v128", "vstore.a.v128");
    let mut module = Module::parse(&assemble(&misaligned_store).unwrap()).unwrap();
    assert!(
        module
            .run()
            .unwrap_err()
            .0
            .contains("aligned v128 store address is not 16-byte aligned")
    );
}

#[test]
fn v128_arithmetic_reduction_and_permute_use_only_low_128_bits() {
    let source = r#"
        .sig main_sig () -> (u64)
        .entry main
        .func main main_sig
          vadd.i32.v128 vr2, vr0, vr1
          vreduce.add.i32.v128 vr3, vr0
          vpermute.i32.v128 vr4, vr0, vr5
          vextract.i32.v128 r0, vr2[3]
          ret
        .end
    "#;
    let mut registers = GuestRegisters::default();
    for (lane, value) in [1u64, 2, 3, 4, 100, 200, 300, 400].into_iter().enumerate() {
        vector_write_lane(&mut registers.vector, 0, lane, 4, value);
    }
    for (lane, value) in [10u64, 20, 30, 40, 0, 0, 0, 0].into_iter().enumerate() {
        vector_write_lane(&mut registers.vector, 1, lane, 4, value);
    }
    for (lane, value) in [3u64, 4, 0, 0, 0, 0, 0, 0].into_iter().enumerate() {
        vector_write_lane(&mut registers.vector, 5, lane, 4, value);
    }

    let mut module = Module::parse(&assemble(source).unwrap()).unwrap();
    let result = module.run_with_registers(registers).unwrap();
    assert_eq!(result.gpr[0], 44);
    assert_eq!(vector_read_lane(&result.vector, 2, 0, 4), 11);
    assert_eq!(vector_read_lane(&result.vector, 2, 3, 4), 44);
    assert!(result.vector[2][16..].iter().all(|byte| *byte == 0));
    assert_eq!(vector_read_lane(&result.vector, 3, 0, 4), 10);
    assert!(result.vector[3][16..].iter().all(|byte| *byte == 0));
    assert_eq!(vector_read_lane(&result.vector, 4, 0, 4), 4);
    assert_eq!(vector_read_lane(&result.vector, 4, 1, 4), 0);
    assert!(result.vector[4][16..].iter().all(|byte| *byte == 0));
}

#[test]
fn v128_masks_shifts_shuffles_and_conversions_use_low_lanes() {
    let source = r#"
        .sig main_sig () -> (u64)
        .entry main
        .func main main_sig
          vshift.gpr.sll.i32.v128 vr2, vr0, r6
          vcmp.lt.s.i32.v128 vr14, vr0, vr1
          vselect.i32.v128 vr3, vr0, vr1
          vmask.to_gpr.i32.v128 r7
          vzip.lo.i32.v128 vr4, vr0, vr1
          vreverse.i32.v128 vr5, vr0
          vcvt.i2f.s.f32.v128 vr8, vr0
          vcvt.f2i.sat.s.f32.v128 vr9, vr8
          vcvt.widen.lo.i8.v128 vr10, vr7
          vcvt.widen.hi.i8.v128 vr11, vr7
          vcvt.narrow.wrap.i16.v128 vr12, vr10, vr11
          vpopcnt.i8.v128 vr13, vr7
          ret
        .end
    "#;
    let mut registers = GuestRegisters::default();
    for (lane, value) in [1u64, 2, 3, 4, 100, 200, 300, 400].into_iter().enumerate() {
        vector_write_lane(&mut registers.vector, 0, lane, 4, value);
    }
    for (lane, value) in [2u64, 1, 4, 3, 0, 0, 0, 0].into_iter().enumerate() {
        vector_write_lane(&mut registers.vector, 1, lane, 4, value);
    }
    registers.gpr[6] = 1;
    registers.vector[5][16..].fill(0xFF);
    for (index, byte) in (1u8..=16).enumerate() {
        registers.vector[7][index] = byte;
    }
    registers.vector[7][16..].fill(0xFF);

    let mut module = Module::parse(&assemble(source).unwrap()).unwrap();
    let result = module.run_with_registers(registers).unwrap();
    assert_eq!(result.gpr[7], 0b0101);
    assert_eq!(vector_read_lane(&result.vector, 2, 3, 4), 8);
    assert_eq!(vector_read_lane(&result.vector, 3, 0, 4), 1);
    assert_eq!(vector_read_lane(&result.vector, 3, 1, 4), 1);
    assert_eq!(vector_read_lane(&result.vector, 3, 2, 4), 3);
    assert_eq!(vector_read_lane(&result.vector, 3, 3, 4), 3);
    assert_eq!(
        (0..4)
            .map(|lane| vector_read_lane(&result.vector, 4, lane, 4))
            .collect::<Vec<_>>(),
        vec![1, 2, 2, 1]
    );
    assert_eq!(
        (0..4)
            .map(|lane| vector_read_lane(&result.vector, 5, lane, 4))
            .collect::<Vec<_>>(),
        vec![4, 3, 2, 1]
    );
    assert_eq!(
        (0..4)
            .map(|lane| vector_read_lane(&result.vector, 9, lane, 4))
            .collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );
    assert_eq!(&result.vector[12][..16], &(1u8..=16).collect::<Vec<_>>());
    assert_eq!(vector_read_lane(&result.vector, 13, 0, 1), 1);
    assert_eq!(vector_read_lane(&result.vector, 13, 2, 1), 2);
    for register in [2, 3, 4, 5, 8, 9, 10, 11, 12, 13, 14] {
        assert!(
            result.vector[register][16..].iter().all(|byte| *byte == 0),
            "V128 result in vr{register} must clear its upper half"
        );
    }
}

#[test]
fn v128_fma_sqrt_sign_average_and_byte_shuffle_clear_upper_halves() {
    let source = r#"
        .sig main_sig () -> (u64)
        .entry main
        .func main main_sig
          vfmadd.f32.v128 vr3, vr0, vr1, vr2
          vfsqrt.f32.v128 vr4, vr1
          vabs.i32.v128 vr7, vr5
          vneg.i32.v128 vr8, vr5
          vavg.i32.v128 vr9, vr5, vr6
          vshuffle128.b.v128 vr12, vr10, vr11
          vextract.f32.v128 r0, vr3[3]
          ret
        .end
    "#;
    let mut registers = GuestRegisters::default();
    for (register, values) in [
        (0, [2.0f32, 3.0, 4.0, 5.0]),
        (1, [4.0f32, 9.0, 16.0, 25.0]),
        (2, [1.0f32, 1.0, 1.0, 1.0]),
    ] {
        for (lane, value) in values.into_iter().enumerate() {
            vector_write_lane(
                &mut registers.vector,
                register,
                lane,
                4,
                u64::from(value.to_bits()),
            );
        }
        registers.vector[register][16..].fill(0xFF);
    }
    for (lane, value) in [-2i32, -3, -4, -5, -100, -100, -100, -100]
        .into_iter()
        .enumerate()
    {
        vector_write_lane(&mut registers.vector, 5, lane, 4, value as u32 as u64);
    }
    for (lane, value) in [0i32, 8, 10, 12, 100, 100, 100, 100]
        .into_iter()
        .enumerate()
    {
        vector_write_lane(&mut registers.vector, 6, lane, 4, value as u32 as u64);
    }
    for index in 0..32 {
        registers.vector[10][index] = index as u8;
        registers.vector[11][index] = (15 - index % 16) as u8;
    }

    let mut module = Module::parse(&assemble(source).unwrap()).unwrap();
    let result = module.run_with_registers(registers).unwrap();
    assert_eq!(result.gpr[0], u64::from(126.0f32.to_bits()));
    assert_eq!(
        (0..4)
            .map(|lane| f32::from_bits(vector_read_lane(&result.vector, 3, lane, 4) as u32))
            .collect::<Vec<_>>(),
        vec![9.0, 28.0, 65.0, 126.0]
    );
    assert_eq!(
        (0..4)
            .map(|lane| f32::from_bits(vector_read_lane(&result.vector, 4, lane, 4) as u32))
            .collect::<Vec<_>>(),
        vec![2.0, 3.0, 4.0, 5.0]
    );
    assert_eq!(vector_read_lane(&result.vector, 7, 0, 4), 2);
    assert_eq!(vector_read_lane(&result.vector, 8, 0, 4), 2);
    assert_eq!(
        vector_read_lane(&result.vector, 9, 0, 4),
        (-1i32) as u32 as u64
    );
    assert_eq!(
        &result.vector[12][..16],
        &(0u8..16).rev().collect::<Vec<_>>()
    );
    for register in [3, 4, 7, 8, 9, 12] {
        assert!(result.vector[register][16..].iter().all(|byte| *byte == 0));
    }
}

#[test]
fn v128_masked_gather_aliasing_and_dot4_use_four_active_result_lanes() {
    let source = r#"
        .sig main_sig () -> (u64)
        .entry main
        .data
        buffer:
          .u32 100, 200
        .end
        .func main main_sig
          lea.global r1, buffer
          addi r0, r0, 3
          vmask.from_gpr.i32.v128 vr14, r0
          vgather.i32.s.masked.v128 vr1, [r1 + vr1 * 4]
          vdot4.s8s8.wrap.v128 vr4, vr0, vr3, vr1
          vextract.i32.v128 r0, vr4[0]
          ret
        .end
    "#;
    let mut registers = GuestRegisters::default();
    for lane in 0..16 {
        registers.vector[0][lane] = 1;
        registers.vector[3][lane] = 2;
    }
    registers.vector[0][16..].fill(0xFF);
    registers.vector[3][16..].fill(0xFF);
    for (lane, index) in [0u64, 1, 0xFFFF, 0xFFFF].into_iter().enumerate() {
        vector_write_lane(&mut registers.vector, 1, lane, 4, index);
    }
    registers.vector[1][16..].fill(0xFF);

    let mut module = Module::parse(&assemble(source).unwrap()).unwrap();
    let result = module.run_with_registers(registers).unwrap();
    assert_eq!(result.gpr[0], 108);
    assert_eq!(vector_read_lane(&result.vector, 4, 0, 4), 108);
    assert_eq!(vector_read_lane(&result.vector, 4, 1, 4), 208);
    assert_eq!(vector_read_lane(&result.vector, 4, 2, 4), 8);
    assert_eq!(vector_read_lane(&result.vector, 4, 3, 4), 8);
    assert!(result.vector[4][16..].iter().all(|byte| *byte == 0));
}

#[test]
fn v128_call_arguments_returns_and_exception_payloads_zero_upper_halves() {
    let call_source = r#"
        .sig main_sig () -> (u64)
        .sig vector_sig (v128) -> (v128)
        .entry main
        .func main main_sig
          call worker
          ret
        .end
        .func worker vector_sig
          ret
        .end
    "#;
    let call_binary = assemble(call_source).unwrap();
    let call_disassembly = disassemble(&call_binary).unwrap();
    assert_eq!(call_binary, assemble(&call_disassembly).unwrap());
    let mut registers = GuestRegisters::default();
    registers.vector[0][..16].copy_from_slice(&[0x5A; 16]);
    registers.vector[0][16..].copy_from_slice(&[0xA5; 16]);
    let mut module = Module::parse(&call_binary).unwrap();
    let result = module.run_with_registers(registers).unwrap();
    assert_eq!(&result.vector[0][..16], &[0x5A; 16]);
    assert!(result.vector[0][16..].iter().all(|byte| *byte == 0));

    let exception_source = r#"
        .sig main_sig () -> (u64)
        .sig payload_sig (v128) -> ()
        .tag payload payload_sig local
        .entry main
        .func main main_sig
          .eh_region try_start try_end { catch payload -> caught }
        try_start:
          eh.throw payload
        try_end:
          ret
        caught:
          ret
        .end
    "#;
    let mut registers = GuestRegisters::default();
    registers.vector[0][16..].copy_from_slice(&[0xA5; 16]);
    let mut module = Module::parse(&assemble(exception_source).unwrap()).unwrap();
    let result = module.run_with_registers(registers).unwrap();
    assert!(result.vector[0][16..].iter().all(|byte| *byte == 0));
}

#[test]
fn v128_aliases_and_signatures_are_always_enabled() {
    let source = r#"
        .sig main_sig () -> (u64)
        .entry main
        .func main main_sig
          vadd.i32.v128 vr0, vr1, vr2
          ret
        .end
    "#;
    assert!(Module::parse(&assemble(source).unwrap()).is_ok());

    let signature_source = r#"
        .sig main_sig () -> (v128)
        .entry main
        .func main main_sig
          ret
        .end
    "#;
    assert!(Module::parse(&assemble(signature_source).unwrap()).is_ok());

    let extern_vector = r#"
        .sig callback extern_c (v128) -> ()
        .entry none
        .func callback callback extern_c
          ret
        .end
    "#;
    assert!(
        assemble(extern_vector)
            .unwrap_err()
            .0
            .contains("extern c signature cannot use v128")
    );

    let tail_with_stack_vector_args = r#"
        .sig main_sig () -> ()
        .sig target_sig (v128, v128, v128, v128, v128, v128, v128, v128, v128) -> ()
        .entry main
        .func main main_sig
          call.tail target
        .end
        .func target target_sig
          ret
        .end
    "#;
    assert!(
        assemble(tail_with_stack_vector_args)
            .unwrap_err()
            .0
            .contains("unsupported signature")
    );

    let invalid_v128_lane = r#"
        .sig main_sig () -> (u64)
        .entry main
        .func main main_sig
          vextract.i32.v128 r0, vr1[4]
          ret
        .end
    "#;
    assert!(
        assemble(invalid_v128_lane)
            .unwrap_err()
            .0
            .contains("extract lane is out of range")
    );
}

#[test]
fn executes_vector_f32_arithmetic() {
    let mut constants = Vec::new();
    for _ in 0..8 {
        constants.extend_from_slice(&1.5f32.to_bits().to_le_bytes());
    }
    for _ in 0..8 {
        constants.extend_from_slice(&2.25f32.to_bits().to_le_bytes());
    }
    let code = [
        vector_constant(0, 0),
        vector_constant(1, 32),
        vector_r3(0x4D, 2, 0, 1, 8),
        (0x72 << 24) | (1 << 20),
        vector_memory(0x2E, 2, 1, 0),
        (0x28 << 24) | (1 << 16) | 5,
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[0; 32], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 3.75f32.to_bits() as u64);
}

#[test]
fn executes_vector_float_divide_and_square_root() {
    let mut constants = Vec::new();
    for value in [9.0f32, 16.0, 25.0, 36.0, 49.0, 64.0, 81.0, 100.0] {
        constants.extend_from_slice(&value.to_bits().to_le_bytes());
    }
    for value in [3.0f32, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0] {
        constants.extend_from_slice(&value.to_bits().to_le_bytes());
    }
    let code = [
        vector_constant(0, 0),
        vector_constant(1, 32),
        vector_r3(0x50, 0, 0, 1, 8),
        vector_r3(0x52, 0, 0, 0, 8),
        (0x72 << 24) | (1 << 20),
        vector_memory(0x2E, 0, 1, 0),
        (0x28 << 24) | (1 << 16) | (4 << 4) | 5,
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[0; 32], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 2.0f32.to_bits() as u64);
}

#[test]
fn executes_vector_fused_multiply_add() {
    let mut constants = Vec::new();
    for value in [2.0f32; 8] {
        constants.extend_from_slice(&value.to_bits().to_le_bytes());
    }
    for value in [3.0f32; 8] {
        constants.extend_from_slice(&value.to_bits().to_le_bytes());
    }
    for value in [4.0f32; 8] {
        constants.extend_from_slice(&value.to_bits().to_le_bytes());
    }
    let vfma = (0x51 << 24) | (1 << 12) | (2 << 8) | (8 << 4);
    let code = [
        vector_constant(0, 0),
        vector_constant(1, 32),
        vector_constant(2, 64),
        vfma,
        (0x72 << 24) | (1 << 20),
        vector_memory(0x2E, 0, 1, 0),
        (0x28 << 24) | (1 << 16) | 5,
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[0; 32], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 10.0f32.to_bits() as u64);
}

#[test]
fn executes_vector_integer_absolute_and_negation() {
    let mut constants = Vec::new();
    for value in [-8i32, -4, 4, 8, -16, 16, -32, 32] {
        constants.extend_from_slice(&value.to_le_bytes());
    }
    let code = [
        vector_constant(0, 0),
        vector_r3(0x53, 1, 0, 0, 4),
        vector_r3(0x53, 2, 0, 0, 4) | 1,
        (0x72 << 24) | (1 << 20),
        vector_memory(0x2E, 1, 1, 0),
        addi(1, 1, 32),
        vector_memory(0x2E, 2, 1, 0),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[0; 64], 0)).unwrap();
    module.run().unwrap();
    assert_eq!(
        u32::from_le_bytes(module.globals[..4].try_into().unwrap()),
        8
    );
    assert_eq!(
        u32::from_le_bytes(module.globals[32..36].try_into().unwrap()),
        8
    );
}

#[test]
fn executes_vector_broadcast_extract_and_insert() {
    let mut constants = Vec::new();
    for value in 10u32..18 {
        constants.extend_from_slice(&value.to_le_bytes());
    }
    let code = [
        addi(1, 0, 42),
        vector_lane_op(0x5F, 0, 1, 0, 4, 0),
        vector_lane_op(0x60, 2, 0, 0, 4, 7),
        vector_constant(1, 0),
        vector_lane_op(0x5F, 2, 1, 0, 4, 0x82),
        vector_lane_op(0x60, 3, 2, 0, 4, 0),
        addi(2, 0, 99),
        vector_lane_op(0x61, 1, 1, 2, 4, 3),
        vector_lane_op(0x60, 0, 1, 0, 4, 3),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 99);
}

#[test]
fn executes_vector_insert_from_low_vector_lane_and_extracts_to_vector() {
    let mut constants = Vec::new();
    for value in 1u32..=8 {
        constants.extend_from_slice(&value.to_le_bytes());
    }
    for value in 90u32..98 {
        constants.extend_from_slice(&value.to_le_bytes());
    }
    let code = [
        vector_constant(0, 0),
        vector_constant(1, 32),
        vector_lane_op(0x61, 0, 0, 1, 4, 0x84),
        vector_lane_op(0x60, 2, 0, 0, 4, 0x84),
        vector_lane_op(0x60, 0, 2, 0, 4, 0),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 90);
}

#[test]
fn executes_vector_integer_float_conversions() {
    let mut constants = Vec::new();
    for value in [-5i32, -4, 3, 4, 5, 6, 7, 8] {
        constants.extend_from_slice(&value.to_le_bytes());
    }
    let code = [
        vector_constant(0, 0),
        vector_lane_op(0x68, 1, 0, 0, 8, 0),
        vector_lane_op(0x69, 0, 1, 0, 8, 0),
        vector_lane_op(0x60, 0, 0, 0, 4, 0),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, (-5i32) as u32 as u64);
}

#[test]
fn saturates_vector_float_to_unsigned_integer() {
    let mut constants = Vec::new();
    for _ in 0..8 {
        constants.extend_from_slice(&f32::MAX.to_bits().to_le_bytes());
    }
    let code = [
        vector_constant(0, 0),
        vector_lane_op(0x69, 1, 0, 0, 8, 1),
        vector_lane_op(0x60, 0, 1, 0, 4, 0),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, u32::MAX as u64);
}

#[test]
fn reverses_vector_lanes() {
    let mut constants = Vec::new();
    for value in 1u32..=8 {
        constants.extend_from_slice(&value.to_le_bytes());
    }
    let code = [
        vector_constant(0, 0),
        vector_lane_op(0x64, 1, 0, 0, 4, 0),
        vector_lane_op(0x60, 0, 1, 0, 4, 0),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 8);
}

#[test]
fn computes_signed_and_unsigned_vector_rounding_averages() {
    let mut constants = Vec::new();
    for _ in 0..8 {
        constants.extend_from_slice(&(-2i32).to_le_bytes());
    }
    for _ in 0..8 {
        constants.extend_from_slice(&(-1i32).to_le_bytes());
    }
    let signed = [
        vector_constant(0, 0),
        vector_constant(1, 32),
        vector_lane_op(0x6C, 2, 0, 1, 4, 0),
        vector_lane_op(0x60, 0, 2, 0, 4, 0),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&signed, &constants, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, u32::MAX as u64);

    constants.clear();
    for _ in 0..8 {
        constants.extend_from_slice(&u32::MAX.to_le_bytes());
    }
    for _ in 0..8 {
        constants.extend_from_slice(&u32::MAX.to_le_bytes());
    }
    let unsigned = [
        vector_constant(0, 0),
        vector_constant(1, 32),
        vector_lane_op(0x6C, 2, 0, 1, 5, 0),
        vector_lane_op(0x60, 0, 2, 0, 4, 0),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&unsigned, &constants, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, u32::MAX as u64);
}

#[test]
fn executes_vector_horizontal_reductions() {
    let mut constants = vec![250u8, 10];
    constants.resize(32, 0);
    let sum = [
        vector_constant(0, 0),
        vector_lane_op(0x67, 1, 0, 0, 1, 0),
        vector_lane_op(0x60, 0, 1, 0, 1, 0),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&sum, &constants, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 4);

    constants.clear();
    constants.extend_from_slice(&[0x80u8, 0x7F]);
    constants.resize(32, 0);
    let signed_min = [
        vector_constant(0, 0),
        vector_lane_op(0x67, 1, 0, 0, 0, 1),
        vector_lane_op(0x60, 0, 1, 0, 0, 0),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&signed_min, &constants, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 0x80);

    constants.clear();
    constants.extend_from_slice(&[0x0F, 0x33, 0x55]);
    constants.resize(32, 0);
    let xor = [
        vector_constant(0, 0),
        vector_lane_op(0x67, 1, 0, 0, 0, 5),
        vector_lane_op(0x60, 0, 1, 0, 0, 0),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&xor, &constants, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 0x69);

    constants.clear();
    for value in [1.5f32, 3.5, -2.0, 0.0, 0.0, 0.0, 0.0, 0.0] {
        constants.extend_from_slice(&value.to_bits().to_le_bytes());
    }
    let float_sum = [
        vector_constant(0, 0),
        vector_lane_op(0x67, 1, 0, 0, 8, 0),
        vector_lane_op(0x60, 0, 1, 0, 8, 0),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&float_sum, &constants, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 3.0f32.to_bits() as u64);

    let float_max = [
        vector_constant(0, 0),
        vector_lane_op(0x67, 1, 0, 0, 8, 2),
        vector_lane_op(0x60, 0, 1, 0, 8, 0),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&float_max, &constants, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 3.5f32.to_bits() as u64);
}

#[test]
fn executes_vector_zip_unzip_per_128_bit_half() {
    let mut vr = [[0u8; 32]; 16];
    for lane in 0..8 {
        vector_write_lane(&mut vr, 1, lane, 4, lane as u64);
        vector_write_lane(&mut vr, 2, lane, 4, (10 + lane) as u64);
    }

    execute_vector_zip(&mut vr, 0x62, 0, 1, 2, 4, 0, 32).unwrap();
    assert_eq!(
        (0..8)
            .map(|lane| vector_read_lane(&vr, 0, lane, 4))
            .collect::<Vec<_>>(),
        vec![0, 10, 1, 11, 4, 14, 5, 15]
    );
    execute_vector_zip(&mut vr, 0x62, 0, 1, 2, 4, 1, 32).unwrap();
    assert_eq!(
        (0..8)
            .map(|lane| vector_read_lane(&vr, 0, lane, 4))
            .collect::<Vec<_>>(),
        vec![2, 12, 3, 13, 6, 16, 7, 17]
    );
    execute_vector_zip(&mut vr, 0x63, 0, 1, 2, 4, 0, 32).unwrap();
    assert_eq!(
        (0..8)
            .map(|lane| vector_read_lane(&vr, 0, lane, 4))
            .collect::<Vec<_>>(),
        vec![0, 2, 10, 12, 4, 6, 14, 16]
    );
    execute_vector_zip(&mut vr, 0x63, 0, 1, 2, 4, 1, 32).unwrap();
    assert_eq!(
        (0..8)
            .map(|lane| vector_read_lane(&vr, 0, lane, 4))
            .collect::<Vec<_>>(),
        vec![1, 3, 11, 13, 5, 7, 15, 17]
    );
}

#[test]
fn executes_vector_permute_and_byte_shuffle() {
    let mut vr = [[0u8; 32]; 16];
    for lane in 0..8 {
        vector_write_lane(&mut vr, 1, lane, 4, (100 + lane) as u64);
        vector_write_lane(&mut vr, 2, lane, 4, (7 - lane) as u64);
    }
    vector_write_lane(&mut vr, 2, 0, 4, 8);
    execute_vector_permute(&mut vr, 0x65, 0, 1, 2, 4, 0, 32).unwrap();
    assert_eq!(vector_read_lane(&vr, 0, 0, 4), 0);
    assert_eq!(
        (1..8)
            .map(|lane| vector_read_lane(&vr, 0, lane, 4))
            .collect::<Vec<_>>(),
        vec![106, 105, 104, 103, 102, 101, 100]
    );

    for (index, byte) in vr[2].iter_mut().enumerate() {
        *byte = (index % 16) as u8;
    }
    vr[2][16] = 0x80;
    execute_vector_permute(&mut vr, 0x66, 0, 1, 2, 0, 0, 32).unwrap();
    for index in 0..16 {
        assert_eq!(vr[0][index], vr[1][(index / 16) * 16 + index % 16]);
    }
    assert_eq!(vr[0][16], 0);
    assert_eq!(vr[0][17], vr[1][17]);
}

#[test]
fn executes_vector_widening_and_narrowing() {
    let mut vr = [[0u8; 32]; 16];
    for lane in 0..32 {
        vector_write_lane(&mut vr, 1, lane, 1, lane as u64);
    }
    execute_vector_widen_narrow(&mut vr, 0x6A, 0, 1, 0, 1, 0, 32).unwrap();
    assert_eq!(vector_read_lane(&vr, 0, 0, 2), 0);
    assert_eq!(vector_read_lane(&vr, 0, 15, 2), 15);
    execute_vector_widen_narrow(&mut vr, 0x6A, 0, 1, 0, 1, 1, 32).unwrap();
    assert_eq!(vector_read_lane(&vr, 0, 0, 2), 16);
    assert_eq!(vector_read_lane(&vr, 0, 15, 2), 31);

    vr[1] = [0; 32];
    vr[2] = [0; 32];
    vector_write_lane(&mut vr, 1, 0, 2, 0x7FFF);
    vector_write_lane(&mut vr, 1, 1, 2, 0x8000);
    vector_write_lane(&mut vr, 1, 2, 2, 0xFFFF);
    vector_write_lane(&mut vr, 2, 0, 2, 0x1234);
    execute_vector_widen_narrow(&mut vr, 0x6B, 0, 1, 2, 2, 1, 32).unwrap();
    assert_eq!(vector_read_lane(&vr, 0, 0, 1), 0x7F);
    assert_eq!(vector_read_lane(&vr, 0, 1, 1), 0x80);
    assert_eq!(vector_read_lane(&vr, 0, 2, 1), 0xFF);
    assert_eq!(vector_read_lane(&vr, 0, 16, 1), 0x7F);

    vr[1] = [0; 32];
    vector_write_lane(&mut vr, 1, 0, 2, 0xFFFF);
    vector_write_lane(&mut vr, 1, 1, 2, 0x8000);
    vector_write_lane(&mut vr, 1, 2, 2, 0x7FFF);
    execute_vector_widen_narrow(&mut vr, 0x6A, 0, 1, 0, 2, 0, 32).unwrap();
    assert_eq!(vector_read_lane(&vr, 0, 0, 4), u32::MAX as u64);
    assert_eq!(vector_read_lane(&vr, 0, 1, 4), 0xFFFF_8000);
    assert_eq!(vector_read_lane(&vr, 0, 2, 4), 0x7FFF);
}

#[test]
fn executes_signed_and_unsigned_extended_multiply_for_all_widths_and_halves() {
    for vector_bytes in [16usize, 32] {
        for type4 in 0u8..=5 {
            let source_width = match type4 {
                0 | 1 => 1,
                2 | 3 => 2,
                _ => 4,
            };
            let bits = source_width * 8;
            let mask = integer_width_mask(bits as u32);
            let signed = type4.is_multiple_of(2);
            let source_lanes = vector_bytes / source_width;
            let half_lanes = source_lanes / 2;

            for half in 0..=1 {
                let mut vr = [[0u8; 32]; 16];
                for lane in 0..source_lanes {
                    let a = if signed {
                        if lane.is_multiple_of(2) {
                            1u64 << (bits - 1)
                        } else {
                            (1u64 << (bits - 1)) - 1
                        }
                    } else if lane.is_multiple_of(2) {
                        mask
                    } else {
                        1u64 << (bits - 1)
                    };
                    let b = if signed {
                        if lane.is_multiple_of(2) {
                            (1u64 << (bits - 1)) - 1
                        } else {
                            1u64 << (bits - 1)
                        }
                    } else if lane.is_multiple_of(2) {
                        3
                    } else {
                        mask
                    };
                    vector_write_lane(&mut vr, 1, lane, source_width, a);
                    vector_write_lane(&mut vr, 2, lane, source_width, b);
                }

                execute_vector_extmul(&mut vr, 0, 1, 2, type4, half, vector_bytes).unwrap();
                for lane in 0..half_lanes {
                    let source_lane = usize::from(half) * half_lanes + lane;
                    let a = vector_read_lane(&vr, 1, source_lane, source_width);
                    let b = vector_read_lane(&vr, 2, source_lane, source_width);
                    let expected = if signed {
                        (sign_extend_width(a, bits as u32) * sign_extend_width(b, bits as u32))
                            as u64
                    } else {
                        a * b
                    } & integer_width_mask((source_width * 16) as u32);
                    assert_eq!(
                        vector_read_lane(&vr, 0, lane, source_width * 2),
                        expected,
                        "type4={type4}, half={half}, vector_bytes={vector_bytes}, lane={lane}"
                    );
                }
                if vector_bytes == 16 {
                    assert!(vr[0][16..].iter().all(|byte| *byte == 0));
                }
            }
        }
    }
}

#[test]
fn executes_pairwise_extended_add_for_all_types_and_widths() {
    for vector_bytes in [16usize, 32] {
        for type4 in 0u8..=3 {
            let source_width = if type4 < 2 { 1 } else { 2 };
            let result_width = source_width * 2;
            let source_lanes = vector_bytes / source_width;
            let signed = type4 & 1 == 0;
            let bits = (source_width * 8) as u32;
            let mask = integer_width_mask(bits);
            let mut vr = [[0u8; 32]; 16];
            for lane in 0..source_lanes {
                let value = match (lane % 4, signed) {
                    (0, true) => 1u64 << (bits - 1),
                    (1, true) => (1u64 << (bits - 1)) - 1,
                    (2, true) => mask,
                    (3, true) => 1,
                    (0, false) => mask,
                    (1, false) => 1u64 << (bits - 1),
                    (2, false) => 0,
                    (3, false) => 1,
                    _ => unreachable!(),
                };
                vector_write_lane(&mut vr, 1, lane, source_width, value);
            }

            execute_vector_extadd_pair(&mut vr, 0, 1, type4, vector_bytes).unwrap();
            for lane in 0..source_lanes / 2 {
                let a = vector_read_lane(&vr, 1, lane * 2, source_width);
                let b = vector_read_lane(&vr, 1, lane * 2 + 1, source_width);
                let expected = if signed {
                    (sign_extend_width(a, bits) + sign_extend_width(b, bits)) as u64
                } else {
                    a + b
                } & integer_width_mask((result_width * 8) as u32);
                assert_eq!(
                    vector_read_lane(&vr, 0, lane, result_width),
                    expected,
                    "type4={type4}, vector_bytes={vector_bytes}, lane={lane}"
                );
            }
            if vector_bytes == 16 {
                assert!(vr[0][16..].iter().all(|byte| *byte == 0));
            }
        }
    }
}

#[test]
fn q15_and_i16_dot_examples_use_qmath_opcodes() {
    let q15_bytes = assemble(include_str!("../examples/instructions/q15mulr_sat.kasm")).unwrap();
    let mut q15_module = Module::parse(&q15_bytes).unwrap();
    assert_eq!(q15_module.version(), (1, 0));
    assert_eq!(q15_module.run().unwrap().r0, 1);
    assert!(
        disassemble(&q15_bytes)
            .unwrap()
            .contains("vq15mulr.sat.i16.v128")
    );

    let dot_bytes = assemble(include_str!("../examples/instructions/i16_dot.kasm")).unwrap();
    let mut dot_module = Module::parse(&dot_bytes).unwrap();
    assert_eq!(dot_module.run().unwrap().r0, 1);
    assert!(
        disassemble(&dot_bytes)
            .unwrap()
            .contains("vdot2.i16.s.v128")
    );
}

#[test]
fn qmath_v256_matches_v128_lane_semantics() {
    let bytes = assemble(include_str!(
        "../examples/conformance/qmath_conformance.kasm"
    ))
    .unwrap();
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 1);
}

#[test]
fn rejects_unsupported_vector_reduction_encoding() {
    let invalid_selector = vector_lane_op(0x67, 1, 0, 0, 4, 6);
    assert!(
        Module::parse(&module_with_code(&[invalid_selector, 0x0A00_0000]))
            .unwrap_err()
            .0
            .contains("invalid vector reduction encoding")
    );

    let float_bitwise = vector_lane_op(0x67, 1, 0, 0, 8, 3);
    assert!(
        Module::parse(&module_with_code(&[float_bitwise, 0x0A00_0000]))
            .unwrap_err()
            .0
            .contains("invalid vector reduction encoding")
    );
}

#[test]
fn executes_vector_variable_arithmetic_shift() {
    let mut constants = Vec::new();
    for value in [-8i32, -4, 4, 8, -16, 16, -32, 32] {
        constants.extend_from_slice(&value.to_le_bytes());
    }
    for _ in 0..8 {
        constants.extend_from_slice(&1u32.to_le_bytes());
    }
    let code = [
        vector_constant(0, 0),
        vector_constant(1, 32),
        vector_r3(0x59, 0, 0, 1, 4) | 2,
        (0x72 << 24) | (2 << 20),
        vector_memory(0x2E, 0, 2, 0),
        (0x28 << 24) | (2 << 16) | (4 << 4) | 5,
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[0; 32], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, (-2i32) as u32 as u64);
}

#[test]
fn executes_vector_uniform_shift_from_gpr() {
    let mut constants = Vec::new();
    for value in 1u32..=8 {
        constants.extend_from_slice(&value.to_le_bytes());
    }
    let code = [
        addi(1, 0, 2),
        vector_constant(0, 0),
        vector_r3(0x58, 0, 0, 1, 4),
        (0x72 << 24) | (2 << 20),
        vector_memory(0x2E, 0, 2, 0),
        (0x28 << 24) | (2 << 16) | 5,
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[0; 32], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 4);
}

#[test]
fn executes_vector_compare_select_and_mask_to_gpr() {
    let mut constants = Vec::new();
    for value in 1u32..=8 {
        constants.extend_from_slice(&value.to_le_bytes());
    }
    for _ in 0..8 {
        constants.extend_from_slice(&4u32.to_le_bytes());
    }
    let vcmp_slt_i32 = (0x5A << 24) | (14 << 20) | (1 << 12) | (4 << 8) | 2;
    let vmask_to_gpr = (0x5D << 24) | (2 << 20) | (4 << 8) | 2;
    let code = [
        vector_constant(0, 0),
        vector_constant(1, 32),
        vcmp_slt_i32,
        vmask_to_gpr,
        (0x72 << 24) | (1 << 20),
        (0x29 << 24) | (2 << 20) | (1 << 16) | 6,
        vector_r3(0x5E, 2, 0, 1, 4),
        addi(1, 1, 8),
        vector_memory(0x2E, 2, 1, 0),
        (0x28 << 24) | (1 << 16) | (12 << 4) | 5,
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[0; 40], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 4);
    assert_eq!(
        u64::from_le_bytes(module.globals[..8].try_into().unwrap()),
        7
    );
}

#[test]
fn executes_vector_tail_mask_and_mask_not() {
    let vtail_mask = (0x5B << 24) | (14 << 20) | (1 << 16) | (4 << 8);
    let vmask_not = (0x5C << 24) | (14 << 20) | (14 << 16) | 3;
    let vmask_to_gpr = (0x5D << 24) | (4 << 8) | 2;
    let code = [
        addi(1, 0, 3),
        vtail_mask,
        vmask_to_gpr,
        vmask_not,
        vmask_to_gpr,
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_code(&code)).unwrap();
    assert_eq!(module.run().unwrap().r0, 0xF8);
}

#[test]
fn masked_vector_load_zeroes_inactive_lanes_without_accessing_them() {
    let tail_mask = (0x5B << 24) | (14 << 20) | (2 << 16) | (4 << 8);
    let compare_equal_zero = (0x5A << 24) | (14 << 20) | (1 << 12) | (4 << 8);
    let mask_to_gpr = (0x5D << 24) | (4 << 8) | 2;
    let code = [
        addi(2, 0, 2),
        tail_mask,
        (0x72 << 24) | (1 << 20),
        masked_vector_memory(0x31, 0, 1, 0, 4),
        vector_constant(1, 0),
        compare_equal_zero,
        mask_to_gpr,
        0x0A00_0000,
    ];
    let initial = [11u32.to_le_bytes(), 22u32.to_le_bytes()].concat();
    let mut module = Module::parse(&module_with_memory(&code, &[0; 32], &initial, 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 0xFC);
}

#[test]
fn masked_vector_store_writes_active_lanes_only() {
    let mut constants = Vec::new();
    for value in 100u32..108 {
        constants.extend_from_slice(&value.to_le_bytes());
    }
    let tail_mask = (0x5B << 24) | (14 << 20) | (2 << 16) | (4 << 8);
    let code = [
        addi(2, 0, 2),
        tail_mask,
        vector_constant(0, 0),
        (0x72 << 24) | (1 << 20),
        masked_vector_memory(0x32, 0, 1, 0, 4),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[0; 8], 0)).unwrap();
    module.run().unwrap();
    assert_eq!(&module.globals[..], &[100, 0, 0, 0, 101, 0, 0, 0]);
}

#[test]
fn masked_vector_load_traps_when_an_active_lane_is_out_of_bounds() {
    let tail_mask = (0x5B << 24) | (14 << 20) | (2 << 16) | (4 << 8);
    let code = [
        addi(2, 0, 3),
        tail_mask,
        (0x72 << 24) | (1 << 20),
        masked_vector_memory(0x31, 0, 1, 0, 4),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &[], &[0; 8], 0)).unwrap();
    assert_eq!(
        module.run().unwrap_err().0,
        "memory load is outside module memory"
    );
}

#[test]
fn vector_mask_test_reports_any_and_all() {
    let all_lanes_active = (0x5B << 24) | (14 << 20) | (1 << 16) | (4 << 8);
    let test_all = (0x5D << 24) | (4 << 8) | 1;
    let code = [addi(1, 0, 8), all_lanes_active, test_all, 0x0A00_0000];
    let mut module = Module::parse(&module_with_code(&code)).unwrap();
    assert_eq!(module.run().unwrap().r0, 1);

    let any_lane_active = (0x5B << 24) | (14 << 20) | (1 << 16) | (4 << 8);
    let test_any = (0x5D << 24) | (4 << 8);
    let code = [addi(1, 0, 1), any_lane_active, test_any, 0x0A00_0000];
    let mut module = Module::parse(&module_with_code(&code)).unwrap();
    assert_eq!(module.run().unwrap().r0, 1);
}

#[test]
fn executes_aligned_vector_load_and_store() {
    let code = [
        (0x72 << 24) | (1 << 20),
        (0x13 << 24) | (2 << 20) | (1 << 12),
        (0x24 << 24) | (2 << 20) | (2 << 16) | (31 << 4),
        (0x12 << 24) | (1 << 20) | (1 << 16) | (2 << 12),
        vector_memory(0x2D, 0, 1, 0),
        vector_memory(0x2F, 0, 1, 0),
        (0x28 << 24) | (1 << 16) | 5,
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &[], &[42; 64], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 0x2A2A_2A2A);
}

#[test]
fn rejects_vector_registers_reserved_for_masks_and_scratch() {
    let code = [vector_r3(0x4D, 14, 0, 1, 4), 0x0A00_0000];
    assert!(
        Module::parse(&module_with_code(&code))
            .unwrap_err()
            .0
            .contains("reserved")
    );
}

#[test]
fn executes_vector_multiply_for_integer_and_floating_point_types() {
    let mut rodata = Vec::new();
    for value in [1.5f32, -2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0] {
        rodata.extend_from_slice(&value.to_le_bytes());
    }
    for value in [2.0f32, 3.5, -1.0, 0.5, 2.0, 2.0, 2.0, 2.0] {
        rodata.extend_from_slice(&value.to_le_bytes());
    }
    for value in [1.5f64, -2.5, 4.0, 8.0] {
        rodata.extend_from_slice(&value.to_le_bytes());
    }
    for value in [4.0f64, 2.0, 0.25, 1.5] {
        rodata.extend_from_slice(&value.to_le_bytes());
    }

    let code = [
        (0x30 << 24) | (1 << 20),
        (0x30 << 24) | (2 << 20) | 32,
        vector_r3(0x4F, 3, 1, 2, 8),
        (0x30 << 24) | (4 << 20) | 64,
        (0x30 << 24) | (5 << 20) | 96,
        vector_r3(0x4F, 6, 4, 5, 9),
        (0x60 << 24) | (1 << 20) | (3 << 16) | (8 << 8) | 1,
        (0x60 << 24) | (2 << 20) | (6 << 16) | (9 << 8) | 1,
        (0x12 << 24) | (1 << 16) | (2 << 12),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &rodata, &[], 0)).unwrap();
    let expected = u64::from((-7.0f32).to_bits()).wrapping_add((-5.0f64).to_bits());
    assert_eq!(module.run().unwrap().r0, expected);

    let invalid_type = [vector_r3(0x4F, 0, 1, 2, 0xA), 0x0A00_0000];
    assert!(
        Module::parse(&module_with_code(&invalid_type))
            .unwrap_err()
            .0
            .contains("invalid vector arithmetic encoding")
    );
}

#[test]
fn executes_narrow_uniform_vector_shifts_and_unsigned_permute() {
    let mut rodata = [0u8; 64];
    rodata[0] = 0x80; // -128i8
    rodata[1] = 0x03;
    // u32 lane indices [1, 0, 0, 0, 0, 0, 0, 0]
    rodata[32..36].copy_from_slice(&1u32.to_le_bytes());

    let sra_i8 = (0x58 << 24) | (2 << 20) | (1 << 16) | (1 << 12) | 2;
    let extract_i8_lane0 = (0x60 << 24) | (3 << 20) | (2 << 16);
    let permute_u32 = vector_r3(0x65, 4, 2, 3, 5);
    let extract_u32_lane0 = (0x60 << 24) | (4 << 20) | (4 << 16) | (5 << 8);
    let code = [
        (0x30 << 24) | (1 << 20),
        (0x30 << 24) | (3 << 20) | 32,
        addi(1, 0, 1),
        sra_i8,
        extract_i8_lane0,
        permute_u32,
        extract_u32_lane0,
        (0x10 << 24) | (3 << 16),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &rodata, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 0xC0);
}

#[test]
fn enforces_ieee754_signed_zero_min_max_and_single_rounded_i2f() {
    // 0x0080_0000_0000_0001u64 is slightly above midpoint for f32 only if not double-rounded?
    // Use exact double-rounding counterexample: (1u64 << 53) + (1u64 << 29) + 1
    // Wait: for f32 (24-bit significand), 2^53 + 2^29 = 0x0020_0000_2000_0000 is exact midpoint
    // between 2^53 and 2^53 + 2^30; adding 1 makes it strictly above midpoint so single-rounded
    // u64 -> f32 rounds UP to 2^53 + 2^30, whereas u64 -> f64 rounds DOWN to 2^53 + 2^29
    // and then f64 -> f32 rounds to EVEN (DOWN to 2^53)!
    let counterexample = (1u64 << 53) + (1u64 << 29) + 1;
    let expected_f32 = (counterexample as f32).to_bits();
    assert_ne!(expected_f32, ((counterexample as f64) as f32).to_bits());

    let mut rodata = Vec::new();
    rodata.extend_from_slice(&counterexample.to_le_bytes());
    rodata.extend_from_slice(&(-0.0f64).to_bits().to_le_bytes());
    rodata.extend_from_slice(&(0.0f64).to_bits().to_le_bytes());

    let code = [
        (0x2A << 24) | (1 << 20),                            // r1 = counterexample
        (0x45 << 24) | (1 << 20) | (1 << 16) | (8 << 8) | 1, // cvt.i2f u64 -> f32 into vr1
        (0x27 << 24) | (2 << 20) | (1 << 16) | (8 << 8) | 1, // bitcast.v2g f32 vr1 -> r2
        (0x2A << 24) | (3 << 20) | 8,                        // r3 = -0.0f64 bits
        (0x2A << 24) | (4 << 20) | 16,                       // r4 = +0.0f64 bits
        (0x27 << 24) | (2 << 20) | (3 << 16) | (9 << 8),     // vr2 = -0.0f64
        (0x27 << 24) | (3 << 20) | (4 << 16) | (9 << 8),     // vr3 = +0.0f64
        (0x40 << 24) | (4 << 20) | (3 << 16) | (2 << 12) | (9 << 8), // fmin(+0.0, -0.0) -> -0.0
        (0x27 << 24) | (5 << 20) | (4 << 16) | (9 << 8) | 1, // r5 = bits(-0.0)
        (0x1C << 24) | (2 << 16) | (5 << 12),                // r0 = r2 | r5
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &rodata, &[], 0)).unwrap();
    assert_eq!(
        module.run().unwrap().r0,
        u64::from(expected_f32) | (-0.0f64).to_bits()
    );
}

#[test]
fn supports_library_modules_debug_cold_flag_and_stack_lea_prefetch() {
    let mut bytes = module_with_export();
    // Set entry_func to 0xFFFFFFFF (library module)
    bytes[28..32].copy_from_slice(&u32::MAX.to_le_bytes());
    let mut lib = Module::parse(&bytes).unwrap();
    assert!(
        lib.run()
            .unwrap_err()
            .0
            .contains("library module has no entry function")
    );
    let mut regs = GuestRegisters::default();
    regs.gpr[0] = 99;
    assert_eq!(lib.call_export("callback", regs).unwrap().gpr[0], 100);

    // Verify a cold .debug section (kind=11, flags=1) is accepted.
    let mut with_debug = module_with_code(&[0x0A00_0000]);
    let section_count = read_u32(&with_debug, 24).unwrap() as usize;
    let old_dir_end = HEADER_SIZE + section_count * DIRECTORY_ENTRY_SIZE;
    with_debug.splice(old_dir_end..old_dir_end, [0u8; DIRECTORY_ENTRY_SIZE]);
    for i in 0..section_count {
        let entry = HEADER_SIZE + i * DIRECTORY_ENTRY_SIZE;
        let offset = read_u32(&with_debug, entry + 8).unwrap();
        if offset != 0 {
            with_debug[entry + 8..entry + 12]
                .copy_from_slice(&(offset + DIRECTORY_ENTRY_SIZE as u32).to_le_bytes());
        }
    }
    let debug_offset = (with_debug.len() + 3) & !3;
    with_debug.resize(debug_offset + 4, 0);
    with_debug[24..28].copy_from_slice(&((section_count + 1) as u32).to_le_bytes());
    let debug_entry = HEADER_SIZE + section_count * DIRECTORY_ENTRY_SIZE;
    with_debug[debug_entry..debug_entry + 4].copy_from_slice(&11u32.to_le_bytes());
    with_debug[debug_entry + 4..debug_entry + 8].copy_from_slice(&1u32.to_le_bytes());
    with_debug[debug_entry + 8..debug_entry + 12]
        .copy_from_slice(&(debug_offset as u32).to_le_bytes());
    with_debug[debug_entry + 12..debug_entry + 16].copy_from_slice(&4u32.to_le_bytes());
    let total_len = with_debug.len() as u32;
    with_debug[32..36].copy_from_slice(&total_len.to_le_bytes());
    assert_eq!(Module::parse(&with_debug).unwrap().run().unwrap().r0, 0);

    let adjust_sp =
        |amount: i32| (0x11 << 24) | (15 << 20) | (15 << 16) | (((amount as u32) & 0xFFF) << 4);
    let lea_sp_16 = (0x2B << 24) | (1 << 20) | (15 << 16) | (16 << 4);
    let prefetch_sp_256 = (0x48 << 24) | (15 << 16) | (256 << 4);
    let store_r2_at_r1 = (0x29 << 24) | (2 << 20) | (1 << 16) | 7;
    let load_r0_at_sp_16 = (0x28 << 24) | (15 << 16) | (16 << 4) | 7;
    let mut stack_mod = module_with_code(&[
        adjust_sp(-32),
        prefetch_sp_256,
        lea_sp_16,
        addi(2, 0, 77),
        store_r2_at_r1,
        load_r0_at_sp_16,
        adjust_sp(32),
        0x0A00_0000,
    ]);
    let sc = read_u32(&stack_mod, 24).unwrap() as usize;
    let funcs_offset = (0..sc)
        .map(|i| HEADER_SIZE + i * DIRECTORY_ENTRY_SIZE)
        .find(|e| read_u32(&stack_mod, *e).unwrap() == 8)
        .map(|e| read_u32(&stack_mod, e + 8).unwrap() as usize)
        .unwrap();
    stack_mod[funcs_offset + 12..funcs_offset + 16].copy_from_slice(&32u32.to_le_bytes());
    let mut module = Module::parse(&stack_mod).unwrap();
    assert_eq!(module.run().unwrap().r0, 77);
}

#[test]
fn rejects_nonzero_unused_fields_in_verifier() {
    // vload with non-zero type4
    assert!(Module::parse(&module_with_code(&[(0x2C << 24) | 1, 0x0A00_0000])).is_err());
    // prefetch with non-zero type4 (bits 3:0)
    assert!(Module::parse(&module_with_code(&[(0x48 << 24) | 1, 0x0A00_0000])).is_err());
    // vfround with non-zero rb
    assert!(
        Module::parse(&module_with_code(&[
            (0x57 << 24) | (1 << 12) | (8 << 8),
            0x0A00_0000
        ]))
        .is_err()
    );
    // vbroadcast with non-zero rb
    assert!(Module::parse(&module_with_code(&[(0x5F << 24) | (1 << 12), 0x0A00_0000])).is_err());
    // atomic.load with non-zero rb
    let atomic_bad = module_with_code(&[(0x33 << 24) | (1 << 12), 0x0A00_0000]);
    assert!(Module::parse(&atomic_bad).is_err());
}

#[test]
fn executes_vcmp_combine_modes_and_gpr_vmask_ops() {
    // 8 x i32 lanes:
    // a = [0, 1, 2, 3, 4, 5, 6, 7]
    // b = [2, 2, 2, 2, 2, 2, 2, 2]
    // c = [5, 5, 5, 5, 5, 5, 5, 5]
    let mut rodata = Vec::new();
    for v in 0..8i32 {
        rodata.extend_from_slice(&v.to_le_bytes());
    }
    for _ in 0..8 {
        rodata.extend_from_slice(&2i32.to_le_bytes());
    }
    for _ in 0..8 {
        rodata.extend_from_slice(&5i32.to_le_bytes());
    }

    // 1) vtail.mask for 6 lanes -> 0b0011_1111
    // 2) vcmp.and (a >= b) -> lanes 2..=5 -> 0b0011_1100
    // 3) vcmp.or  (a == c) -> still 0b0011_1100, then vcmp.xor (a > c) -> lanes 2..=7 -> 0b1111_1100
    // 4) save via vmask.test to_gpr -> r1 = 0b1111_1100
    // 5) vmask.op from_gpr r2 (0b0101_0101) -> vr14 = 0b0101_0101
    // 6) vmask.op and r1 -> 0b0101_0100
    // 7) vmask.op or  r3 (0b0000_0010) -> 0b0101_0110
    // 8) vmask.op xor r3 -> 0b0101_0100
    // 9) vmask.test to_gpr -> r0 = 0b0101_0100 (0x54)
    let vcmp_and_ge = (0x5A << 24) | (14 << 20) | (1 << 16) | (2 << 12) | (4 << 8) | (1 << 4) | 3;
    let vcmp_or_eq = (0x5A << 24) | (14 << 20) | (1 << 16) | (3 << 12) | (4 << 8) | (2 << 4);
    let vcmp_xor_gt = (0x5A << 24) | (14 << 20) | (1 << 16) | (3 << 12) | (4 << 8) | (3 << 4) | 5;
    let vmask_to_gpr = |rd: u32| (0x5D << 24) | (rd << 20) | (4 << 8) | 2;
    let vmask_from_gpr = (0x5C << 24) | (14 << 20) | (2 << 12) | (4 << 8) | 4;
    let vmask_and = (0x5C << 24) | (14 << 20) | (14 << 16) | (1 << 12) | (4 << 8);
    let vmask_or = (0x5C << 24) | (14 << 20) | (14 << 16) | (3 << 12) | (4 << 8) | 1;
    let vmask_xor = (0x5C << 24) | (14 << 20) | (14 << 16) | (3 << 12) | (4 << 8) | 2;

    let code = [
        (0x30 << 24) | (1 << 20),
        (0x30 << 24) | (2 << 20) | 32,
        (0x30 << 24) | (3 << 20) | 64,
        addi(4, 0, 6),
        (0x5B << 24) | (14 << 20) | (4 << 16) | (4 << 8),
        vcmp_and_ge,
        vcmp_or_eq,
        vcmp_xor_gt,
        vmask_to_gpr(1),
        addi(2, 0, 0x55),
        addi(3, 0, 0x02),
        vmask_from_gpr,
        vmask_and,
        vmask_or,
        vmask_xor,
        vmask_to_gpr(0),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &rodata, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 0x54);
}

#[test]
fn rejects_invalid_vcmp_and_vmask_op_encodings() {
    // vcmp with high flags8[7:6] set
    let bad_vcmp = [(0x5A << 24) | (14 << 20) | (4 << 8) | 0x40, 0x0A00_0000];
    assert!(Module::parse(&module_with_code(&bad_vcmp)).is_err());

    // vmask.op with flags == 5
    let bad_op = [(0x5C << 24) | (14 << 20) | (14 << 16) | 5, 0x0A00_0000];
    assert!(Module::parse(&module_with_code(&bad_op)).is_err());

    // vmask.op not with non-zero rb
    let bad_not = [
        (0x5C << 24) | (14 << 20) | (14 << 16) | (1 << 12) | 3,
        0x0A00_0000,
    ];
    assert!(Module::parse(&module_with_code(&bad_not)).is_err());

    // vmask.op from_gpr with non-zero ra
    let bad_from_gpr = [
        (0x5C << 24) | (14 << 20) | (14 << 16) | (4 << 8) | 4,
        0x0A00_0000,
    ];
    assert!(Module::parse(&module_with_code(&bad_from_gpr)).is_err());

    // vmask.op and with rb == sp (r15)
    let bad_sp = [
        (0x5C << 24) | (14 << 20) | (14 << 16) | (15 << 12) | (4 << 8),
        0x0A00_0000,
    ];
    assert!(Module::parse(&module_with_code(&bad_sp)).is_err());
}

#[test]
fn traps_on_misaligned_aligned_vector_load() {
    let code = [
        (0x72 << 24) | (1 << 20),
        addi(1, 1, 1),
        vector_memory(0x2D, 0, 1, 0),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &[], &[0; 64], 0)).unwrap();
    assert_eq!(
        module.run().unwrap_err().0,
        "aligned vector load address is not 32-byte aligned"
    );
}

#[test]
fn traps_on_division_by_zero() {
    let bytes = module_with_code(&[addi(1, 0, 1), (0x18 << 24) | (2 << 20), 0x0A00_0000]);
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap_err().0, "integer division by zero");
}

#[test]
fn rejects_out_of_bounds_branch_before_execution() {
    let bytes = module_with_code(&[(0x02 << 24) | 1, 0x0A00_0000]);
    assert!(
        Module::parse(&bytes)
            .unwrap_err()
            .0
            .contains("branch target is out of bounds")
    );
}

#[test]
fn executes_conditional_branch() {
    let branch_eq_to_return = (0x03 << 24) | (1 << 20) | (1 << 16) | (1 << 4);
    let bytes = module_with_code(&[
        addi(0, 0, 42),
        branch_eq_to_return,
        addi(0, 0, 1),
        0x0A00_0000,
    ]);
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 42);
}

#[test]
fn executes_integer_condition_and_select() {
    let bytes = module_with_code(&[
        addi(0, 0, 6),
        addi(1, 1, 7),
        (0x0B << 24) | (2 << 20) | (1 << 12) | 6,
        (0x0C << 24) | (1 << 12) | (2 << 8),
        0x0A00_0000,
    ]);
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 6);
}

#[test]
fn executes_branch_table_entries_and_default() {
    let mut table = Vec::new();
    table.extend_from_slice(&1u32.to_le_bytes());
    table.extend_from_slice(&4u32.to_le_bytes());
    table.extend_from_slice(&2u32.to_le_bytes());
    let branch_table_r1 = (0x0D << 24) | (1 << 20);
    let code = [
        addi(1, 0, 0),
        branch_table_r1,
        addi(0, 0, 42),
        0x0A00_0000,
        addi(0, 0, 99),
        0x0A00_0000,
    ];
    let mut selected = Module::parse(&module_with_memory(&code, &table, &[], 0)).unwrap();
    assert_eq!(selected.run().unwrap().r0, 42);

    let mut defaulted = Module::parse(&module_with_memory(
        &[
            addi(1, 0, 1),
            branch_table_r1,
            addi(0, 0, 42),
            0x0A00_0000,
            addi(0, 0, 99),
            0x0A00_0000,
        ],
        &table,
        &[],
        0,
    ))
    .unwrap();
    assert_eq!(defaulted.run().unwrap().r0, 99);
}

#[test]
fn executes_checked_32_bit_addition() {
    let mut constants = Vec::new();
    constants.extend_from_slice(&0xFFFF_FFFFu64.to_le_bytes());
    constants.extend_from_slice(&1u64.to_le_bytes());
    let load_left = (0x2A << 24) | (1 << 20);
    let load_right = (0x2A << 24) | (2 << 20) | 8;
    let alu_add_u32 = (0x75 << 24) | (4 << 20) | (1 << 16) | (2 << 12) | (5 << 8) | 8;
    let mov_result = (0x10 << 24) | (4 << 16);
    let mov_overflow = (0x10 << 24) | (5 << 16);
    let code = [load_left, load_right, alu_add_u32, mov_result, 0x0A00_0000];
    let mut result_module = Module::parse(&module_with_memory(&code, &constants, &[], 0)).unwrap();
    assert_eq!(result_module.run().unwrap().r0, 0);

    let code = [
        load_left,
        load_right,
        alu_add_u32,
        mov_overflow,
        0x0A00_0000,
    ];
    let mut overflow_module =
        Module::parse(&module_with_memory(&code, &constants, &[], 0)).unwrap();
    assert_eq!(overflow_module.run().unwrap().r0, 1);
}

#[test]
fn executes_signed_checked_32_bit_addition() {
    let mut constants = Vec::new();
    constants.extend_from_slice(&0x7FFF_FFFFu64.to_le_bytes());
    constants.extend_from_slice(&1u64.to_le_bytes());
    let code = [
        (0x2A << 24) | (1 << 20),
        (0x2A << 24) | (2 << 20) | 8,
        (0x75 << 24) | (4 << 20) | (1 << 16) | (2 << 12) | (5 << 8) | 12,
        (0x10 << 24) | (4 << 16),
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 0xFFFF_FFFF_8000_0000);
}

#[test]
fn executes_scalar_f32_arithmetic_and_bitcasts() {
    let mut constants = Vec::new();
    constants.extend_from_slice(&(1.5f32.to_bits() as u64).to_le_bytes());
    constants.extend_from_slice(&(2.25f32.to_bits() as u64).to_le_bytes());
    let code = [
        (0x2A << 24) | (1 << 20),
        (0x2A << 24) | (2 << 20) | 8,
        (0x27 << 24) | (1 << 16) | (8 << 8),
        (0x27 << 24) | (1 << 20) | (2 << 16) | (8 << 8),
        (0x38 << 24) | (2 << 20) | (1 << 12) | (8 << 8),
        (0x27 << 24) | (2 << 16) | (8 << 8) | 1,
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&code, &constants, &[], 0)).unwrap();
    assert_eq!(module.run().unwrap().r0, 3.75f32.to_bits() as u64);
}

#[test]
fn implements_quiet_float_comparisons_and_minnum_nan_behavior() {
    let mut constants = Vec::new();
    constants.extend_from_slice(&(f32::NAN.to_bits() as u64).to_le_bytes());
    constants.extend_from_slice(&(2.0f32.to_bits() as u64).to_le_bytes());
    let nan_to_vr0 = (0x27 << 24) | (1 << 16) | (8 << 8);
    let two_to_vr1 = (0x27 << 24) | (1 << 20) | (2 << 16) | (8 << 8);
    let fmin_vr2 = (0x40 << 24) | (2 << 20) | (1 << 12) | (8 << 8);
    let result_to_gpr = (0x27 << 24) | (2 << 16) | (8 << 8) | 1;
    let code = [
        (0x2A << 24) | (1 << 20),
        (0x2A << 24) | (2 << 20) | 8,
        nan_to_vr0,
        two_to_vr1,
        fmin_vr2,
        result_to_gpr,
        0x0A00_0000,
    ];
    let mut min_module = Module::parse(&module_with_memory(&code, &constants, &[], 0)).unwrap();
    assert_eq!(min_module.run().unwrap().r0, 2.0f32.to_bits() as u64);

    let fset_ne = (0x43 << 24) | (3 << 20) | (1 << 12) | (8 << 8) | 1;
    let move_result = (0x10 << 24) | (3 << 16);
    let mut compare_module = Module::parse(&module_with_memory(
        &[
            (0x2A << 24) | (1 << 20),
            (0x2A << 24) | (2 << 20) | 8,
            nan_to_vr0,
            two_to_vr1,
            fset_ne,
            move_result,
            0x0A00_0000,
        ],
        &constants,
        &[],
        0,
    ))
    .unwrap();
    assert_eq!(compare_module.run().unwrap().r0, 1);
}

#[test]
fn executes_scalar_float_integer_conversions_with_saturation() {
    let i2f_i8 = (0x45 << 24) | (1 << 16) | (8 << 8) | 6;
    let bitcast_to_gpr = (0x27 << 24) | (8 << 8) | 1;
    let mut i2f = Module::parse(&module_with_code(&[
        addi(1, 0, 123),
        i2f_i8,
        bitcast_to_gpr,
        0x0A00_0000,
    ]))
    .unwrap();
    assert_eq!(i2f.run().unwrap().r0, 123.0f32.to_bits() as u64);

    let mut constants = Vec::new();
    constants.extend_from_slice(&(123.75f32.to_bits() as u64).to_le_bytes());
    let f2i_i8 = (0x46 << 24) | (8 << 8) | 6;
    let mut f2i = Module::parse(&module_with_memory(
        &[
            (0x2A << 24) | (1 << 20),
            (0x27 << 24) | (1 << 16) | (8 << 8),
            f2i_i8,
            0x0A00_0000,
        ],
        &constants,
        &[],
        0,
    ))
    .unwrap();
    assert_eq!(f2i.run().unwrap().r0, 123);
}

#[test]
fn covers_fp_rounding_fma_and_saturating_edge_cases() {
    assert_eq!(round_float64(2.5, 3), 2.0);
    assert_eq!(round_float64(3.5, 3), 4.0);
    assert_eq!(round_float64(-2.5, 3), -2.0);

    let mut vr = [[0u8; 32]; 16];
    write_fp64(&mut vr, 0, 2.0);
    write_fp64(&mut vr, 1, 3.0);
    write_fp64(&mut vr, 2, 4.0);
    let mut regs = [0; 16];
    execute_fp_fma(&mut vr, &mut regs, 3, 0, 1, 2, 0x90).unwrap();
    assert_eq!(read_fp64(&vr, 3), 10.0);

    write_fp32(&mut vr, 4, f32::NAN);
    assert_eq!(execute_f2i(&vr, &regs, 4, 8, 0).unwrap(), 0);
    write_fp64(&mut vr, 4, f64::INFINITY);
    assert_eq!(execute_f2i(&vr, &regs, 4, 9, 6).unwrap(), i8::MAX as u64);
    write_fp64(&mut vr, 4, f64::NEG_INFINITY);
    assert_eq!(
        execute_f2i(&vr, &regs, 4, 9, 6).unwrap(),
        i8::MIN as i64 as u64
    );
    assert_eq!(execute_f2i(&vr, &regs, 4, 9, 7).unwrap(), 0);

    write_fp32(&mut vr, 5, 1.25);
    execute_f2f(&mut vr, &mut regs, 6, 5, 9, 0).unwrap();
    assert_eq!(read_fp64(&vr, 6), 1.25);
}

#[test]
fn executes_conditional_traps_and_performance_hints() {
    let trap_equal_code_42 = (0x76 << 24) | (1 << 20) | (2 << 16) | (42 << 4);
    let mut traps = Module::parse(&module_with_code(&[
        addi(1, 0, 5),
        addi(2, 0, 5),
        trap_equal_code_42,
        0x0A00_0000,
    ]))
    .unwrap();
    assert_eq!(traps.run().unwrap_err().0, "KBC trap 42");

    let mut no_trap = Module::parse(&module_with_code(&[
        addi(1, 0, 5),
        addi(2, 0, 6),
        trap_equal_code_42,
        addi(0, 0, 17),
        0x0A00_0000,
    ]))
    .unwrap();
    assert_eq!(no_trap.run().unwrap().r0, 17);

    let prefetch = (0x48 << 24) | (3 << 4);
    let pause = 0x7A00_0000;
    let mut hints = Module::parse(&module_with_code(&[
        addi(0, 0, 17),
        prefetch,
        pause,
        0x0A00_0000,
    ]))
    .unwrap();
    assert_eq!(hints.run().unwrap().r0, 17);
}

#[test]
fn executes_direct_calls_and_tail_calls() {
    let call_callee = (0x07 << 24) | 1;
    let add_two = addi(0, 0, 2);
    let mut caller = Module::parse(&module_with_callee(
        &[addi(0, 0, 40), call_callee, add_two, 0x0A00_0000],
        &[add_two, 0x0A00_0000],
    ))
    .unwrap();
    assert_eq!(caller.run().unwrap().r0, 44);

    let tail_call_callee = (0x0E << 24) | 1;
    let mut tail_caller = Module::parse(&module_with_callee(
        &[addi(0, 0, 40), tail_call_callee],
        &[add_two, 0x0A00_0000],
    ))
    .unwrap();
    assert_eq!(tail_caller.run().unwrap().r0, 42);

    let read_preserved_register = (0x10 << 24) | (10 << 16);
    let mut preserved_call = Module::parse(&module_with_callee(
        &[addi(10, 0, 9), call_callee, 0x0A00_0000],
        &[read_preserved_register, 0x0A00_0000],
    ))
    .unwrap();
    assert_eq!(preserved_call.run().unwrap().r0, 9);

    let mut preserved_tail_call = Module::parse(&module_with_callee(
        &[addi(10, 0, 9), tail_call_callee],
        &[read_preserved_register, 0x0A00_0000],
    ))
    .unwrap();
    assert_eq!(preserved_tail_call.run().unwrap().r0, 9);
}

#[test]
fn enforces_declared_callee_saved_registers() {
    let mut bytes = module_with_callee(
        &[
            addi(10, 0, 9),
            (0x07 << 24) | 1,
            (0x10 << 24) | (10 << 16),
            0x0A00_0000,
        ],
        &[addi(10, 10, 1), 0x0A00_0000],
    );
    let functions_entry = (0..3)
        .map(|index| HEADER_SIZE + index * DIRECTORY_ENTRY_SIZE)
        .find(|entry| read_u32(&bytes, *entry).unwrap() == 8)
        .unwrap();
    let functions_offset = read_u32(&bytes, functions_entry + 8).unwrap() as usize;
    bytes[functions_offset + FUNCTION_RECORD_SIZE + 16
        ..functions_offset + FUNCTION_RECORD_SIZE + 20]
        .copy_from_slice(&(1u32 << 10).to_le_bytes());

    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 9);
}

#[test]
fn executes_stack_frame_memory_accesses() {
    let adjust_sp =
        |amount: i32| (0x11 << 24) | (15 << 20) | (15 << 16) | (((amount as u32) & 0xFFF) << 4);
    let store_u64 = (0x29 << 24) | (15 << 16) | 7;
    let load_u64 = (0x28 << 24) | (15 << 16) | 7;
    let mut bytes = module_with_code(&[
        adjust_sp(-32),
        addi(0, 0, 42),
        store_u64,
        load_u64,
        adjust_sp(32),
        0x0A00_0000,
    ]);
    let section_count = read_u32(&bytes, 24).unwrap() as usize;
    let functions_offset = (0..section_count)
        .map(|index| HEADER_SIZE + index * DIRECTORY_ENTRY_SIZE)
        .find(|entry| read_u32(&bytes, *entry).unwrap() == 8)
        .map(|entry| read_u32(&bytes, entry + 8).unwrap() as usize)
        .unwrap();
    bytes[functions_offset + 12..functions_offset + 16].copy_from_slice(&32u32.to_le_bytes());

    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 42);
}

#[test]
fn tail_calls_release_the_current_stack_frame() {
    let adjust_sp_minus_32 = (0x11 << 24) | (15 << 20) | (15 << 16) | (0xFE0 << 4);
    let mut bytes = module_with_callee(
        &[adjust_sp_minus_32, addi(0, 0, 40), (0x0E << 24) | 1],
        &[addi(0, 0, 2), 0x0A00_0000],
    );
    let functions_entry = (0..3)
        .map(|index| HEADER_SIZE + index * DIRECTORY_ENTRY_SIZE)
        .find(|entry| read_u32(&bytes, *entry).unwrap() == 8)
        .unwrap();
    let functions_offset = read_u32(&bytes, functions_entry + 8).unwrap() as usize;
    bytes[functions_offset + 12..functions_offset + 16].copy_from_slice(&32u32.to_le_bytes());

    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 42);
}

#[test]
fn rejects_stack_frames_larger_than_function_metadata() {
    let adjust_sp_minus_32 = (0x11 << 24) | (15 << 20) | (15 << 16) | (0xFE0 << 4);
    let mut module = Module::parse(&module_with_code(&[adjust_sp_minus_32, 0x0A00_0000])).unwrap();
    assert!(
        module
            .run()
            .unwrap_err()
            .0
            .contains("frame exceeds .funcs metadata")
    );
}

#[test]
fn executes_indirect_calls_and_function_addresses() {
    let function_address = (0x73 << 24) | (1 << 20) | 1;
    let indirect_call = (0x08 << 24) | (1 << 16);
    let tail_call = (0x0F << 24) | (1 << 16);
    let callee = [addi(0, 0, 42), 0x0A00_0000];

    let mut caller = Module::parse(&module_with_callee(
        &[function_address, indirect_call, 0x0A00_0000],
        &callee,
    ))
    .unwrap();
    assert_eq!(caller.run().unwrap().r0, 42);

    let mut tail_caller =
        Module::parse(&module_with_callee(&[function_address, tail_call], &callee)).unwrap();
    assert_eq!(tail_caller.run().unwrap().r0, 42);

    // Typed call.ind and call.ind.tail targeting .sigs[1] (matching callee) succeed:
    let typed_call_sig1 = (0x08 << 24) | (1 << 20) | (1 << 16) | 1;
    let typed_tail_sig1 = (0x0F << 24) | (1 << 20) | (1 << 16) | 1;
    let mut typed_caller = Module::parse(&module_with_callee(
        &[function_address, typed_call_sig1, 0x0A00_0000],
        &callee,
    ))
    .unwrap();
    assert_eq!(typed_caller.run().unwrap().r0, 42);

    let mut typed_tail_caller = Module::parse(&module_with_callee(
        &[function_address, typed_tail_sig1],
        &callee,
    ))
    .unwrap();
    assert_eq!(typed_tail_caller.run().unwrap().r0, 42);

    // Typed call.ind and call.ind.tail targeting .sigs[0] (mismatched with callee's .sigs[1]) trap:
    let typed_call_sig0 = (0x08 << 24) | (1 << 20) | (1 << 16);
    let typed_tail_sig0 = (0x0F << 24) | (1 << 20) | (1 << 16);
    let mut mismatch_caller = Module::parse(&module_with_callee(
        &[function_address, typed_call_sig0, 0x0A00_0000],
        &callee,
    ))
    .unwrap();
    assert!(
        mismatch_caller
            .run()
            .unwrap_err()
            .0
            .contains("indirect call signature mismatch")
    );

    let mut mismatch_tail = Module::parse(&module_with_callee(
        &[function_address, typed_tail_sig0],
        &callee,
    ))
    .unwrap();
    assert!(
        mismatch_tail
            .run()
            .unwrap_err()
            .0
            .contains("indirect tail-call signature mismatch")
    );

    // Verifier rejects rd >= 2, untyped with non-zero sig16, and out-of-bounds sig16:
    assert!(
        Module::parse(&module_with_callee(
            &[(0x08 << 24) | (2 << 20) | (1 << 16), 0x0A00_0000],
            &callee
        ))
        .is_err()
    );
    assert!(
        Module::parse(&module_with_callee(
            &[(0x08 << 24) | (1 << 16) | 1, 0x0A00_0000],
            &callee
        ))
        .is_err()
    );
    assert!(
        Module::parse(&module_with_callee(
            &[(0x08 << 24) | (1 << 20) | (1 << 16) | 99, 0x0A00_0000],
            &callee
        ))
        .is_err()
    );
}

#[test]
fn rejects_direct_call_to_missing_function() {
    let call_function_one = (0x07 << 24) | 1;
    assert!(
        Module::parse(&module_with_code(&[call_function_one, 0x0A00_0000]))
            .unwrap_err()
            .0
            .contains("call target is out of bounds")
    );
}

#[test]
fn rejects_tail_calls_with_mismatched_return_signatures() {
    let mut bytes = module_with_callee(&[(0x0E << 24) | 1], &[0x0A00_0000]);
    let entry_return_type = HEADER_SIZE + 3 * DIRECTORY_ENTRY_SIZE + 4;
    bytes[entry_return_type] = 6;
    assert!(
        Module::parse(&bytes)
            .unwrap_err()
            .0
            .contains("tail-call return signature mismatch")
    );
}

#[test]
fn enforces_call_stack_and_supported_signature_limits() {
    let recursive_call = (0x07 << 24) | 1;
    let mut recursive = Module::parse(&module_with_callee(
        &[recursive_call, 0x0A00_0000],
        &[recursive_call, 0x0A00_0000],
    ))
    .unwrap();
    assert_eq!(recursive.run().unwrap_err().0, "call stack limit exceeded");

    let mut unsupported_argument =
        module_with_callee(&[(0x07 << 24) | 1, 0x0A00_0000], &[0x0A00_0000]);
    let callee_arg_type = HEADER_SIZE + 3 * DIRECTORY_ENTRY_SIZE + 12;
    unsupported_argument[callee_arg_type] = 0x12;
    assert!(
        Module::parse(&unsupported_argument)
            .unwrap_err()
            .0
            .contains("call uses an unsupported signature")
    );
}

#[test]
fn checks_checked_arithmetic_overflow_boundaries() {
    assert_eq!(
        alu_overflow(u64::MAX, 1, 0, false, false).unwrap(),
        (0, true)
    );
    assert_eq!(
        alu_overflow(0, 1, 1, false, false).unwrap(),
        (u64::MAX, true)
    );
    assert_eq!(
        alu_overflow(i64::MAX as u64, 2, 2, true, false).unwrap(),
        (u64::MAX - 1, true)
    );
    assert_eq!(
        alu_overflow(0x7FFF_FFFF, 1, 0, true, true).unwrap(),
        (0xFFFF_FFFF_8000_0000, true)
    );
    assert_eq!(
        alu_overflow(0xFFFF_FFFF, 2, 2, false, true).unwrap(),
        (0xFFFF_FFFE, true)
    );
}

#[test]
fn executes_byte_swap_and_rotates() {
    let bswap_u32 = (0x49 << 24) | (1 << 16) | (4 << 8);
    let bytes = module_with_code(&[addi(1, 0, 0x1234), bswap_u32, 0x0A00_0000]);
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 0x3402_0000);

    let rol = (0x4A << 24) | (1 << 16) | (2 << 12);
    let ror = (0x4B << 24) | (1 << 16) | (2 << 12);
    let mut module = Module::parse(&module_with_code(&[
        addi(1, 0, 1),
        addi(2, 0, 4),
        rol,
        0x0A00_0000,
    ]))
    .unwrap();
    assert_eq!(module.run().unwrap().r0, 16);

    let mut module = Module::parse(&module_with_code(&[
        addi(1, 0, 16),
        addi(2, 0, 4),
        ror,
        0x0A00_0000,
    ]))
    .unwrap();
    assert_eq!(module.run().unwrap().r0, 1);
}

#[test]
fn rejects_constant_outside_rodata() {
    let bytes = module_with_code(&[(0x2A << 24), 0x0A00_0000]);
    assert!(
        Module::parse(&bytes)
            .unwrap_err()
            .0
            .contains("constant is out of bounds")
    );
}

#[test]
fn rejects_malformed_branch_table_descriptors() {
    let branch_table = 0x0D00_0000;
    let mut short_table = Vec::new();
    short_table.extend_from_slice(&1u32.to_le_bytes());
    short_table.extend_from_slice(&0u32.to_le_bytes());
    assert!(
        Module::parse(&module_with_memory(
            &[branch_table, 0x0A00_0000],
            &short_table,
            &[],
            0
        ))
        .unwrap_err()
        .0
        .contains("branch table entries are out of bounds")
    );

    let mut bad_target = Vec::new();
    bad_target.extend_from_slice(&0u32.to_le_bytes());
    bad_target.extend_from_slice(&2u32.to_le_bytes());
    assert!(
        Module::parse(&module_with_memory(
            &[branch_table, 0x0A00_0000],
            &bad_target,
            &[],
            0
        ))
        .unwrap_err()
        .0
        .contains("branch table target is out of bounds")
    );
}

#[test]
fn loads_constant_from_rodata() {
    let bytes = module_with_memory(
        &[(0x2A << 24), 0x0A00_0000],
        &0x0123_4567_89AB_CDEFi64.to_le_bytes(),
        &[],
        0,
    );
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 0x0123_4567_89AB_CDEF);
}

#[test]
fn applies_data_to_rodata_relocations() {
    let code = [
        (0x72 << 24) | (1 << 20),
        (0x28 << 24) | (1 << 16) | 7,
        0x0A00_0000,
    ];
    let mut bytes = module_with_memory(&code, &[0xAA; 8], &[0; 8], 0);
    let section_count = read_u32(&bytes, 24).unwrap() as usize;
    let directory_entry = HEADER_SIZE + section_count * DIRECTORY_ENTRY_SIZE;
    let relocation_offset = (bytes.len() + 3) & !3;
    bytes.resize(relocation_offset + 16, 0);
    bytes[24..28].copy_from_slice(&((section_count + 1) as u32).to_le_bytes());
    bytes[directory_entry..directory_entry + 4].copy_from_slice(&4u32.to_le_bytes());
    bytes[directory_entry + 8..directory_entry + 12]
        .copy_from_slice(&(relocation_offset as u32).to_le_bytes());
    bytes[directory_entry + 12..directory_entry + 16].copy_from_slice(&16u32.to_le_bytes());
    let file_size = bytes.len() as u32;
    bytes[32..36].copy_from_slice(&file_size.to_le_bytes());
    bytes[relocation_offset..relocation_offset + 4].copy_from_slice(&2u32.to_le_bytes());
    bytes[relocation_offset + 8..relocation_offset + 12].copy_from_slice(&2u32.to_le_bytes());

    let mut module = Module::parse(&bytes).unwrap();
    let rodata_address = module.rodata.as_ptr() as usize as u64;
    assert_eq!(module.run().unwrap().r0, rodata_address);
}

#[test]
fn dispatches_foreign_imports_through_host_interface() {
    struct TestHost;

    impl Host for TestHost {
        fn call_import(
            &mut self,
            name: &str,
            signature: &Signature,
            registers: &mut GuestRegisters,
            memory: &mut GuestMemory<'_>,
        ) -> Result<(), KbcError> {
            assert_eq!(name, "host_fn");
            assert_eq!(signature.argument_types, [7]);
            let slot_addr = registers.gpr[15];
            let slot_val = memory.read_u64(slot_addr)?;
            memory.write_u64(slot_addr, slot_val + 1)?;
            registers.gpr[0] += slot_val;
            Ok(())
        }
    }

    let adjust_sp =
        |amount: i32| (0x11 << 24) | (15 << 20) | (15 << 16) | (((amount as u32) & 0xFFF) << 4);
    let store_r1_at_sp = (0x29 << 24) | (1 << 20) | (15 << 16) | 7;
    let load_r2_at_sp = (0x28 << 24) | (2 << 20) | (15 << 16) | 7;
    let mut bytes = module_with_import(&[
        adjust_sp(-32),
        addi(1, 0, 5),
        store_r1_at_sp,
        addi(0, 0, 31),
        0x0900_0000,
        load_r2_at_sp,
        (0x12 << 24) | (2 << 12),
        adjust_sp(32),
        0x0A00_0000,
    ]);
    let section_count = read_u32(&bytes, 24).unwrap() as usize;
    let funcs_offset = (0..section_count)
        .map(|i| HEADER_SIZE + i * DIRECTORY_ENTRY_SIZE)
        .find(|e| read_u32(&bytes, *e).unwrap() == 8)
        .map(|e| read_u32(&bytes, e + 8).unwrap() as usize)
        .unwrap();
    bytes[funcs_offset + 12..funcs_offset + 16].copy_from_slice(&32u32.to_le_bytes());

    let mut module = Module::parse(&bytes).unwrap();
    assert!(module.run().unwrap_err().0.contains("host is required"));
    // 31 + 5 (read by host) + 6 (written back by host) = 42
    assert_eq!(module.run_with_host(&mut TestHost).unwrap().r0, 42);
}

#[test]
fn binds_typed_extern_c_functions_with_host_registry() {
    extern "C" fn c_add_scaled(a: i32, b: f64) -> f64 {
        f64::from(a) + b
    }

    // sig 0: () -> f64
    // sig 1: extern c (i32, f64) -> f64
    let sigs = [
        0, 0, 0, 1, 9, 0, 0, 0, // sig 0
        1, 0, 2, 1, 4, 9, 9, 0, // sig 1
    ];
    let imports = [0, 0, 0, 0, 1, 0, 0, 0];
    let strings = b"c_add_scaled\0";
    let code = [
        addi(0, 0, 40),
        addi(1, 1, 2),
        (0x45 << 24) | (1 << 16) | (9 << 8), // cvt.i2f i64 -> f64 into vr0
        0x0900_0000,                         // call.ffi 0
        0x0A00_0000,
    ];
    let mut funcs = [0u8; FUNCTION_RECORD_SIZE];
    funcs[4..8].copy_from_slice(&(code.len() as u32).to_le_bytes());
    let mut code_bytes = Vec::new();
    for word in code {
        code_bytes.extend_from_slice(&word.to_le_bytes());
    }
    let sections: [(u32, &[u8], usize); 5] = [
        (5, &sigs, 4),
        (6, &imports, 4),
        (8, &funcs, 8),
        (9, &code_bytes, 4),
        (10, strings, 1),
    ];
    let mut offsets = Vec::new();
    let mut file_size = HEADER_SIZE + sections.len() * DIRECTORY_ENTRY_SIZE;
    for (_, data, alignment) in sections {
        file_size = (file_size + alignment - 1) & !(alignment - 1);
        offsets.push(file_size);
        file_size += data.len();
    }
    let mut bytes = vec![0; file_size];
    bytes[..4].copy_from_slice(b"KBC\0");
    bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
    bytes[24..28].copy_from_slice(&(sections.len() as u32).to_le_bytes());
    bytes[28..32].copy_from_slice(&0u32.to_le_bytes());
    bytes[32..36].copy_from_slice(&(file_size as u32).to_le_bytes());
    for (index, (kind, data, _)) in sections.iter().enumerate() {
        write_section(&mut bytes, index, *kind, offsets[index], data.len());
        bytes[offsets[index]..offsets[index] + data.len()].copy_from_slice(data);
    }

    let mut module = Module::parse(&bytes).unwrap();

    // Missing import fails cleanly:
    let mut empty_host = HostRegistry::new();
    assert!(
        module
            .run_with_registers_and_host(GuestRegisters::default(), &mut empty_host)
            .unwrap_err()
            .0
            .contains("unresolved host import c_add_scaled")
    );

    // Wrong signature fails cleanly:
    let mut wrong_sig_host = HostRegistry::new();
    wrong_sig_host.register_fn("c_add_scaled", |a: i64, b: i64| a + b);
    assert!(
        module
            .run_with_registers_and_host(GuestRegisters::default(), &mut wrong_sig_host)
            .unwrap_err()
            .0
            .contains("host import signature mismatch")
    );

    // Matching extern "C" fn succeeds:
    let mut host = HostRegistry::new();
    host.register_c_fn(
        "c_add_scaled",
        c_add_scaled as extern "C" fn(i32, f64) -> f64,
    );
    let result = module
        .run_with_registers_and_host(GuestRegisters::default(), &mut host)
        .unwrap();
    assert_eq!(
        f64::from_le_bytes(result.vector[0][..8].try_into().unwrap()),
        42.0
    );
}

#[test]
fn passes_stack_overflow_arguments_in_non_tail_calls_and_rejects_them_in_tail_calls() {
    // Signature 0: () -> u64; Signature 1: (9 x u64) -> u64 (9th arg on stack at [sp + 0])
    let sigs = [
        0, 0, 0, 1, 7, 0, 0, 0, // sig 0
        0, 0, 9, 1, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 0, 0, // sig 1
    ];
    let adjust_sp =
        |amount: i32| (0x11 << 24) | (15 << 20) | (15 << 16) | (((amount as u32) & 0xFFF) << 4);
    let store_r8_at_sp = (0x29 << 24) | (8 << 20) | (15 << 16) | 7;
    let load_r8_at_sp = (0x28 << 24) | (8 << 20) | (15 << 16) | 7;
    let build_module = |use_tail_call: bool| {
        let entry_code: Vec<u32> = if use_tail_call {
            vec![(0x0E << 24) | 1]
        } else {
            vec![
                adjust_sp(-32),
                addi(0, 0, 10),
                addi(8, 8, 32),
                store_r8_at_sp,
                (0x07 << 24) | 1,
                adjust_sp(32),
                0x0A00_0000,
            ]
        };
        let callee_code = [load_r8_at_sp, (0x12 << 24) | (8 << 12), 0x0A00_0000];
        let mut funcs = [0u8; 2 * FUNCTION_RECORD_SIZE];
        funcs[4..8].copy_from_slice(&(entry_code.len() as u32).to_le_bytes());
        if !use_tail_call {
            funcs[12..16].copy_from_slice(&32u32.to_le_bytes());
        }
        let c = FUNCTION_RECORD_SIZE;
        funcs[c..c + 4].copy_from_slice(&(entry_code.len() as u32).to_le_bytes());
        funcs[c + 4..c + 8].copy_from_slice(&(callee_code.len() as u32).to_le_bytes());
        funcs[c + 8..c + 12].copy_from_slice(&1u32.to_le_bytes());
        let mut code_bytes = Vec::new();
        for word in entry_code.iter().chain(&callee_code) {
            code_bytes.extend_from_slice(&word.to_le_bytes());
        }
        let sections: [(u32, &[u8], usize); 3] =
            [(5, &sigs, 4), (8, &funcs, 8), (9, &code_bytes, 4)];
        let mut offsets = Vec::new();
        let mut file_size = HEADER_SIZE + sections.len() * DIRECTORY_ENTRY_SIZE;
        for (_, data, alignment) in sections {
            file_size = (file_size + alignment - 1) & !(alignment - 1);
            offsets.push(file_size);
            file_size += data.len();
        }
        let mut bytes = vec![0; file_size];
        bytes[..4].copy_from_slice(b"KBC\0");
        bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
        bytes[24..28].copy_from_slice(&(sections.len() as u32).to_le_bytes());
        bytes[28..32].copy_from_slice(&0u32.to_le_bytes());
        bytes[32..36].copy_from_slice(&(file_size as u32).to_le_bytes());
        for (index, (kind, data, _)) in sections.iter().enumerate() {
            write_section(&mut bytes, index, *kind, offsets[index], data.len());
            bytes[offsets[index]..offsets[index] + data.len()].copy_from_slice(data);
        }
        bytes
    };

    let mut module = Module::parse(&build_module(false)).unwrap();
    assert_eq!(module.run().unwrap().r0, 42);
    assert!(
        Module::parse(&build_module(true))
            .unwrap_err()
            .0
            .contains("call uses an unsupported signature")
    );
}

#[test]
fn invokes_exported_callback_with_guest_registers() {
    let mut module = Module::parse(&module_with_export()).unwrap();
    assert_eq!(module.exports().collect::<Vec<_>>(), [("callback", 1)]);

    let mut registers = GuestRegisters::default();
    registers.gpr[0] = 41;
    let result = module.call_export("callback", registers).unwrap();
    assert_eq!(result.gpr[0], 42);
    assert!(
        module
            .call_export("missing", GuestRegisters::default())
            .unwrap_err()
            .0
            .contains("unknown export")
    );
}

#[test]
fn reads_and_writes_initialized_global_memory() {
    let lea_global_r2 = (0x72 << 24) | (2 << 20);
    let store_u32 = (0x29 << 24) | (1 << 20) | (2 << 16) | 5;
    let load_u32 = (0x28 << 24) | (2 << 16) | 5;
    let bytes = module_with_memory(
        &[
            addi(1, 0, 0x123),
            lea_global_r2,
            store_u32,
            load_u32,
            0x0A00_0000,
        ],
        &[],
        &[0; 4],
        0,
    );
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 0x123);
}

#[test]
fn executes_width_limited_atomics_and_fences() {
    let address_global = (0x72 << 24) | (1 << 20);
    let atomic_load = (0x33 << 24) | (2 << 20) | (1 << 16) | (2 << 3);
    let atomic_store = (0x34 << 24) | (1 << 16) | (2 << 12) | (2 << 3) | 2;
    let atomic_cas = (0x35 << 24) | (3 << 20) | (1 << 16) | (2 << 12) | (4 << 8) | (2 << 3) | 3;
    let atomic_add = (0x36 << 24) | (5 << 20) | (1 << 16) | (4 << 12) | (2 << 3) | (1 << 5) | 4;
    let atomic_fence = (0x37 << 24) | 4;
    let program = [
        address_global,
        atomic_load,
        addi(2, 0, 9),
        atomic_store,
        addi(2, 0, 9),
        addi(4, 0, 12),
        atomic_cas,
        addi(4, 0, 3),
        atomic_add,
        atomic_fence,
        (0x10 << 24) | (5 << 16),
        0x0A00_0000,
    ];
    let bytes = module_with_memory(&program, &[], &5u32.to_le_bytes(), 0);
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 12);
    assert_eq!(
        module
            .load_scalar(module.globals.as_ptr() as usize as u64, 4, false)
            .unwrap(),
        15
    );

    let wrong_expected_cas = (0x35 << 24) | (3 << 20) | (1 << 16) | (2 << 12) | (4 << 8) | (2 << 3);
    let failed_cas = [
        address_global,
        addi(2, 0, 0),
        addi(4, 0, 12),
        wrong_expected_cas,
        (0x10 << 24) | (3 << 16),
        0x0A00_0000,
    ];
    let bytes = module_with_memory(&failed_cas, &[], &5u32.to_le_bytes(), 0);
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 5);
}

#[test]
fn atomics_are_synchronized_across_host_threads() {
    use std::sync::atomic::{AtomicU64, Ordering};

    let atomic_add = (0x36 << 24) | (1 << 16) | (2 << 12) | (3 << 3) | (1 << 5) | 4;
    let bytes = module_with_memory(
        &[
            (0x72 << 24) | (1 << 20),
            addi(2, 0, 1),
            atomic_add,
            0x0A00_0000,
        ],
        &[],
        &0u64.to_le_bytes(),
        0,
    );
    let mut module = Module::parse(&bytes).unwrap();
    let address = module.globals.as_ptr() as usize;
    assert_eq!(address % std::mem::align_of::<AtomicU64>(), 0);

    std::thread::scope(|scope| {
        scope.spawn(move || {
            // SAFETY: the aligned global stays allocated until the scope ends, and every
            // concurrent access to it in this test uses the same atomic type.
            let counter = unsafe { AtomicU64::from_ptr(address as *mut u64) };
            for _ in 0..5_000 {
                counter.fetch_add(1, Ordering::SeqCst);
            }
        });
        for _ in 0..5_000 {
            module.run().unwrap();
        }
    });

    assert_eq!(
        module
            .load_scalar(module.globals.as_ptr() as usize as u64, 8, false)
            .unwrap(),
        10_000
    );
}

#[test]
fn atomics_are_available_in_v1_modules() {
    let bytes = module_with_code(&[(0x37 << 24) | 4, 0x0A00_0000]);
    assert_eq!(Module::parse(&bytes).unwrap().version(), (1, 0));
}

#[test]
fn reads_and_writes_scaled_indexed_global_memory() {
    let lea_global_r2 = (0x72 << 24) | (2 << 20);
    let store_u8_indexed = (0x71 << 24) | (1 << 20) | (2 << 16) | (3 << 12) | (1 << 8) | 1;
    let load_u8_indexed = (0x70 << 24) | (2 << 16) | (3 << 12) | (1 << 8) | 1;
    let bytes = module_with_memory(
        &[
            addi(1, 0, 0x5A),
            addi(3, 0, 1),
            lea_global_r2,
            store_u8_indexed,
            load_u8_indexed,
            0x0A00_0000,
        ],
        &[],
        &[0; 4],
        0,
    );
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 0x5A);
}

#[test]
fn sign_extends_signed_loads_and_zero_extends_unsigned_loads() {
    let lea_global_r1 = (0x72 << 24) | (1 << 20);
    let load_i8 = (0x28 << 24) | (1 << 16);
    let load_u8 = (0x28 << 24) | (1 << 16) | 1;
    let mut signed = Module::parse(&module_with_memory(
        &[lea_global_r1, load_i8, 0x0A00_0000],
        &[],
        &[0x80],
        0,
    ))
    .unwrap();
    assert_eq!(signed.run().unwrap().r0, 0xFFFF_FFFF_FFFF_FF80);

    let mut unsigned = Module::parse(&module_with_memory(
        &[lea_global_r1, load_u8, 0x0A00_0000],
        &[],
        &[0x80],
        0,
    ))
    .unwrap();
    assert_eq!(unsigned.run().unwrap().r0, 0x80);
}

#[test]
fn zero_initializes_bss_and_preserves_instance_globals_between_runs() {
    let lea_global_r2 = (0x72 << 24) | (2 << 20);
    let load_u64 = (0x28 << 24) | (1 << 20) | (2 << 16) | 7;
    let store_u64 = (0x29 << 24) | (1 << 20) | (2 << 16) | 7;
    let mov_r0_r1 = (0x10 << 24) | (1 << 16);
    let program = [
        lea_global_r2,
        load_u64,
        addi(1, 1, 1),
        store_u64,
        mov_r0_r1,
        0x0A00_0000,
    ];
    let mut module = Module::parse(&module_with_memory(&program, &[], &[], 8)).unwrap();
    assert_eq!(module.run().unwrap().r0, 1);
    assert_eq!(module.globals[0], 1);
    assert_eq!(module.run().unwrap().r0, 2);
}

#[test]
fn traps_on_invalid_runtime_memory_access() {
    let load_u8 = (0x28 << 24) | 1;
    let mut module = Module::parse(&module_with_code(&[load_u8, 0x0A00_0000])).unwrap();
    assert_eq!(
        module.run().unwrap_err().0,
        "memory load is outside module memory"
    );
}

#[test]
fn rejects_global_address_outside_module_memory() {
    let lea_global_offset_one = (0x72 << 24) | (1 << 20) | 1;
    let bytes = module_with_memory(&[lea_global_offset_one, 0x0A00_0000], &[], &[0], 0);
    assert!(
        Module::parse(&bytes)
            .unwrap_err()
            .0
            .contains("global address is out of bounds")
    );
}

#[test]
fn rejects_bad_magic() {
    let mut bytes = module_with_code(&[0x0A00_0000]);
    bytes[0] = 0;
    assert_eq!(Module::parse(&bytes).unwrap_err().0, "invalid KBC magic");
}

#[test]
fn supports_flexible_entry_signatures_via_run_with_registers() {
    // 1) Entry with 1 integer argument: parse succeeds, run() rejects, run_with_registers() succeeds.
    let mut with_arg = module_with_code(&[addi(0, 0, 10), 0x0A00_0000]);
    let sigs_offset = HEADER_SIZE + 3 * DIRECTORY_ENTRY_SIZE;
    with_arg[sigs_offset + 2] = 1; // arg_count = 1 (u64), ret_count = 1 (i8)
    let mut module = Module::parse(&with_arg).unwrap();
    assert_eq!(module.entry_signature().unwrap().argument_types, [7]);
    assert!(
        module
            .run()
            .unwrap_err()
            .0
            .contains("entry function requires arguments")
    );
    let mut regs = GuestRegisters::default();
    regs.gpr[0] = 32;
    assert_eq!(module.run_with_registers(regs).unwrap().gpr[0], 42);

    // 2) Void entry () -> (): run() succeeds and returns r0 = 0.
    let mut void_entry = module_with_code(&[addi(0, 0, 99), 0x0A00_0000]);
    void_entry[sigs_offset + 3] = 0; // ret_count = 0
    void_entry[sigs_offset + 4] = 0; // clear padding byte
    let mut void_module = Module::parse(&void_entry).unwrap();
    assert_eq!(void_module.run().unwrap().r0, 0);

    // 3) Float entry () -> f64: run() rejects, run_with_registers() returns vr0.
    let mut float_entry = module_with_code(&[
        addi(1, 0, 42),
        (0x45 << 24) | (1 << 16) | (9 << 8), // cvt.i2f i64 -> f64 into vr0
        0x0A00_0000,
    ]);
    float_entry[sigs_offset + 4] = 9; // ret0 = f64
    let mut float_module = Module::parse(&float_entry).unwrap();
    assert!(
        float_module
            .run()
            .unwrap_err()
            .0
            .contains("return signature requires run_with_registers")
    );
    let out = float_module
        .run_with_registers(GuestRegisters::default())
        .unwrap();
    assert_eq!(
        f64::from_le_bytes(out.vector[0][..8].try_into().unwrap()),
        42.0
    );
}

#[test]
fn rejects_overlapping_sections() {
    let mut bytes = module_with_code(&[0x0A00_0000]);
    let funcs_offset = HEADER_SIZE + 3 * DIRECTORY_ENTRY_SIZE + 8;
    let code_size = 4;
    set_section(&mut bytes, 2, funcs_offset, code_size);
    assert!(
        Module::parse(&bytes)
            .unwrap_err()
            .0
            .contains("sections 8 and 9 overlap")
    );
}

#[test]
fn rejects_non_v1_modules_and_nonzero_reserved_header_bytes() {
    let original = module_with_code(&[0x0A00_0000]);
    for version_minor in [1u16, 2] {
        let mut bytes = original.clone();
        bytes[6..8].copy_from_slice(&version_minor.to_le_bytes());
        assert!(
            Module::parse(&bytes)
                .unwrap_err()
                .0
                .contains("only KBC version 1.0 is supported")
        );
    }

    for offset in [8, 16, 40] {
        let mut bytes = original.clone();
        bytes[offset] = 1;
        assert!(
            Module::parse(&bytes)
                .unwrap_err()
                .0
                .contains("reserved header bytes must be zero")
        );
    }

    assert!(assemble(".cap obsolete\n").is_err());
}

#[test]
fn vector_extensions_are_v1_core_instructions() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.func main main_sig
  vextmul.lo.i16.v128 vr0, vr1, vr2
  ret
.end
";
    let bytes = assemble(source).unwrap();
    assert_eq!(Module::parse(&bytes).unwrap().version(), (1, 0));
    let disassembled = disassemble(&bytes).unwrap();
    assert!(disassembled.contains("vextmul.lo.i16.v128"));
    assert_eq!(assemble(&disassembled).unwrap(), bytes);

    let qmath_source = "\
.sig main_sig () -> (u64)
.entry main
.func main main_sig
  vq15mulr.sat.i16.v128 vr0, vr1, vr2
  vdot2.i16.s.v128 vr3, vr1, vr2
  ret
.end
";
    let qmath_bytes = assemble(qmath_source).unwrap();
    assert_eq!(Module::parse(&qmath_bytes).unwrap().version(), (1, 0));
    let qmath_disassembly = disassemble(&qmath_bytes).unwrap();
    assert!(qmath_disassembly.contains("vq15mulr.sat.i16.v128"));
    assert!(qmath_disassembly.contains("vdot2.i16.s.v128"));
    assert_eq!(assemble(&qmath_disassembly).unwrap(), qmath_bytes);
}

fn build_module_with_sections(
    sections: &[(u32, &[u8], usize)],
    bss_size: usize,
    tbss_size: usize,
) -> Vec<u8> {
    let mut entries: Vec<(u32, &[u8], usize, usize)> = Vec::new();
    for &(kind, data, align) in sections {
        entries.push((kind, data, align, data.len()));
    }
    if bss_size != 0 {
        entries.push((3, &[], 32, bss_size));
    }
    if tbss_size != 0 {
        entries.push((13, &[], 32, tbss_size));
    }
    let mut offsets = Vec::with_capacity(entries.len());
    let mut file_size = HEADER_SIZE + entries.len() * DIRECTORY_ENTRY_SIZE;
    for &(kind, data, align, _) in &entries {
        if kind == 3 || kind == 13 {
            offsets.push(0);
            continue;
        }
        file_size = (file_size + align - 1) & !(align - 1);
        offsets.push(file_size);
        file_size += data.len();
    }
    let mut bytes = vec![0; file_size];
    bytes[0..4].copy_from_slice(b"KBC\0");
    bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
    bytes[6..8].copy_from_slice(&0u16.to_le_bytes());
    bytes[24..28].copy_from_slice(&(entries.len() as u32).to_le_bytes());
    bytes[28..32].copy_from_slice(&0u32.to_le_bytes());
    bytes[32..36].copy_from_slice(&(file_size as u32).to_le_bytes());
    for (index, &(kind, data, _, size)) in entries.iter().enumerate() {
        write_section(&mut bytes, index, kind, offsets[index], size);
        if !data.is_empty() {
            bytes[offsets[index]..offsets[index] + data.len()].copy_from_slice(data);
        }
    }
    bytes
}

#[test]
fn verified_program_instances_have_independent_memory_and_relocations() {
    let rodata = [0u8; 24];
    let data = 7u64.to_le_bytes();
    let tdata = [0u8; 8];
    let mut reloc = [0u8; 64];
    reloc[0..4].copy_from_slice(&1u32.to_le_bytes());
    reloc[16..20].copy_from_slice(&1u32.to_le_bytes());
    reloc[20..24].copy_from_slice(&8u32.to_le_bytes());
    reloc[24..28].copy_from_slice(&1u32.to_le_bytes());
    reloc[32..36].copy_from_slice(&1u32.to_le_bytes());
    reloc[36..40].copy_from_slice(&16u32.to_le_bytes());
    reloc[40..44].copy_from_slice(&3u32.to_le_bytes());
    reloc[48..52].copy_from_slice(&12u32.to_le_bytes());
    reloc[56..60].copy_from_slice(&2u32.to_le_bytes());
    let sigs = [0, 0, 0, 1, 7, 0, 0, 0];
    let mut funcs = [0u8; FUNCTION_RECORD_SIZE];
    funcs[4..8].copy_from_slice(&1u32.to_le_bytes());
    let code = 0x0A00_0000u32.to_le_bytes();
    let bytes = build_module_with_sections(
        &[
            (1, &rodata, 32),
            (2, &data, 32),
            (4, &reloc, 4),
            (5, &sigs, 4),
            (8, &funcs, 8),
            (9, &code, 4),
            (12, &tdata, 32),
        ],
        8,
        0,
    );
    let verified = VerifiedModule::parse(&bytes).unwrap();
    let mut first = verified.instantiate().unwrap();
    let mut second = verified.clone().instantiate().unwrap();
    assert!(Arc::ptr_eq(&first.program, &second.program));

    for instance in [&mut first, &mut second] {
        let relocated_global = u64::from_le_bytes(instance.rodata[..8].try_into().unwrap());
        assert_eq!(relocated_global, instance.globals.as_ptr() as usize as u64);
        let relocated_bss = u64::from_le_bytes(instance.rodata[8..16].try_into().unwrap());
        assert_eq!(relocated_bss, relocated_global + 8);
        assert_eq!(
            u64::from_le_bytes(instance.rodata[16..24].try_into().unwrap()),
            0
        );
        let tls = instance.ensure_current_tls().unwrap();
        let relocated_rodata = instance.load_scalar(tls, 8, false).unwrap();
        assert_eq!(relocated_rodata, instance.rodata.as_ptr() as usize as u64);
    }

    first.globals[0] = 42;
    assert_eq!(second.globals[0], 7);
    assert_eq!(verified.instantiate().unwrap().globals[0], 7);
}

#[test]
fn verified_program_rejects_invalid_relocations_before_instantiation() {
    let sigs = [0, 0, 0, 1, 7, 0, 0, 0];
    let mut funcs = [0u8; FUNCTION_RECORD_SIZE];
    funcs[4..8].copy_from_slice(&1u32.to_le_bytes());
    let code = 0x0A00_0000u32.to_le_bytes();
    let reloc = [0u8; 16];
    let bytes = build_module_with_sections(
        &[(4, &reloc, 4), (5, &sigs, 4), (8, &funcs, 8), (9, &code, 4)],
        0,
        0,
    );
    assert!(VerifiedModule::parse(&bytes).is_err());
}

#[test]
fn executes_tls_per_thread_with_relocations_and_tbss() {
    let rodata = 100u64.to_le_bytes();
    let mut tdata = [0u8; 16];
    tdata[8..16].copy_from_slice(&10u64.to_le_bytes());
    // Reloc: target_section=12 (.tdata), target_offset=0, kind=2 (addr_rodata), source_ref=0
    let mut reloc = [0u8; 16];
    reloc[0..4].copy_from_slice(&12u32.to_le_bytes());
    reloc[8..12].copy_from_slice(&2u32.to_le_bytes());
    let sigs = [0, 0, 0, 1, 7, 0, 0, 0];
    let code = [
        (0x74 << 24) | (1 << 20),
        (0x28 << 24) | (2 << 20) | (1 << 16) | 7,
        (0x28 << 24) | (3 << 20) | (2 << 16) | 7,
        (0x74 << 24) | (4 << 20) | 8,
        (0x28 << 24) | (5 << 20) | (4 << 16) | 7,
        addi(5, 5, 1),
        (0x29 << 24) | (5 << 20) | (4 << 16) | 7,
        (0x74 << 24) | (6 << 20) | 16,
        (0x28 << 24) | (7 << 20) | (6 << 16) | 7,
        addi(7, 7, 5),
        (0x29 << 24) | (7 << 20) | (6 << 16) | 7,
        (0x12 << 24) | (3 << 16) | (5 << 12),
        (0x12 << 24) | (7 << 12),
        0x0A00_0000,
    ];
    let mut funcs = [0u8; FUNCTION_RECORD_SIZE];
    funcs[4..8].copy_from_slice(&(code.len() as u32).to_le_bytes());
    let mut code_bytes = Vec::new();
    for word in code {
        code_bytes.extend_from_slice(&word.to_le_bytes());
    }

    let bytes = build_module_with_sections(
        &[
            (1, &rodata, 32),
            (4, &reloc, 4),
            (5, &sigs, 4),
            (8, &funcs, 8),
            (9, &code_bytes, 4),
            (12, &tdata, 32),
        ],
        0,
        16,
    );
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.version(), (1, 0));
    assert_eq!(module.tls_len(), 32);

    // Thread 1: two runs accumulate in thread 1's TLS.
    assert_eq!(module.run().unwrap().r0, 116);
    assert_eq!(module.run().unwrap().r0, 122);
    assert_eq!(module.ensure_current_tls().unwrap() % 32, 0);

    // Thread 2 gets its own fresh clone of .tdata + zeroed .tbss.
    let mut module = std::thread::spawn(move || {
        assert_eq!(module.run().unwrap().r0, 116);
        module
    })
    .join()
    .unwrap();

    // Thread 1 still observes its own prior state (3rd run: 100 + 13 + 15 = 128).
    assert_eq!(module.run().unwrap().r0, 128);
    module.drop_current_thread_tls();
    assert_eq!(module.run().unwrap().r0, 116);
}

#[test]
fn validates_tls_verifier_rules() {
    let sigs = [0, 0, 0, 1, 7, 0, 0, 0];
    let code: [u32; 2] = [(0x74 << 24), 0x0A00_0000];
    let tdata = [0u8; 8];
    let tbss_size = 8;
    let mut funcs = [0u8; FUNCTION_RECORD_SIZE];
    funcs[4..8].copy_from_slice(&(code.len() as u32).to_le_bytes());
    let mut code_bytes = Vec::new();
    for word in code {
        code_bytes.extend_from_slice(&word.to_le_bytes());
    }

    let module_bytes = build_module_with_sections(
        &[
            (5, &sigs, 4),
            (8, &funcs, 8),
            (9, &code_bytes, 4),
            (12, &tdata, 32),
        ],
        0,
        tbss_size,
    );
    let module = Module::parse(&module_bytes).unwrap();
    assert_eq!(module.tls_len(), tdata.len() + tbss_size);
    let disassembly = disassemble(&module_bytes).unwrap();
    assert!(!disassembly.contains(".cap "));

    let oob_code: [u32; 2] = [(0x74 << 24) | 8, 0x0A00_0000];
    let mut oob_code_bytes = Vec::new();
    for word in oob_code {
        oob_code_bytes.extend_from_slice(&word.to_le_bytes());
    }
    let oob = build_module_with_sections(
        &[(5, &sigs, 4), (8, &funcs, 8), (9, &oob_code_bytes, 4)],
        0,
        8,
    );
    assert!(Module::parse(&oob).unwrap_err().0.contains("out of bounds"));

    let sp_code: [u32; 2] = [(0x74 << 24) | (15 << 20), 0x0A00_0000];
    let mut sp_code_bytes = Vec::new();
    for word in sp_code {
        sp_code_bytes.extend_from_slice(&word.to_le_bytes());
    }
    let sp_bad = build_module_with_sections(
        &[(5, &sigs, 4), (8, &funcs, 8), (9, &sp_code_bytes, 4)],
        0,
        8,
    );
    assert!(Module::parse(&sp_bad).is_err());
}

fn encode_eh_section(regions: &[[u32; 6]], clauses: &[[u32; 3]]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(
        8 + regions.len() * EH_REGION_RECORD_SIZE + clauses.len() * EH_CLAUSE_RECORD_SIZE,
    );
    bytes.extend_from_slice(&(regions.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&(clauses.len() as u32).to_le_bytes());
    for region in regions {
        for word in region {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
    }
    for clause in clauses {
        for word in clause {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
    }
    bytes
}

#[test]
fn executes_eh_unwind_catch_ref_rethrow_tail_call_and_ffi_throw() {
    let sigs = [
        0, 0, 0, 1, 7, 0, 0, 0, // sig 0: () -> u64
        0, 0, 1, 0, 7, 0, 0, 0, // sig 1: (u64) -> ()
        0, 0, 1, 1, 0x13, 7, 0, 0, // sig 2: (exnref) -> u64
        1, 0, 0, 0, // sig 3: extern c () -> ()
    ];
    let strings = b"host_throw\0host_err\0";
    let imports = [0, 0, 0, 0, 3, 0, 0, 0];
    let mut tags = Vec::new();
    for (sig_idx, attr, name_off) in [(1u32, 0u32, u32::MAX), (1u32, 1u32, 11u32)] {
        tags.extend_from_slice(&sig_idx.to_le_bytes());
        tags.extend_from_slice(&attr.to_le_bytes());
        tags.extend_from_slice(&name_off.to_le_bytes());
    }

    let adjust_sp =
        |amount: i32| (0x11 << 24) | (15 << 20) | (15 << 16) | (((amount as u32) & 0xFFF) << 4);
    let func0 = [
        addi(10, 0, 100),
        adjust_sp(-32),
        (0x07 << 24) | 1,
        adjust_sp(32),
        0x0A00_0000,
        (0x10 << 24) | (1 << 20),
        (0x78 << 24) | (8 << 16), // eh.throw.ref r8
        0x0A00_0000,
        (0x10 << 24) | (11 << 20),
        0x0900_0000, // call.ffi 0
        adjust_sp(32),
        0x0A00_0000,
        (0x79 << 24) | (8 << 16), // eh.drop r8
        (0x12 << 24) | (10 << 16) | (11 << 12),
        adjust_sp(32),
        0x0A00_0000,
    ];
    let func1 = [
        addi(10, 10, 555),
        (0x0E << 24) | 2,
        addi(0, 0, 999),
        0x0A00_0000,
    ];
    let func2 = [adjust_sp(-32), addi(0, 0, 20), 0x7700_0000];

    let mut funcs = vec![0u8; 3 * FUNCTION_RECORD_SIZE];
    funcs[4..8].copy_from_slice(&(func0.len() as u32).to_le_bytes());
    funcs[12..16].copy_from_slice(&32u32.to_le_bytes());
    let f1 = FUNCTION_RECORD_SIZE;
    funcs[f1..f1 + 4].copy_from_slice(&(func0.len() as u32).to_le_bytes());
    funcs[f1 + 4..f1 + 8].copy_from_slice(&(func1.len() as u32).to_le_bytes());
    funcs[f1 + 16..f1 + 20].copy_from_slice(&(1u32 << 10).to_le_bytes());
    let f2 = 2 * FUNCTION_RECORD_SIZE;
    funcs[f2..f2 + 4].copy_from_slice(&((func0.len() + func1.len()) as u32).to_le_bytes());
    funcs[f2 + 4..f2 + 8].copy_from_slice(&(func2.len() as u32).to_le_bytes());
    funcs[f2 + 12..f2 + 16].copy_from_slice(&32u32.to_le_bytes());

    let mut code_bytes = Vec::new();
    for word in func0.iter().chain(&func1).chain(&func2) {
        code_bytes.extend_from_slice(&word.to_le_bytes());
    }

    let eh = encode_eh_section(
        &[
            [0, 2, 8, u32::MAX, 0, 1],
            [0, 2, 3, 0, 1, 1],
            [0, 9, 10, u32::MAX, 2, 1],
            [1, 1, 2, u32::MAX, 3, 1],
        ],
        &[[0, 0, 8], [1, 0, 5], [3, u32::MAX, 12], [2, u32::MAX, 2]],
    );

    let bytes = build_module_with_sections(
        &[
            (5, &sigs, 4),
            (6, &imports, 4),
            (8, &funcs, 8),
            (9, &code_bytes, 4),
            (10, strings, 1),
            (14, &tags, 4),
            (15, &eh, 4),
        ],
        0,
        0,
    );

    let mut host = HostRegistry::new();
    host.register_raw("host_throw", |_sig, _regs, memory| {
        let mut payload = GuestRegisters::default();
        payload.gpr[0] = 7;
        memory.throw_imported_tag("host_err", &payload)
    });

    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.tag_count(), 2);
    assert_eq!(module.eh_region_count(), 4);
    assert_eq!(module.run_with_host(&mut host).unwrap().r0, 120);
    assert_eq!(module.live_exception_count(), 0);
}

#[test]
fn traps_are_not_catchable_and_eh_verifier_rejects_malformed_tables() {
    let sigs = [0, 0, 0, 1, 7, 0, 0, 0];
    let null_rethrow_code = [(0x78 << 24) | (1 << 16), addi(0, 0, 99), 0x0A00_0000];
    let mut funcs = [0u8; FUNCTION_RECORD_SIZE];
    funcs[4..8].copy_from_slice(&(null_rethrow_code.len() as u32).to_le_bytes());
    let mut code_bytes = Vec::new();
    for w in null_rethrow_code {
        code_bytes.extend_from_slice(&w.to_le_bytes());
    }
    let eh = encode_eh_section(&[[0, 0, 1, u32::MAX, 0, 1]], &[[2, u32::MAX, 1]]);
    let bytes = build_module_with_sections(
        &[
            (5, &sigs, 4),
            (8, &funcs, 8),
            (9, &code_bytes, 4),
            (15, &eh, 4),
        ],
        0,
        0,
    );
    let mut module = Module::parse(&bytes).unwrap();
    assert!(module.run().unwrap_err().0.contains("null exnref"));

    let bad_extern_sigs = [1, 0, 1, 0, 0x13, 0, 0, 0];
    let ret_code = [0x0A00_0000u32];
    let mut ret_funcs = [0u8; FUNCTION_RECORD_SIZE];
    ret_funcs[4..8].copy_from_slice(&1u32.to_le_bytes());
    let bad_extern = build_module_with_sections(
        &[
            (5, &bad_extern_sigs, 4),
            (8, &ret_funcs, 8),
            (9, &ret_code[0].to_le_bytes(), 4),
        ],
        0,
        0,
    );
    assert!(
        Module::parse(&bad_extern)
            .unwrap_err()
            .0
            .contains("extern c")
    );

    let nop3 = [0x0000_0000u32, 0x0000_0000, 0x0000_0000, 0x0A00_0000];
    let mut nop3_bytes = Vec::new();
    for w in nop3 {
        nop3_bytes.extend_from_slice(&w.to_le_bytes());
    }
    let mut nop3_funcs = [0u8; FUNCTION_RECORD_SIZE];
    nop3_funcs[4..8].copy_from_slice(&(nop3.len() as u32).to_le_bytes());
    let overlap_eh = encode_eh_section(
        &[[0, 0, 2, u32::MAX, 0, 1], [0, 1, 3, u32::MAX, 0, 1]],
        &[[2, u32::MAX, 3]],
    );
    let overlap = build_module_with_sections(
        &[
            (5, &sigs, 4),
            (8, &nop3_funcs, 8),
            (9, &nop3_bytes, 4),
            (15, &overlap_eh, 4),
        ],
        0,
        0,
    );
    assert!(Module::parse(&overlap).unwrap_err().0.contains("overlaps"));

    let catch_all_order = encode_eh_section(
        &[[0, 0, 2, u32::MAX, 0, 2]],
        &[[2, u32::MAX, 3], [2, u32::MAX, 3]],
    );
    let bad_order = build_module_with_sections(
        &[
            (5, &sigs, 4),
            (8, &nop3_funcs, 8),
            (9, &nop3_bytes, 4),
            (15, &catch_all_order, 4),
        ],
        0,
        0,
    );
    assert!(
        Module::parse(&bad_order)
            .unwrap_err()
            .0
            .contains("catch.all")
    );

    let bad_target_eh = encode_eh_section(&[[0, 0, 3, u32::MAX, 0, 1]], &[[2, u32::MAX, 1]]);
    let bad_target = build_module_with_sections(
        &[
            (5, &sigs, 4),
            (8, &nop3_funcs, 8),
            (9, &nop3_bytes, 4),
            (15, &bad_target_eh, 4),
        ],
        0,
        0,
    );
    assert!(
        Module::parse(&bad_target)
            .unwrap_err()
            .0
            .contains("outside protected")
    );
}

#[test]
fn executes_vgather_signed_unsigned_and_masked() {
    // .data holds 8 x i32 = [10, 20, 30, 40, 50, 60, 70, 80] (offset 0..32)
    // plus 4 x u64 = [100, 200, 300, 400] (offset 32..64)
    let mut data = Vec::new();
    for v in [10i32, 20, 30, 40, 50, 60, 70, 80] {
        data.extend_from_slice(&v.to_le_bytes());
    }
    for v in [100u64, 200, 300, 400] {
        data.extend_from_slice(&v.to_le_bytes());
    }
    // .rodata:
    // [0..32]: signed i32 indices relative to data[4] (= 50): [-4, 0, 3, -1, 9999, 9999, 9999, 9999]
    // [32..64]: unsigned u64 indices relative to data+32: [3, 1, 2, 0]
    let mut rodata = Vec::new();
    for idx in [-4i32, 0, 3, -1, 9999, 9999, 9999, 9999] {
        rodata.extend_from_slice(&idx.to_le_bytes());
    }
    for idx in [3u64, 1, 2, 0] {
        rodata.extend_from_slice(&idx.to_le_bytes());
    }

    // Masked signed i32 gather with scale=2 (x4) from base = &data[4] (offset 16), 4 active lanes via vtail.mask:
    //   Active lanes gather: data[0]=10, data[4]=50, data[7]=80, data[3]=40; inactive lanes 4..7 zeroed without faulting!
    //   Also test rd == rb aliasing (gather into vr1 using vr1 indices).
    // Unmasked unsigned u64 gather with scale=3 (x8) from base = &data+32 into vr2:
    //   Gathers [400, 200, 300, 100]; extract lane 0 (400) + reduced sum of i32 lanes (10+50+80+40=180) = 580.
    let vgather_i32_masked_signed_scale4 =
        (0x6D << 24) | (1 << 20) | (1 << 16) | (1 << 12) | (4 << 8) | 0x06; // scale=2, masked=1, signed=0
    let vgather_u64_unsigned_scale8 =
        (0x6D << 24) | (2 << 20) | (2 << 16) | (2 << 12) | (7 << 8) | 0x0B; // scale=3, masked=0, unsigned=1
    let vreduce_add_i32 = (0x67 << 24) | (3 << 20) | (1 << 16) | (4 << 8);
    let extract_i32_0 = (0x60 << 24) | (4 << 20) | (3 << 16) | (4 << 8);
    let extract_u64_0 = (0x60 << 24) | (5 << 20) | (2 << 16) | (7 << 8);
    let code = [
        (0x72 << 24) | (1 << 20) | 16,                    // r1 = &data + 16
        (0x72 << 24) | (2 << 20) | 32,                    // r2 = &data + 32
        (0x30 << 24) | (1 << 20),                         // vr1 = signed i32 indices
        (0x30 << 24) | (2 << 20) | 32,                    // vr2 = unsigned u64 indices
        addi(3, 0, 4),                                    // r3 = 4 active lanes
        (0x5B << 24) | (14 << 20) | (3 << 16) | (4 << 8), // vtail.mask i32, 4
        vgather_i32_masked_signed_scale4,
        vgather_u64_unsigned_scale8,
        vreduce_add_i32,
        extract_i32_0,
        extract_u64_0,
        (0x12 << 24) | (4 << 16) | (5 << 12), // r0 = 180 + 400 = 580
        0x0A00_0000,
    ];
    let bytes = module_with_memory(&code, &rodata, &data, 0);
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 580);

    // An active lane with zero base and index accesses null, outside all module memory:
    let unmasked_oob = [
        (0x6D << 24) | (1 << 20) | (1 << 16) | (1 << 12) | (4 << 8) | 0x02,
        0x0A00_0000,
    ];
    let oob_bytes = module_with_memory(&unmasked_oob, &rodata, &data, 0);
    assert!(
        Module::parse(&oob_bytes)
            .unwrap()
            .run()
            .unwrap_err()
            .0
            .contains("outside module memory")
    );
}

#[test]
fn vgather_is_always_enabled_and_encodings_are_validated() {
    let gather = [
        (0x6D << 24) | (1 << 20) | (1 << 16) | (2 << 12) | (4 << 8),
        0x0A00_0000,
    ];
    assert!(Module::parse(&module_with_code(&gather)).is_ok());

    // Invalid type4 (i16 = 2 not allowed):
    let bad_type = module_with_code(&[
        (0x6D << 24) | (1 << 20) | (1 << 16) | (2 << 12) | (2 << 8),
        0x0A00_0000,
    ]);
    assert!(Module::parse(&bad_type).is_err());

    // Reserved flags8[7:4] non-zero:
    let bad_flags = module_with_code(&[
        (0x6D << 24) | (1 << 20) | (1 << 16) | (2 << 12) | (4 << 8) | 0x10,
        0x0A00_0000,
    ]);
    assert!(Module::parse(&bad_flags).is_err());
}

#[test]
fn executes_vdot4_signed_unsigned_mixed_and_saturating_modes() {
    // .rodata (128 bytes):
    // [0..32]   vr1 (a): lane 0 = [-128i8, -128i8, -128i8, -128i8], lane 1 = [200u8, 2, 3, 4], rest 0
    // [32..64]  vr2 (b): lane 0 = [-128i8, -128i8, -128i8, -128i8], lane 1 = [-1i8, 2, 3, 4], rest 0
    // [64..96]  vr3 (c_s): lane 0 = i32::MAX - 10, lane 1 = 1000, rest 0
    // [96..128] vr4 (c_u): lane 0 = u32::MAX - 10, lane 1 = 10, rest 0
    let mut rodata = [0u8; 128];
    rodata[0..4].copy_from_slice(&[0x80, 0x80, 0x80, 0x80]); // -128i8 or 128u8
    rodata[4..8].copy_from_slice(&[200, 2, 3, 4]);
    rodata[32..36].copy_from_slice(&[0x80, 0x80, 0x80, 0x80]); // -128i8 or 128u8
    rodata[36..40].copy_from_slice(&[0xFF, 2, 3, 4]); // -1i8 or 255u8
    rodata[64..68].copy_from_slice(&(i32::MAX - 10).to_le_bytes());
    rodata[68..72].copy_from_slice(&1000i32.to_le_bytes());
    rodata[96..100].copy_from_slice(&(u32::MAX - 10).to_le_bytes());
    rodata[100..104].copy_from_slice(&10u32.to_le_bytes());

    // 1) s8*s8 wrapping (flags=0):
    //    lane 0: (i32::MAX - 10) + 4*(-128)*(-128) = (i32::MAX - 10) + 65536 (wraps)
    //    No intermediate i16 saturation bug! (Exact 65536, unlike naive vpmaddubsw!)
    // 2) s8*s8 saturating (flags=4): lane 0 clamps to i32::MAX.
    // 3) u8*u8 saturating (flags=5): lane 0 clamps to u32::MAX; lane 1 = 10 + (200*255 + 4 + 9 + 16) = 51039.
    // 4) u8*s8 wrapping (flags=2): lane 1 = 1000 + (200*(-1) + 2*2 + 3*3 + 4*4) = 1000 - 200 + 29 = 829.
    let vdot4 = |rd: u32, ra: u32, rb: u32, rc: u32, flags: u32| {
        (0x6E << 24) | (rd << 20) | (ra << 16) | (rb << 12) | (rc << 8) | flags
    };
    let extract_u32 =
        |rd: u32, ra: u32, lane: u32| (0x60 << 24) | (rd << 20) | (ra << 16) | (5 << 8) | lane;

    let code = [
        (0x30 << 24) | (1 << 20),
        (0x30 << 24) | (2 << 20) | 32,
        (0x30 << 24) | (3 << 20) | 64,
        (0x30 << 24) | (4 << 20) | 96,
        vdot4(5, 1, 2, 3, 0), // vr5: s8*s8 wrap
        vdot4(6, 1, 2, 3, 4), // vr6: s8*s8 sat
        vdot4(7, 1, 2, 4, 5), // vr7: u8*u8 sat
        vdot4(8, 1, 2, 3, 2), // vr8: u8*s8 wrap
        extract_u32(1, 5, 0), // r1 = (i32::MAX - 10).wrapping_add(65536) as u32
        extract_u32(2, 6, 0), // r2 = i32::MAX as u32
        extract_u32(3, 7, 0), // r3 = u32::MAX
        extract_u32(4, 7, 1), // r4 = 51039
        extract_u32(5, 8, 1), // r5 = 829
        (0x12 << 24) | (1 << 16) | (2 << 12),
        (0x12 << 24) | (3 << 12),
        (0x12 << 24) | (4 << 12),
        (0x12 << 24) | (5 << 12),
        0x0A00_0000,
    ];
    let bytes = module_with_memory(&code, &rodata, &[], 0);
    let mut module = Module::parse(&bytes).unwrap();
    let expected = u64::from((i32::MAX - 10).wrapping_add(65_536) as u32)
        .wrapping_add(u64::from(i32::MAX as u32))
        .wrapping_add(u64::from(u32::MAX))
        .wrapping_add(51_039)
        .wrapping_add(829);
    assert_eq!(module.run().unwrap().r0, expected);
}

#[test]
fn validates_vdot4_verifier_rules() {
    let dot4 = [
        (0x6E << 24) | (1 << 20) | (2 << 16) | (3 << 12) | (4 << 8),
        0x0A00_0000,
    ];
    assert!(Module::parse(&module_with_code(&dot4)).is_ok());

    // Mode 3 is illegal:
    let bad_mode = module_with_code(&[(0x6E << 24) | 3, 0x0A00_0000]);
    assert!(Module::parse(&bad_mode).is_err());

    // High reserved flags bits [7:3] non-zero:
    let bad_flags = module_with_code(&[(0x6E << 24) | 8, 0x0A00_0000]);
    assert!(Module::parse(&bad_flags).is_err());

    // Reserved vr14 in rc:
    let bad_rc = module_with_code(&[(0x6E << 24) | (14 << 8), 0x0A00_0000]);
    assert!(Module::parse(&bad_rc).is_err());
}

#[test]
fn executes_new_bit_operations_and_generates_avx2_lowerings() {
    let source = include_str!("../tests/fixtures/new_bit_instructions.kasm");
    let binary = assemble(source).unwrap();
    let mut module = Module::parse(&binary).unwrap();

    let crc_sum = [0xC69F_7B68u32, 0xEBD9_54D6, 0xC461_3A5B, 0xA755_E2F9]
        .into_iter()
        .map(u64::from)
        .sum::<u64>();
    assert_eq!(module.run().unwrap().r0, 237 + 480 + crc_sum);

    let generated = aot::generate_c_for(&module, aot::AotCpu::Avx2).unwrap();
    assert!(generated.contains("kbc_pext_hw"));
    assert!(generated.contains("kbc_pdep_soft"));
    assert!(generated.contains("_mm_crc32_u64"));
    assert!(generated.contains("_mm256_shuffle_epi8"));
}

#[test]
fn aot_omits_unused_runtime_helpers_and_fallthrough_jumps() {
    let bytes = module_with_code(&[(0x10 << 24), 0x0A00_0000]);
    let mut module = Module::parse(&bytes).unwrap();
    let generated = aot::generate_c(&module).unwrap();

    assert!(!generated.contains("kbc_runtime_init"));
    assert!(!generated.contains("kbc_pext4"));
    assert!(!generated.contains("kbc_crc32c"));
    assert!(!generated.contains("kbc_mask_bits"));
    assert!(!generated.contains("goto kbc_L1;"));
    assert!(!generated.contains("kbc_L1: ;"));
    assert!(generated.contains("#define KBC_STACK_LEN 32"));
    assert_eq!(module.run().unwrap().r0, 0);
}

#[test]
fn aot_keeps_full_guest_stack_for_functions_with_frames() {
    let bytes = assemble(include_str!("../examples/conformance/aot_call_state.kasm")).unwrap();
    let module = Module::parse(&bytes).unwrap();
    let generated = aot::generate_c(&module).unwrap();

    assert!(generated.contains("#define KBC_STACK_LEN 1048576"));
}

#[test]
fn aot_does_not_emit_zero_length_v256_constant_clears() {
    let bytes = assemble(include_str!(
        "../examples/programs/ray_scene/ray_scene.kasm"
    ))
    .unwrap();
    let module = Module::parse(&bytes).unwrap();
    let generated = aot::generate_c_for(&module, aot::AotCpu::Arm64).unwrap();
    let function_body = &generated[generated.find("static inline void kbc_fn0(").unwrap()..];

    assert!(!generated.contains("kbc_sse2_extend128"));
    assert!(!generated.contains("static inline uint8x16_t kbc_arm_dot4"));
    assert!(!generated.contains("static inline float kbc_bf16_to_f32"));
    assert!(!generated.contains("static inline uint64_t kbc_clz64"));
    assert!(generated.contains("static inline uint32_t kbc_mask_bits"));
    assert!(!generated.contains("memset(vr["));
    assert!(!generated.contains(", 0, 0u);"));
    assert!(!function_body.contains("_mm256_add_ps"));
    assert!(!function_body.contains("_mm256_sub_ps"));
    assert!(!function_body.contains("_mm256_mul_ps"));
    assert!(!function_body.contains("_mm256_sqrt_ps"));
}

#[test]
fn pext_and_pdep_match_bitwise_reference_for_sparse_and_dense_masks() {
    let cases = [
        (0, 0),
        (u64::MAX, u64::MAX),
        (0x0123_4567_89AB_CDEF, 0xF0F0_F0F0_0F0F_0F0F),
        (0xFEDC_BA98_7654_3210, 0x8000_0000_0000_0001),
        (0xAAAA_AAAA_AAAA_AAAA, 0x5555_5555_5555_5555),
        (0xFFFF_0000_FFFF_0000, 0x0000_FFFF_0000_FFFF),
    ];
    for (value, mask) in cases {
        let mut extracted = 0;
        let mut deposited = 0;
        let mut packed_bit = 0;
        for bit in 0..64 {
            let mask_bit = 1u64 << bit;
            if mask & mask_bit != 0 {
                if value & mask_bit != 0 {
                    extracted |= 1u64 << packed_bit;
                }
                if value & (1u64 << packed_bit) != 0 {
                    deposited |= mask_bit;
                }
                packed_bit += 1;
            }
        }
        assert_eq!(
            pext64(value, mask),
            extracted,
            "value={value:#x}, mask={mask:#x}"
        );
        assert_eq!(
            pdep64(value, mask),
            deposited,
            "value={value:#x}, mask={mask:#x}"
        );
    }
}

#[test]
fn validates_new_bit_instruction_encodings() {
    for word in [
        (0x6F << 24) | (1 << 20) | (1 << 16) | (8 << 8),
        (0x7B << 24) | (1 << 20) | (1 << 16) | (1 << 8),
        (0x7C << 24) | (15 << 20) | (1 << 16) | (2 << 12),
        (0x7D << 24) | (1 << 20) | (1 << 16) | (2 << 12) | (8 << 8),
    ] {
        assert!(Module::parse(&module_with_code(&[word, 0x0A00_0000])).is_err());
    }
}

#[test]
fn executes_f16_and_bf16_widen_and_narrow_with_ieee_rne() {
    // Test edge-case f16/bf16 conversions directly + through KBC vcvt.narrow / vcvt.widen:
    assert_eq!(f16_to_f32(0x3C00), 1.0);
    assert_eq!(f16_to_f32(0xBC00), -1.0);
    assert_eq!(f16_to_f32(0x0001), 2f32.powi(-24)); // smallest f16 subnormal
    assert_eq!(f16_to_f32(0x0400), 2f32.powi(-14)); // smallest f16 normal
    assert_eq!(f16_to_f32(0x7BFF), 65504.0); // largest finite f16
    assert!(f16_to_f32(0x7C00).is_infinite() && f16_to_f32(0x7C00).is_sign_positive());
    assert!(f16_to_f32(0x7E00).is_nan());
    assert_eq!(f32_to_f16_rne(1.0), 0x3C00);
    assert_eq!(f32_to_f16_rne(-0.0), 0x8000);
    assert_eq!(f32_to_f16_rne(65519.0), 0x7BFF); // rounds to max finite
    assert_eq!(f32_to_f16_rne(65520.0), 0x7C00); // midpoint tie -> +Inf (even)
    assert_eq!(f32_to_f16_rne(2f32.powi(-25)), 0x0000); // tie to even zero
    assert_eq!(f32_to_f16_rne(2f32.powi(-25) * 1.0001), 0x0001); // > midpoint -> smallest subnormal
    assert_eq!(f32_to_bf16_rne(f32::from_bits(0x3F80_8000)), 0x3F80); // tie to even
    assert_eq!(f32_to_bf16_rne(f32::from_bits(0x3F81_8000)), 0x3F82); // tie to even
    assert_eq!(bf16_to_f32(0x3F80), 1.0);

    // Build KBC program: narrow 16 x f32 (vr1, vr2) -> 16 x f16 (vr3) and 16 x bf16 (vr4),
    // then widen high half of vr3 (f16) -> vr5 and low half of vr4 (bf16) -> vr6.
    let mut rodata = Vec::new();
    for v in [1.5f32, -2.25, 0.0, 65504.0, 2f32.powi(-24), 3.5, 4.0, 5.0] {
        rodata.extend_from_slice(&v.to_le_bytes());
    }
    for v in [-0.5f32, 10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0] {
        rodata.extend_from_slice(&v.to_le_bytes());
    }

    let narrow_f16 = (0x6B << 24) | (3 << 20) | (1 << 16) | (2 << 12) | (8 << 8);
    let narrow_bf16 = (0x6B << 24) | (4 << 20) | (1 << 16) | (2 << 12) | (8 << 8) | 1;
    let widen_f16_hi = (0x6A << 24) | (5 << 20) | (3 << 16) | (0xA << 8) | 1;
    let widen_bf16_lo = (0x6A << 24) | (6 << 20) | (4 << 16) | (0xB << 8);
    // vr5[1] == 10.0f32 (from vr2[1]), vr6[0] == 1.5f32 (from vr1[0])
    let extract_vr5_1 = (0x60 << 24) | (1 << 20) | (5 << 16) | (8 << 8) | 1;
    let extract_vr6_0 = (0x60 << 24) | (2 << 20) | (6 << 16) | (8 << 8);
    let code = [
        (0x30 << 24) | (1 << 20),
        (0x30 << 24) | (2 << 20) | 32,
        narrow_f16,
        narrow_bf16,
        widen_f16_hi,
        widen_bf16_lo,
        extract_vr5_1,
        extract_vr6_0,
        (0x12 << 24) | (1 << 16) | (2 << 12),
        0x0A00_0000,
    ];
    let bytes = module_with_memory(&code, &rodata, &[], 0);
    let mut module = Module::parse(&bytes).unwrap();
    let expected = u64::from(10.0f32.to_bits()).wrapping_add(u64::from(1.5f32.to_bits()));
    assert_eq!(module.run().unwrap().r0, expected);

    assert!(Module::parse(&module_with_code(&[widen_f16_hi, 0x0A00_0000])).is_ok());
    assert!(Module::parse(&module_with_code(&[narrow_f16, 0x0A00_0000])).is_ok());
}

#[test]
fn executes_end_to_end_int8_q8_block_dot_product_with_f16_scale() {
    // Simulates one Q8_0-style quantized LLM block (32 x i8 weights * 32 x i8 activations)
    // scaled by an IEEE f16 block scale (0.5f16 = 0x3800) and accumulated into f32 via vfma + vreduce.add:
    //   weights[i]     = 2i8  for all 32 bytes
    //   activations[i] = -3i8 for all 32 bytes
    //   each of 8 i32 lanes of vdot4 = 4 * 2 * (-3) = -24
    //   scaled by 0.5f32 = -12.0f32 per lane; sum of 8 lanes = -96.0f32
    let mut rodata = [0u8; 96];
    rodata[0..32].fill(2u8); // weights: 32 x (+2i8)
    rodata[32..64].fill((-3i8) as u8); // activations: 32 x (-3i8)
    rodata[64..66].copy_from_slice(&0x3800u16.to_le_bytes()); // f16 scale = 0.5

    let vdot4_s8 = (0x6E << 24) | (3 << 20) | (1 << 16) | (2 << 12) | (3 << 8); // vr3 += dot4(vr1, vr2)
    let vcvt_i32_to_f32 = (0x68 << 24) | (4 << 20) | (3 << 16) | (8 << 8); // signed i32 -> f32
    let vcvt_widen_f16 = (0x6A << 24) | (5 << 20) | (5 << 16) | (0xA << 8); // f16[0..8] -> f32
    let vbroadcast_lane0 = (0x5F << 24) | (5 << 20) | (5 << 16) | (8 << 8) | 0x80; // splat vr5[0]
    let vfma_f32 = (0x51 << 24) | (6 << 20) | (4 << 16) | (5 << 12) | (6 << 8) | (8 << 4); // vr6 = vr4*vr5 + vr6
    let vreduce_add_f32 = (0x67 << 24) | (6 << 16) | (8 << 8); // vr0[0] = sum(vr6)
    let extract_f32_0 = (0x60 << 24) | (8 << 8); // r0 = bits(vr0[0])

    let code = [
        (0x30 << 24) | (1 << 20),      // vr1 = weights
        (0x30 << 24) | (2 << 20) | 32, // vr2 = activations
        (0x30 << 24) | (5 << 20) | 64, // vr5 = f16 scale block
        vdot4_s8,
        vcvt_i32_to_f32,
        vcvt_widen_f16,
        vbroadcast_lane0,
        vfma_f32,
        vreduce_add_f32,
        extract_f32_0,
        0x0A00_0000,
    ];
    let bytes = module_with_memory(&code, &rodata, &[], 0);
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, u64::from((-96.0f32).to_bits()));
}

#[test]
fn assembles_and_roundtrips_kasm_programs() {
    let factorial_src = r#"
            ; Compute 6! = 720 using a loop and labels
            .checksum crc32c
            .sig main_sig () -> (u64)
            .entry main

            .func main main_sig
              addi r1, r0, 6
              addi r0, r0, 1
            loop:
              br.le.s r1, r2, done
              mul r0, r0, r1
              addi r1, r1, -1
              jmp loop
            done:
              ret
            .end
        "#;
    let bin1 = assemble(factorial_src).unwrap();
    let mut module = Module::parse(&bin1).unwrap();
    assert_eq!(module.run().unwrap().r0, 720);

    let dis = disassemble(&bin1).unwrap();
    assert!(!dis.contains(".cap "));
    let bin2 = assemble(&dis).unwrap();
    assert_eq!(bin1, bin2);
    assert_eq!(Module::parse(&bin2).unwrap().run().unwrap().r0, 720);

    // Full v1.0 feature assembly + roundtrip.
    let full_src = r#"
            .sig entry_sig () -> (u64)
            .sig tag_sig (u64) -> ()
            .entry main

            .rodata
              .align 32
            weights:
              .i8 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2
              .i8 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2
            acts:
              .i8 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3
              .i8 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3
            scale_f16:
              .f16 0.5
              .zero 30
            gather_idx:
              .i32 0, 1, 2, 3, 0, 0, 0, 0
            .end

            .data
            table_data:
              .i32 10, 20, 30, 40
            .end

            .tdata
            tls_val:
              .u64 100
            .end

            .tag err_tag tag_sig local

            .func main entry_sig
              .eh_region try_start try_end { catch err_tag -> caught }
              vload.const vr1, weights
              vload.const vr2, acts
              vload.const vr3, scale_f16
              vdot4.s8s8.wrap vr4, vr1, vr2, vr4
              vcvt.i2f.s.f32 vr4, vr4
              vcvt.widen.lo.f16 vr3, vr3
              vbroadcast.f32 vr3, vr3[0]
              vfmadd.f32 vr5, vr4, vr3, vr5
              vreduce.add.f32 vr5, vr5
              cvt.f2i.sat.f32.i64 r1, vr5        ; 32 * 2 * 3 * 0.5 = 96

              lea.global r2, table_data
              vload.const vr6, gather_idx
              addi r3, r0, 4
              vtail.mask.i32 vr14, r3
              vgather.i32.s.masked vr7, [r2 + vr6 * 4]
              vreduce.add.i32 vr7, vr7
              vextract.i32 r4, vr7[0]            ; 10 + 20 + 30 + 40 = 100

              tls.addr r5, tls_val
              atomic.add.i64.seq_cst r6, [r5], r4 ; returns old 100

              add r0, r1, r6                     ; 96 + 100 = 196
            try_start:
              eh.throw err_tag
            try_end:
              ret
            caught:
              addi r0, r0, 4                     ; 196 + 4 = 200
              ret
            .end
        "#;
    let full_bin = assemble(full_src).unwrap();
    assert_eq!(Module::parse(&full_bin).unwrap().run().unwrap().r0, 200);
    let full_dis = disassemble(&full_bin).unwrap();
    let full_bin2 = assemble(&full_dis).unwrap();
    assert_eq!(full_bin, full_bin2);
    assert_eq!(Module::parse(&full_bin2).unwrap().run().unwrap().r0, 200);
}

#[test]
fn validates_crc32c_when_present() {
    assert_eq!(crc32c(b"123456789"), 0xE306_9283);

    let mut bytes = module_with_code(&[0x0A00_0000]);
    let checksum = crc32c(&bytes[40..]);
    bytes[36..40].copy_from_slice(&checksum.to_le_bytes());
    assert!(Module::parse(&bytes).is_ok());

    let last_byte = bytes.len() - 1;
    bytes[last_byte] ^= 1;
    assert_eq!(
        Module::parse(&bytes).unwrap_err().0,
        "CRC32C checksum mismatch"
    );
}

#[test]
fn aot_generates_tls_and_exception_lowerings() {
    let source = include_str!("../examples/conformance/aot_tls_eh.kasm");
    let mut module = Module::parse(&assemble(source).unwrap()).unwrap();
    assert_eq!(module.run().unwrap().r0, 42);

    let generated = aot::generate_c(&module).unwrap();
    assert!(generated.contains("_Thread_local uint8_t kbc_tls[16]"));
    assert!(generated.contains("kbc_tls + 0u"));
    assert!(generated.contains("kbc_contains((uintptr_t)kbc_tls, KBC_TLS_LEN"));
    assert!(generated.contains("kbc_exception_create(0u, r, vr)"));
    assert!(generated.contains("if (!kbc_fn0(kbc_call, kbc_call_vr, pending))"));
    assert!(generated.contains("kbc_exception_take(r[8])"));
    assert!(generated.contains("kbc_exception_release(kbc_exception_take(r[8]))"));
    assert!(generated.contains("kbc_exception_register(*pending)"));
}

#[test]
fn typed_i32_operations_wrap_mask_counts_and_zero_extend() {
    let run_i32 = |instruction: &str, a: u64, b: u64| -> Result<u64, KbcError> {
        let mut registers = GuestRegisters::default();
        registers.gpr[1] = a;
        registers.gpr[2] = b;
        Ok(run_gpr_type_program(instruction, registers)?.gpr[0])
    };

    assert_eq!(
        run_i32(
            "add.i32 r0, r1, r2",
            0x1234_5678_FFFF_FFFF,
            0xABCD_EF01_0000_0001
        )
        .unwrap(),
        0
    );
    assert_eq!(
        run_i32("sub.i32 r0, r1, r2", 0, 1).unwrap(),
        u32::MAX as u64
    );
    assert_eq!(
        run_i32("mul.i32 r0, r1, r2", 0xFFFF_FFFF, 3).unwrap(),
        0xFFFF_FFFD
    );
    assert_eq!(
        run_i32("mulh.s.i32 r0, r1, r2", 0xFFFF_FFFE, 3).unwrap(),
        u32::MAX as u64
    );
    assert_eq!(
        run_i32("mulh.u.i32 r0, r1, r2", 0xFFFF_FFFF, 0xFFFF_FFFF).unwrap(),
        0xFFFF_FFFE
    );
    assert_eq!(
        run_i32("div.s.i32 r0, r1, r2", 0xAAAA_AAAA_FFFF_FFF9, 3).unwrap(),
        0xFFFF_FFFE
    );
    assert_eq!(
        run_i32("div.u.i32 r0, r1, r2", 0xFFFF_FFFF, 2).unwrap(),
        0x7FFF_FFFF
    );
    assert_eq!(
        run_i32("rem.s.i32 r0, r1, r2", 0xFFFF_FFF9, 3).unwrap(),
        u32::MAX as u64
    );
    assert_eq!(
        run_i32("rem.s.i32 r0, r1, r2", 0x8000_0000, 0xFFFF_FFFF).unwrap(),
        0
    );
    assert!(
        run_i32("div.s.i32 r0, r1, r2", 0x8000_0000, 0xFFFF_FFFF)
            .unwrap_err()
            .0
            .contains("division overflow")
    );
    assert!(
        run_i32("div.u.i32 r0, r1, r2", 10, 0x1_0000_0000)
            .unwrap_err()
            .0
            .contains("division by zero")
    );

    assert_eq!(run_i32("shl.i32 r0, r1, r2", 0x8000_0001, 33).unwrap(), 2);
    assert_eq!(
        run_i32("shr.u.i32 r0, r1, r2", 0x8000_0000, 32).unwrap(),
        0x8000_0000
    );
    assert_eq!(
        run_i32("shr.s.i32 r0, r1, r2", 0xFFFF_FFF8, 2).unwrap(),
        0xFFFF_FFFE
    );
    assert_eq!(run_i32("shli.i32 r0, r1, 33", 0x8000_0001, 0).unwrap(), 2);
    assert_eq!(
        run_i32("shri.s.i32 r0, r1, 2", 0xFFFF_FFF8, 0).unwrap(),
        0xFFFF_FFFE
    );
    assert_eq!(
        run_i32("andi.i32 r0, r1, 0xFF", 0xABCD_1234, 0).unwrap(),
        0x34
    );
    assert_eq!(
        run_i32("ori.i32 r0, r1, -1", 0x1234_5678, 0).unwrap(),
        u32::MAX as u64
    );
    assert_eq!(
        run_i32("xori.i32 r0, r1, 0xFF", 0x1234_12FF, 0).unwrap(),
        0x1234_1200
    );
    assert_eq!(
        run_i32("addi.i32 r0, r1, 1", u32::MAX as u64, 0).unwrap(),
        0
    );

    assert_eq!(
        run_i32("and.i32 r0, r1, r2", 0xFFFF_0000, 0x1234_5678).unwrap(),
        0x1234_0000
    );
    assert_eq!(
        run_i32("or.i32 r0, r1, r2", 0x8000_0000, 0x1234).unwrap(),
        0x8000_1234
    );
    assert_eq!(
        run_i32("xor.i32 r0, r1, r2", 0xFFFF_0000, 0x1234_5678).unwrap(),
        0xEDCB_5678
    );
    assert_eq!(
        run_i32("not.i32 r0, r1", 0x1234_5678, 0).unwrap(),
        0xEDCB_A987
    );
    assert_eq!(run_i32("clz.i32 r0, r1", 0, 0).unwrap(), 32);
    assert_eq!(run_i32("ctz.i32 r0, r1", 0, 0).unwrap(), 32);
    assert_eq!(run_i32("popcnt.i32 r0, r1", 0x8001_0000, 0).unwrap(), 2);
    assert_eq!(run_i32("rol.i32 r0, r1, r2", 0x8000_0001, 1).unwrap(), 3);
    assert_eq!(
        run_i32("ror.i32 r0, r1, r2", 0x8000_0001, 1).unwrap(),
        0xC000_0000
    );
    assert_eq!(
        run_i32("set.lt.s.i32 r0, r1, r2", 0xFFFF_FFFF, 0).unwrap(),
        1
    );
    assert_eq!(
        run_i32("set.lt.u.i32 r0, r1, r2", 0xFFFF_FFFF, 0).unwrap(),
        0
    );
    assert_eq!(
        run_i32("set.eq.i32 r0, r1, r2", 0xFFFF_FFFF_0000_0001, 0x1).unwrap(),
        1
    );
}

#[test]
fn gpr_f32_operations_use_ieee_values_and_zero_extend_bits() {
    let mut registers = GuestRegisters::default();
    registers.gpr[1] = 0xDEAD_BEEF_3FC0_0000;
    registers.gpr[2] = 0xFFFF_FFFF_4010_0000;
    let result = run_gpr_type_program("fadd.f32.gpr r1, r1, r2", registers).unwrap();
    assert_eq!(result.gpr[1], 0x4070_0000);

    for (instruction, expected) in [
        ("fsub.f32.gpr r0, r1, r2", 4.0f32),
        ("fmul.f32.gpr r0, r1, r2", 12.0f32),
        ("fdiv.f32.gpr r0, r1, r2", 3.0f32),
    ] {
        let mut registers = GuestRegisters::default();
        registers.gpr[1] = u64::from(6.0f32.to_bits());
        registers.gpr[2] = u64::from(2.0f32.to_bits());
        let result = run_gpr_type_program(instruction, registers).unwrap();
        assert_eq!(result.gpr[0], u64::from(expected.to_bits()));
    }

    let a = f32::from_bits(0x3F80_0001);
    let b = f32::from_bits(0x3F7F_FFFE);
    let c = -1.0f32;
    let mut registers = GuestRegisters::default();
    registers.gpr[1] = u64::from(a.to_bits());
    registers.gpr[2] = u64::from(b.to_bits());
    registers.gpr[3] = u64::from(c.to_bits());
    let result = run_gpr_type_program("fmadd.f32.gpr r1, r1, r2, r3", registers).unwrap();
    assert_eq!(result.gpr[1], u64::from(a.mul_add(b, c).to_bits()));
    assert_ne!(result.gpr[1], 0);

    let mut registers = GuestRegisters::default();
    registers.gpr[1] = u64::from((-0.0f32).to_bits());
    let result = run_gpr_type_program("fabs.f32.gpr r0, r1", registers.clone()).unwrap();
    assert_eq!(result.gpr[0], 0);
    let result = run_gpr_type_program("fneg.f32.gpr r0, r1", registers.clone()).unwrap();
    assert_eq!(result.gpr[0], 0);
    registers.gpr[1] = 0;
    let result = run_gpr_type_program("fneg.f32.gpr r0, r1", registers).unwrap();
    assert_eq!(result.gpr[0], 0x8000_0000);

    let mut registers = GuestRegisters::default();
    registers.gpr[1] = u64::from(9.0f32.to_bits());
    let result = run_gpr_type_program("fsqrt.f32.gpr r0, r1", registers).unwrap();
    assert_eq!(result.gpr[0], u64::from(3.0f32.to_bits()));

    let mut registers = GuestRegisters::default();
    registers.gpr[1] = u64::from(3.5f32.to_bits());
    registers.gpr[2] = u64::from((-0.0f32).to_bits());
    let result = run_gpr_type_program("fcopysign.f32.gpr r0, r1, r2", registers).unwrap();
    assert_eq!(result.gpr[0], u64::from((-3.5f32).to_bits()));

    let mut registers = GuestRegisters::default();
    registers.gpr[1] = u64::from(f32::NAN.to_bits());
    registers.gpr[2] = u64::from(2.0f32.to_bits());
    let result = run_gpr_type_program("fmin.f32.gpr r0, r1, r2", registers.clone()).unwrap();
    assert_eq!(result.gpr[0], u64::from(2.0f32.to_bits()));
    let result = run_gpr_type_program("fmax.f32.gpr r0, r2, r1", registers).unwrap();
    assert_eq!(result.gpr[0], u64::from(2.0f32.to_bits()));

    let mut registers = GuestRegisters::default();
    registers.gpr[1] = u64::from((-0.0f32).to_bits());
    registers.gpr[2] = u64::from(0.0f32.to_bits());
    let result = run_gpr_type_program("fmin.f32.gpr r0, r1, r2", registers.clone()).unwrap();
    assert_eq!(result.gpr[0], 0x8000_0000);
    let result = run_gpr_type_program("fmax.f32.gpr r0, r1, r2", registers).unwrap();
    assert_eq!(result.gpr[0], 0);

    let mut registers = GuestRegisters::default();
    registers.gpr[1] = u64::from(2.5f32.to_bits());
    let result = run_gpr_type_program("fround.roundeven.f32.gpr r0, r1", registers).unwrap();
    assert_eq!(result.gpr[0], u64::from(2.0f32.to_bits()));

    let mut registers = GuestRegisters::default();
    registers.gpr[1] = u64::from(f32::NAN.to_bits());
    registers.gpr[2] = u64::from(1.0f32.to_bits());
    assert_eq!(
        run_gpr_type_program("fset.ne.f32.gpr r0, r1, r2", registers.clone())
            .unwrap()
            .gpr[0],
        1
    );
    assert_eq!(
        run_gpr_type_program("fset.eq.f32.gpr r0, r1, r2", registers)
            .unwrap()
            .gpr[0],
        0
    );

    let mut registers = GuestRegisters::default();
    registers.gpr[1] = 0xFFFF_FFFF_3FA0_0000;
    registers.gpr[2] = 0xABCD_EF01_4020_0000;
    registers.gpr[3] = 1;
    let result = run_gpr_type_program("fselect.f32.gpr r0, r1, r2, r3", registers.clone()).unwrap();
    assert_eq!(result.gpr[0], 0x3FA0_0000);
    registers.gpr[3] = 0;
    let result = run_gpr_type_program("fselect.f32.gpr r0, r1, r2, r3", registers).unwrap();
    assert_eq!(result.gpr[0], 0x4020_0000);

    let mut registers = GuestRegisters::default();
    registers.gpr[1] = 0xFFFF_FFFF_FFFF_FFFB;
    let result = run_gpr_type_program("cvt.i2f.i32.f32.gpr r1, r1", registers).unwrap();
    assert_eq!(result.gpr[1], u64::from((-5.0f32).to_bits()));

    let mut registers = GuestRegisters::default();
    registers.gpr[1] = u64::from(f32::INFINITY.to_bits());
    let result = run_gpr_type_program("cvt.f2i.sat.f32.gpr.i32 r1, r1", registers.clone()).unwrap();
    assert_eq!(result.gpr[1], i32::MAX as u32 as u64);
    registers.gpr[1] = u64::from(f32::NEG_INFINITY.to_bits());
    let result = run_gpr_type_program("cvt.f2i.sat.f32.gpr.i32 r0, r1", registers.clone()).unwrap();
    assert_eq!(result.gpr[0], i32::MIN as u32 as u64);
    registers.gpr[1] = u64::from(f32::NAN.to_bits());
    let result = run_gpr_type_program("cvt.f2i.sat.f32.gpr.u32 r0, r1", registers).unwrap();
    assert_eq!(result.gpr[0], 0);

    let mut registers = GuestRegisters::default();
    registers.gpr[1] = u64::from(1.25f32.to_bits());
    let result = run_gpr_type_program("cvt.f2f.gpr.f64 vr0, r1", registers).unwrap();
    assert_eq!(read_fp64(&result.vector, 0), 1.25);
    let mut registers = result;
    registers.vector[0][..8].copy_from_slice(&(-3.5f64).to_bits().to_le_bytes());
    let result = run_gpr_type_program("cvt.f2f.f32.gpr r0, vr0", registers).unwrap();
    assert_eq!(result.gpr[0], u64::from((-3.5f32).to_bits()));
}

#[test]
fn gpr_type_encodings_are_always_enabled_and_roundtrip_canonically() {
    let source = include_str!("../examples/conformance/gpr_type_conformance.kasm");
    let binary = assemble(source).unwrap();
    let disassembled = disassemble(&binary).unwrap();
    assert_eq!(binary, assemble(&disassembled).unwrap());

    let mut module = Module::parse(&binary).unwrap();
    let expected_fma = f32::from_bits(0x3F80_0001)
        .mul_add(f32::from_bits(0x3F7F_FFFE), -1.0)
        .to_bits();
    assert_eq!(
        module.run().unwrap().r0,
        u64::from(33.0f32.to_bits() ^ expected_fma)
    );
    let generated = aot::generate_c(&module).unwrap();
    assert!(generated.contains("kbc_get_r_f32"));
    assert!(generated.contains("fmaf("));
    assert!(generated.contains("kbc_clz32"));

    let typed_without_cap = module_with_code(&[(0x12 << 24) | (4 << 8), 0x0A00_0000]);
    assert!(Module::parse(&typed_without_cap).is_ok());
    let invalid_selector = module_with_code(&[(0x12 << 24) | (13 << 8), 0x0A00_0000]);
    assert!(Module::parse(&invalid_selector).is_err());

    let gpr_float_signature =
        assemble(".sig main_sig () -> (f32.gpr)\n.entry main\n.func main main_sig\nret\n.end\n")
            .unwrap();
    assert!(Module::parse(&gpr_float_signature).is_ok());
    let extern_gpr_float = assemble(
        ".sig cb_sig extern_c (f32.gpr) -> ()\n.entry none\n.func cb cb_sig extern_c\nret\n.end\n",
    )
    .unwrap_err();
    assert!(
        extern_gpr_float
            .0
            .contains("extern c signature cannot use f32.gpr")
    );
}

#[test]
fn gpr_f32_signatures_follow_gpr_calling_convention_and_exception_payloads() {
    let direct_source = r#"
        .sig main_sig () -> (u64)
        .sig fp_sig (f32.gpr) -> (f32.gpr)
        .entry main
        .rodata
        .align 8
        input:
          .u64 0x3FA00000
        .end
        .func main main_sig
          ld.const r0, input
          call worker
          ret
        .end
        .func worker fp_sig
          fadd.f32.gpr r0, r0, r0
          ret
        .end
    "#;
    let direct_binary = assemble(direct_source).unwrap();
    let direct_disassembly = disassemble(&direct_binary).unwrap();
    assert_eq!(direct_binary, assemble(&direct_disassembly).unwrap());
    let mut direct = Module::parse(&direct_binary).unwrap();
    assert_eq!(direct.run().unwrap().r0, u64::from(2.5f32.to_bits()));

    let indirect_source =
        direct_source.replace("call worker", "lea.func r8, worker\n  call.ind r8, fp_sig");
    let mut indirect = Module::parse(&assemble(&indirect_source).unwrap()).unwrap();
    assert_eq!(indirect.run().unwrap().r0, u64::from(2.5f32.to_bits()));

    let tail_source = r#"
        .sig result_sig () -> (f32.gpr)
        .entry main
        .rodata
        .align 8
        input:
          .u64 0x3FA00000
        .end
        .func main result_sig
          ld.const r0, input
          call.tail worker
        .end
        .func worker result_sig
          fadd.f32.gpr r0, r0, r0
          ret
        .end
    "#;
    let mut tail = Module::parse(&assemble(tail_source).unwrap()).unwrap();
    assert_eq!(
        tail.run_with_registers(GuestRegisters::default())
            .unwrap()
            .gpr[0],
        u64::from(2.5f32.to_bits())
    );

    let stack_args = (0..9).map(|_| "f32.gpr").collect::<Vec<_>>().join(", ");
    let stack_source = format!(
        ".sig main_sig () -> (u64)\n\
         .sig worker_sig ({stack_args}) -> (u64)\n\
         .entry main\n\
         .func main main_sig frame=32\n\
           addi r8, r0, 77\n\
           addi sp, sp, -32\n\
           st.u64 r8, [sp]\n\
           call worker\n\
           addi sp, sp, 32\n\
           ret\n\
         .end\n\
         .func worker worker_sig\n\
           ld.u64 r0, [sp]\n\
           ret\n\
         .end\n"
    );
    let mut stack = Module::parse(&assemble(&stack_source).unwrap()).unwrap();
    assert_eq!(stack.run().unwrap().r0, 77);

    let tail_overflow_args = (0..9).map(|_| "f32.gpr").collect::<Vec<_>>().join(", ");
    let invalid_tail = format!(
        ".sig main_sig () -> (u64)\n\
         .sig worker_sig ({tail_overflow_args}) -> (u64)\n\
         .entry main\n\
         .func main main_sig\n\
           call.tail worker\n\
         .end\n\
         .func worker worker_sig\n\
           ret\n\
         .end\n"
    );
    assert!(
        assemble(&invalid_tail)
            .unwrap_err()
            .0
            .contains("unsupported signature")
    );

    let eh_source = r#"
        .sig main_sig () -> (u64)
        .sig payload_sig (f32.gpr) -> ()
        .tag payload payload_sig local
        .entry main
        .rodata
        .align 8
        payload_value:
          .u64 0x7FC12345
        .end
        .func main main_sig
          .eh_region try_start try_end { catch payload -> caught }
        try_start:
          ld.const r0, payload_value
          eh.throw payload
        try_end:
          ret
        caught:
          ret
        .end
    "#;
    let mut exception = Module::parse(&assemble(eh_source).unwrap()).unwrap();
    assert_eq!(exception.run().unwrap().r0, 0x7FC1_2345);
}
