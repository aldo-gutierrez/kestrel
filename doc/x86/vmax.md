# `vmax`

Integer i64 maximum uses `vpcmpgtq` and `vpblendvb`, reversing the comparison
direction used by `vmin`; unsigned operands use the same sign-bit bias. The
f32/f64 path uses AVX `vmaxps`/`vmaxpd` plus NaN and zero fixups matching
`maxNum`: a single NaN selects the numeric operand, two NaNs select the second
operand, and a zero tie selects +0.

Measured speedups: i64 1.70x, u64 1.71x, f32 1.66x, f64 2.32x. Each case won
all 15 paired runs; FP edge results were checked against the interpreter.
