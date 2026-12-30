use kestrel::{Module, asm::assemble, disasm::disassemble};
use std::collections::BTreeSet;

const V1_OPCODE_TABLE: &str = include_str!("../doc/SPEC.md");

fn instruction_opcodes(module: &[u8]) -> BTreeSet<u8> {
    let section_count = u32::from_le_bytes(module[24..28].try_into().unwrap()) as usize;
    for index in 0..section_count {
        let entry = 64 + index * 16;
        let kind = u32::from_le_bytes(module[entry..entry + 4].try_into().unwrap());
        if kind == 9 {
            let offset =
                u32::from_le_bytes(module[entry + 8..entry + 12].try_into().unwrap()) as usize;
            let size =
                u32::from_le_bytes(module[entry + 12..entry + 16].try_into().unwrap()) as usize;
            return module[offset..offset + size]
                .chunks_exact(4)
                .map(|word| (u32::from_le_bytes(word.try_into().unwrap()) >> 24) as u8)
                .collect();
        }
    }
    panic!("assembled module must contain a .code section");
}

fn code_section_offset(module: &[u8]) -> usize {
    let section_count = u32::from_le_bytes(module[24..28].try_into().unwrap()) as usize;
    for index in 0..section_count {
        let entry = 64 + index * 16;
        let kind = u32::from_le_bytes(module[entry..entry + 4].try_into().unwrap());
        if kind == 9 {
            return u32::from_le_bytes(module[entry + 8..entry + 12].try_into().unwrap()) as usize;
        }
    }
    panic!("assembled module must contain a .code section");
}

#[test]
fn specification_lists_every_allocated_v10_opcode_once() {
    let opcode_table = V1_OPCODE_TABLE
        .split("### 4.1")
        .nth(1)
        .and_then(|rest| rest.split("### 4.7").next())
        .expect("SPEC.md must contain the v1.0 opcode table");
    let mut documented = Vec::new();

    for line in opcode_table.lines() {
        let Some(cell) = line.split('|').nth(1) else {
            continue;
        };
        let Some(hex) = cell
            .trim()
            .strip_prefix("`0x")
            .and_then(|s| s.strip_suffix('`'))
        else {
            continue;
        };
        if hex.len() != 2 {
            continue;
        }
        let opcode = u8::from_str_radix(hex, 16).expect("opcode table cells must be hex");
        if opcode <= 0x7D {
            documented.push(opcode);
        }
    }

    let expected = (0x00..=0x7D).collect::<Vec<_>>();
    assert_eq!(documented, expected);
}

#[test]
fn verifier_and_disassembler_reject_reserved_opcode_ranges() {
    let source =
        ".sig main_sig () -> (u64)\n.entry main\n.func main main_sig\n  nop\n  ret\n.end\n";
    let valid = assemble(source).expect("baseline module must assemble and verify");
    let code_offset = code_section_offset(&valid);

    for opcode in [0x7E, 0x7F, 0x80, 0xFD, 0xFE, 0xFF] {
        let mut invalid = valid.clone();
        invalid[code_offset + 3] = opcode;
        assert!(
            Module::parse(&invalid).is_err(),
            "verifier must reject reserved opcode 0x{opcode:02X}"
        );
        assert!(
            disassemble(&invalid).is_err(),
            "disassembler must reject reserved opcode 0x{opcode:02X}"
        );
    }
}

