# `vmul`

For i8/u8, the AVX2 path zero-extends each byte to i16, multiplies with
`vpmullw`, masks to the low byte, packs, then restores lane order across the
128-bit halves. Signed and unsigned products share the same low-bit result.
For i64/u64, it combines low×low and the two cross 32-bit products; high×high
is discarded because KBC multiplication wraps modulo 2^64.

The measured i8 kernel improved from 78.824 ms to 28.188 ms (2.80x); i64
improved from 20.679 ms to 15.463 ms (1.34x). Both won all 15 paired runs.
