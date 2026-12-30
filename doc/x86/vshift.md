# Vector shifts

AVX2 lowering now handles signed i64 arithmetic-right shifts for both
`vshift.gpr` and the verifier-legal `vshift.vr` form. The AVX2 sequence uses a
logical qword shift, a sign comparison, and a fill mask. The scalar C lowering
is retained in generated comments. On the measured host, `vshift.gpr.sra.i64`
improved from 22.307 ms to 14.389 ms (1.55x); `vshift.vr.sra.i64` improved from
48.587 ms to 16.357 ms (2.97x), with 15/15 paired wins.

`vshift.vr` i8/i16 encodings are rejected by the KBC verifier: per-lane variable
shifts are valid only for i32/i64. The AOT source has a scalar fallback branch
for those widths, but it cannot be reached from a verified module. The KBC
instruction set was intentionally left unchanged; see the verifier constraint
in [`../SPEC.md`](../SPEC.md). Uniform `vshift.gpr` i8 still uses a scalar
fallback and was not benchmarked in this pass.