#[test]
fn assembles_verifies_disassembles_and_executes_scalar_vector_corpus() {
    let source = r#"
        .sig main_sig () -> (u64)
        .entry main

        .func main main_sig
          addi r1, r0, 6
          addi r2, r0, 7
          nop
          mov r3, r1
          addi r3, r3, -1
          add r3, r1, r2
          sub r3, r1, r2
          mul r3, r1, r2
          mulh.s r3, r1, r2
          mulh.u r3, r1, r2
          div.s r3, r1, r2
          div.u r3, r1, r2
          rem.s r3, r1, r2
          rem.u r3, r1, r2
          and r3, r1, r2
          or r3, r1, r2
          xor r3, r1, r2
          not r3, r1
          shl r3, r1, r2
          shr.u r3, r1, r2
          shr.s r3, r1, r2
          shli r3, r1, 2
          shri.u r3, r1, 2
          shri.s r3, r1, 2
          andi r3, r1, 3
          ori r3, r1, 3
          xori r3, r1, 3
          clz r3, r1
          ctz r3, r1
          popcnt r3, r1
          pext r3, r1, r2
          pdep r3, r1, r2
          crc32c.i64 r3, r1, r2
          sext.i8 r3, r1
          zext.i16 r3, r1
          bitcast.g2v.i64 vr0, r1
          bitcast.v2g.i64 r3, vr0
          fadd.f32 vr0, vr1, vr2
          fsub.f64 vr0, vr1, vr2
          fmul.f32 vr0, vr1, vr2
          fdiv.f64 vr0, vr1, vr2
          fmadd.f32 vr0, vr1, vr2, vr3
          fsqrt.f32 vr0, vr1
          fabs.f32 vr0, vr1
          fneg.f64 vr0, vr1
          fcopysign.f32 vr0, vr1, vr2
          fmin.f32 vr0, vr1, vr2
          fmax.f64 vr0, vr1, vr2
          fround.roundeven.f32 vr0, vr1
          fset.eq.f32 r3, vr1, vr2
          fselect.f32 vr0, vr1, vr2, r3
          cvt.i2f.i64.f32 vr0, r1
          cvt.f2i.sat.f32.i64 r3, vr0
          cvt.f2f.f64 vr0, vr1
          bswap.i32 r3, r1
          rol r3, r1, r2
          ror r3, r1, r2
          vmov vr0, vr1
          vadd.i32 vr0, vr1, vr2
          vsub.u16 vr0, vr1, vr2
          vmul.i64 vr0, vr1, vr2
          vfdiv.f32 vr0, vr1, vr2
          vfmadd.f32 vr0, vr1, vr2, vr3
          vfsqrt.f64 vr0, vr1
          vabs.i16 vr0, vr1
          vneg.i32 vr0, vr1
          vand vr0, vr1, vr2
          vor vr0, vr1, vr2
          vxor vr0, vr1, vr2
          vnot vr0, vr1
          vmin.i32 vr0, vr1, vr2
          vmax.u32 vr0, vr1, vr2
          vfround.floor.f32 vr0, vr1
          vshift.gpr.sll.i32 vr0, vr1, r2
          vshift.vr.srl.i32 vr0, vr1, vr2
          vcmp.eq.i32 vr14, vr1, vr2
          vtail.mask.i32 vr14, r1
          vmask.not vr14, vr14
          vmask.any.i32 r3
          vselect.i32 vr0, vr1, vr2
          vbroadcast.i32 vr0, r1
          vbroadcast.i32 vr0, vr1[0]
          vextract.i32 r3, vr0[0]
          vextract.i32 vr0, vr1[0]
          vinsert.i32 vr0, vr1, r2, 0
          vinsert.i32 vr0, vr1, vr2, 0
          vzip.lo.i32 vr0, vr1, vr2
          vunzip.hi.i32 vr0, vr1, vr2
          vreverse.i32 vr0, vr1
          vpermute.i32 vr0, vr1, vr2
          vshuffle128.b vr0, vr1, vr2
          vreduce.add.i32 vr0, vr1
          vcvt.i2f.s.f32 vr0, vr1
          vcvt.f2i.sat.s.f32 vr0, vr1
          vcvt.widen.lo.i8 vr0, vr1
          vcvt.narrow.wrap.i16 vr0, vr1, vr2
          vavg.i32 vr0, vr1, vr2
          vpopcnt.i32 vr0, vr1
          addi r0, r0, 42
          ret
        .end
    "#;

    let first = assemble(source).expect("scalar/vector corpus must assemble and verify");
    let mut expected_opcodes = BTreeSet::from([0x00, 0x0A]);
    expected_opcodes.extend(0x10..=0x27);
    expected_opcodes.extend(0x38..=0x47);
    expected_opcodes.extend(0x49..=0x6C);
    expected_opcodes.extend([0x6F, 0x7B, 0x7C, 0x7D]);
    assert_eq!(instruction_opcodes(&first), expected_opcodes);

    let mut module = Module::parse(&first).expect("assembled corpus must verify");
    assert_eq!(module.run().expect("corpus must execute").r0, 42);

    let canonical = disassemble(&first).expect("verified corpus must disassemble");
    let second = assemble(&canonical).expect("disassembly must reassemble and verify");
    assert_eq!(
        first, second,
        "canonical disassembly must preserve module bytes"
    );
    assert_eq!(
        Module::parse(&second)
            .expect("round-tripped corpus must verify")
            .run()
            .expect("round-tripped corpus must execute")
            .r0,
        42
    );
}

