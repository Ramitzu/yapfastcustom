# Native Windows build

The original supported Linux/Nix cross-build remains in
[Windows](windows-beta.md). `scripts/build-windows-native.ps1` is an additional
native Windows x64 route for local work. It does not install or replace the app,
and packaging with this script marks the result as unpublished.

## Everyday local updates

Run `scripts/update-windows-local.cmd`, or the **Update Yapfast** desktop
shortcut on Rami's PC. This builds the completed local commits in this checkout
and updates the existing `%LOCALAPPDATA%\Programs\Yapfast` installation.
Uncommitted work must be finished first. The updater never fetches/pulls Git,
downloads upstream releases, pushes commits, or creates an installer.

It reuses the native release build and portable/source packaging, with Cargo
offline. After checking the package and executable, it stops the installed app
(ending any active call), verifies a fresh backup of its files and on-disk
settings/state, copies the local build and restarts Yapfast in the tray.
Copy/start failures restore the verified old files and settings. Existing
installer/uninstaller files remain in place.

Backups and their SHA-256 manifests stay in `.local/backups/local-updates`;
they include private account state and must not be uploaded. Credentials in
Windows Credential Manager are not changed. New build inputs must already
be prepared locally; missing offline dependencies fail before replacement.
Windows' installed-app listing continues to use the original installer's
registration; `BUILD.json` in the app folder identifies the current local build.

Upstream merges remain a separate task, only when Rami asks. After ordinary
changes, finish checks and local commits, then use this updater. Build an
installer only when one is explicitly requested.

Updater transaction tests: `py -3.13 scripts/test_update_windows_local.py`.

## Prepared inputs

Use Visual Studio 2022 C++ tools with a Windows SDK, Python 3.13, the repository's
pinned Rust toolchain, LLVM 21.1.7, CMake, Protoc and NASM 2.16.03. The script discovers Visual
Studio and keeps its environment changes in the current build process. Other
tools and native libraries can stay in the ignored `.local` directory. It does
not download or install them itself.

The following environment variables override its local defaults:

| Variable | Input |
| --- | --- |
| `LLVM_HOME` | LLVM 21.1.7 installation, including clang-cl, libclang and llvm-rc |
| `LK_CUSTOM_WEBRTC` | Extracted `webrtc-win-x64-release.zip` from LiveKit tag `webrtc-51ef663` |
| `PROTOC` | Protobuf compiler executable |
| `NASM` | NASM 2.16.03 (`nasm-2.16.03-win64.zip`), which assembles x264's and FFmpeg's x86-64 code |
| `YAPFAST_SKIA_WINDOWS_SOURCE` | Skia's pinned source and third-party dependency notices |
| `SKIA_BINARIES_URL` | Local, static-CRT Windows Skia archive after the namespace verification |
| `ISCC` | Portable Inno Setup 7.1.0 command-line compiler |

Prepare Skia with the original native
[preparation script](../scripts/prepare-windows-skia.py), which builds the
pinned revision, features and static `/MT` runtime and runs the
[namespace verifier](../nix/prepare-skia-native.py). The build script takes its
archive from `.local/windows/skia/prepared` and the notices from
`.local/windows/skia/source/tree`. Run it from a shell whose `CFLAGS` and
`CXXFLAGS` map the home and checkout folders, in both slash forms, as the build
script's own flags do, so the wrapper's asserts don't name them:

```powershell
$env:PATH="$PWD\.local\tools\clang+llvm-21.1.7-x86_64-pc-windows-msvc\bin;$env:PATH"
$h=$env:USERPROFILE; $s=$PWD.Path
$env:CFLAGS="/clang:-ffile-prefix-map=$($h.Replace('\','/'))=/home /clang:-ffile-prefix-map=$h=/home /clang:-ffile-prefix-map=$($s.Replace('\','/'))=/yapfast /clang:-ffile-prefix-map=$s=/yapfast"
$env:CXXFLAGS=$env:CFLAGS
py -3.13 scripts/prepare-windows-skia.py --jobs 8
```

A later Skia version needs this again before building. Do not disable the
archive verifier or replace the static archive with a runtime-incompatible
download.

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
