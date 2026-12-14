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
    $pwsh = "$env:ProgramFiles\PowerShell\7\pwsh.exe"
    $install = !(Test-Path -LiteralPath $pwsh)
    if (!$install) {
        $info = (Get-Item -LiteralPath $pwsh).VersionInfo
        $install = ($info.FileMajorPart -lt 7 -or ($info.FileMajorPart -eq 7 -and $info.FileMinorPart -lt 3))
    }
    if ($install) {
        if (!(Get-Command winget.exe -ErrorAction SilentlyContinue)) {
            Write-Host 'Install or update Microsoft App Installer in the Store, then double-click Build-Windows.cmd again.'
            Start-Process 'ms-windows-store://pdp/?ProductId=9NBLGGH4NNS1'
            throw 'WinGet is required for verified installation.'
        }
        Write-Host 'Microsoft PowerShell 7 is needed. WinGet will verify the installer hash. UAC may prompt.'
        if ((Read-Host 'Install PowerShell 7 now? [y/N]') -ne 'y') { throw 'Cancelled.' }
        & winget.exe install --source winget --exact --id Microsoft.PowerShell --scope machine --architecture x64 --silent
        if ($LASTEXITCODE -ne 0) { throw "PowerShell install failed ($LASTEXITCODE). Restart if requested, then retry." }
    }
    if (!(Test-Path -LiteralPath $pwsh)) { throw 'Install x64 PowerShell 7.3+ from Microsoft using its default installation folder.' }
    $env:Path = (Split-Path $pwsh -Parent) + ';' + $env:Path
    & $pwsh -NoProfile -File .\build-installer.ps1 -OneClick
    if ($LASTEXITCODE -ne 0) { throw "Installer build stopped ($LASTEXITCODE). See target\installer\build-x64.log." }
    Invoke-Item -LiteralPath .\target\installer\x64
} finally {
    Stop-Transcript | Out-Null
}
