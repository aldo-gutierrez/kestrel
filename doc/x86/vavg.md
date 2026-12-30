# `vavg.i32` / `vavg.i64`

The AVX2 lowering avoids overflow with the identity
`floor((a+b)/2) = (a & b) + ((a ^ b) >> 1)`, then adds the low bit of `a ^ b`
to round upward. Signed i32 uses arithmetic shift; signed i64 synthesizes its
sign fill with a qword compare, while unsigned lanes use logical shifts. The
scalar fallback remains commented in generated C.

Measured speedups were i32 5.36x, u32 4.78x, i64 3.56x, and u64 1.63x; each won
all 15 paired runs. Boundary and odd-negative cases were compared with the
interpreter. Signed i8/i16 still use the scalar fallback; AVX2's `vpavgb` and
`vpavgw` are unsigned, and a signed correction path was not benchmarked here.
