# `vcvt.i2f`

Signed i32→f32 already used `vcvtdq2ps`. Unsigned u32→f32 now splits each
value into 16-bit halves, converts both halves exactly, scales the high half,
and performs one final f32 addition for RNE. i64/u64→f64 splits each qword into
32-bit limbs, corrects unsigned limbs, scales the high limb, and rounds once
when the two exact doubles are added. The scalar C sequences remain commented.

Measured speedups: u32→f32 3.04x, i64→f64 2.29x, u64→f64 2.11x. Each won all
15 paired runs. Tests include high-bit and double-rounding boundary values.
