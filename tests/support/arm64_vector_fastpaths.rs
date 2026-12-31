use std::fmt::Write as _;

const PREAMBLE: &str = r#"
.sig main_sig () -> (u64)
.sig hash_sig (u64, ptr) -> (u64)
.entry main
.rodata
.align 32
sample_a:
  .u8 0, 1, 2, 3, 0x7f, 0x80, 0xfe, 0xff, 15, 16, 31, 32, 63, 64, 127, 128
  .u8 255, 254, 129, 128, 127, 126, 65, 64, 33, 32, 17, 16, 15, 3, 1, 0
sample_b:
  .u8 255, 128, 127, 16, 15, 1, 0, 2, 0x80, 0x7f, 0xff, 0x01, 7, 9, 11, 13
  .u8 0, 1, 2, 3, 4, 5, 6, 7, 127, 128, 129, 250, 251, 252, 254, 255
controls:
  .u8 0, 15, 16, 17, 31, 127, 128, 255, 1, 14, 2, 13, 3, 12, 4, 11
  .u8 15, 0, 255, 128, 127, 16, 14, 1, 13, 2, 12, 3, 11, 4, 10, 5
dot_a:
  .u8 128, 128, 128, 128, 127, 127, 127, 127, 255, 255, 255, 255, 1, 2, 3, 4
  .u8 255, 255, 255, 255, 0, 0, 0, 0, 128, 127, 255, 1, 1, 1, 1, 1
dot_b:
  .u8 128, 128, 128, 128, 128, 128, 128, 128, 255, 255, 255, 255, 1, 2, 3, 4
  .u8 127, 127, 127, 127, 255, 255, 255, 255, 127, 128, 1, 255, 128, 128, 128, 128
accumulator:
  .u32 0x7ffffffe, 0x80000001, 0xfffffffe, 0, 0x7fffffff, 0xffffffff, 1, 0x80000000
floats:
  .u32 0x7fc00001, 0x7f800000, 0xff800000, 0xbff33333
  .u32 0x4f7fffff, 0x4f800000, 0xcf000000, 0x3ff33333
floats_edges:
  .u32 0x7f800001, 0xffc00001, 0x80000000, 0x00000001
  .u32 0x4effffff, 0xcf000001, 0x3f7fffff, 0xbf800000
integer_edges:
  .u64 0x8000000000000000, 0x7fffffffffffffff, 0x8000800080008000, 0x7fff7fff7fff7fff
minmax_a:
  .u32 0x7f800001, 0x7fc01234, 0x80000000, 0x00000000
  .u32 0x00000001, 0x80000001, 0x7f800000, 0xff800000
minmax_b:
  .u32 0x7fc05678, 0x7f800002, 0x00000000, 0x80000000
  .u32 0x00000000, 0x80000000, 0xff800000, 0x7f800000
gather_permutation:
  .u32 7, 0, 6, 1, 5, 2, 4, 3
gather_duplicate:
  .u32 0, 1, 2, 3, 4, 5, 6, 6
gather_short:
  .u32 0, 1, 2, 3, 0, 1, 2, 3
gather_partial:
  .u32 0, 1, 2, 3, 0xffffffff, 0x80000000, 0xffffffff, 0x7fffffff
gather_negative:
  .i32 -4, -3, -2, -1, 0, 1, 2, 3
shift_count_max:
  .u64 0xffffffffffffffff
shift_count_high:
  .u64 0x8000000000000041
.align 32
shift_lanes:
  .u64 0, 1, 63, 64
shift_lanes_edges:
  .u64 65, 127, 0xffffffffffffffff, 0x8000000000000040
.align 32
poison:
  .u64 0xfedcba9876543210, 0x0123456789abcdef, 0xa5a5a5a5a5a5a5a5, 0x5a5a5a5a5a5a5a5a
fnv_offset:
  .u64 14695981039346656037
fnv_prime:
  .u64 1099511628211
.end
.data
.align 32
scratch:
  .zero 32
gather_values:
  .u32 0x11223344, 0x55667788, 0x99aabbcc, 0xddeeff00
  .u32 0x01020304, 0x50607080, 0x90a0b0c0, 0xd0e0f000
gather_tail:
  .u32 11, 22, 33, 44
.end
.func hash hash_sig
  xor r2, r2, r2
  ld.const r3, fnv_prime
hash_loop:
  ld.idx.u8 r4, [r1 + r2]
  xor r0, r0, r4
  mul r0, r0, r3
  addi r2, r2, 1
  xor r4, r4, r4
  addi r4, r4, 32
  br.lt.u r2, r4, hash_loop
  ret
