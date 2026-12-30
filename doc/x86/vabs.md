# `vabs.i64`

AVX2 has no packed qword absolute-value instruction. The lowering creates an
all-ones sign mask with `vpcmpgtq`, then computes `(value ^ sign) - sign` with
`vpxor` and `vpsubq`. `INT64_MIN` remains the same bit pattern, matching KBC's
wrapping lane behavior. The old scalar loop is retained in generated comments.

The measured kernel improved from 21.957 ms to 8.880 ms (2.47x, 15/15 paired
wins).
