# `vreduce`

Integer reductions use an AVX2 tree: swap 128-bit halves, then apply
`vpshufb` partner shuffles and packed add/min/max/bitwise operations until the
low lane contains the result. Only the low lane is written, leaving the other
destination lanes unchanged. Integer addition still wraps at the source lane
width.

FP reductions retain the scalar left fold because changing its order can
change rounding, NaN, or signed-zero results. Representative integer kernels
improved 1.07x–2.18x (15/15 paired wins per measured case). Representative
integer operation/lane combinations were compared with the interpreter; the
full Cartesian matrix was not separately benchmarked.

V128 aliases reduce `16 / lane_width` lanes only. Their upper-half source
values are excluded from the reduction, and bytes 16–31 of the vector result
are cleared after writing the low result lane.
