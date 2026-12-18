param([switch]$Check, [switch]$Test, [switch]$NoPackage)
$ErrorActionPreference='Stop'
if(!$env:CARGO_BUILD_JOBS){$env:CARGO_BUILD_JOBS='2'}
Set-Location (Split-Path $PSScriptRoot -Parent)

# Optional native-host route. The original Linux/Nix build is unchanged.
# Native tools and prepared libraries stay under ignored .local, or can be
# supplied through the environment; no machine-wide installation is performed.
$vswhere=Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$visualStudio=& $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if(!$visualStudio){throw 'Visual Studio C++ build tools and the Windows SDK are required'}
$devCommand=Join-Path $visualStudio 'Common7\Tools\VsDevCmd.bat'
$compilerEnvironment=& cmd.exe /d /s /c ('"'+$devCommand+'" -arch=x64 -host_arch=x64 >nul && set')
foreach($line in $compilerEnvironment){if($line -match '^([^=]+)=(.*)$'){[Environment]::SetEnvironmentVariable($matches[1],$matches[2],'Process')}}
if(!$env:LLVM_HOME){$env:LLVM_HOME=(Resolve-Path '.local/tools/clang+llvm-21.1.7-x86_64-pc-windows-msvc').Path}
$python=& py -3.13 -c 'import sys; print(sys.executable)'
$env:PATH=(Join-Path $env:LLVM_HOME 'bin')+';'+(Split-Path $python)+';'+$env:PATH
$env:CC='clang-cl'; $env:CXX='clang-cl'; $env:LIBCLANG_PATH=Join-Path $env:LLVM_HOME 'bin'
if(!$env:LK_CUSTOM_WEBRTC){$env:LK_CUSTOM_WEBRTC=(Resolve-Path '.local/tools/webrtc/win-x64-release').Path}
if(!$env:PROTOC){$env:PROTOC=(Resolve-Path '.local/tools/protoc/bin/protoc.exe').Path}
if(!$env:NASM){$env:NASM=(Resolve-Path '.local/tools/nasm-2.16.03/nasm.exe').Path}
# Inno Setup only for an installer; the local updater makes the portable ZIP.
if(!$env:ISCC -and (Test-Path '.local/tools/InnoSetup/ISCC.exe')){$env:ISCC=(Resolve-Path '.local/tools/InnoSetup/ISCC.exe').Path}
# The webrtc-51ef663 archive's SHA-256, which package-windows.py records.
if(!$env:YAPFAST_WEBRTC_ARCHIVE_HASH){$env:YAPFAST_WEBRTC_ARCHIVE_HASH='0a56a5c91b3b7b4222082b8a09388d16a802cde22d67295beb24c55700755b30'}
$sourceRoot=$PWD.Path
$cargoRoot=if($env:CARGO_HOME){$env:CARGO_HOME}else{Join-Path $env:USERPROFILE '.cargo'}
$env:CARGO_ENCODED_RUSTFLAGS=@('-Ctarget-feature=+crt-static',"--remap-path-prefix=$env:USERPROFILE=/home","--remap-path-prefix=$cargoRoot=/cargo","--remap-path-prefix=$sourceRoot=/yapfast") -join [char]31
$env:CFLAGS="/clang:-ffile-prefix-map=$($env:USERPROFILE.Replace('\','/'))=/home /clang:-ffile-prefix-map=$($sourceRoot.Replace('\','/'))=/yapfast"
$env:CXXFLAGS=$env:CFLAGS

$features=@('--locked','--no-default-features','--features','desktop,discord,plugins')
# The original notification/paste modules have Windows-only dead-code warnings.
# The style lints the original's Linux checks never meet in Windows-only code
# (safety comments, allow reasons) are left to it. Keep all other compiler and
# Clippy warnings fatal on this native route.
if($Check){& cargo clippy @features --profile fast --all-targets -- -D warnings -A dead_code -A elided_lifetimes_in_paths -A clippy::undocumented_unsafe_blocks -A clippy::allow_attributes_without_reason -A clippy::semicolon_if_nothing_returned; if($LASTEXITCODE){throw 'Windows checks failed'}; exit}
if($Test){& cargo test @features --profile fast; if($LASTEXITCODE){throw 'Windows tests failed'}; exit}
& cargo build @features --release
if($LASTEXITCODE){throw 'Windows build failed'}
if(!$NoPackage){& $python scripts/package-windows.py --local --exe target/release/yapfast.exe; if($LASTEXITCODE){throw 'Windows packaging failed'}}
