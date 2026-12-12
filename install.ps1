# SWPL installer (Windows / PowerShell).
#
# Downloads the prebuilt release zip when available; otherwise (or when
# run from a source checkout) builds from source with Cargo. Installs
# into $env:SWPL_PREFIX (default: $HOME\.local):
#
#   PREFIX\bin\swpl.exe
#   PREFIX\share\swpl\stdlib\
#
# Overrides:
#   SWPL_PREFIX        install prefix (default: $HOME\.local)
#   SWPL_VERSION       release version to fetch (default: 0.1.0)
#   SWPL_RELEASE_BASE  base URL of the release assets
#                      (default: https://github.com/silentwolfproject/swpl-core/releases)
$ErrorActionPreference = 'Stop'

$Prefix  = if ($env:SWPL_PREFIX) { $env:SWPL_PREFIX } else { Join-Path $HOME '.local' }
$Version = if ($env:SWPL_VERSION) { $env:SWPL_VERSION } else { '0.1.0' }
$Base    = if ($env:SWPL_RELEASE_BASE) { $env:SWPL_RELEASE_BASE } else { 'https://github.com/silentwolfproject/swpl-core/releases' }

$Arch = switch ($env:PROCESSOR_ARCHITECTURE) {
  'AMD64' { 'x86_64' }
  'ARM64' { 'aarch64' }
  default { throw "unsupported architecture '$env:PROCESSOR_ARCHITECTURE'" }
}
# Prebuilt zips are published only for windows-x86_64 (release.yml matrix).
if ($Arch -ne 'x86_64') {
  throw "no prebuilt SWPL $Version zip is published for windows-$Arch; build from source instead (git clone https://github.com/silentwolfproject/swpl-core; cargo build --release)"
}
$Asset = "swpl-$Version-windows-$Arch.zip"
$Url   = "$Base/download/v$Version/$Asset"
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path

function Install-Tree($StagedBin, $StagedStdlib) {
  New-Item -ItemType Directory -Force -Path (Join-Path $Prefix 'bin') | Out-Null
  New-Item -ItemType Directory -Force -Path (Join-Path $Prefix 'share\swpl') | Out-Null
  Copy-Item -Force $StagedBin (Join-Path $Prefix 'bin\swpl.exe')
  $stdlibDst = Join-Path $Prefix 'share\swpl\stdlib'
  if (Test-Path $stdlibDst) { Remove-Item -Recurse -Force $stdlibDst }
  Copy-Item -Recurse -Force $StagedStdlib $stdlibDst
  Write-Host "Installed SWPL $Version into $Prefix"
}

if ((Test-Path (Join-Path $ScriptDir 'Cargo.toml')) -and (Test-Path (Join-Path $ScriptDir 'stdlib'))) {
  Write-Host "Source checkout detected; building SWPL $Version with Cargo..." -ForegroundColor DarkYellow
  Push-Location $ScriptDir
  try { cargo build --release --quiet; if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' } }
  finally { Pop-Location }
  Install-Tree (Join-Path $ScriptDir 'target\release\swpl.exe') (Join-Path $ScriptDir 'stdlib')
} else {
  $Tmp = Join-Path $env:TEMP ("swpl-install-" + [guid]::NewGuid().ToString('N'))
  New-Item -ItemType Directory -Force -Path $Tmp | Out-Null
  try {
    Write-Host "Downloading $Url"
    Invoke-WebRequest -Uri $Url -OutFile (Join-Path $Tmp $Asset)
    # Verify SHA256 when the published checksum is available.
    $shaDownloaded = $false
    try {
      Invoke-WebRequest -Uri "$Url.sha256" -OutFile (Join-Path $Tmp "$Asset.sha256")
      $shaDownloaded = $true
    } catch {
      Write-Host "No SHA256 checksum available; skipping verification." -ForegroundColor DarkYellow
    }
    if ($shaDownloaded) {
      $expected = ((Get-Content (Join-Path $Tmp "$Asset.sha256")) -split '\s+')[0].ToLower()
      $actual = (Get-FileHash (Join-Path $Tmp $Asset) -Algorithm SHA256).Hash.ToLower()
      if ($expected -and $actual -ne $expected) { throw "SHA256 mismatch for $Asset (expected $expected, got $actual)" }
    }
    Expand-Archive -Path (Join-Path $Tmp $Asset) -DestinationPath $Tmp -Force
    # Current zips are flat (bin\, share\ at top level); tolerate the older
    # nested layout (swpl-VERSION-windows-x86_64\bin\swpl.exe) as well.
    $bin = Join-Path $Tmp 'bin\swpl.exe'
    $root = $Tmp
    if (-not (Test-Path $bin)) {
      $nested = Get-ChildItem -Path $Tmp -Directory | Where-Object { Test-Path (Join-Path $_.FullName 'bin\swpl.exe') } | Select-Object -First 1
      if ($null -eq $nested) { throw "extracted archive does not contain bin\swpl.exe" }
      $root = $nested.FullName
      $bin = Join-Path $root 'bin\swpl.exe'
    }
    Install-Tree $bin (Join-Path $root 'share\swpl\stdlib')
  } finally {
    Remove-Item -Recurse -Force $Tmp -ErrorAction SilentlyContinue
  }
}

& (Join-Path $Prefix 'bin\swpl.exe') version | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'installed binary does not run' }
$BinDir = Join-Path $Prefix 'bin'
if (($env:PATH -split ';') -notcontains $BinDir) {
  Write-Host "Add $BinDir to your PATH, e.g.:"
  Write-Host "  \$env:PATH = `"$BinDir;`" + \$env:PATH"
}
