$ErrorActionPreference = 'Stop'
$archive = 'agent-sbx-x86_64-pc-windows-msvc.zip'
$dist = (Resolve-Path dist).Path
$testRoot = Join-Path ([IO.Path]::GetTempPath()) ("agent-sbx-test-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $testRoot | Out-Null
try {
    Expand-Archive -LiteralPath (Join-Path $dist $archive) -DestinationPath (Join-Path $testRoot unpack)
    $version = (& (Join-Path $testRoot 'unpack/agent-sbx.exe') --version).Split(' ')[1]
    $installDir = Join-Path $testRoot bin
    $badChecksum = $false
    function gh {
        if ($args[1] -eq 'view') { "v$version"; $global:LASTEXITCODE = 0; return }
        $destination = $args[([array]::IndexOf($args, '--dir') + 1)]
        Copy-Item (Join-Path $dist $archive) $destination
        Copy-Item (Join-Path $dist "$archive.sha256") $destination
        if ($badChecksum) { Add-Content (Join-Path $destination $archive) 'bad' }
        $global:LASTEXITCODE = 0
    }
    & "$PSScriptRoot/install.ps1" -InstallDir $installDir
    $installed = Join-Path $installDir 'agent-sbx.exe'
    if ((& $installed --version) -ne "agent-sbx $version") { throw 'Installation failed.' }
    & "$PSScriptRoot/install.ps1" -Version "v$version" -InstallDir $installDir
    $badChecksum = $true
    $rejected = $false
    try {
        & "$PSScriptRoot/install.ps1" -InstallDir $installDir
    } catch {
        if ($_.Exception.Message -notmatch 'Checksum verification failed') { throw }
        $rejected = $true
    }
    if (-not $rejected) { throw 'Installer accepted corrupt archive.' }
    if ((& $installed --version) -ne "agent-sbx $version") { throw 'Existing installation damaged.' }
} finally {
    Remove-Item -LiteralPath $testRoot -Recurse -Force
}
