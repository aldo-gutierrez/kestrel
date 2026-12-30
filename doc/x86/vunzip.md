# `vunzip`

`vunzip` is emitted with two `vpshufb` masks per 128-bit half and `vpor` to
combine the selected bytes. The masks place the requested even/odd source
lanes into the two output segments while preserving each lane's bytes. The
scalar lane-copy implementation is retained in generated comments.

Measured speedups were i8 3.14x, i16 4.66x, i32 2.92x, and i64 2.78x; all won
15/15 paired runs. Explicit low-half lane-order checks matched the interpreter
for i8/i16; the i32/i64 cases were exercised by the performance kernels.
