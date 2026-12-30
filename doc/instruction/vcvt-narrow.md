# `vcvt.narrow`

Integer narrowing uses packed AVX2 operations: masked low-bit packing for
wrapping, signed packs for signed saturation, unsigned clamps plus packs for
u16/u32 saturation, and qword compare/clamp plus low-dword extraction for
i64/u64→i32. F32→F16 uses F16C `vcvtps2ph` with RNE; F32→BF16 uses a vector
RNE bias/shift path with a NaN quieting fixup. The scalar routines remain
commented in generated C.

Measured speedups: integer narrowing cases 2.15x–7.99x, F16 8.21x, BF16
5.15x; every measured case won 15/15 paired runs. Edge, saturation, NaN, and
RNE cases matched the interpreter. The F16 path requires `-mf16c`.

V128 narrowing reads only the low 128 bits of each input and packs the active
lanes from both sources into 128 result bits. The AOT path uses the scalar
lane conversion for this width so high input lanes cannot enter the result.
