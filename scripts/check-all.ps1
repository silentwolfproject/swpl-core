$ErrorActionPreference = 'Continue'
$Failures = 0
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location $Root
# Cranelift can exhaust rustc worker stack on Android/Termux ARM64; rustc requested 128 MiB after the 64 MiB retry in the latest Termux ARM64 log.
if (-not $env:RUST_MIN_STACK) { $env:RUST_MIN_STACK = '134217728' }
if (-not $env:CARGO_BUILD_JOBS) { $env:CARGO_BUILD_JOBS = '1' }
if (-not $env:CARGO_PROFILE_DEV_DEBUG) { $env:CARGO_PROFILE_DEV_DEBUG = '0' }
New-Item -ItemType Directory -Force -Path 'logs' | Out-Null
$Log = Join-Path $Root 'logs/swpl_diagnostics.log'
'' | Set-Content -Path $Log
function Invoke-Logged([string]$Label,[string]$Exe,[string[]]$ArgList) {
  "`r`n===== COMMAND [$Label]: $Exe $($ArgList -join ' ') =====" | Tee-Object -FilePath $Log -Append
  "===== START: $(Get-Date -Format o) =====" | Tee-Object -FilePath $Log -Append
  if (-not (Get-Command $Exe -ErrorAction SilentlyContinue)) {
    "ERROR: executable not found: $Exe" | Add-Content -Path $Log
    $Code = 127
  } else {
    & $Exe @ArgList *>> $Log
    $Code = $LASTEXITCODE
    if ($null -eq $Code) { $Code = 0 }
  }
  "===== EXIT CODE: $Code =====" | Tee-Object -FilePath $Log -Append
  if ($Code -ne 0) { $script:Failures++ }
}
@("SWPL DIAGNOSTIC BUNDLE", "Date: $(Get-Date -Format o)", "OS: $([System.Environment]::OSVersion)", "Rust: $(rustc --version 2>&1)", "Rust details: $(rustc -vV 2>&1)", "Installed targets: $(rustup target list --installed 2>&1)", "Cargo: $(cargo --version 2>&1)", "CC: $(cc --version 2>&1 | Select-Object -First 1)", "RUST_MIN_STACK: $env:RUST_MIN_STACK", "CARGO_BUILD_JOBS: $env:CARGO_BUILD_JOBS", "CARGO_PROFILE_DEV_DEBUG: $env:CARGO_PROFILE_DEV_DEBUG") | Add-Content $Log
Invoke-Logged 'runtime-abi-compile' 'cc' @('-std=c11','-Wall','-Wextra','-Werror','tests/runtime_abi_test.c','crates/swpl/runtime/swpl_runtime.c','-lm','-o','logs/runtime_abi_test.exe')
if (Test-Path 'logs/runtime_abi_test.exe') { Invoke-Logged 'runtime-abi-run' '.\logs\runtime_abi_test.exe' @() }
Invoke-Logged 'cranelift-feature-tree' 'cargo' @('tree','-e','features','-i','cranelift-codegen')
Invoke-Logged 'format-write' 'cargo' @('fmt','--all')
Invoke-Logged 'format-check' 'cargo' @('fmt','--all','--','--check')
Invoke-Logged 'cargo-check' 'cargo' @('check','--workspace','--all-targets')
Invoke-Logged 'tests' 'cargo' @('test','--workspace','--all-targets')
Invoke-Logged 'build' 'cargo' @('build','--workspace')
Invoke-Logged 'version' 'cargo' @('run','--quiet','--','version')
foreach ($File in @('hello','classes','native_classes_end_to_end','imports','operators','native_smoke','generic_smoke')) { Invoke-Logged "check-$File" 'cargo' @('run','--quiet','--','check',"examples/$File.swpl") }
Invoke-Logged 'ast-smoke' 'cargo' @('run','--quiet','--','ast','examples/native_smoke.swpl')
Invoke-Logged 'native-build' 'cargo' @('run','--quiet','--','build','examples/native_smoke.swpl')
Invoke-Logged 'generic-native-build' 'cargo' @('run','--quiet','--','build','examples/generic_smoke.swpl')
Invoke-Logged 'native-class-build' 'cargo' @('run','--quiet','--','build','examples/native_classes_end_to_end.swpl')
Invoke-Logged 'native-class-release-build' 'cargo' @('run','--quiet','--','build','examples/native_classes_end_to_end.swpl','--release')
if (Test-Path 'examples/build/native_smoke.exe') { Invoke-Logged 'native-run' '.\examples\build\native_smoke.exe' @() }
if (Test-Path 'examples/build/generic_smoke.exe') { Invoke-Logged 'generic-native-run' '.\examples\build\generic_smoke.exe' @() }
if (Test-Path 'examples/build/native_classes_end_to_end.exe') { Invoke-Logged 'native-class-run' '.\examples\build\native_classes_end_to_end.exe' @() }
"===== DIAGNOSTIC RUN COMPLETE =====" | Tee-Object -FilePath $Log -Append
Write-Host "Log file: $Log"

if ($Failures -ne 0) {
  "FAILED COMMANDS: $Failures" | Tee-Object -FilePath $Log -Append
  exit 1
}
"ALL VALIDATION COMMANDS PASSED" | Tee-Object -FilePath $Log -Append
