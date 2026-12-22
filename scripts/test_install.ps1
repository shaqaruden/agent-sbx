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
    function Invoke-RestMethod {
        param([string]$Uri, [switch]$UseBasicParsing)
        if ($Uri -ne 'https://api.github.com/repos/shaqaruden/agent-sbx/releases/latest') { throw 'Unexpected release URL.' }
        @{ tag_name = "v$fixtureVersion" }
    }
    function Invoke-WebRequest {
        param([string]$Uri, [string]$OutFile, [switch]$UseBasicParsing)
        $asset = $Uri.Split('/')[-1]
        if ($Uri -ne "https://github.com/shaqaruden/agent-sbx/releases/download/v$fixtureVersion/$asset" -or $asset -notin @($fixtureArchive, "$fixtureArchive.sha256")) {
            throw 'Unexpected asset URL.'
        }
        Copy-Item -LiteralPath (Join-Path $fixtureDist $asset) -Destination $OutFile
        if ($fixtureBadChecksum -and $asset -eq $fixtureArchive) { Add-Content -LiteralPath $OutFile 'bad' }
    }
    & ([scriptblock]::Create((Get-Content -Raw -LiteralPath "$PSScriptRoot/install.ps1"))) -InstallDir $installDir -NoPathUpdate
    $installed = Join-Path $installDir 'agent-sbx.exe'
    if ((& $installed --version) -ne "agent-sbx $fixtureVersion") { throw 'Installation failed.' }
    & "$PSScriptRoot/install.ps1" -Version "v$fixtureVersion" -InstallDir $installDir -NoPathUpdate
    $originalHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $installed).Hash
    $fixtureBadChecksum = $true
    $rejected = $false
    try {
        & "$PSScriptRoot/install.ps1" -InstallDir $installDir -NoPathUpdate
    } catch {
        if ($_.Exception.Message -notmatch 'Checksum verification failed') { throw }
        $rejected = $true
    }
    if (-not $rejected) { throw 'Installer accepted corrupt archive.' }
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $installed).Hash -ne $originalHash) { throw 'Existing installation damaged.' }
} finally {
    Remove-Item -LiteralPath $testRoot -Recurse -Force
}
