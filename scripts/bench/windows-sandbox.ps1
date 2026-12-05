# Gera um .wsb e abre o TsuruPDF no Windows Sandbox com 4 ou 8 GB.
#
# Uso:
#   powershell -File scripts/bench/windows-sandbox.ps1 -MemoryGB 4
#   powershell -File scripts/bench/windows-sandbox.ps1 -MemoryGB 8 -DisableVgpu
#   powershell -File scripts/bench/windows-sandbox.ps1 -MemoryGB 4 -DryRun
#
# Requer a feature Containers-DisposableClientVM habilitada (Windows 11 Pro):
#   Enable-WindowsOptionalFeature -Online -FeatureName Containers-DisposableClientVM -All

param(
    [ValidateSet(4, 8)]
    [int]$MemoryGB = 4,
    [switch]$DisableVgpu,
    [string]$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path,
    [string]$Exe = "",
    [switch]$DryRun
)

$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path $RepoRoot).Path
$exePath = if ($Exe) {
    (Resolve-Path $Exe).Path
} else {
    Join-Path $RepoRoot "target\release\TsuruPDF.exe"
}
if (-not (Test-Path $exePath)) {
    throw "não achei $exePath; rode 'cargo build --release -p tsuro' antes"
}

# Caminho dentro do sandbox: o repo é mapeado em C:\tsuro, então o exe
# precisa estar dentro do repo para ter caminho lá dentro.
$sandboxRepo = "C:\tsuro"
$repoPrefix = $RepoRoot.TrimEnd('\') + '\'
if (-not $exePath.StartsWith($repoPrefix, [System.StringComparison]::OrdinalIgnoreCase)) {
    throw "$exePath está fora de $RepoRoot; o sandbox só mapeia o repo em $sandboxRepo"
}

$exeDir = Split-Path -Parent $exePath
$pdfium = Join-Path $exeDir "pdfium.dll"
if (-not (Test-Path $pdfium)) {
    throw "não achei $pdfium; coloque o pdfium.dll ao lado do TsuruPDF.exe"
}

$relative = $exePath.Substring($repoPrefix.Length)
$sandboxExe = Join-Path $sandboxRepo $relative
$vgpu = if ($DisableVgpu) { "Disable" } else { "Enable" }

$escape = { param($value) [System.Security.SecurityElement]::Escape($value) }
$xml = @"
<Configuration>
  <MemoryInMB>$($MemoryGB * 1024)</MemoryInMB>
  <vGPU>$vgpu</vGPU>
  <Networking>Disable</Networking>
  <MappedFolders>
    <MappedFolder>
      <HostFolder>$(& $escape $RepoRoot)</HostFolder>
      <SandboxFolder>$sandboxRepo</SandboxFolder>
      <ReadOnly>true</ReadOnly>
    </MappedFolder>
  </MappedFolders>
  <LogonCommand>
    <Command>cmd /c start "" "$(& $escape $sandboxExe)"</Command>
  </LogonCommand>
</Configuration>
"@

$wsb = Join-Path $env:TEMP "tsuro-$($MemoryGB)gb$($(if ($DisableVgpu) { '-warp' } else { '' })).wsb"
Set-Content -Path $wsb -Value $xml -Encoding UTF8
Write-Host "Config: $wsb ($MemoryGB GB, vGPU=$vgpu)"
Write-Host "Exe:    $sandboxExe"

if ($DryRun) {
    Write-Host "--- .wsb ---"
    Get-Content $wsb
    exit 0
}

$feature = $null
try {
    $feature = Get-WindowsOptionalFeature -Online -FeatureName Containers-DisposableClientVM -ErrorAction Stop
} catch {
    # Sem elevação a consulta falha; o teste abaixo pelo executável é confiável.
}
if ($feature -and $feature.State -ne "Enabled") {
    Write-Host "Windows Sandbox está desabilitado. Rode como administrador e reinicie:"
    Write-Host "  Enable-WindowsOptionalFeature -Online -FeatureName Containers-DisposableClientVM -All"
    exit 2
}

$sandboxHost = Join-Path $env:WINDIR "System32\WindowsSandbox.exe"
if (-not (Test-Path $sandboxHost)) {
    Write-Host "Windows Sandbox não está instalado. Rode como administrador e reinicie:"
    Write-Host "  Enable-WindowsOptionalFeature -Online -FeatureName Containers-DisposableClientVM -All"
    exit 2
}

Write-Host "Abrindo Windows Sandbox..."
Start-Process -FilePath $wsb
