# `vcvt.widen`

Integer widening and f32→f64 already use AVX2 conversions. F16→f32 now uses
F16C `vcvtph2ps`; BF16→f32 uses AVX2 `vpmovzxwd` plus `vpslld 16`. The old
scalar F16/BF16 conversions remain commented in generated C. Both low/high
half selections are supported.

Measured speedups: F16 5.33x, BF16 2.87x, each with 15/15 paired wins. The
generated F16 path requires compiling for F16C (`-mf16c`).

For V128 aliases, the selected low/high source half is taken within the low
16 input bytes. Integer/f32 conversions and the F16/BF16 path produce only
the active output lanes; bytes 16–31 of the result are cleared.
