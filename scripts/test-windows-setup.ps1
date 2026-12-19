# Tests scripts/windows-setup.ps1 on a Windows machine, elevated (CI's runner is an admin): a
# throwaway account and folders under C:\ (first as there, where Authenticated Users may modify:
# refused; then under a closed folder),
# all removed after. The dry run changes nothing; -Apply makes the account and the ACLs; a second
# -Apply changes nothing; a process run as the account then reads, writes and is denied as granted;
# refused folders are refused, a link out of one or an unlistable subfolder refusing it unchanged.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$setup = Join-Path $PSScriptRoot 'windows-setup.ps1'
$tag = -join ((1..6) | ForEach-Object { '{0:x}' -f (Get-Random -Maximum 16) })
$account = "otw-$tag"
$root = "C:\otw-$tag"
$out = "C:\otw-$tag-out"
$plainRoot = "C:\otw-$tag-plain"
$plain = 'Ow1!' + [guid]::NewGuid().ToString('N')
$password = ConvertTo-SecureString $plain -AsPlainText -Force
$failed = @()
function Check([bool] $ok, [string] $what) {
  if ($ok) { Write-Output "ok   $what" } else { Write-Output "FAIL $what"; $script:failed += $what }
}
function Setup([switch] $Apply) {
  $res = & $setup -Account $account -Create -Password $password -Read "$root\read" -Write "$root\write" -Deny "$root\deny" -Apply:$Apply 2>&1 | Out-String
  $res | Out-Host
  return $res
}
function Sddl([string] $p) { (Get-Acl -LiteralPath $p).Sddl }

