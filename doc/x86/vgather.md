# `vgather`: scalar path retained

The AOT lowering still uses a scalar lane loop: it computes each lane's scaled
address, checks overflow, checks module-memory bounds with `kbc_read_ptr`, and
copies the lane. This preserves fault-safe masked behavior and unsigned-index
semantics.

An AVX2 signed-i32 gather prototype performed those checks before using
`_mm256_i32gather_epi32`. Its median improved from 68.328 ms to 62.907 ms, but
only 29 of 30 paired runs were faster. It was reverted rather than accepting a
noisy, non-repeatable win. Only the signed-i32 case was tried; unsigned indices
also need a scalar fallback when they do not fit the signed AVX2 gather index.

For V128 aliases, the scalar loop visits only the low-half lane count
(`16 / lane_width`). It snapshots the index register before writing the result,
skips masked-off addresses entirely, and writes a zero upper half.
