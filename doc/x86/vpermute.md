# `vpermute` width handling

The AVX2 lowering uses `vpermps`/`vpermd`-style lane selection for 32-bit
elements and a control sequence for 64-bit elements. The validity mask must
match the selected KBC width: V256 accepts indexes below `32 / lane_width`,
while a V128 alias accepts only indexes below `16 / lane_width`. An index
valid in the upper V256 half is out of range for V128 and produces a zero
lane.

The V128 result's upper 128 bits are always zero. Masking only the final store
is insufficient if the validity check still uses the V256 lane count, because
low destination lanes could then select high-half source lanes.
