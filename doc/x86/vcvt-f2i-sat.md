# `vcvt.f2i.sat`

For f32→i32/u32, AVX2 `vcvttps2dq` performs truncation and vector comparisons
plus blends handle saturation and NaN-to-zero. Unsigned conversion splits at
2^31 so the signed conversion instruction can cover the full u32 range. For
f64→i64/u64, the lowering truncates, splits the magnitude into 32-bit limbs,
converts/reassembles qwords, then applies signed/unsigned saturation masks.
The previous scalar `kbc_f2i_sat` loop remains in generated comments.

Measured speedups: f32→i32 5.03x, f32→u32 5.48x, f64→i64 2.97x, and f64→u64
3.39x. Each won all 15 paired runs. NaNs, infinities, and integer boundaries
were checked against the interpreter.
