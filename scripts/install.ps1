#Requires -Version 7.0
param(
    [string]$Version,
    [string]$InstallDir = (Join-Path $HOME '.bin')
)
$ErrorActionPreference = 'Stop'
$repo = 'shaqaruden/agent-sbx'
if ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString() -ne 'X64' -or
    [System.Environment]::OSVersion.Platform -ne 'Win32NT') {
    throw 'The Windows release supports x64 Windows only.'
}
if (-not (Get-Command gh -ErrorAction SilentlyContinue)) {
    throw 'Install and authenticate GitHub CLI (gh) first.'
}
if (-not $Version) {
    $Version = (gh release view --repo $repo --json tagName --jq .tagName)
    if ($LASTEXITCODE -ne 0) { throw 'Could not resolve the latest release.' }
}
if ($Version -notmatch '^v[0-9]') { throw 'Expected a version tag (vX.Y.Z).' }
$archive = 'agent-sbx-x86_64-pc-windows-msvc.zip'
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("agent-sbx-" + [guid]::NewGuid())
$stage = $null
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    gh release download $Version --repo $repo --dir $tmp --pattern $archive --pattern "$archive.sha256"
    if ($LASTEXITCODE -ne 0) { throw 'Release download failed.' }
    $archivePath = Join-Path $tmp $archive
    $checksum = (Get-Content -Raw (Join-Path $tmp "$archive.sha256")).Trim()
    if ($checksum -notmatch "^([0-9a-fA-F]{64})\s+$([regex]::Escape($archive))$") {
        throw 'Invalid checksum file.'
    }
    $expected = $Matches[1]
    if ((Get-FileHash -Algorithm SHA256 $archivePath).Hash -ne $expected) {
        throw 'Checksum verification failed.'
    }
    Expand-Archive -LiteralPath $archivePath -DestinationPath (Join-Path $tmp extracted)
    $binary = Join-Path $tmp 'extracted/agent-sbx.exe'
    $actualVersion = & $binary --version
    if ($LASTEXITCODE -ne 0 -or $actualVersion -ne "agent-sbx $($Version.Substring(1))") {
        throw 'Version verification failed.'
    }
    $InstallDir = [IO.Path]::GetFullPath($InstallDir)
    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    $stage = Join-Path $InstallDir ('.agent-sbx-' + [guid]::NewGuid() + '.exe')
    Copy-Item -LiteralPath $binary -Destination $stage
    $destination = Join-Path $InstallDir 'agent-sbx.exe'
    [IO.File]::Move($stage, $destination, $true)
    Write-Host "Installed $actualVersion to $destination"
    if (($env:Path -split ';' | ForEach-Object { $_.TrimEnd('\') }) -notcontains $InstallDir.TrimEnd('\')) {
        Write-Warning "Add $InstallDir to PATH if it is not already configured."
    }
} finally {
    if ($stage -and (Test-Path -LiteralPath $stage)) { Remove-Item -LiteralPath $stage -Force }
    Remove-Item -LiteralPath $tmp -Recurse -Force
}