.end
.func main main_sig saved=r10,r11
  ld.const r10, fnv_offset
  lea.global r11, scratch
"#;

fn probe(source: &mut String, operation: &str, destination: usize, a: &str, b: &str) {
    writeln!(
        source,
        "  vload.const vr1, {a}\n\
         \x20 vload.const vr2, {b}\n\
         \x20 vload.const vr3, accumulator\n\
         \x20 vload.const vr4, poison\n\
         \x20 {operation}\n\
         \x20 vstore vr{destination}, [r11]\n\
         \x20 mov r0, r10\n\
         \x20 mov r1, r11\n\
         \x20 call hash\n\
         \x20 mov r10, r0"
    )
    .unwrap();
}

fn append_conversions(source: &mut String, widths: &[&str]) {
    for suffix in widths {
        for input in ["floats", "floats_edges"] {
            for signedness in ["s", "u"] {
                for destination in [1, 4] {
                    let operation =
                        format!("vcvt.f2i.sat.{signedness}.f32{suffix} vr{destination}, vr1");
                    probe(source, &operation, destination, input, "sample_b");
                }
            }
        }
    }
}

pub fn conversion_source() -> String {
    let mut source = PREAMBLE.to_owned();
    append_conversions(&mut source, &[""]);
    source.push_str("  mov r0, r10\n  ret\n.end\n");
    source
}

pub fn optimization_source() -> String {
    let mut source = PREAMBLE.to_owned();
    for suffix in ["", ".v128"] {
        for ty in ["i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64"] {
            for mnemonic in ["vadd", "vsub"] {
                for destination in [1, 2, 4] {
                    let operation = format!("{mnemonic}.{ty}{suffix} vr{destination}, vr1, vr2");
                    probe(
                        &mut source,
                        &operation,
                        destination,
                        "integer_edges",
                        "sample_b",
                    );
                }
                for destination in [1, 4] {
                    let operation = format!("{mnemonic}.{ty}{suffix} vr{destination}, vr1, vr1");
                    probe(
                        &mut source,
                        &operation,
                        destination,
                        "integer_edges",
                        "sample_b",
                    );
                }
            }
            for mnemonic in ["vabs", "vneg"] {
                for destination in [1, 4] {
                    let operation = format!("{mnemonic}.{ty}{suffix} vr{destination}, vr1");
                    probe(
                        &mut source,
                        &operation,
                        destination,
                        "integer_edges",
                        "sample_b",
                    );
                }
            }
        }
        for ty in ["i8", "u8", "i16", "u16", "i32", "u32"] {
            for half in ["lo", "hi"] {
                for destination in [1, 4] {
                    let operation = format!("vcvt.widen.{half}.{ty}{suffix} vr{destination}, vr1");
                    probe(
                        &mut source,
                        &operation,
                        destination,
                        "integer_edges",
                        "sample_b",
                    );
                }
            }
        }
        for ty in ["i16", "u16"] {
            for destination in [1, 2, 4] {
                let operation = format!("vcvt.narrow.wrap.{ty}{suffix} vr{destination}, vr1, vr2");
                probe(
                    &mut source,
                    &operation,
                    destination,
                    "integer_edges",
                    "sample_b",
                );
            }
            for destination in [1, 4] {
                let operation = format!("vcvt.narrow.wrap.{ty}{suffix} vr{destination}, vr1, vr1");
                probe(
                    &mut source,
                    &operation,
                    destination,
                    "integer_edges",
                    "sample_b",
                );
            }
        }
        for count in [0, 1, 31, 63, 64, 65, 127] {
            for destination in [1, 4] {
                writeln!(source, "  xor r5, r5, r5\n  addi r5, r5, {count}").unwrap();
                let operation = format!("vshift.gpr.sra.i64{suffix} vr{destination}, vr1, r5");
                probe(
                    &mut source,
                    &operation,
                    destination,
                    "integer_edges",
                    "sample_b",
                );
            }
        }
        for count in ["shift_count_max", "shift_count_high"] {
            for destination in [1, 4] {
                writeln!(source, "  ld.const r5, {count}").unwrap();
                let operation = format!("vshift.gpr.sra.i64{suffix} vr{destination}, vr1, r5");
                probe(
                    &mut source,
                    &operation,
                    destination,
                    "integer_edges",
                    "sample_b",
                );
            }
        }
    }
    source.push_str("  mov r0, r10\n  ret\n.end\n");
    source
}

