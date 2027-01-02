<#
.SYNOPSIS
Installs the latest Windows worker, or moves this PC to it, and starts it.

.DESCRIPTION
Downloads main's latest build (the worker-windows-latest release), checks its SHA-256, puts it in
%LOCALAPPDATA%\Programs\ottospace-worker and starts it. Pairing, shared folders and allowed apps stay: they are in
the worker's own folder. A worker running from anywhere else is replaced; start at login, if on, follows.

A running job ends with its worker, so with one it stops and changes nothing, unless -Force.

  powershell -ExecutionPolicy Bypass -File update-worker.ps1

.PARAMETER From
A folder with ottospace-worker.exe and ottospace-worker-window.exe to install instead: a build of your own.
.PARAMETER Force
Replaces the worker though jobs run: they end.
.PARAMETER Dir
Where it is installed.
#>
param(
    [string]$From,
    [switch]$Force,
    [string]$Dir = (Join-Path $env:LOCALAPPDATA 'Programs\ottospace-worker')
)
# Windows PowerShell 5.1 runs this too: ASCII, and nothing newer.
Set-StrictMode -Version 2
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
trap { [Console]::Error.WriteLine("update-worker: $($_.Exception.Message)"); exit 1 }

$release = 'https://github.com/bryan-uipath/taloplex/releases/download/worker-windows-latest'
$zip = 'ottospace-worker-windows-x86_64.zip'
$names = 'ottospace-worker.exe', 'ottospace-worker-window.exe'
$settings = if ($env:OTTOSPACE_HOME) { Join-Path $env:OTTOSPACE_HOME 'worker' } else { Join-Path $env:LOCALAPPDATA 'ottospace\worker' }

Add-Type -Namespace Ottospace -Name Pipe -MemberDefinition @'
[DllImport("kernel32.dll", SetLastError = true)]
public static extern bool GetNamedPipeServerProcessId(Microsoft.Win32.SafeHandles.SafePipeHandle pipe, out uint process);
'@

# The worker of these settings, by who answers its control pipe: never another's. None: it is not running.
function Get-Worker([int]$wait = 2000) {
    $file = Join-Path $settings 'control.pipe'
    if (-not (Test-Path -LiteralPath $file)) { return }
    $name = ([IO.File]::ReadAllText($file)).Trim() -replace '^\\\\\.\\pipe\\', ''
    $pipe = New-Object IO.Pipes.NamedPipeClientStream '.', $name, 'InOut'
    try {
        $pipe.Connect($wait)
        $id = [uint32]0
        if (-not [Ottospace.Pipe]::GetNamedPipeServerProcessId($pipe.SafePipeHandle, [ref]$id)) { return }
        Get-Process -Id $id -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -eq 'ottospace-worker' }
    } catch [TimeoutException], [IO.IOException] {
        return
    } finally { $pipe.Dispose() }
}

function Invoke-Worker([string]$exe, [string[]]$with) {
    # Its stderr is words, not an error of ours.
    $ErrorActionPreference = 'Continue'
    & $exe @with 2>$null
}

function Start-Worker {
    Start-Process -FilePath (Join-Path $Dir $names[1]) -ArgumentList '--start-worker' -WorkingDirectory $Dir
    # The one before has ended: whoever answers is the new one.
    $late = (Get-Date).AddSeconds(15)
    while ((Get-Date) -lt $late) {
        Start-Sleep -Milliseconds 300
        if (Get-Worker 200) { return $true }
    }
    $false
}

