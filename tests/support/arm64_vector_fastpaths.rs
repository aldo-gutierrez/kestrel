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