pub fn minmax_source() -> String {
    let mut source = PREAMBLE.to_owned();
    for suffix in ["", ".v128"] {
        for a in ["minmax_a", "minmax_b", "floats", "floats_edges"] {
            for b in ["minmax_a", "minmax_b", "floats", "floats_edges"] {
                for mnemonic in ["vmin", "vmax"] {
                    for destination in [1, 2, 4] {
                        let operation = format!("{mnemonic}.f32{suffix} vr{destination}, vr1, vr2");
                        probe(&mut source, &operation, destination, a, b);
                    }
                    for mnemonic in ["vmin", "vmax"] {
                        for destination in [1, 4] {
                            let operation =
                                format!("{mnemonic}.f32{suffix} vr{destination}, vr1, vr1");
                            probe(&mut source, &operation, destination, a, "sample_b");
                        }
                    }
                }
            }
        }
    }
    source.push_str("  mov r0, r10\n  ret\n.end\n");
    source
}

pub fn vector_chain_source() -> String {
    let mut source = PREAMBLE.to_owned();
    for suffix in ["", ".v128"] {
        for ty in ["i64", "u64"] {
            for destination in [1, 2, 4] {
                let operation = format!("vmul.{ty}{suffix} vr{destination}, vr1, vr2");
                probe(
                    &mut source,
                    &operation,
                    destination,
                    "integer_edges",
                    "sample_b",
                );
            }
            for destination in [1, 4] {
                let operation = format!("vmul.{ty}{suffix} vr{destination}, vr1, vr1");
                probe(
                    &mut source,
                    &operation,
                    destination,
                    "integer_edges",
                    "sample_b",
                );
            }
        }
        for counts in ["shift_lanes", "shift_lanes_edges"] {
            for destination in [1, 2, 4] {
                let operation = format!("vshift.vr.sra.i64{suffix} vr{destination}, vr1, vr2");
                probe(
                    &mut source,
                    &operation,
                    destination,
                    "integer_edges",
                    counts,
                );
            }
        }
        for destination in [1, 4] {
            let operation = format!("vshift.vr.sra.i64{suffix} vr{destination}, vr1, vr1");
            probe(
                &mut source,
                &operation,
                destination,
                "integer_edges",
                "sample_b",
            );
        }
        for mask in [0, 5, 15, 85, 255] {
            writeln!(
                source,
                "  xor r5, r5, r5\n  addi r5, r5, {mask}\n  vmask.from_gpr.i32{suffix} vr14, r5"
            )
            .unwrap();
            for destination in [1, 2, 4] {
                let operation = format!(
                    "vselect.i32{suffix} vr{destination}, vr1, vr2\n  vadd.i32{suffix} vr{destination}, vr{destination}, vr2"
                );
                probe(&mut source, &operation, destination, "sample_a", "sample_b");
            }
        }
        for destination in [1, 2, 4] {
            let operation = format!(
                "vzip.lo.i32{suffix} vr{destination}, vr1, vr2\n  vunzip.hi.i32{suffix} vr2, vr{destination}, vr1\n  vadd.i32{suffix} vr{destination}, vr{destination}, vr2"
            );
            probe(&mut source, &operation, destination, "sample_a", "sample_b");
        }
        for mask in [0, 5, 15, 85, 255] {
            writeln!(
                source,
                "  vload.const vr2, sample_b\n\
                 \x20 lea.global r8, gather_values\n\
                 \x20 xor r5, r5, r5\n\
                 \x20 addi r5, r5, {mask}\n\
                 \x20 vmask.from_gpr.i32{suffix} vr14, r5\n\
                 \x20 vload.masked.i32{suffix} vr1, [r8]\n\
                 \x20 vadd.i32{suffix} vr1, vr1, vr2\n\
                 \x20 vstore.masked.i32{suffix} vr1, [r8]\n\
                 \x20 vstore vr1, [r11]\n\
                 \x20 mov r0, r10\n\
                 \x20 mov r1, r11\n\
                 \x20 call hash\n\
                 \x20 mov r10, r0"
            )
            .unwrap();
        }
    }
    source.push_str("  mov r0, r10\n  ret\n.end\n");
    source
}

