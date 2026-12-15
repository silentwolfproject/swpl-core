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
#   SWPL_VERSION       release version to fetch (default: 0.2.8)
#   SWPL_RELEASE_BASE  base URL of the release assets
#                      (default: https://github.com/silentwolfproject/swpl-core/releases)
$ErrorActionPreference = 'Stop'

$Prefix  = if ($env:SWPL_PREFIX) { $env:SWPL_PREFIX } else { Join-Path $HOME '.local' }
$Version = if ($env:SWPL_VERSION) { $env:SWPL_VERSION } else { '0.2.8' }
$Base    = if ($env:SWPL_RELEASE_BASE) { $env:SWPL_RELEASE_BASE.TrimEnd('/') } else { 'https://github.com/silentwolfproject/swpl-core/releases' }

if ([string]::IsNullOrWhiteSpace($Version) -or $Version.Contains('/') -or $Version.Contains('..')) {
  throw "invalid SWPL_VERSION '$Version'"
}
if ([System.IO.Path]::IsPathRooted($Prefix) -and [System.IO.Path]::GetPathRoot($Prefix) -eq $Prefix) {
  throw "refusing to install into the filesystem root"
}

$Arch = switch ($env:PROCESSOR_ARCHITECTURE) {
  'AMD64' { 'x86_64' }
  'ARM64' { 'aarch64' }
  default { throw "unsupported architecture '$env:PROCESSOR_ARCHITECTURE'" }
}
# Prebuilt zips are published for windows-x86_64 and windows-aarch64
# (release.yml), so both mainstream Windows architectures install a
# finished binary with no local build.
$Asset = "swpl-$Version-windows-$Arch.zip"
$Url   = "$Base/download/v$Version/$Asset"
# Empty when piped in (`irm .../install.ps1 | iex`): then there is no
# script directory and the download path below is used, never cwd.
$ScriptDir = if ($MyInvocation.MyCommand.Path) { Split-Path -Parent $MyInvocation.MyCommand.Path } else { '' }

function Install-Tree($StagedBin, $StagedStdlib) {
  if (-not (Test-Path $StagedBin)) { throw "staged binary missing: $StagedBin" }
  if (-not (Test-Path $StagedStdlib)) { throw "staged stdlib missing: $StagedStdlib" }
  $reparse = Get-ChildItem -Recurse -Force $StagedStdlib | Where-Object { $_.Attributes -band [System.IO.FileAttributes]::ReparsePoint } | Select-Object -First 1
  if ($null -ne $reparse) { throw "staged stdlib contains a reparse point/symlink: $($reparse.FullName)" }
  New-Item -ItemType Directory -Force -Path (Join-Path $Prefix 'bin') | Out-Null
  New-Item -ItemType Directory -Force -Path (Join-Path $Prefix 'share\swpl') | Out-Null
  Copy-Item -Force $StagedBin (Join-Path $Prefix 'bin\swpl.exe')
  $stdlibDst = Join-Path $Prefix 'share\swpl\stdlib'
  if (Test-Path $stdlibDst) { Remove-Item -Recurse -Force $stdlibDst }
  Copy-Item -Recurse -Force $StagedStdlib $stdlibDst
  Write-Host "Installed SWPL $Version into $Prefix"
}

if ($ScriptDir -and (Test-Path (Join-Path $ScriptDir 'Cargo.toml')) -and (Test-Path (Join-Path $ScriptDir 'stdlib'))) {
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
    # Verify SHA256 against the per-platform SHA256SUMS file that the
    # release publishes. Verification is mandatory: without a
    # trustworthy checksum we do not extract.
    $SumsUrl = "$Base/download/v$Version/SHA256SUMS-windows-$Arch.txt"
    $SumsFile = Join-Path $Tmp "SHA256SUMS-windows-$Arch.txt"
    try {
      Invoke-WebRequest -Uri $SumsUrl -OutFile $SumsFile
    } catch {
      throw "could not download checksums from $SumsUrl; refusing to install an unverified archive"
    }
    $expected = $null
    foreach ($line in Get-Content $SumsFile) {
      $parts = ($line.Trim() -split '\s+') | Where-Object { $_ }
      if ($parts.Count -ge 2 -and $parts[1].TrimStart('*') -eq $Asset) { $expected = $parts[0].ToLower(); break }
    }
    if (-not $expected -or $expected -notmatch '^[0-9a-f]{64}$') {
      throw "no valid SHA256 entry for $Asset in SHA256SUMS-windows-$Arch.txt"
    }
    $actual = (Get-FileHash (Join-Path $Tmp $Asset) -Algorithm SHA256).Hash.ToLower()
    if ($actual -ne $expected) { throw "SHA256 mismatch for $Asset (expected $expected, got $actual)" }
    Write-Host "SHA256 verified for $Asset"
    # Validate zip entry names before extracting (zip-slip guard).
    try {
      Add-Type -AssemblyName System.IO.Compression.FileSystem
      $zip = [System.IO.Compression.ZipFile]::OpenRead((Join-Path $Tmp $Asset))
      try {
        foreach ($entry in $zip.Entries) {
          $name = $entry.FullName
          $segments = $name -split '/'
          if ([System.IO.Path]::IsPathRooted($name) -or $name.StartsWith('/') -or ($segments -contains '..')) {
            throw "unsafe zip entry path '$name'; refusing to extract"
          }
        }
      } finally { $zip.Dispose() }
    } catch [System.IO.FileNotFoundException] {
      # Compression assembly unavailable: Expand-Archive below still
      # refuses destinations outside the target in modern PowerShell.
      Write-Host "Zip entry validation unavailable; relying on Expand-Archive destination checks." -ForegroundColor DarkYellow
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
  # Persist $BinDir on the user PATH (like Python's installer) so `swpl`
  # resolves as a plain command in every new terminal; honor the same
  # SWPL_NO_MODIFY_RC-style opt-out as install.sh.
  if ($env:SWPL_NO_MODIFY_PATH) {
    Write-Host "Add $BinDir to your PATH, e.g.:"
    Write-Host "  \$env:PATH = `"$BinDir;`" + \$env:PATH"
  } else {
    $UserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (($UserPath -split ';') -notcontains $BinDir) {
      $NewUserPath = (@($BinDir) + @($UserPath -split ';' | Where-Object { $_ -ne '' })) -join ';'
      [Environment]::SetEnvironmentVariable('Path', $NewUserPath, 'User')
      Write-Host "Added $BinDir to your user PATH."
    }
    $env:PATH = "$BinDir;$env:PATH"
    Write-Host "Open a new terminal to use 'swpl' (or run: swpl version)."
  }
}
