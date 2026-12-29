# Particle Simulation

## Purpose

Exercise scalar and vector floating-point behavior with a compact numerical
workload whose input is deterministic and whose result can be checked with a
documented tolerance.

## Workload

- Simulate 9 particles in three dimensions for 10 time steps.
- Particle mass for index `i` is `1.0 + i/8`.
- Initial position component `d` for particle `i` is
  `((7*i + 11*d) mod 17 - 8) / 8.0`.
- Initial velocity component `d` for particle `i` is
  `((5*i + 3*d) mod 13 - 6) / 64.0`.
- Use `dt = 1/64` and softening constant `epsilon = 1/16`.

The modulo expressions use nonnegative integer arithmetic before subtracting
their offsets.

## Algorithm

At the beginning of each step, initialize all accelerations to zero, then
compute every particle's acceleration from all other particles using the same
position snapshot:

`delta = position[j] - position[i]`

`r2 = delta.x^2 + delta.y^2 + delta.z^2 + epsilon`

`scale = mass[j] / (r2 * sqrt(r2))`

For each component `d`:

`acceleration[i][d] = fma(delta[d], scale, acceleration[i][d])`

After all accelerations have been computed, update every particle using
semi-implicit Euler. Compute each update with a single-rounding FMA:

`velocity = fma(dt, acceleration, velocity)`

Clamp each velocity component to `[-2.0, 2.0]` after the update.

`position = fma(dt, velocity, position)`

Use binary64 throughout and preserve the stated operation order. Clamp with
`max(-2.0, min(velocity, 2.0))`. The explicit FMA steps must map to KBC
`fma`/`vfma`; do not enable implicit contraction.

## Observable result

Return or print all final positions and velocities, plus total kinetic energy
`sum(0.5 * mass[i] * dot(velocity[i], velocity[i]))`. C, Rust, and KBC results
must agree within absolute error `1e-10` for each component and the energy.

## KBC features to exercise

Use scalar and vector `fadd`, `fsub`, `fmul`, `fdiv`, `fma`, `fsqrt`, `fmin`,
`fmax`, floating comparisons, and horizontal reductions. Use vector
loads/stores and masked tails for the 9-particle workload, and direct calls
for force and energy helpers. In a separate one-step edge-case run, set
particles 0 and 1 to identical positions and zero velocities; assert that all
results remain finite to validate softening.

## Current implementation status

The initial KBC workload uses scalar binary64 operations and explicit
single-rounding `fma` instructions; its deterministic initial state is stored
in the module data. The C and Rust references also run the one-step coincident
particle check. Their results are printed at full precision and compared within
the specified `1e-10` tolerance. The KBC/AOT fingerprint hashes values rounded
to a `1e-10` grid so harmless cross-compiler low-bit differences do not change
the fingerprint.

The AOT backend currently lowers the scalar floating-point operations used by
this workload, including FMA, square root, min/max, rounding, and conversion.
Vector floating-point lowering, masked tails, horizontal reductions, direct
force/energy helper calls, and the edge-case run in KBC remain future work.
