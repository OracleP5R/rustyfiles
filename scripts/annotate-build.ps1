param([Parameter(Mandatory)][string]$LogPath)

Get-ChildItem -Path $LogPath -ErrorAction SilentlyContinue |
  Select-String -Pattern '^error(\[E\d+\])?:|^test .* FAILED$|^Build failed:' -Context 0,2 |
  Select-Object -First 10 | ForEach-Object {
    $message = (@($_.Line) + $_.Context.PostContext) -join ' '
    Write-Host "::error::$($message.Replace('%','%25'))"
  }