#[test]
fn roundtrips_control_memory_atomic_and_capability_opcodes() {
    let source = r#"
        .cap CAP_ATOMICS CAP_TLS CAP_EH CAP_VGATHER CAP_AI_ML
        .sig main_sig () -> (u64)
        .sig host_sig extern_c () -> (u64)
        .sig tag_sig () -> ()
        .sig exception_sig (exnref) -> ()
        .entry main
        .import "host_call" host_sig
        .tag sample_tag tag_sig local

        .rodata
          .align 8
        scalar_constant:
          .u64 123
          .align 32
        vector_constant:
          .zero 32
        gather_indices:
          .i32 0, 1, 2, 3, 0, 0, 0, 0
        .end

        .data
          .align 32
        global_data:
          .zero 64
        .end

        .tdata
        tls_data:
          .u64 0
        .end

        .func main main_sig
          .brtable jump_table, finished, finished
          trap.eq r1, r2, 7
          set.eq r3, r1, r2
          select r3, r1, r2, r3
          jmp jump_done
          nop
        jump_done:
          br.eq r1, r2, branch_done
          nop
        branch_done:
          br.z r0, branch_zero_done
          nop
        branch_zero_done:
          br.nz r1, branch_nonzero_done
          nop
        branch_nonzero_done:
          br.feq.f32 vr0, vr1, branch_fp_done
          nop
        branch_fp_done:
          call helper
          lea.func r5, helper
          call.ind r5, main_sig
          call.ffi host_call
          ld.const r6, scalar_constant
          lea.global r4, global_data
          lea r5, [r4 + 8]
          ld.i64 r6, [r4 + 0]
          st.i64 r6, [r4 + 8]
          ld.idx.i64 r6, [r4 + r2 * 8]
          st.idx.i64 r6, [r4 + r2 * 8]
          prefetch [r4 + 0]
          vload.const vr0, vector_constant
          vload vr1, [r4 + 0]
          vload.a vr1, [r4 + 0]
          vstore vr1, [r4 + 0]
          vstore.a vr1, [r4 + 0]
          vload.masked.i32 vr1, [r4 + 0]
          vstore.masked.i32 vr1, [r4 + 0]
          atomic.load.i64.seq_cst r6, [r4]
          atomic.store.i64.seq_cst [r4], r6
          atomic.cas.i64.seq_cst r6, [r4], r1, r2
          atomic.add.i64.seq_cst r6, [r4], r2
          atomic.fence.seq_cst
          tls.addr r7, tls_data
          vload.const vr2, gather_indices
          vgather.i32.s.masked vr3, [r4 + vr2 * 4]
          vdot4.s8s8.wrap vr4, vr1, vr2, vr3
          alu.ovf.add.u64 r8, r1, r2, r9
          br.table r1, jump_table
        finished:
          pause
          ret
        .end

        .func helper main_sig
          ret
        .end

        .func direct_tail main_sig
          call.tail helper
        .end

        .func indirect_tail main_sig
          lea.func r1, helper
          call.ind.tail r1, main_sig
        .end

        .func trapper main_sig
          trap 17
        .end

        .func thrower tag_sig
          eh.throw sample_tag
        .end

        .func rethrower exception_sig
          eh.throw.ref r0
        .end

        .func drop_exception exception_sig
          eh.drop r0
          ret
        .end
    "#;
    let binary = assemble(source).expect("control/memory corpus must assemble and verify");
    let canonical = disassemble(&binary).expect("verified corpus must disassemble");
    let roundtrip = assemble(&canonical).expect("disassembly must reassemble and verify");
    assert_eq!(
        binary, roundtrip,
        "canonical disassembly must preserve module bytes"
    );

    let mut combined = instruction_opcodes(&binary);
    combined.insert(0x00);
    combined.insert(0x0A);
    combined.extend(0x10..=0x27);
    combined.extend(0x38..=0x47);
    combined.extend(0x49..=0x6C);
    combined.extend([0x6F, 0x7B, 0x7C, 0x7D]);
    let expected = (0x00..=0x7D).collect();
    assert_eq!(combined, expected);
}
