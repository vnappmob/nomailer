# Working aid (card sec-06): what explorer.exe and ShellExecute hand to the
# program that opens them for hostile addresses, read from the command lines
# of the processes that appear. Runs on a throwaway CI runner only: it ends
# the browser processes. Synthetic addresses only.
$ErrorActionPreference = 'Continue'
function Get-Folders { @((New-Object -ComObject Shell.Application).Windows() | ForEach-Object { $_.LocationURL }) }

# The command line Rust's std::process::Command builds for one argument.
function Get-RustQuoted([string]$a) {
    $q = $a -replace '(\\*)"', '$1$1\"'
    if ($a -match '[ \t]') { '"' + ($q -replace '(\\+)$', '$1$1') + '"' } else { $q }
}

$long = 'https://example.test/' + ('a' * 2500)
$cases = @(
    'https://example.test/plain',
    'https://example.test/a,b',
    'https://example.test/?a=1&b=2',
    'https://example.test/?q=a=b',
    'https://example.test/?x=%22&y=%20',
    'https://example.test/?,/select,C:\Windows\win.ini',
    'https://example.test/#,/root,C:\Windows',
    'https://example.test/?a=1,C:\Windows\System32\calc.exe',
    'mailto:a@example.test?subject=Hi&body=one,two',
    'mailto:a@example.test,/select,C:\Windows\win.ini',
    'mailto:a b@example.test',
    'mailto:a" --flag "b@example.test',
    $long
)
foreach ($how in 'explorer', 'shellexecute') {
    foreach ($url in $cases) {
        $before = Get-Folders
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        if ($how -eq 'explorer') {
            $psi.FileName = 'explorer.exe'
            $psi.Arguments = Get-RustQuoted $url
            $psi.UseShellExecute = $false
        } else {
            $psi.FileName = $url
            $psi.UseShellExecute = $true
        }
        try { [System.Diagnostics.Process]::Start($psi) | Out-Null } catch { Write-Host "  start failed: $($_.Exception.Message)" }
        Start-Sleep -Seconds 4
        $started = @(Get-CimInstance Win32_Process | Where-Object {
            $_.ProcessId -ne $PID -and $_.CommandLine -match 'example\.test' -and $_.CommandLine -notmatch '--type='
        })
        $folders = @(Get-Folders | Where-Object { $before -notcontains $_ })
        $shown = if ($url.Length -gt 90) { $url.Substring(0, 60) + "... ($($url.Length) chars)" } else { $url }
        Write-Host "$how | $shown"
        if (-not $started.Count) { Write-Host "    received by: (nothing)" }
        foreach ($p in $started) {
            $line = $p.CommandLine
            if ($line.Length -gt 300) { $line = $line.Substring(0, 220) + "... ($($line.Length) chars)" }
            Write-Host "    received by $($p.Name): $line"
        }
        if ($folders.Count) { Write-Host "    new folder windows: $($folders -join ', ')" }
        Get-Process msedge, OpenWith -ErrorAction SilentlyContinue | Stop-Process -Force
        Start-Sleep -Milliseconds 500
    }
}
# The shell checks (tests/shell_win.rs) read what the recorder saw.
if ($env:GITHUB_ENV) { Add-Content -Path $env:GITHUB_ENV -Value "NOMAILER_URL_RECORDER=$log" }
exit 0
