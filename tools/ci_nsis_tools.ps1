# Pinned GitHub-hosted Windows image. Both builders need the same two tools.
$ErrorActionPreference = 'Stop'
$makensis = 'C:\Program Files (x86)\NSIS\makensis.exe'
if (-not (Get-Command makensis -ErrorAction SilentlyContinue)) {
    if (-not (Test-Path $makensis)) {
        for ($attempt = 1; $attempt -le 3; $attempt++) {
            choco install nsis -y --no-progress
            if (Test-Path $makensis) { break }
            Start-Sleep -Seconds (5 * $attempt)
        }
    }
    if (-not (Test-Path $makensis)) {
        winget install --id NSIS.NSIS --exact --silent --accept-package-agreements --accept-source-agreements
    }
    if (-not (Test-Path $makensis)) { throw 'makensis.exe not found after installing NSIS' }
    Split-Path $makensis | Out-File -FilePath $env:GITHUB_PATH -Encoding utf8 -Append
}
$signtool = Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe' -ErrorAction SilentlyContinue | Sort-Object FullName -Descending | Select-Object -First 1
if (-not $signtool) { throw 'signtool.exe not found under Windows Kits' }
$signtool.DirectoryName | Out-File -FilePath $env:GITHUB_PATH -Encoding utf8 -Append
