# `vfma`

The four KBC sign variants map directly to FMA3 `fmadd`, `fmsub`, `fnmadd`, and
`fnmsub` intrinsics for both f32 and f64. This preserves single-rounding
semantics; the old per-lane `fmaf`/`fma` code remains commented in generated C.
Generated code must be compiled with FMA3 enabled (`-mfma`).

The combined f32/f64 FMA kernel improved from 26.068 ms to 23.144 ms (1.13x,
15/15 paired wins). All eight type/sign variants were compiled and compared
with the interpreter.