pub fn logic_gather_source() -> String {
    let cases = [
        GatherCase {
            indices: "gather_permutation",
            base: "gather_values",
            offset: 0,
            count: 8,
            mask_type: "i32",
            scale: 4,
            masked: true,
        },
        GatherCase {
            indices: "gather_duplicate",
            base: "gather_values",
            offset: 0,
            count: 8,
            mask_type: "i32",
            scale: 4,
            masked: true,
        },
        GatherCase {
            indices: "gather_permutation",
            base: "gather_values",
            offset: 1,
            count: 8,
            mask_type: "i32",
            scale: 4,
            masked: true,
        },
        GatherCase {
            indices: "gather_partial",
            base: "gather_values",
            offset: 0,
            count: 4,
            mask_type: "i32",
            scale: 4,
            masked: true,
        },
        GatherCase {
            indices: "gather_short",
            base: "gather_tail",
            offset: 0,
            count: 8,
            mask_type: "i32",
            scale: 4,
            masked: true,
        },
    ];
    let mut source = PREAMBLE.to_owned();
    for suffix in ["", ".v128"] {
        for mnemonic in ["vand", "vor", "vxor"] {
            for destination in [1, 2, 4] {
                let operation = format!("{mnemonic}{suffix} vr{destination}, vr1, vr2");
                probe(&mut source, &operation, destination, "sample_a", "sample_b");
            }
            for destination in [1, 4] {
                let operation = format!("{mnemonic}{suffix} vr{destination}, vr1, vr1");
                probe(&mut source, &operation, destination, "sample_a", "sample_b");
            }
        }
        for destination in [1, 4] {
            let operation = format!("vnot{suffix} vr{destination}, vr1");
            probe(&mut source, &operation, destination, "sample_a", "sample_b");
        }
        for mnemonic in ["vand", "vor", "vxor"] {
            let operation =
                format!("{mnemonic}{suffix} vr1, vr1, vr2\n  vadd.i32{suffix} vr1, vr1, vr2");
            probe(&mut source, &operation, 1, "sample_a", "sample_b");
            let operation =
                format!("vadd.u32{suffix} vr1, vr1, vr2\n  {mnemonic}{suffix} vr1, vr1, vr2");
            probe(&mut source, &operation, 1, "sample_a", "sample_b");
        }
        let operation = format!("vnot{suffix} vr1, vr1\n  vadd.i32{suffix} vr1, vr1, vr2");
        probe(&mut source, &operation, 1, "sample_a", "sample_b");
        let operation = format!("vadd.i32{suffix} vr1, vr1, vr2\n  vnot{suffix} vr1, vr1");
        probe(&mut source, &operation, 1, "sample_a", "sample_b");
        let label = if suffix.is_empty() {
            "skip_logic_v256"
        } else {
            "skip_logic_v128"
        };
        let operation = format!(
            "jmp {label}\n  vand{suffix} vr1, vr1, vr2\n{label}:\n  vadd.i32{suffix} vr4, vr1, vr2"
        );
        probe(&mut source, &operation, 4, "sample_a", "sample_b");

        for element in ["i32", "u32", "f32"] {
            for index_mode in ["s", "u"] {
                for destination in [1, 4] {
                    for case in &cases {
                        gather_probe(&mut source, suffix, element, index_mode, destination, case);
                    }
                }
            }
        }
        for destination in [1, 4] {
            gather_probe(
                &mut source,
                suffix,
                "i32",
                "s",
                destination,
                &GatherCase {
                    indices: "gather_negative",
                    base: "gather_values",
                    offset: 16,
                    count: 8,
                    mask_type: "i32",
                    scale: 4,
                    masked: true,
                },
            );
            gather_probe(
                &mut source,
                suffix,
                "i32",
                "s",
                destination,
                &GatherCase {
                    indices: "gather_short",
                    base: "gather_values",
                    offset: 0,
                    count: 19,
                    mask_type: "i8",
                    scale: 4,
                    masked: true,
                },
            );
            for scale in [1, 2, 8] {
                gather_probe(
                    &mut source,
                    suffix,
                    "i32",
                    "s",
                    destination,
                    &GatherCase {
                        indices: "gather_short",
                        base: "gather_values",
                        offset: 0,
                        count: 8,
                        mask_type: "i32",
                        scale,
                        masked: true,
                    },
                );
            }
            gather_probe(
                &mut source,
                suffix,
                "i32",
                "s",
                destination,
                &GatherCase {
                    indices: "gather_permutation",
                    base: "gather_values",
                    offset: 0,
                    count: 0,
                    mask_type: "i32",
                    scale: 4,
                    masked: false,
                },
            );
        }
        writeln!(
            source,
            "  vload.const vr1, gather_partial\n\
             \x20 xor r5, r5, r5\n\
             \x20 xor r8, r8, r8\n\
             \x20 vtail.mask.i32{suffix} vr14, r5\n\
             \x20 vgather.i32.s.masked{suffix} vr1, [r8 + vr1 * 4]\n\
             \x20 vstore vr1, [r11]\n\
             \x20 mov r0, r10\n\
             \x20 mov r1, r11\n\
             \x20 call hash\n\
             \x20 mov r10, r0"
        )
        .unwrap();
    }
    source.push_str("  mov r0, r10\n  ret\n.end\n");
    source
}

