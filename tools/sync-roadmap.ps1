# Sincroniza el roadmap de la propuesta con la copia que sirve el CRM en /api/roadmap.
# Uso:  powershell -ExecutionPolicy Bypass -File tools\sync-roadmap.ps1
param(
  [string]$Source = 'C:\Users\User1\Desktop\propuesta luxe grip  traking\Roadmap-CRM-Luxe-Grip.html',
  [string]$Target = (Join-Path $PSScriptRoot '..\server\roadmap.html')
)

if (-not (Test-Path -LiteralPath $Source)) {
  Write-Error "No existe el roadmap de la propuesta: $Source"
  exit 1
}

$text = [System.IO.File]::ReadAllText($Source, [System.Text.Encoding]::UTF8)

# Los enlaces a la propuesta original no existen dentro del CRM: se reemplazan por anclas.
$text = $text.Replace('<a class="brand" href="./Propuesta-Luxe-Grip-Tracking.html">', '<a class="brand" href="#resumen">')
$text = $text.Replace('<a href="./Propuesta-Luxe-Grip-Tracking.html">Volver a la propuesta original</a>', '<a href="#resumen">Volver al inicio del roadmap</a>')
$text = [regex]::Replace($text, '(?m)^\s*<a href="\./Propuesta-Luxe-Grip-Tracking\.html">Abrir propuesta original.*\r?\n', '')

if ($text -match 'Propuesta-Luxe-Grip-Tracking\.html') {
  Write-Error 'Quedaron enlaces a la propuesta original sin convertir.'
  exit 1
}

[System.IO.File]::WriteAllText($Target, $text, (New-Object System.Text.UTF8Encoding($false)))
Write-Host "Roadmap sincronizado en $Target"
