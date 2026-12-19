# Tests scripts/windows-setup.ps1 on a Windows machine, elevated (CI's runner is an admin): a
# throwaway account and folders under C:\ (where Authenticated Users may modify, as on a laptop),
# all removed after. The dry run changes nothing; -Apply makes the account and the ACLs; a second
# -Apply changes nothing; a process run as the account then reads, writes and is denied as granted;
# refused folders are refused.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$setup = Join-Path $PSScriptRoot 'windows-setup.ps1'
$tag = -join ((1..6) | ForEach-Object { '{0:x}' -f (Get-Random -Maximum 16) })
$account = "otw-$tag"
$root = "C:\otw-$tag"
$plain = 'Ow1!' + [guid]::NewGuid().ToString('N')
$password = ConvertTo-SecureString $plain -AsPlainText -Force
$failed = @()
function Check([bool] $ok, [string] $what) {
  if ($ok) { Write-Output "ok   $what" } else { Write-Output "FAIL $what"; $script:failed += $what }
}
function Setup([string[]] $more) {
  $out = & $setup -Account $account -Create -Password $password -Read "$root\read" -Write "$root\write" -Deny "$root\deny" @more 2>&1 | Out-String
  $out | Out-Host
  return $out
}
function Sddl([string] $p) { (Get-Acl -LiteralPath $p).Sddl }

try {
  foreach ($d in 'read', 'write', 'deny') { New-Item -ItemType Directory -Force "$root\$d" | Out-Null }
  Set-Content "$root\read\a.txt" 'readable'
  Set-Content "$root\deny\secret.txt" 'secret'
  $before = @{}; foreach ($d in 'read', 'write', 'deny') { $before[$d] = Sddl "$root\$d" }

  # Dry run: says what it would do, does nothing.
  $dry = Setup @()
  Check ($dry -match "would: create the local account $account") 'the dry run would create the account'
  Check ($dry -match "would: read $([regex]::Escape("$root\read"))") 'the dry run would set the read folder'
  Check (-not (Get-LocalUser -Name $account -ErrorAction SilentlyContinue)) 'the dry run made no account'
  Check ((Sddl "$root\read") -eq $before.read -and (Sddl "$root\deny") -eq $before.deny) 'the dry run changed no ACL'

  # Applied.
  $applied = Setup @('-Apply')
  $user = Get-LocalUser -Name $account -ErrorAction SilentlyContinue
  Check ([bool] $user) 'the account exists'
  $admin = Get-LocalGroupMember -SID 'S-1-5-32-544' | Where-Object { $_.SID -eq $user.SID }
  Check (-not $admin) 'the account is no administrator'
  Check ((Get-Acl "$root\read").GetOwner([Security.Principal.SecurityIdentifier]).Value -eq 'S-1-5-32-544') 'Administrators own the read folder'
  Check ($applied -match 'icacls .*read /deny \*S-1-5-.*\(W,DE,DC,WDAC,WO\)') 'it printed the icacls it ran'

  # Again: nothing to change.
  $again = Setup @('-Apply')
  Check ($again -match 'nothing to change') 'a second run changes nothing'

  # As the account: what it may and may not do.
  $probe = @'
$r = @()
function T($name, [scriptblock] $act) { try { & $act | Out-Null; "$name=allowed" } catch { "$name=denied" } }
$r += T 'read-read' { Get-Content C:\ROOT\read\a.txt }
$r += T 'read-write' { Set-Content C:\ROOT\read\b.txt 'x' }
$r += T 'read-delete' { Remove-Item C:\ROOT\read\a.txt }
$r += T 'read-acl' { $a = Get-Acl C:\ROOT\read; $a.SetOwner([Security.Principal.NTAccount]"$env:USERNAME"); Set-Acl C:\ROOT\read $a }
$r += T 'write-write' { Set-Content C:\ROOT\write\b.txt 'x' }
$r += T 'deny-list' { Get-ChildItem C:\ROOT\deny -ErrorAction Stop }
$r += T 'deny-read' { Get-Content C:\ROOT\deny\secret.txt }
$r | Set-Content C:\ROOT\write\probe.txt
'@.Replace('C:\ROOT', $root)
  $probeFile = "$root\write\probe.ps1"
  Set-Content $probeFile $probe
  $cred = New-Object System.Management.Automation.PSCredential($account, $password)
  $p = Start-Process -FilePath powershell.exe -Credential $cred -WorkingDirectory "$root\write" -WindowStyle Hidden `
    -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $probeFile -PassThru -Wait
  $seen = if (Test-Path "$root\write\probe.txt") { Get-Content "$root\write\probe.txt" } else { @() }
  Write-Output "as ${account}: $($seen -join ', ') (exit $($p.ExitCode))"
  foreach ($want in 'read-read=allowed', 'read-write=denied', 'read-delete=denied', 'read-acl=denied',
    'write-write=allowed', 'deny-list=denied', 'deny-read=denied') {
    Check ($seen -contains $want) "as the account: $want"
  }

  # Refused folders.
  $worker = Join-Path $env:LOCALAPPDATA "ottospace\worker\otw-$tag"
  $made = -not (Test-Path (Join-Path $env:LOCALAPPDATA 'ottospace'))
  New-Item -ItemType Directory -Force $worker | Out-Null
  New-Item -ItemType Junction -Path "$root\link" -Target "$root\write" | Out-Null
  New-Item -ItemType Directory -Force "$root\holds" | Out-Null
  New-Item -ItemType Junction -Path "$root\holds\win" -Target $env:SystemRoot | Out-Null
  foreach ($bad in 'C:\', $env:SystemRoot, (Split-Path $env:PUBLIC), $worker, (Join-Path $env:LOCALAPPDATA 'ottospace'),
    $env:USERPROFILE, "$root\link", "$root\holds", "$root\none") {
    $out = try { & $setup -Account $account -Read $bad 2>&1 | Out-String } catch { "$_" }
    Check ($out -match 'refused') "refused: $bad"
  }
  Remove-Item -Recurse -Force $(if ($made) { Join-Path $env:LOCALAPPDATA 'ottospace' } else { $worker })
} finally {
  # The links first, as links (never through them), so nothing below touches what they point at.
  foreach ($l in "$root\link", "$root\holds\win") { if (Test-Path -LiteralPath $l) { [IO.Directory]::Delete($l) } }
  # The account, its profile if one was made, the folders.
  $u = Get-LocalUser -Name $account -ErrorAction SilentlyContinue
  if ($u) {
    Get-CimInstance Win32_UserProfile | Where-Object { $_.SID -eq $u.SID.Value } | Remove-CimInstance -ErrorAction SilentlyContinue
    Remove-LocalUser -Name $account
  }
  if (Test-Path $root) {
    & icacls.exe $root /setowner "*S-1-5-32-544" /T /C /Q | Out-Null
    & icacls.exe $root /reset /T /C /Q | Out-Null
    Remove-Item -Recurse -Force $root
  }
}
Check (-not (Get-LocalUser -Name $account -ErrorAction SilentlyContinue) -and -not (Test-Path $root)) 'cleaned up'
if ($failed.Count) { throw "$($failed.Count) failed: $($failed -join '; ')" }
Write-Output 'all passed'