try {
  # As made under C:\, Authenticated Users may delete the folder holding it: refused, listed.
  New-Item -ItemType Directory -Force "$plainRoot\read" | Out-Null
  $open = try { & $setup -Account $account -Create -Password $password -Read "$plainRoot\read" 2>&1 | Out-String } catch { "$_" }
  Check ($open -match 'refused' -and $open -match "$([regex]::Escape($plainRoot)): lets S-1-5-11") 'a folder Authenticated Users may delete above is refused'

  # The root closed first, so what it holds inherits that as it is made.
  New-Item -ItemType Directory -Force $root | Out-Null
  & icacls.exe $root /inheritance:r /grant:r '*S-1-5-32-544:(OI)(CI)F' '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-545:(OI)(CI)RX' | Out-Null
  foreach ($d in 'read', 'write', 'deny') { New-Item -ItemType Directory -Force "$root\$d" | Out-Null }
  Set-Content "$root\read\a.txt" 'readable'
  Set-Content "$root\deny\secret.txt" 'secret'
  # Entries inheritance can't reach: protected and open to all, or with an allow of their own.
  foreach ($f in "$root\read\open.txt", "$root\deny\open.txt") {
    Set-Content $f 'open'
    & icacls.exe $f /inheritance:r /grant:r '*S-1-5-11:F' '*S-1-5-32-544:F' | Out-Null
  }
  New-Item -ItemType Directory -Force "$root\read\sub" | Out-Null
  & icacls.exe "$root\read\sub" /grant '*S-1-5-32-545:(OI)(CI)M' | Out-Null
  $before = @{}; foreach ($d in 'read', 'write', 'deny') { $before[$d] = Sddl "$root\$d" }

  # Dry run: says what it would do, does nothing.
  $dry = Setup
  Check ($dry -match "would: create the local account $account") 'the dry run would create the account'
  Check ($dry -match "would: read $([regex]::Escape("$root\read"))") 'the dry run would set the read folder'
  Check (-not (Get-LocalUser -Name $account -ErrorAction SilentlyContinue)) 'the dry run made no account'
  Check ((Sddl "$root\read") -eq $before.read -and (Sddl "$root\deny") -eq $before.deny) 'the dry run changed no ACL'

  # Applied.
  $applied = Setup -Apply
  $user = Get-LocalUser -Name $account -ErrorAction SilentlyContinue
  Check ([bool] $user) 'the account exists'
  $admin = Get-LocalGroupMember -SID 'S-1-5-32-544' | Where-Object { $_.SID -eq $user.SID }
  Check (-not $admin) 'the account is no administrator'
  Check ((Get-Acl "$root\read").GetOwner([Security.Principal.SecurityIdentifier]).Value -eq 'S-1-5-32-544') 'Administrators own the read folder'
  Check ($applied -match 'do: read .*open\.txt: .*Deny 0xD0156') 'it printed the deny it set on a protected entry'
  Check ((Get-Acl "$root\read\open.txt").GetOwner([Security.Principal.SecurityIdentifier]).Value -eq 'S-1-5-32-544') 'Administrators own what the read folder holds'

  # Again: nothing to change.
  $again = Setup -Apply
  Check ($again -match 'nothing to change') 'a second run changes nothing'

  # As the account: what it may and may not do.
  $probe = @'
$ErrorActionPreference = 'Stop'
$r = @()
function T($name, [scriptblock] $act) { try { & $act | Out-Null; "$name=allowed" } catch { "$name=denied" } }
$r += T 'read-read' { Get-Content C:\ROOT\read\a.txt }
$r += T 'read-write' { Set-Content C:\ROOT\read\b.txt 'x' }
$r += T 'read-delete' { Remove-Item C:\ROOT\read\a.txt }
$r += T 'read-acl' { $a = Get-Acl C:\ROOT\read; $a.SetOwner([Security.Principal.NTAccount]"$env:USERNAME"); Set-Acl C:\ROOT\read $a }
$r += T 'read-open-write' { Add-Content C:\ROOT\read\open.txt 'x' }
$r += T 'read-sub-write' { Set-Content C:\ROOT\read\sub\c.txt 'x' }
$r += T 'deny-open-read' { Get-Content C:\ROOT\deny\open.txt }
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
    'read-open-write=denied', 'read-sub-write=denied', 'deny-open-read=denied', 'write-write=allowed', 'deny-list=denied', 'deny-read=denied') {
    Check ($seen -contains $want) "as the account: $want"
  }

  # Refused: a read folder under one the account owns; a deny folder in another user's profile.
  New-Item -ItemType Directory -Force "$root\owned\ro" | Out-Null
  & icacls.exe "$root\owned" /setowner "*$($user.SID.Value)" | Out-Null
  $res = try { & $setup -Account $account -Read "$root\owned\ro" 2>&1 | Out-String } catch { "$_" }
  Check ($res -match 'refused' -and $res -match 'owned\b.*owned by') 'a read folder under one the account owns is refused'
  $theirs = Join-Path $env:USERPROFILE "otw-$tag"
  New-Item -ItemType Directory -Force $theirs | Out-Null
  $res = try { & $setup -Account $account -Deny $theirs 2>&1 | Out-String } catch { "$_" }
  Check ($res -match "another user's profile") "a deny folder in another user's profile is refused"
  Remove-Item -Recurse -Force $theirs

  # Refused folders.
  $worker = Join-Path $env:LOCALAPPDATA "ottospace\worker\otw-$tag"
  $made = -not (Test-Path (Join-Path $env:LOCALAPPDATA 'ottospace'))
  New-Item -ItemType Directory -Force $worker | Out-Null
  New-Item -ItemType Junction -Path "$root\link" -Target "$root\write" | Out-Null
  New-Item -ItemType Directory -Force "$root\holds" | Out-Null
  New-Item -ItemType Junction -Path "$root\holds\win" -Target $env:SystemRoot | Out-Null
  foreach ($bad in 'C:\', $env:SystemRoot, (Split-Path $env:PUBLIC), $worker, (Join-Path $env:LOCALAPPDATA 'ottospace'),
    $env:USERPROFILE, "$root\link", "$root\holds", "$root\none") {
    $res = try { & $setup -Account $account -Read $bad 2>&1 | Out-String } catch { "$_" }
    Check ($res -match 'refused') "refused: $bad"
  }

  # Refused, each checked before anything changes: in a system folder; holding a hard link; one
  # folder in another; a write folder under a junction.
  $res = try { & $setup -Account $account -Write (Join-Path $env:SystemRoot 'Temp') 2>&1 | Out-String } catch { "$_" }
  Check ($res -match 'a system folder or in one') 'a write folder in Windows is refused'
  New-Item -ItemType Directory -Force "$root\hl" | Out-Null
  Set-Content "$root\hl\a.txt" 'a'
  New-Item -ItemType HardLink -Path "$root\hl\b.txt" -Target "$root\hl\a.txt" | Out-Null
  $was = Sddl "$root\hl"
  $res = try { & $setup -Account $account -Read "$root\hl" -Apply 2>&1 | Out-String } catch { "$_" }
  Check ($res -match 'a hard link' -and (Sddl "$root\hl") -eq $was) 'a folder holding a hard link is refused unchanged'
  New-Item -ItemType Directory -Force "$root\write\inner" | Out-Null
  $was = Sddl "$root\write\inner"
  $res = try { & $setup -Account $account -Write "$root\write" -Deny "$root\write\inner" -Apply 2>&1 | Out-String } catch { "$_" }
  Check ($res -match 'also named' -and (Sddl "$root\write\inner") -eq $was) 'a folder in another named is refused unchanged'
  New-Item -ItemType Junction -Path "$root\alias" -Target "$root\write" | Out-Null
  $res = try { & $setup -Account $account -Write "$root\alias\inner" 2>&1 | Out-String } catch { "$_" }
  Check ($res -match 'is a link or junction') 'a write folder under a junction is refused'

  # A junction out of a folder: refused, and what it points at keeps its ACL.
  New-Item -ItemType Directory -Force $out, "$root\via" | Out-Null
  Set-Content "$out\x.txt" 'outside'
  New-Item -ItemType Junction -Path "$root\via\out" -Target $out | Out-Null
  $was = @((Sddl $out), (Sddl "$out\x.txt"))
  $res = try { & $setup -Account $account -Write "$root\via" -Apply 2>&1 | Out-String } catch { "$_" }
  Check ($res -match 'refused' -and $res -match 'a link or junction') 'a folder holding a junction out is refused'
  Check ((Sddl $out) -eq $was[0] -and (Sddl "$out\x.txt") -eq $was[1]) 'what the junction points at is unchanged'

  # A subfolder this admin can't list: refused, not skipped; nothing changed.
  New-Item -ItemType Directory -Force "$root\shut\inner" | Out-Null
  & icacls.exe "$root\shut\inner" /deny '*S-1-5-32-544:(RD)' | Out-Null
  $was = Sddl "$root\shut"
  $res = try { & $setup -Account $account -Read "$root\shut" -Apply 2>&1 | Out-String } catch { "$_" }
  Check ($res -match 'refused' -and $res -match 'inner') 'a folder holding an unlistable subfolder is refused'
  Check ((Sddl "$root\shut") -eq $was) 'the unlistable one refused, its parent is unchanged'

  Remove-Item -Recurse -Force $(if ($made) { Join-Path $env:LOCALAPPDATA 'ottospace' } else { $worker })
} finally {
  # The links first, as links (never through them), so nothing below touches what they point at.
  foreach ($l in "$root\link", "$root\holds\win", "$root\via\out", "$root\alias") { if (Test-Path -LiteralPath $l) { [IO.Directory]::Delete($l) } }
  # The account, its profile if one was made, the folders.
  $u = Get-LocalUser -Name $account -ErrorAction SilentlyContinue
  if ($u) {
    Get-CimInstance Win32_UserProfile | Where-Object { $_.SID -eq $u.SID.Value } | Remove-CimInstance -ErrorAction SilentlyContinue
    Remove-LocalUser -Name $account
  }
  if (Test-Path $root) {
    & takeown.exe /F $root /R /D Y /A | Out-Null
    & icacls.exe $root /setowner "*S-1-5-32-544" /T /C /Q | Out-Null
    & icacls.exe $root /reset /T /C /Q | Out-Null
    Remove-Item -Recurse -Force $root
  }
  foreach ($d in $out, $plainRoot) { if (Test-Path $d) { Remove-Item -Recurse -Force $d } }
}
Check (-not (Get-LocalUser -Name $account -ErrorAction SilentlyContinue) -and -not (Test-Path $root) -and -not (Test-Path $out) -and -not (Test-Path $plainRoot)) 'cleaned up'
if ($failed.Count) { throw "$($failed.Count) failed: $($failed -join '; ')" }
Write-Output 'all passed'
