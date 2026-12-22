$ErrorActionPreference = 'Stop'
$fixtureArchive = 'agent-sbx-x86_64-pc-windows-msvc.zip'
$fixtureDist = (Resolve-Path dist).Path
$testRoot = Join-Path ([IO.Path]::GetTempPath()) ("agent-sbx-test-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $testRoot | Out-Null
try {
    Expand-Archive -LiteralPath (Join-Path $fixtureDist $fixtureArchive) -DestinationPath (Join-Path $testRoot unpack)
    $fixtureVersion = (& (Join-Path $testRoot 'unpack/agent-sbx.exe') --version).Split(' ')[1]
    $installDir = Join-Path $testRoot bin
    $fixtureBadChecksum = $false
    function gh {
        if ($args[1] -eq 'view') { "v$fixtureVersion"; $global:LASTEXITCODE = 0; return }
        if ($args[1] -ne 'download' -or $args[2] -ne "v$fixtureVersion") { throw 'Unexpected mock release command or tag.' }
        $destination = $args[([array]::IndexOf($args, '--dir') + 1)]
        Copy-Item (Join-Path $fixtureDist $fixtureArchive) $destination
        Copy-Item (Join-Path $fixtureDist "$fixtureArchive.sha256") $destination
        if ($fixtureBadChecksum) { Add-Content (Join-Path $destination $fixtureArchive) 'bad' }
        $global:LASTEXITCODE = 0
    }
    & "$PSScriptRoot/install.ps1" -InstallDir $installDir
    $installed = Join-Path $installDir 'agent-sbx.exe'
    if ((& $installed --version) -ne "agent-sbx $fixtureVersion") { throw 'Installation failed.' }
    & "$PSScriptRoot/install.ps1" -Version "v$fixtureVersion" -InstallDir $installDir
    $fixtureBadChecksum = $true
    $rejected = $false
    try {
        & "$PSScriptRoot/install.ps1" -InstallDir $installDir
    } catch {
        if ($_.Exception.Message -notmatch 'Checksum verification failed') { throw }
        $rejected = $true
    }
    if (-not $rejected) { throw 'Installer accepted corrupt archive.' }
    if ((& $installed --version) -ne "agent-sbx $fixtureVersion") { throw 'Existing installation damaged.' }
} finally {
    Remove-Item -LiteralPath $testRoot -Recurse -Force
}
