# Working aid (card sec-06): what explorer.exe and ShellExecute hand to the
# registered handler for hostile addresses. Runs on a throwaway CI runner
# only: it registers a recorder as the handler of http, https and mailto for
# the runner's user. Synthetic addresses only.
$ErrorActionPreference = 'Continue'
$dir = Join-Path $env:RUNNER_TEMP 'urlprobe'
New-Item -ItemType Directory -Force $dir | Out-Null
$log = Join-Path $dir 'seen.log'
$exe = Join-Path $dir 'recorder.exe'
Add-Type -OutputType ConsoleApplication -OutputAssembly $exe -TypeDefinition @"
public static class Recorder {
    public static void Main(string[] args) {
        System.IO.File.AppendAllText(@"$log", "args=" + args.Length + " [" + string.Join("] [", args) + "]\n");
    }
}
"@
foreach ($scheme in 'http', 'https', 'mailto') {
    $key = "HKCU:\Software\Classes\$scheme"
    New-Item -Force "$key\shell\open\command" | Out-Null
    New-ItemProperty -Force -Path $key -Name 'URL Protocol' -Value '' | Out-Null
    Set-Item "$key\shell\open\command" -Value "`"$exe`" `"%1`""
}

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
        Remove-Item $log -ErrorAction SilentlyContinue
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
        $until = (Get-Date).AddSeconds(5)
        while (-not (Test-Path $log) -and (Get-Date) -lt $until) { Start-Sleep -Milliseconds 200 }
        Start-Sleep -Milliseconds 500
        $seen = if (Test-Path $log) { (Get-Content $log) -join ' | ' } else { '(handler not run)' }
        $folders = @(Get-Folders | Where-Object { $before -notcontains $_ })
        $shown = if ($url.Length -gt 90) { $url.Substring(0, 60) + "... ($($url.Length) chars)" } else { $url }
        $seen = if ($seen.Length -gt 200) { $seen.Substring(0, 120) + "... ($($seen.Length) chars)" } else { $seen }
        Write-Host "$how | $shown"
        Write-Host "    handler: $seen"
        if ($folders.Count) { Write-Host "    new folder windows: $($folders -join ', ')" }
    }
}
exit 0
