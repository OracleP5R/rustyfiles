#requires -Version 5.1
[CmdletBinding(SupportsShouldProcess)]
param([ValidateSet('x64','arm64')][string]$Arch='x64', [switch]$OneClick, [switch]$Yes, [switch]$NoBootstrap)
$ErrorActionPreference='Stop'
if ($env:OS -ne 'Windows_NT' -or ![Environment]::Is64BitProcess -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64' -or
    [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') {
    throw 'Use x64 Windows PowerShell 5.1 or PowerShell 7 on x64 Windows. For ARM64 output pass -Arch arm64.'
}
function Run($exe, [string[]]$argv) {
    Write-Host "> $exe $argv"
    & $exe @argv | Out-Host
    # WinGet found an existing package with no upgrade. The post-install
    # capability check below must still pass before we attempt the build.
    if ($exe -eq 'winget' -and $LASTEXITCODE -eq -1978335189) {
        Write-Host 'Already installed; rechecking components.'
        return
    }
    if ($LASTEXITCODE -in 1641,3010) { throw 'Restart Windows and rerun this script.' }
    if ($LASTEXITCODE) { throw "$exe failed ($LASTEXITCODE). Check output above; if restart requested, reboot before retrying." }
}
function Approve($action) {
    Write-Host $action
    if ($NoBootstrap -or (!$Yes -and (Read-Host 'Proceed? [y/N]') -ne 'y')) { throw "Install manually and rerun: $action" }
}
$packageId='OracleP5R.RustyFilesFlashlight'
$target='x86_64-pc-windows-msvc'
$channel='win'
$components=@('Microsoft.VisualStudio.Component.VC.Tools.x86.x64')
if ($Arch -eq 'arm64') {
    $target='aarch64-pc-windows-msvc'
    $channel='win-arm64'
    $components+='Microsoft.VisualStudio.Component.VC.Tools.ARM64'
}
# Refresh this process only: Explorer may still have the pre-install environment.
$env:Path = @($env:Path, [Environment]::GetEnvironmentVariable('Path','Machine'),
    [Environment]::GetEnvironmentVariable('Path','User'), "$HOME\.cargo\bin",
    "$env:ProgramFiles\dotnet", "$env:ProgramFiles\LLVM\bin", "$HOME\.dotnet\tools") -join ';'
$missing=@()
if (!(Get-Command rustup -ErrorAction Ignore)) { $missing+='Rustlang.Rustup' }
if (!(Get-Command dotnet -ErrorAction Ignore) -or !(dotnet --list-sdks | Select-String '^8\.')) { $missing+='Microsoft.DotNet.SDK.8' }
if ($Arch -eq 'arm64' -and !(Get-Command clang -ErrorAction Ignore)) { $missing+='LLVM.LLVM' }
$vs="${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$tools=(Test-Path $vs) -and (& $vs -latest -products '*' -requires @components -property installationPath)
$sdk=Test-Path "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\rc.exe"
if (!$tools -or !$sdk) { $missing=@('Microsoft.VisualStudio.2022.BuildTools') + $missing }
Write-Host "Target: $target; missing: $missing; stable Rust, vpk 1.2.161; output target/installer/$Arch"
if (!$PSCmdlet.ShouldProcess($PSScriptRoot,'Check tools, build locked release and pack unsigned binaries')) { return }
Push-Location $PSScriptRoot
$logging=$false
try {
    New-Item -Type Directory -Force target/installer | Out-Null
    Start-Transcript -Path "target/installer/build-$Arch.log" -Append | Out-Null
    $logging=$true
    if ($OneClick -and !$NoBootstrap -and !$Yes) {
        Approve "Install missing tools via WinGet (hash checked): $($missing -join ', '); configure stable Rust MSVC and local NuGet vpk 1.2.161 as needed. VS includes Desktop C++ and SDK. Allow vendor UAC prompts. Build only; no app installation."
        $Yes=$true
    }
    if ($missing) {
        Approve "Install via WinGet (SHA256 checked): $missing. VS includes Desktop C++, SDK and $components. Approve vendor UAC prompts if shown."
        if (!(Get-Command winget -ErrorAction Ignore)) { throw 'Install Microsoft App Installer from Microsoft Store, then retry.' }
        foreach ($id in $missing) {
            $options=@('install','--source','winget','--exact','--id',$id,'--silent')
            if ($id -like '*BuildTools') {
                $options+=@('--override',"--wait --passive --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --add $($components -join ' --add ')")
                Write-Host 'For existing VS installations use Visual Studio Installer > Modify to add these components.'
            }
            Run winget $options
        }
        # Re-read persisted PATH without changing the user's environment. Recheck
        # once, never recursively reinstall if setup failed to add a component.
        $env:Path = @($env:Path, [Environment]::GetEnvironmentVariable('Path','Machine'),
            [Environment]::GetEnvironmentVariable('Path','User'), "$HOME\.cargo\bin",
            "$env:ProgramFiles\dotnet", "$env:ProgramFiles\LLVM\bin") -join ';'
        $ready = (& $vs -latest -products '*' -requires @components -property installationPath)
        if (!$ready -or !(Test-Path "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\rc.exe") -or
            !(Get-Command rustup -ErrorAction Ignore) -or !(Get-Command dotnet -ErrorAction Ignore) -or
            !(dotnet --list-sdks | Select-String '^8\.') -or ($Arch -eq 'arm64' -and !(Get-Command clang -ErrorAction Ignore))) {
            throw 'Setup incomplete. Restart if requested and retry. Check VS Installer > Modify > Desktop development with C++ and Windows SDK.'
        }
    }
    $tc='stable-x86_64-pc-windows-msvc'
    if (!(rustup toolchain list | Select-String "^$tc")) {
        Approve "Install $tc via rustup"
        Run rustup @('toolchain','install',$tc,'--profile','minimal')
    }
    if ($target -notin (rustup target list --installed --toolchain $tc)) {
        Approve "Add Rust target $target via rustup"
        Run rustup @('target','add',$target,'--toolchain',$tc)
    }
    $root=Join-Path $PWD 'target/installer'
    $tool="$root/vpk-1.2.161"
    $vpk="$tool/vpk.exe"
    if (!(Test-Path $vpk)) {
        $existing = Get-Command vpk.exe -CommandType Application -ErrorAction Ignore
        if ($existing -and ((& $existing.Source --version) -match '\b1\.2\.161\b') -and $LASTEXITCODE -eq 0) {
            $vpk = $existing.Source
        }
    }
    if (!(Test-Path $vpk)) {
        Approve 'Install vpk 1.2.161 locally from NuGet.org'
        $config="$root/NuGet.Config"
        Set-Content $config '<configuration><packageSources><clear/><add key="nuget" value="https://api.nuget.org/v3/index.json"/></packageSources></configuration>'
        Run dotnet @('tool','install','vpk','--version','1.2.161','--tool-path',$tool,'--configfile',$config)
    }
    $meta=cargo "+$tc" metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'cargo metadata failed' }
    $version=($meta.packages | Where-Object name -eq "rf-app").version
    if (!$version -or ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -cne "v$version")) { throw 'Expected tag matching v<workspace version>' }
    Run cargo @("+$tc",'build','--release','--locked','--target',$target,'-p','rf-app','-p','rf-dialog','-p','rf-shellguard','-p','rf-elevate','-p','rf-launcher')
    $bin="$($meta.target_directory)/$target/release"
    $launcher="$bin/rustyfiles-launcher.exe"
    $stage="$root/stage-$Arch"
    $out="$root/$Arch"
    foreach ($dir in $stage,$out) {
        if (Test-Path $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
        New-Item -Type Directory $dir | Out-Null
    }
    Copy-Item "$bin/rustyfiles.exe","$bin/directlook.exe","$bin/rustyfiles-shellguard.exe","$bin/rustyfiles-elevated.exe","$bin/rustyfiles_dialog.dll","LICENSE" $stage
    $hook='powershell.exe -NoProfile -File "{0}/scripts/vpk-sign.ps1" "{1}" {{{{file}}}}' -f $PWD,$launcher
    # Legacy native argument passing removes unescaped quotes inside arguments.
    if (!$PSNativeCommandArgumentPassing -or $PSNativeCommandArgumentPassing -eq 'Legacy') {
        $hook=$hook.Replace('"','\"')
    }
    $options=@('pack','-u',$packageId,'-v',$version,'-o',$out,'-p',$stage,'-e','rustyfiles.exe','--packTitle','rustyfiles','--packAuthors','OracleP5R','-i','crates/rf-app/assets/rustyfiles.ico','-s','crates/rf-app/assets/splash.gif','--splashProgressColor','#ff6a1a','--signTemplate',$hook)
    if ($Arch -eq 'arm64') { $options+=@('-r',$channel,'-c',$channel) }
    Run $vpk $options
    foreach ($pattern in '*-Setup.exe','*-full.nupkg',"releases.$channel.json",'*-Portable.zip') {
        $files = @(Get-ChildItem -LiteralPath $out -Filter $pattern -File)
        if ($files.Count -ne 1 -or $files[0].Length -eq 0) { throw "Expected one non-empty $pattern" }
    }
    # Cross-check what installed clients will download, not just file presence.
    $feed = Get-Content -LiteralPath "$out/releases.$channel.json" -Raw -Encoding UTF8 | ConvertFrom-Json
    $full = @($feed.Assets | Where-Object { $_.Type -eq 'Full' })
    $package = Get-ChildItem -LiteralPath $out -Filter '*-full.nupkg' -File
    if ($full.Count -ne 1 -or $full[0].PackageId -ne $packageId -or $full[0].Version -ne $version -or
        $full[0].FileName -cne $package.Name -or $full[0].Size -ne $package.Length -or
        $full[0].SHA256 -ne (Get-FileHash -LiteralPath $package.FullName -Algorithm SHA256).Hash) {
        throw "Invalid update feed or package for $packageId $version ($channel)"
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip=[IO.Compression.ZipFile]::OpenRead((Get-ChildItem -LiteralPath $out -Filter '*-Portable.zip' -File).FullName)
    try {
        # Velopack can name the root stub after the package rather than the
        # main executable. Verify its contents, never a nested current/ binary.
        $entries = @($zip.Entries | Where-Object { $_.FullName -match '^[^/\\]+\.exe$' })
        $names = $entries.FullName -join ', '
        Write-Host "Portable root executables: $names"
        $expected = (Get-FileHash -LiteralPath $launcher -Algorithm SHA256).Hash
        $verified = $false
        foreach ($entry in $entries) {
            $stream = $entry.Open()
            try {
                $hash = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash
            } finally { $stream.Dispose() }
            if ($hash -eq $expected) {
                Write-Host "Verified portable launcher: $($entry.FullName)"
                $verified = $true
                break
            }
        }
        if (!$verified) { throw "No root executable matched the launcher SHA256 ($expected). Found: [$names]" }
    } finally { $zip.Dispose() }
    Get-ChildItem $out
} catch {
    Write-Host "Build failed: $($_.Exception.Message)"
    Write-Host $_.InvocationInfo.PositionMessage
    Write-Host $_.ScriptStackTrace
    throw
} finally {
    if ($logging) { Stop-Transcript | Out-Null }
    Pop-Location
}
