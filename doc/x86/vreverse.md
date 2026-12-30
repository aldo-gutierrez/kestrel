# `vreverse.i8` / `vreverse.i16`

`vpshufb` reverses lanes within each 128-bit half; `vperm2i128` then swaps the
halves to reverse the full 256-bit vector. This avoids the scalar lane-copy
loop while preserving each word's byte order.

Measured speedups were 1.51x for i8 and 4.05x for i16, both with 15/15 paired
wins. Lane-order checks matched the interpreter.

For a V128 alias, reversing the full YMM register would incorrectly pull lanes
from bytes 16–31. The AVX2 AOT path therefore reverses only the active low-half
lanes and zeroes the result's upper half.
