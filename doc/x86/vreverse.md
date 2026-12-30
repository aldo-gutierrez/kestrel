# `vreverse.i8` / `vreverse.i16`

`vpshufb` reverses lanes within each 128-bit half; `vperm2i128` then swaps the
halves to reverse the full 256-bit vector. This avoids the scalar lane-copy
loop while preserving each word's byte order.

Measured speedups were 1.51x for i8 and 4.05x for i16, both with 15/15 paired
wins. Lane-order checks matched the interpreter.
