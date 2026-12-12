# Genera server\roadmap.pdf: el roadmap de ejecución y cobro tal como queda al imprimir,
# sin el módulo de pago en línea (lo oculta el bloque @media print de roadmap.html).
# Uso:  powershell -ExecutionPolicy Bypass -File tools\build-roadmap-pdf.ps1
param(
  [string]$Source = (Join-Path $PSScriptRoot '..\server\roadmap.html'),
  [string]$Target = (Join-Path $PSScriptRoot '..\server\roadmap.pdf')
)

if (-not (Test-Path -LiteralPath $Source)) {
  Write-Error "No existe el roadmap: $Source"
  exit 1
}

$candidatos = @(
  "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe",
  "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe",
  "$env:ProgramFiles\Google\Chrome\Application\chrome.exe",
  "${env:ProgramFiles(x86)}\Google\Chrome\Application\chrome.exe",
  "$env:LOCALAPPDATA\Google\Chrome\Application\chrome.exe"
)
$navegador = $candidatos | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (-not $navegador) {
  Write-Error 'No se encontró Microsoft Edge ni Google Chrome para imprimir el PDF.'
  exit 1
}

$Source = (Resolve-Path -LiteralPath $Source).Path
$Target = [System.IO.Path]::GetFullPath($Target)
$uri = ([System.Uri]$Source).AbsoluteUri
$perfil = Join-Path $env:TEMP ('roadmap-pdf-' + [guid]::NewGuid().ToString('N'))

$argumentos = @(
  '--headless=new',
  '--disable-gpu',
  '--no-first-run',
  '--no-default-browser-check',
  '--no-pdf-header-footer',
  '--run-all-compositor-stages-before-draw',
  '--virtual-time-budget=6000',
  "--user-data-dir=$perfil",
  "--print-to-pdf=$Target",
  $uri
)

$proceso = Start-Process -FilePath $navegador -ArgumentList ($argumentos | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }) -Wait -PassThru -NoNewWindow
Remove-Item -LiteralPath $perfil -Recurse -Force -ErrorAction SilentlyContinue

if (-not (Test-Path -LiteralPath $Target)) {
  Write-Error "El navegador no generó el PDF (código $($proceso.ExitCode))."
  exit 1
}

$cabecera = [System.IO.File]::ReadAllBytes($Target)[0..4]
if ([System.Text.Encoding]::ASCII.GetString($cabecera) -ne '%PDF-') {
  Write-Error 'El archivo generado no es un PDF válido.'
  exit 1
}

$tamano = [math]::Round((Get-Item -LiteralPath $Target).Length / 1KB)
Write-Host "PDF del roadmap generado en $Target ($tamano KB)"
