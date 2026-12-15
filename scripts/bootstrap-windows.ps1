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
    function Find-PowerShell7 {
        $candidates = @(
            "$env:ProgramFiles\PowerShell\7\pwsh.exe"
            "$env:LOCALAPPDATA\Microsoft\WindowsApps\pwsh.exe"
            Get-Command pwsh.exe -CommandType Application -All -ErrorAction SilentlyContinue | ForEach-Object { $_.Source }
            if (Get-Command Get-AppxPackage -ErrorAction SilentlyContinue) {
                Get-AppxPackage -Name 'Microsoft.PowerShell*' -ErrorAction SilentlyContinue |
                    Where-Object { $_.InstallLocation -and $_.Name -notmatch 'Preview' } |
                    ForEach-Object { Join-Path $_.InstallLocation 'pwsh.exe' }
            }
        )
        foreach ($candidate in ($candidates | Select-Object -Unique)) {
            try {
                if (!(Test-Path -LiteralPath $candidate -PathType Leaf)) { continue }
                $probe = & $candidate -NoLogo -NoProfile -NonInteractive -Command 'if ($PSVersionTable.PSVersion -ge [semver]''7.3.0'' -and [Environment]::Is64BitProcess) { ''ready'' }' 2>$null
                if ($LASTEXITCODE -eq 0 -and $probe -eq 'ready') { return $candidate }
            } catch { Write-Verbose "Cannot launch ${candidate}: $_" }
        }
    }
    $pwsh = Find-PowerShell7
    if (!$pwsh) {
        if (!(Get-Command winget.exe -ErrorAction SilentlyContinue)) {
            Write-Host 'Install or update Microsoft App Installer in the Store, then double-click Build-Windows.cmd again.'
            Start-Process 'ms-windows-store://pdp/?ProductId=9NBLGGH4NNS1'
            throw 'WinGet is required for verified installation.'
        }
        Write-Host 'Microsoft PowerShell 7 is needed. WinGet will verify the installer hash. UAC may prompt.'
        if ((Read-Host 'Install PowerShell 7 now? [y/N]') -ne 'y') { throw 'Cancelled.' }
        & winget.exe install --source winget --exact --id Microsoft.PowerShell --architecture x64 --silent
        if ($LASTEXITCODE -ne 0) { throw "PowerShell install failed ($LASTEXITCODE). Restart if requested, then retry." }
        $pwsh = Find-PowerShell7
        if (!$pwsh) { throw 'Enable pwsh.exe in Settings > App execution aliases, then reopen the launcher.' }
    }
    Write-Host "Using PowerShell: $pwsh"
    $env:Path = (Split-Path $pwsh -Parent) + ';' + $env:Path
    & $pwsh -NoProfile -File .\build-installer.ps1 -OneClick
    if ($LASTEXITCODE -ne 0) { throw "Installer build stopped ($LASTEXITCODE). See target\installer\build-x64.log." }
    Invoke-Item -LiteralPath .\target\installer\x64
} finally {
    Stop-Transcript | Out-Null
}
