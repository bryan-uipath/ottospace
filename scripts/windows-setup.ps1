<#
.SYNOPSIS
  Sets up the remote worker's dedicated Windows account (docs/ai/remote-workers/plan.md §5): a local,
  non-admin account that reaches only the folders granted to it.

.DESCRIPTION
  Run it yourself, elevated, from an admin account: never from the worker or a main. Dry run by
  default: it prints each change it would make; -Apply makes them. Run again, it changes nothing.
  Everything is checked before anything changes: one refusal, and nothing is changed.

  -Create makes the account if it is missing (local, in Users, never in Administrators); its password
  is asked, or given as -Password. An account in Administrators, or not a local one, is refused.

  Each folder must exist, with no link on its path from the drive's root, and none inside another
  named. Refused: a drive's root or a share; Windows, Program Files, ProgramData and anything in
  them; the Users folder; any other user's profile and anything in it; any folder holding worker
  data (an `ottospace` folder under a profile's AppData\Local) or inside it. Each is walked entry by
  entry, never through a link, and refused if it holds a link, a file with more than one name (a
  hard link: its ACL is also another path's), or anything unreadable.

  Read folders: this account may read; every write is denied (also delete, its permissions and
  owner), and Administrators own all it holds (SYSTEM may keep its own). Write folders: it may change
  them (Modify). Deny folders (your own working trees, say): it reaches nothing in them, and
  Administrators own what they hold (SYSTEM may keep its own). Below each folder the account's own
  entries are removed, except on an entry inheritance can't reach (protected, or with an allow of
  its own): there it gets the folder's (read: read, writes denied; deny: all denied). Above a read
  or deny folder nothing may let the account remove or replace it (an owner it is or is in, an allow
  of delete or permissions): what does is listed and the folder refused.

  Not changed: what this account reaches elsewhere as a member of Users (folders readable by all
  local users). Keep what it must not read in your profile or in a deny folder.

  The worker's home is the account's own %LOCALAPPDATA%\ottospace\worker: its profile is made at its
  first logon, and is its alone.

.EXAMPLE
  .\scripts\windows-setup.ps1 -Account otto-worker -Create -Read C:\work\docs -Write C:\work\app -Deny C:\code
  .\scripts\windows-setup.ps1 -Account otto-worker -Create -Read C:\work\docs -Write C:\work\app -Deny C:\code -Apply
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory)] [string] $Account,
  [switch] $Create,
  [securestring] $Password,
  [string[]] $Read = @(),
  [string[]] $Write = @(),
  [string[]] $Deny = @(),
  [switch] $Apply
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$Admins = 'S-1-5-32-544'
$System = 'S-1-5-18'
$Users = 'S-1-5-32-545'
$verb = if ($Apply) { 'do' } else { 'would' }

