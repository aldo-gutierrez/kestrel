# `vmin`

Integer i64 minimum uses `vpcmpgtq` and `vpblendvb`; unsigned operands are
sign-bit biased before comparison. The f32/f64 path uses AVX `vminps`/`vminpd`
plus fixups: if one operand is NaN it selects the numeric operand, if both are
NaN it returns the second operand, and a zero tie selects -0. The previous
scalar code is retained in generated comments.

Measured speedups were 1.73x for signed i64, 2.24x for f32, and 3.06x for f64;
each case won all 15 paired runs. NaN payload and signed-zero cases were
checked against the interpreter.
