# `vdot4`

The AVX2 lowering widens the signed/unsigned byte inputs, multiplies in 16-bit
lanes, uses `vpmaddwd` for pair sums, then combines pairs into the eight i32
dot-product lanes. The u8×u8 mode biases each unsigned product by 0x8000 before
the signed multiply-add and adds the exact 131072 correction per four-byte
group. Saturating modes use vector overflow detection and signed/unsigned
clamps; the scalar lowering is kept in generated C comments.

The signed wrapping kernel improved from 95.226 ms to 10.281 ms (9.26x, 15/15
paired wins). All signed, unsigned, mixed, wrapping, and saturating modes were
checked against the interpreter, including extrema that would break
`vpmaddubsw`-based shortcuts.

The V128 alias processes the low 16 input bytes and four accumulator lanes.
The remaining result bytes are zero; no upper-half input or accumulator lane
participates.
