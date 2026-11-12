$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
$lock = $null
try {
    Write-Host 'Update Yapfast from this project''s completed local work.'
    Write-Host 'Yapfast will restart in the tray. Any active call will end.'
    Write-Host 'Keep this window open until it says Yapfast restarted (about a minute).' -ForegroundColor Yellow
    $pending = & git status --porcelain --untracked-files=all
    if ($LASTEXITCODE) { throw 'Cannot read this project''s Git state.' }
    if ($pending) { throw 'There is unfinished local work. Finish and commit it before updating.' }
    New-Item -ItemType Directory -Force '.local/updates' | Out-Null
    $lock = [IO.File]::Open((Join-Path $PWD '.local/updates/update.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
    $commit = & git rev-parse HEAD
    $env:CARGO_NET_OFFLINE = 'true'
    Write-Host 'Step 1 of 3: building. Yapfast keeps running for now.' -ForegroundColor Cyan
    & "$PSScriptRoot/build-windows-native.ps1" -NoPackage
    if ($LASTEXITCODE) { throw 'Build failed; the installed app was not changed.' }
    if ((& git rev-parse HEAD) -ne $commit -or (& git status --porcelain --untracked-files=all)) {
        throw 'Local work changed during the build. Run the updater again after it is committed.'
    }
    $output = Join-Path $PWD '.local/updates/package'
    Write-Host 'Step 2 of 3: packaging and checking the new build. Yapfast keeps running for now.' -ForegroundColor Cyan
    & py -3.13 -X utf8 "$PSScriptRoot/package-windows.py" --local --no-installer --exe target/release/yapfast.exe --output $output
    if ($LASTEXITCODE) { throw 'Package verification failed; the installed app was not changed.' }
    if ((& git rev-parse HEAD) -ne $commit -or (& git status --porcelain --untracked-files=all)) {
        throw 'Local work changed during packaging. Run the updater again after it is committed.'
    }
    Write-Host 'Step 3 of 3: closing Yapfast, backing it up, installing and restarting it.' -ForegroundColor Cyan
    & py -3.13 -X utf8 "$PSScriptRoot/update_windows_local.py" $output
    if ($LASTEXITCODE) { throw 'Update failed. See the message above.' }
} catch {
    Write-Host $_.Exception.Message -ForegroundColor Red
    exit 1
} finally {
    if ($lock) { $lock.Dispose() }
}