struct GatherCase {
    indices: &'static str,
    base: &'static str,
    offset: usize,
    count: usize,
    mask_type: &'static str,
    scale: usize,
    masked: bool,
}

fn gather_probe(
    source: &mut String,
    suffix: &str,
    element: &str,
    index_mode: &str,
    destination: usize,
    case: &GatherCase,
) {
    let GatherCase {
        indices,
        base,
        offset,
        count,
        mask_type,
        scale,
        masked,
    } = case;
    let mask_suffix = if *masked { ".masked" } else { "" };
    writeln!(
        source,
        "  vload.const vr1, {indices}\n\
         \x20 vload.const vr4, poison\n\
         \x20 lea.global r8, {base}\n\
         \x20 addi r8, r8, {offset}\n\
         \x20 xor r5, r5, r5\n\
         \x20 addi r5, r5, {count}\n\
         \x20 vtail.mask.{mask_type}{suffix} vr14, r5\n\
         \x20 vgather.{element}.{index_mode}{mask_suffix}{suffix} vr{destination}, [r8 + vr1 * {scale}]\n\
         \x20 vstore vr{destination}, [r11]\n\
         \x20 mov r0, r10\n\
         \x20 mov r1, r11\n\
         \x20 call hash\n\
         \x20 mov r10, r0"
    )
    .unwrap();
}

pub fn gather_trap_source(indices: &str, base: &str, constant_base: bool) -> String {
    let mut source = PREAMBLE.to_owned();
    let base_op = if constant_base {
        "ld.const"
    } else {
        "lea.global"
    };
    writeln!(
        source,
        "  vload.const vr1, {indices}\n\
         \x20 {base_op} r8, {base}\n\
         \x20 xor r5, r5, r5\n\
         \x20 addi r5, r5, 8\n\
         \x20 vtail.mask.i32 vr14, r5\n\
         \x20 vgather.i32.s.masked vr1, [r8 + vr1 * 4]\n\
         \x20 addi r0, r0, 0\n\
         \x20 ret\n.end"
    )
    .unwrap();
    source
}

pub fn source() -> String {
    let mut source = PREAMBLE.to_owned();
    append_conversions(&mut source, &["", ".v128"]);
    for suffix in ["", ".v128"] {
        for ty in ["i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64"] {
            for destination in [1, 4] {
                let operation = format!("vpopcnt.{ty}{suffix} vr{destination}, vr1");
                probe(&mut source, &operation, destination, "sample_a", "sample_b");
            }
        }
        for ty in ["i8", "u8"] {
            for destination in [1, 2, 4] {
                let operation = format!("vmul.{ty}{suffix} vr{destination}, vr1, vr2");
                probe(&mut source, &operation, destination, "sample_a", "sample_b");
            }
        }
        for mnemonic in ["vshuffle128.b", "vshuffle128.b.relaxed"] {
            for destination in [1, 2, 4] {
                let operation = format!("{mnemonic}{suffix} vr{destination}, vr1, vr2");
                probe(&mut source, &operation, destination, "sample_a", "controls");
            }
        }
        for ty in [
            "i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64", "f32", "f64",
        ] {
            for mnemonic in ["vzip.lo", "vzip.hi", "vunzip.lo", "vunzip.hi"] {
                for destination in [1, 2, 4] {
                    let operation = format!("{mnemonic}.{ty}{suffix} vr{destination}, vr1, vr2");
                    probe(&mut source, &operation, destination, "sample_a", "sample_b");
                }
            }
        }
        for ty in ["i32", "u32"] {
            for destination in [1, 4] {
                let operation = format!("vreduce.add.{ty}{suffix} vr{destination}, vr1");
                probe(&mut source, &operation, destination, "sample_a", "sample_b");
            }
        }
        for mode in ["s8s8", "u8u8", "u8s8"] {
            for overflow in ["wrap", "sat"] {
                for destination in [1, 2, 3, 4] {
                    let operation =
                        format!("vdot4.{mode}.{overflow}{suffix} vr{destination}, vr1, vr2, vr3");
                    probe(&mut source, &operation, destination, "dot_a", "dot_b");
                }
            }
        }
    }
    source.push_str("  mov r0, r10\n  ret\n.end\n");
    source
}
