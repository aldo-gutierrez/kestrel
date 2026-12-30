# x86 AOT optimization notes

This directory records the scalar-to-AVX2 experiments that were not suitable
for the summary comments in [`AVX2.md`](AVX2.md), including the measured
before/after values and the reasons some candidates were not retained.

The host reported `AMD64 Family 23 Model 96, AuthenticAMD`; it was treated as
Zen-2-class for these notes, but the exact CPU SKU was not recorded. GCC 15.2.0
compiled the generated C at `-O2`. Measurements used 15 alternating paired
process runs of the same loop-heavy KBC workload; the reported gain is the
ratio of the scalar median to the vector median. All retained variants won all
15 pairs. These are local kernel measurements, not workload-wide guarantees.

## Retained lowerings

Times are milliseconds. The F16 conversions were compiled with `-mf16c`; the
other vector kernels used the same compiler flags before and after.

| Instruction / case | Scalar median | AVX2 median | Gain |
|---|---:|---:|---:|
| `vdot4.s8s8.wrap` | 95.226 | 10.281 | 9.26x |
| `vfma.f32` + `vfma.f64` kernel | 26.068 | 23.144 | 1.13x |
| `vmul.i8` | 78.824 | 28.188 | 2.80x |
| `vmul.i64` | 20.679 | 15.463 | 1.34x |
| `vmin.i64` | 20.697 | 11.989 | 1.73x |
| `vmax.i64` | 22.860 | 13.466 | 1.70x |
| `vmax.u64` | 23.355 | 13.634 | 1.71x |
| `vabs.i64` | 21.957 | 8.880 | 2.47x |
| `vavg.i32` | 76.242 | 14.221 | 5.36x |
| `vavg.u32` | 68.455 | 14.321 | 4.78x |
| `vavg.i64` | 52.829 | 14.824 | 3.56x |
| `vavg.u64` | 22.676 | 13.937 | 1.63x |
| `vreduce.add.i8` | 94.142 | 43.261 | 2.18x |
| `vreduce.add.i16` | 64.266 | 42.105 | 1.53x |
| `vreduce.add.i32` | 38.898 | 36.432 | 1.07x |
| `vreduce.add.i64` | 42.861 | 34.323 | 1.25x |
| `vreduce.min.i64` | 45.758 | 37.076 | 1.23x |
| `vreduce.xor.i32` | 39.798 | 37.333 | 1.07x |
| `vshift.vr.sra.i64` | 48.587 | 16.357 | 2.97x |
| `vshift.gpr.sra.i64` | 22.307 | 14.389 | 1.55x |
| `vunzip.i8` | 37.189 | 11.861 | 3.14x |
| `vunzip.i16` | 55.481 | 11.915 | 4.66x |
| `vunzip.i32` | 35.399 | 12.120 | 2.92x |
| `vunzip.i64` | 33.721 | 12.149 | 2.78x |
| `vreverse.i8` | 23.593 | 15.641 | 1.51x |
| `vreverse.i16` | 63.658 | 15.701 | 4.05x |
| `vmin.f32` | 64.213 | 28.645 | 2.24x |
| `vmin.f64` | 60.594 | 19.789 | 3.06x |
| `vmax.f32` | 47.860 | 28.797 | 1.66x |
| `vmax.f64` | 45.451 | 19.594 | 2.32x |
| `vcvt.widen.bf16` | 30.377 | 10.602 | 2.87x |
| `vcvt.widen.f16` | 57.504 | 10.798 | 5.33x |
| `vcvt.narrow.f16` | 100.769 | 12.274 | 8.21x |
| `vcvt.narrow.bf16` | 62.050 | 12.040 | 5.15x |
| `vcvt.i2f.u.f32` | 29.886 | 9.842 | 3.04x |
| `vcvt.i2f.s.f64` | 22.444 | 9.815 | 2.29x |
| `vcvt.i2f.u.f64` | 21.380 | 10.109 | 2.11x |
| `vcvt.f2i.sat.s.f32` | 60.329 | 12.002 | 5.03x |
| `vcvt.f2i.sat.u.f32` | 69.873 | 12.749 | 5.48x |
| `vcvt.f2i.sat.s.f64` | 35.083 | 11.814 | 2.97x |
| `vcvt.f2i.sat.u.f64` | 40.583 | 11.977 | 3.39x |
| `vcvt.narrow.wrap.i16` | 78.414 | 9.810 | 7.99x |
| `vcvt.narrow.sat.u16` | 79.848 | 10.098 | 7.91x |
| `vcvt.narrow.wrap.i32` | 41.391 | 10.096 | 4.10x |
| `vcvt.narrow.sat.u32` | 43.816 | 10.359 | 4.23x |
| `vcvt.narrow.wrap.i64` | 21.401 | 9.845 | 2.17x |
| `vcvt.narrow.sat.i64` | 26.866 | 9.686 | 2.77x |
| `vcvt.narrow.sat.u64` | 22.286 | 10.382 | 2.15x |

The reductions table contains representative operation/type combinations;
the AVX2 horizontal tree covers every integer reduction type and operation.
The conversion paths were also checked at integer limits, NaNs, infinities,
signed zero, and half/bfloat rounding boundaries.

## Instruction notes

- [`vdot4`](../instruction/vdot4.md), [`vfma`](../instruction/vfma.md), [`vmul`](../instruction/vmul.md)
- [`vmin`](../instruction/vmin.md), [`vmax`](../instruction/vmax.md), [`vabs`](../instruction/vabs.md)
- [`vavg`](../instruction/vavg.md), [`vreduce`](../instruction/vreduce.md), [`vshift`](../instruction/vshift.md)
- [`vunzip`](../instruction/vunzip.md), [`vreverse`](../instruction/vreverse.md)
- [`vcvt.i2f`](../instruction/vcvt-i2f.md), [`vcvt.f2i.sat`](../instruction/vcvt-f2i-sat.md),
  [`vcvt.widen`](../instruction/vcvt-widen.md), [`vcvt.narrow`](../instruction/vcvt-narrow.md)
- Scalar paths retained after unsuccessful or inapplicable attempts:
  [`vgather`](../instruction/vgather.md), [`vload.masked`](../instruction/vload-masked.md),
  [`vstore.masked`](../instruction/vstore-masked.md)

Width-sensitive V128 AVX2 lowering notes are in
[`vpermute`](../instruction/vpermute.md), [`vreduce`](../instruction/vreduce.md),
[`vreverse`](../instruction/vreverse.md), [`vgather`](../instruction/vgather.md), [`vdot4`](../instruction/vdot4.md),
[`vcvt.widen`](../instruction/vcvt-widen.md), [`vcvt.narrow`](../instruction/vcvt-narrow.md), and the
masked-memory notes above.
