#requires -Version 5.1
# Runs in inbox Windows PowerShell. Leave execution policy and elevation to Windows.
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path $PSScriptRoot -Parent)
if (![Environment]::Is64BitProcess -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64' -or
    [Environment]::OSVersion.Version.Build -lt 19041) {
    throw 'Use Windows 10 2004 or later, x64, from 64-bit Explorer.'
}
New-Item -ItemType Directory -Force target/installer | Out-Null
Start-Transcript -Path target/installer/bootstrap.log -Append | Out-Null
try {
    # Use the inbox host already running this launcher, independent of Store aliases.
    Write-Host "Using Windows PowerShell $($PSVersionTable.PSVersion)"
    & "$PSHOME\powershell.exe" -NoProfile -File .\build-installer.ps1 -OneClick
    if ($LASTEXITCODE -ne 0) { throw "Installer build stopped ($LASTEXITCODE). See target\installer\build-x64.log." }
    Invoke-Item -LiteralPath .\target\installer\x64
} finally {
    Stop-Transcript | Out-Null
}