$temp = Join-Path ([IO.Path]::GetTempPath()) "ottospace-worker-$([Guid]::NewGuid().ToString('N'))"
[void](New-Item -ItemType Directory $temp)
try {
    # 1. The new one, whole and checked, before anything here changes.
    if ($From) {
        foreach ($name in $names) { Copy-Item -LiteralPath (Join-Path $From $name) $temp }
        $build = 'local'
    } else {
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 3072
        $get = { param($name) Invoke-WebRequest -UseBasicParsing "$release/$name" -OutFile (Join-Path $temp $name) }
        & $get 'BUILD-worker-windows'
        $build = ([IO.File]::ReadAllText((Join-Path $temp 'BUILD-worker-windows'))).Trim()
        Write-Host "Latest build: $($build.Substring(0, [Math]::Min(9, $build.Length)))"
        & $get 'SHA256SUMS-worker-windows'
        & $get $zip
        $want = ([IO.File]::ReadAllText((Join-Path $temp 'SHA256SUMS-worker-windows')) -split '\s+')[0]
        $got = (Get-FileHash -Algorithm SHA256 (Join-Path $temp $zip)).Hash
        if ($got -ne $want) { throw 'the download is not what its checksum says (a new build may be going up): try again in a minute' }
        Expand-Archive (Join-Path $temp $zip) $temp
    }
    $new = Join-Path $temp $names[0]
    foreach ($name in $names) { if (-not (Test-Path -LiteralPath (Join-Path $temp $name))) { throw "$name is not in it" } }

    # 2. The one running: left alone while it works.
    $own = 'this runs inside a task of the worker it would stop: run it in a PowerShell of your own'
    $old = Get-Worker
    if ($old) {
        # Read now: a process that ended has no path.
        $was = $old.Path
        # Its agents keep their settings in its folder; else, by who started this.
        $inside = @($env:CLAUDE_CONFIG_DIR, $env:CODEX_HOME) | Where-Object { $_ -and $_.StartsWith($settings, 'OrdinalIgnoreCase') }
        if ($inside) { throw $own }
        $up = $PID
        while ($up) {
            if ($up -eq $old.Id) { throw $own }
            $parent = Get-CimInstance Win32_Process -Filter "ProcessId=$up" -ErrorAction SilentlyContinue
            $up = if ($parent -and $parent.ParentProcessId -ne $up) { $parent.ParentProcessId } else { 0 }
        }
        $jobs = @(Invoke-Worker $was 'status' | Where-Object { $_ -match '^job .*: running' })
        if ($jobs.Count -and -not $Force) {
            throw "$($jobs.Count) job(s) run on this PC and would end. Nothing was changed. Run it again once they are done, or with -Force"
        }
    }
    # Asked of one known to run here, if there is one.
    $installed = Join-Path $Dir $names[0]
    $ask = if ($old) { $was } elseif (Test-Path -LiteralPath $installed) { $installed } else { $new }
    $login = (Invoke-Worker $ask 'start-at-login') -eq 'on'
    # Unpaired, there is nothing to start: its window pairs it.
    $paired = @(Invoke-Worker $ask 'status' | Where-Object { $_ -match '^main ' }).Count -gt 0

    # 3. Out with the old: its windows (all, for this PC's own settings), then itself.
    $dirs = @($Dir) + @(if ($old) { Split-Path $was })
    $windows = @(Get-Process 'ottospace-worker-window' -ErrorAction SilentlyContinue |
        Where-Object { -not $env:OTTOSPACE_HOME -or ($_.Path -and $dirs -contains (Split-Path $_.Path)) })
    foreach ($window in $windows) { [void]$window.CloseMainWindow() }
    foreach ($window in $windows) { if (-not $window.WaitForExit(3000)) { Stop-Process -Id $window.Id -Force } }
    if ($old) {
        Stop-Process -Id $old.Id -Force
        if (-not $old.WaitForExit(10000)) { throw "the worker (process $($old.Id)) did not end" }
    }

    # 4. In with the new; the last one is kept, and put back if the new one does not start.
    [void](New-Item -ItemType Directory -Force $Dir)
    $last = Join-Path $Dir 'previous'
    $had = Test-Path -LiteralPath (Join-Path $Dir $names[0])
    if ($had) {
        [void](New-Item -ItemType Directory -Force $last)
        foreach ($name in $names) { Move-Item -Force -LiteralPath (Join-Path $Dir $name) $last }
    }
    foreach ($name in $names) { Copy-Item -LiteralPath (Join-Path $temp $name) $Dir }
    [IO.File]::WriteAllText((Join-Path $Dir 'BUILD'), $build)
    Get-ChildItem -LiteralPath $Dir -Filter *.exe | Unblock-File

    if (-not $paired) {
        Write-Host "Installed in $Dir. Pair it with your Mac in its window."
        Start-Process -FilePath (Join-Path $Dir $names[1]) -WorkingDirectory $Dir
        return
    }
    if (-not (Start-Worker)) {
        $log = Join-Path $settings 'worker.log'
        if ($had) {
            foreach ($name in $names) { Copy-Item -Force -LiteralPath (Join-Path $last $name) $Dir }
            [IO.File]::WriteAllText((Join-Path $Dir 'BUILD'), 'previous')
            $back = Start-Worker
            throw "the new worker did not start (see $log). The one before is back$(if (-not $back) { ', but is not running either' })"
        }
        throw "the new worker did not start (see $log)$(if ($old) { ". The one before is still at $was" })"
    }
    if ($login) { [void](Invoke-Worker (Join-Path $Dir $names[0]) 'start-at-login', 'on') }
    Write-Host "Running from $Dir."
    # It dials its Macs as it starts: a moment to reach one.
    foreach ($i in 1..10) {
        $macs = @(Invoke-Worker (Join-Path $Dir $names[0]) 'status' | Where-Object { $_ -match '^main ' })
        if ($macs -match ': connected') { break }
        Start-Sleep -Milliseconds 500
    }
    $macs | ForEach-Object { Write-Host ($_ -replace ' \[fp:[^\]]*\]', '') }
} finally {
    Remove-Item -Recurse -Force -LiteralPath $temp -ErrorAction SilentlyContinue
}