function Say($text) { Write-Output $text }
function Refuse($text) { throw "refused: $text" }
function Icacls([string[]] $argv) {
  Say "  icacls $($argv -join ' ')"
  & icacls.exe @argv | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "icacls $($argv -join ' '): exit $LASTEXITCODE" }
}
function Inside([string] $folder, [string] $path) {
  $f = $folder.TrimEnd('\') + '\'
  return ($path.TrimEnd('\') + '\').StartsWith($f, [StringComparison]::OrdinalIgnoreCase)
}

$me = [Security.Principal.WindowsIdentity]::GetCurrent()
if (-not ([Security.Principal.WindowsPrincipal] $me).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
  Refuse 'run it elevated, from an admin account'
}

# The account, as it is (made only once all is checked).
$user = Get-LocalUser -Name $Account -ErrorAction SilentlyContinue
$sid = $null
if ($user) {
  if ($user.PrincipalSource -ne 'Local') { Refuse "$Account is not a local account ($($user.PrincipalSource))" }
  if ($user.SID.Value -eq $me.User.Value) { Refuse "run it from an admin account, not as $Account" }
  $isAdmin = Get-LocalGroupMember -SID $Admins | Where-Object { $_.SID -eq $user.SID }
  if ($isAdmin) { Refuse "$Account is in Administrators: remove it first (Remove-LocalGroupMember -SID $Admins -Member $Account)" }
  $sid = $user.SID.Value
} elseif (-not $Create) {
  Refuse "no local account $Account (add -Create)"
}

# Folders never granted, nor what they hold; profiles; worker data.
$userProfiles = @(Get-CimInstance Win32_UserProfile | Where-Object { $_.LocalPath })
$system = @($env:SystemRoot, $env:ProgramFiles, ${env:ProgramFiles(x86)}, $env:ProgramData) | Where-Object { $_ }
$usersRoot = Split-Path $env:PUBLIC
$workerData = $userProfiles | ForEach-Object { Join-Path $_.LocalPath 'AppData\Local\ottospace' }

# Who the account is to an ACL: itself, the groups every logon of it holds, and its local groups.
$mine = @('S-1-1-0', 'S-1-2-0', 'S-1-2-1', 'S-1-5-2', 'S-1-5-3', 'S-1-5-4', 'S-1-5-11', 'S-1-5-14', 'S-1-5-15', 'S-1-5-113', $Users)
if ($sid) {
  $mine += $sid
  $mine += @(Get-CimInstance Win32_UserAccount -Filter "LocalAccount=True AND SID='$sid'" |
    Get-CimAssociatedInstance -Association Win32_GroupUser | ForEach-Object { $_.SID })
}
function Mine([string] $id) { $id -in $mine -or $id.StartsWith('S-1-5-64-') }

# A file's count of names (hard links), by its handle; -1 if unreadable.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
public static class OttospaceLinks {
  [StructLayout(LayoutKind.Sequential, Pack = 4)]
  struct Info { public uint Attr; public long Made, Read, Written; public uint Volume, SizeHigh, SizeLow, Links, IndexHigh, IndexLow; }
  [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
  static extern SafeFileHandle CreateFileW(string name, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);
  [DllImport("kernel32.dll", SetLastError = true)]
  static extern bool GetFileInformationByHandle(SafeFileHandle handle, out Info info);
  public static int Count(string path) {
    // FILE_READ_ATTRIBUTES, all sharing, OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT | BACKUP_SEMANTICS.
    using (var h = CreateFileW(@"\\?\" + path, 0x80, 7, IntPtr.Zero, 3, 0x00200000 | 0x02000000, IntPtr.Zero)) {
      Info info;
      if (h.IsInvalid || !GetFileInformationByHandle(h, out info)) return -1;
      return (int)info.Links;
    }
  }
}
'@

# A named folder, as its full path: there, a folder, no link from the drive's root, nowhere refused.
function Folder([string] $path) {
  $item = Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
  if (-not $item -or -not $item.PSIsContainer) { Refuse "$path is not a folder" }
  $full = $item.FullName.TrimEnd('\')
  if ($full -notmatch '^[A-Za-z]:\\' -or $full -match '^[A-Za-z]:$') { Refuse "$full is a drive's root or a share" }
  for ($d = $item; $d; $d = $d.Parent) {
    if ($d.Attributes -band [IO.FileAttributes]::ReparsePoint) { Refuse "$full`: $($d.FullName) is a link or junction" }
  }
  foreach ($n in $system) { if (Inside $n $full) { Refuse "$full is a system folder or in one ($n)" } }
  if ($full -ieq $usersRoot.TrimEnd('\')) { Refuse "$full is the Users folder" }
  foreach ($u in $userProfiles) {
    if ($full -ieq $u.LocalPath.TrimEnd('\')) { Refuse "$full is a profile's root" }
    if ((Inside $u.LocalPath $full) -and $u.SID -ne $sid) { Refuse "$full is in $($u.LocalPath), another user's profile" }
  }
  foreach ($d in $workerData) {
    if ((Inside $full $d) -or (Inside $d $full)) { Refuse "$full holds worker data or is in it ($d)" }
  }
  return $full
}

# DELETE, WRITE_DAC, WRITE_OWNER: what removes or replaces a folder; FILE_DELETE_CHILD: what removes
# any entry of a folder.
$Remove = 0x10000 -bor 0x40000 -bor 0x80000
$DeleteChild = 0x40

# What above a read or deny folder would let the account remove or replace it (rename C:\work away,
# make its own C:\work\docs): up to the drive's root, an unreadable ACL, an owner it is (or is in),
# or an allow to it (or a group it is in) of $Remove, or $DeleteChild. Deny entries are not counted.
function Above([string] $full) {
  $bad = @()
  for ($dir = [IO.Directory]::GetParent($full); $dir; $dir = $dir.Parent) {
    $path = $dir.FullName
    try {
      $acl = $dir.GetAccessControl('Access, Owner')
      $owner = $acl.GetOwner([Security.Principal.SecurityIdentifier]).Value
      if (Mine $owner) { $bad += "${path}: owned by $owner, which $Account is or is in" }
      foreach ($r in $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])) {
        $id = $r.IdentityReference.Value
        $rights = [int] $r.FileSystemRights
        # GENERIC_ALL, as on some roots' own entries, is all.
        if ($rights -band 0x10000000) { $rights = 0xF01FF }
        if ($r.AccessControlType -eq 'Allow' -and -not ($r.PropagationFlags -band [Security.AccessControl.PropagationFlags]::InheritOnly) -and
          (Mine $id) -and ($rights -band ($Remove -bor $DeleteChild))) {
          $bad += "${path}: lets $id remove or rewrite it, or what it holds (0x$('{0:X}' -f $rights))"
        }
      }
    } catch { $bad += "${path}: $($_.Exception.Message)" }
  }
  if ($bad) { Refuse "$full`: these above it would let $Account remove or replace it; fix them first:`n  $($bad -join "`n  ")" }
}

# Everything a folder holds, walked by hand, never through a link: a link, a hard-linked file, an
# entry outside the folder, or anything unreadable refuses the folder.
$MaxEntries = 200000
function Walk([string] $full) {
  $items = New-Object Collections.Generic.List[IO.FileSystemInfo]
  $bad = New-Object Collections.Generic.List[string]
  $stack = New-Object Collections.Generic.Stack[IO.DirectoryInfo]
  $top = New-Object IO.DirectoryInfo $full
  $items.Add($top); $stack.Push($top)
  while ($stack.Count -and $bad.Count -lt 20) {
    $dir = $stack.Pop()
    try { $kids = $dir.GetFileSystemInfos() } catch { $bad.Add("$($dir.FullName): $($_.Exception.Message)"); continue }
    foreach ($k in $kids) {
      if (-not (Inside $full $k.FullName) -or $k.FullName.Contains('\..\')) { $bad.Add("$($k.FullName): outside $full"); continue }
      if ($k.Attributes -band [IO.FileAttributes]::ReparsePoint) { $bad.Add("$($k.FullName): a link or junction"); continue }
      if ($k -is [IO.DirectoryInfo]) { $stack.Push($k) }
      else {
        $n = [OttospaceLinks]::Count($k.FullName)
        if ($n -ne 1) { $bad.Add("$($k.FullName): $(if ($n -lt 0) { 'unreadable' } else { "$n names (a hard link)" })"); continue }
      }
      $items.Add($k)
    }
    if ($items.Count -gt $MaxEntries) { $bad.Add("$full holds more than $MaxEntries entries"); break }
  }
  if ($bad.Count) { Refuse "$full`: remove or fix these first:`n  $($bad -join "`n  ")" }
  return $items
}

# Rights as masks, Synchronize left out (.NET adds it to allows, drops it from denies).
$RX = 0x200A9
$Modify = 0x301BF
$Full = 0xF01FF
# Write, append, attributes, delete, delete children, change permissions, take ownership.
$Writes = 0x2 -bor 0x4 -bor 0x10 -bor 0x40 -bor 0x100 -bor 0x10000 -bor 0x40000 -bor 0x80000
# The account's explicit entries each kind wants: on the folder (inherited by all it holds), and on
# an entry inheritance can't reach (its DACL protected, or an explicit allow of its own, which would
# come before an inherited deny). A write folder's such entries stay closed to the account.
$onFolder = @{ read = @(@('Allow', $RX), @('Deny', $Writes)); write = @(, @('Allow', $Modify)); deny = @(, @('Deny', $Full)) }
$onEntry = @{ read = @(@('Allow', $RX), @('Deny', $Writes)); write = @(); deny = @(, @('Deny', $Full)) }

function Flags([IO.FileSystemInfo] $i) {
  if ($i -is [IO.DirectoryInfo]) { 'ContainerInherit, ObjectInherit' } else { 'None' }
}
function Show($rules) { ($rules | ForEach-Object { "$($_[0]) 0x$('{0:X}' -f $_[1])" }) -join ', ' }

# The account's explicit entries on an ACL, as (kind, mask, inherits) text, to compare.
function Has($acl) {
  if (-not $sid) { return '' }
  ($acl.GetAccessRules($true, $false, [Security.Principal.SecurityIdentifier]) |
    Where-Object { $_.IdentityReference.Value -eq $sid } |
    ForEach-Object { "$($_.AccessControlType)|$([int] $_.FileSystemRights -band -bnot 0x100000)|$($_.InheritanceFlags)|$($_.PropagationFlags)" } |
    Sort-Object) -join ';'
}
function Wants($rules, [IO.FileSystemInfo] $i) {
  ($rules | ForEach-Object { "$($_[0])|$($_[1])|$(Flags $i)|None" } | Sort-Object) -join ';'
}

function SetRules([IO.FileSystemInfo] $i, $rules) {
  $who = New-Object Security.Principal.SecurityIdentifier $script:sid
  $acl = $i.GetAccessControl('Access')
  $acl.PurgeAccessRules($who)
  foreach ($r in $rules) {
    $acl.AddAccessRule((New-Object Security.AccessControl.FileSystemAccessRule $who, $r[1], (Flags $i), 'None', $r[0]))
  }
  $i.SetAccessControl($acl)
}

# Every folder checked, then every entry's change planned; nothing changes before all is.
$named = @()
foreach ($kind in 'read', 'write', 'deny') {
  $list = switch ($kind) { 'read' { $Read } 'write' { $Write } 'deny' { $Deny } }
  foreach ($p in $list) { $named += , @($kind, (Folder $p)) }
}
for ($x = 0; $x -lt $named.Count; $x++) {
  for ($y = 0; $y -lt $named.Count; $y++) {
    $a, $b = $named[$x][1], $named[$y][1]
    if ($x -ne $y -and (Inside $a $b)) {
      Refuse "$b is $(if ($a -ieq $b) { 'named twice' } else { "in $a, also named" }): name each folder once, none in another"
    }
  }
}
foreach ($n in $named) { if ($n[0] -ne 'write') { Above $n[1] } }

$plan = New-Object Collections.Generic.List[object]
foreach ($n in $named) {
  $kind, $full = $n
  foreach ($i in (Walk $full)) {
    $path = $i.FullName
    $acl = try { $i.GetAccessControl('Access, Owner') } catch { Refuse "$path`: $($_.Exception.Message)" }
    $rules = @(if ($path -eq $full) { $onFolder[$kind] } else {
      $open = $acl.AreAccessRulesProtected -or ($acl.GetAccessRules($true, $false, [Security.Principal.SecurityIdentifier]) |
        Where-Object { $_.AccessControlType -eq 'Allow' -and $_.IdentityReference.Value -ne $sid })
      if ($open) { $onEntry[$kind] } else { @() }
    })
    if ((Has $acl) -ne (Wants $rules $i)) {
      $what = if ($rules.Count) { Show $rules } else { 'none' }
      $plan.Add(@{ Text = "$kind $path`: $Account's own entries: $what"; Item = $i; Rules = $rules })
    }
    # Whoever owns an entry may rewrite its DACL: Administrators own what a read or deny folder
    # holds, unless SYSTEM does.
    $owner = $acl.GetOwner([Security.Principal.SecurityIdentifier]).Value
    if ($kind -ne 'write' -and $owner -notin $Admins, $System) {
      $plan.Add(@{ Text = "$kind $path`: owner $owner -> Administrators"; Item = $i; Owner = $true })
    }
  }
  $plan.Add(@{ Done = "$kind $full" })
}

# All checked: now the changes, each printed.
$changes = 0
if (-not $user) {
  $changes++
  Say "$verb`: create the local account $Account (not an administrator), in Users"
  if ($Apply) {
    if (-not $Password) { $Password = Read-Host -AsSecureString "Password for $Account" }
    $user = New-LocalUser -Name $Account -Password $Password -AccountNeverExpires -PasswordNeverExpires `
      -Description 'ottospace remote worker (dedicated)'
    if (-not (Get-LocalGroupMember -SID $Users | Where-Object { $_.SID -eq $user.SID })) {
      Add-LocalGroupMember -SID $Users -Member $user
    }
    $script:sid = $user.SID.Value
  }
}
$since = 0
foreach ($step in $plan) {
  if ($step.ContainsKey('Done')) {
    if ($since -eq 0) { Say "ok: $($step.Done)" }
    $since = 0
    continue
  }
  $changes++; $since++
  Say "$verb`: $($step.Text)"
  if (-not $Apply) { continue }
  if ($step.ContainsKey('Owner')) { Icacls @($step.Item.FullName, '/setowner', "*$Admins", '/L', '/Q') }
  else { SetRules $step.Item $step.Rules }
}

if ($changes -eq 0) { Say 'nothing to change' }
elseif (-not $Apply) { Say "$changes change(s): run again with -Apply to make them" }
