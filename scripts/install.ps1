#Requires -Version 5.1
param(
    [string]$Version,
    [string]$InstallDir = (Join-Path $HOME '.bin'),
    [switch]$NoPathUpdate
)
$ErrorActionPreference = 'Stop'
$repo = 'shaqaruden/agent-sbx'
$hostArchitecture = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
if ($hostArchitecture -ne 'AMD64' -or
    [System.Environment]::OSVersion.Platform -ne 'Win32NT') {
    throw 'The Windows release supports x64 Windows only.'
}
if (-not $Version) {
    $release = Invoke-RestMethod -UseBasicParsing -Uri "https://api.github.com/repos/$repo/releases/latest"
    $Version = $release.tag_name
}
if ($Version -notmatch '^v[0-9][a-zA-Z0-9.+-]*$') { throw 'Expected a version tag (vX.Y.Z).' }
$archive = 'agent-sbx-x86_64-pc-windows-msvc.zip'
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("agent-sbx-" + [guid]::NewGuid())
$stage = $null
$backup = $null
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    $base = "https://github.com/$repo/releases/download/$Version"
    Invoke-WebRequest -UseBasicParsing -Uri "$base/$archive" -OutFile (Join-Path $tmp $archive)
    Invoke-WebRequest -UseBasicParsing -Uri "$base/$archive.sha256" -OutFile (Join-Path $tmp "$archive.sha256")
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
    if (Test-Path -LiteralPath $destination) {
        $backup = Join-Path $InstallDir ('.agent-sbx-backup-' + [guid]::NewGuid() + '.exe')
        [IO.File]::Replace($stage, $destination, $backup)
        Remove-Item -LiteralPath $backup -Force
        $backup = $null
    } else {
        [IO.File]::Move($stage, $destination)
    }
    Write-Host "Installed $actualVersion to $destination"
    if (-not $NoPathUpdate) {
        $userPath = [string][Environment]::GetEnvironmentVariable('Path', 'User')
        if (($userPath -split ';' | ForEach-Object { $_.TrimEnd('\') }) -notcontains $InstallDir.TrimEnd('\')) {
            $newPath = (@($userPath, $InstallDir) | Where-Object { $_ }) -join ';'
            [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
        }
        if (($env:Path -split ';' | ForEach-Object { $_.TrimEnd('\') }) -notcontains $InstallDir.TrimEnd('\')) {
            $env:Path = "$env:Path;$InstallDir"
        }
    }
} finally {
    if ($stage -and (Test-Path -LiteralPath $stage)) { Remove-Item -LiteralPath $stage -Force }
    if ($backup -and (Test-Path -LiteralPath $backup)) { Write-Warning "Previous executable backup retained at $backup" }
    Remove-Item -LiteralPath $tmp -Recurse -Force
}
