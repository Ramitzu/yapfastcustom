# Native Windows build

The original supported Linux/Nix cross-build remains in
[Windows](windows-beta.md). `scripts/build-windows-native.ps1` is an additional
native Windows x64 route for local work. It does not install or replace the app,
and packaging with this script marks the result as unpublished.

## Prepared inputs

Use Visual Studio 2022 C++ tools with a Windows SDK, Python 3.13, the repository's
pinned Rust toolchain, LLVM 21.1.7, CMake and Protoc. The script discovers Visual
Studio and keeps its environment changes in the current build process. Other
tools and native libraries can stay in the ignored `.local` directory. It does
not download or install them itself.

The following environment variables override its local defaults:

| Variable | Input |
| --- | --- |
| `LLVM_HOME` | LLVM 21.1.7 installation, including clang-cl, libclang and llvm-rc |
| `LK_CUSTOM_WEBRTC` | Extracted `webrtc-win-x64-release.zip` from LiveKit tag `webrtc-51ef663` |
| `PROTOC` | Protobuf compiler executable |
| `YAPFAST_SKIA_WINDOWS_SOURCE` | Skia's pinned source and third-party dependency notices |
| `SKIA_BINARIES_URL` | Local, static-CRT Windows Skia archive after the namespace verification |
| `ISCC` | Portable Inno Setup 7.1.0 command-line compiler |

Use the same Skia revision, features and static `/MT` runtime as the original
[preparation script](../nix/prepare-windows-skia.py), with its
[namespace verifier](../nix/prepare-skia-native.py). The native builder is
`nix/skia-windows-builder`; it uses the same pinned `skia-bindings`. A short
source path may be needed because native build tools still encounter Windows
path-length limits. Do not disable the archive verifier or replace the static
archive with a runtime-incompatible download.

rust-skia currently reads the part after `file://` literally: on Windows use
`file://C:/path/to/archive.tar.gz`. The native packaging code accepts this form.
Source paths are remapped for Rust and Clang before release compilation.
Build the native Skia wrapper with `-ffile-prefix-map` for both Windows
backslash and forward-slash home paths too; the packager rejects embedded
home paths, including C++ header assertions.

## Build and check

From PowerShell in the repository:

The native script defaults to two build jobs to limit compiler memory use.
Set `CARGO_BUILD_JOBS` to choose a different compilation concurrency. This
setting does not limit the running app.

```powershell
scripts/build-windows-native.ps1 -Check
scripts/build-windows-native.ps1 -Test
scripts/build-windows-native.ps1
```

The last command builds the Discord-only release and makes the portable ZIP,
matching source ZIP, installer and checksums under `target/dist/discord`.
`-NoPackage` builds only the executable. It does not run the installer, sign in,
push Git commits, create a GitHub release or publish anything.

The native check makes compiler/Clippy warnings fatal except `dead_code`:
the existing notification and clipboard modules have three Windows-only
dead-code warnings. This does not suppress other lints. The complete original
`scripts/check --fast` still requires Linux/Nix, including its other network and
headless combinations; a native Discord-only check is not a claim those ran.

The installer retains the original app identity and installation directory.
Keep it separate from the installed copy until ready to replace that copy.
Before publishing, retain the source ZIP and dependency notices beside the
installer, and verify the generated SHA-256 manifest.
