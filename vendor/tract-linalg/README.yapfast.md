# Yapfast native Windows build fix

This is tract-linalg 0.23.10 from crates.io under its original MIT or
Apache-2.0 license (LICENSE-MIT, LICENSE-APACHE).

Built on a Windows host for MSVC, tract assembles its kernels with MASM
(`ml64`) and renders their templates in MASM syntax. Its AVX-512 VNNI int8
kernel is rendered the same way but handed to the C compiler (`clang-cl`),
which reads GAS syntax and fails ("invalid operand for instruction"). A
build from Linux (cargo-xwin) renders GAS syntax and isn't affected.

Change, marked `Yapfast:` in `build.rs`: with MASM the VNNI kernel is left
out, so its `tract_avx512vnni` cfg stays unset and int8 matrix products use
tract's AVX2 kernels; float products are untouched.
