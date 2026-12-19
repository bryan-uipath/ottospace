<#
.SYNOPSIS
  Sets up the remote worker's dedicated Windows account (docs/ai/remote-workers/plan.md §5): a local,
  non-admin account that reaches only the folders granted to it.

.DESCRIPTION
  Run it yourself, elevated, from an admin account: never from the worker or a main. Dry run by
  default: it prints each change it would make; -Apply makes them. Run again, it changes nothing.

  -Create makes the account if it is missing (local, in Users, never in Administrators); its password
  is asked, or given as -Password. An account in Administrators, or not a local one, is refused.

  Each folder must exist; it is walked entry by entry, never through a link, and refused if it holds
  a link or anything unreadable. Read folders: this account may read; every write is denied (also
  delete, its permissions and owner), and Administrators own all it holds, so the account cannot
  give itself write. Write folders: it may change them (Modify). Deny folders (your own working
  trees, say): it reaches nothing in them. Below each folder, the account's own entries are removed,
  except a deny on any entry inheritance can't reach (protected, or with an allow of its own).
  Administrators own what a read or deny folder holds (SYSTEM may keep what it owns). Above a read
  or deny folder, nothing may let the account remove or replace it (an owner it is or is in, an
  allow of delete or permissions, a link): what does is listed and the folder refused. Nor may one
  be in another user's profile.
  Refused: a drive's root, Windows, Program Files, the Users folder, a profile's root, and any folder holding worker data (an `ottospace` folder under a profile's
  AppData\Local) or inside it.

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
$Users = 'S-1-5-32-545'
$verb = if ($Apply) { 'do' } else { 'would' }
$script:changes = 0

function Say($text) { Write-Output $text }
function Change($text, [scriptblock] $act) {
  $script:changes++
  Say "$verb`: $text"
  if ($Apply) { & $act }
}
function Refuse($text) { throw "refused: $text" }
function Icacls([string[]] $argv) {
  Say "  icacls $($argv -join ' ')"
  & icacls.exe @argv | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "icacls $($argv -join ' '): exit $LASTEXITCODE" }
}

$me = [Security.Principal.WindowsIdentity]::GetCurrent()
if (-not ([Security.Principal.WindowsPrincipal] $me).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
  Refuse 'run it elevated, from an admin account'
}

# The account.
$script:user = $null
$user = Get-LocalUser -Name $Account -ErrorAction SilentlyContinue
if (-not $user) {
  if (-not $Create) { Refuse "no local account $Account (add -Create)" }
  if ($Apply -and -not $Password) { $Password = Read-Host -AsSecureString "Password for $Account" }
  Change "create the local account $Account (not an administrator), in Users" {
    $script:user = New-LocalUser -Name $Account -Password $Password -AccountNeverExpires -PasswordNeverExpires `
      -Description 'ottospace remote worker (dedicated)'
    Add-LocalGroupMember -SID $Users -Member $Account -ErrorAction SilentlyContinue
  }
  $user = $script:user
}
if ($user) {
  if ($user.PrincipalSource -ne 'Local') { Refuse "$Account is not a local account ($($user.PrincipalSource))" }
  if ($user.SID.Value -eq $me.User.Value) { Refuse "run it from an admin account, not as $Account" }
  $isAdmin = Get-LocalGroupMember -SID $Admins | Where-Object { $_.SID -eq $user.SID }
  if ($isAdmin) { Refuse "$Account is in Administrators: remove it first (Remove-LocalGroupMember -SID $Admins -Member $Account)" }
  $sid = $user.SID.Value
} else {
  $sid = $null
}

# Folders that may never be granted, nor hold worker data.
$userProfiles = @(Get-CimInstance Win32_UserProfile | Where-Object { $_.LocalPath })
$profiles = $userProfiles | ForEach-Object { $_.LocalPath.TrimEnd('\') }
$never = @($env:SystemRoot, $env:ProgramFiles, ${env:ProgramFiles(x86)}, $env:ProgramData, (Split-Path $env:PUBLIC)) +
  $profiles | Where-Object { $_ } | ForEach-Object { $_.TrimEnd('\') }
$workerData = $profiles | ForEach-Object { Join-Path $_ 'AppData\Local\ottospace' }

function Inside([string] $folder, [string] $path) {
  $f = $folder.TrimEnd('\') + '\'
  return ($path.TrimEnd('\') + '\').StartsWith($f, [StringComparison]::OrdinalIgnoreCase)
}

function Folder([string] $path) {
  $item = Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
  if (-not $item -or -not $item.PSIsContainer) { Refuse "$path is not a folder" }
  if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { Refuse "$path is a link or junction" }
  $full = $item.FullName.TrimEnd('\')
  if ($full -notmatch '^[A-Za-z]:\\' -or $full -match '^[A-Za-z]:$') { Refuse "$full is a drive's root or a share" }
  foreach ($n in $never) { if ($full -ieq $n) { Refuse "$full is a system or profile folder" } }
  foreach ($d in $workerData) {
    if ((Inside $full $d) -or (Inside $d $full)) { Refuse "$full holds worker data or is in it ($d)" }
  }
  return $full
}

# Everything a folder holds, walked by hand, never through a link: a link, an entry outside the
# folder, or anything unreadable refuses the folder, so nothing is skipped and nothing changed.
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
      $items.Add($k)
      if ($k -is [IO.DirectoryInfo]) { $stack.Push($k) }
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
# come before an inherited deny). A write folder's such entries just stay closed to the account.
$onFolder = @{ read = @(@('Allow', $RX), @('Deny', $Writes)); write = @(, @('Allow', $Modify)); deny = @(, @('Deny', $Full)) }
$onEntry = @{ read = @(, @('Deny', $Writes)); write = @(); deny = @(, @('Deny', $Full)) }

function Flags([IO.FileSystemInfo] $i) {
  if ($i -is [IO.DirectoryInfo]) { 'ContainerInherit, ObjectInherit' } else { 'None' }
}
function Show($rules) { ($rules | ForEach-Object { "$($_[0]) 0x$('{0:X}' -f $_[1])" }) -join ', ' }

# The account's explicit entries on $i, as (kind, mask, inherits) text, to compare.
function Has($acl, [IO.FileSystemInfo] $i) {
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
  $who = New-Object Security.Principal.SecurityIdentifier $sid
  $acl = $i.GetAccessControl('Access')
  $acl.PurgeAccessRules($who)
  foreach ($r in $rules) {
    $acl.AddAccessRule((New-Object Security.AccessControl.FileSystemAccessRule $who, $r[1], (Flags $i), 'None', $r[0]))
  }
  $i.SetAccessControl($acl)
}

# Who the account is to an ACL: itself, the groups every logon of it holds, and its local groups.
$mine = @('S-1-1-0', 'S-1-2-0', 'S-1-2-1', 'S-1-5-2', 'S-1-5-4', 'S-1-5-11', 'S-1-5-14', 'S-1-5-15', 'S-1-5-113', $Users)
if ($sid) {
  $mine += $sid
  $mine += @(Get-CimInstance Win32_UserAccount -Filter "LocalAccount=True AND SID='$sid'" |
    Get-CimAssociatedInstance -Association Win32_GroupUser | ForEach-Object { $_.SID })
}
function Mine([string] $id) { $id -in $mine -or $id.StartsWith('S-1-5-64-') }

# DELETE, WRITE_DAC, WRITE_OWNER: what removes or replaces a folder; FILE_DELETE_CHILD: what removes
# any entry of a folder.
$Remove = 0x10000 -bor 0x40000 -bor 0x80000
$DeleteChild = 0x40

# What above a read or deny folder would let the account remove or replace it (rename C:\work away,
# make its own C:\work\docs): up to the volume's root, a link, an unreadable ACL, an owner it is
# (or is in), or an allow to it (or a group it is in) of $Remove, or on a parent $DeleteChild. Deny
# entries are not counted. And no other user's profile.
function Above([string] $full) {
  foreach ($u in $userProfiles) {
    if ((Inside $u.LocalPath $full) -and $u.SID -ne $sid) { Refuse "$full is in $($u.LocalPath), another user's profile" }
  }
  $bad = @()
  $dir = [IO.Directory]::GetParent($full)
  while ($dir) {
    $path = $dir.FullName
    if ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint) { $bad += "${path}: a link or junction" }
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
    $dir = $dir.Parent
  }
  if ($bad) { Refuse "$full`: these above it would let $Account remove or replace it; fix them first:`n  $($bad -join "`n  ")" }
}

$seen = @{}
foreach ($kind in 'read', 'write', 'deny') {
  $list = switch ($kind) { 'read' { $Read } 'write' { $Write } 'deny' { $Deny } }
  foreach ($p in $list) {
    $full = Folder $p
    if ($seen.ContainsKey($full.ToLowerInvariant())) { Refuse "$full is named twice" }
    $seen[$full.ToLowerInvariant()] = $kind
    if ($kind -ne 'write') { Above $full }
    $before = $script:changes
    foreach ($i in (Walk $full)) {
      $path = $i.FullName
      $acl = try { $i.GetAccessControl('Access, Owner') } catch { Refuse "$path`: $($_.Exception.Message)" }
      $rules = @(if ($path -eq $full) { $onFolder[$kind] } else {
        $open = $acl.AreAccessRulesProtected -or ($acl.GetAccessRules($true, $false, [Security.Principal.SecurityIdentifier]) |
          Where-Object { $_.AccessControlType -eq 'Allow' -and $_.IdentityReference.Value -ne $sid })
        if ($open) { $onEntry[$kind] } else { @() }
      })
      if ((Has $acl $i) -ne (Wants $rules $i)) {
        $what = if ($rules.Count) { Show $rules } else { 'none' }
        Change "$kind $path`: $Account's own entries: $what" { SetRules $i $rules }
      }
      # Whoever owns an entry may rewrite its DACL: Administrators own what a read folder holds, and
      # what a deny folder holds unless SYSTEM does.
      $owner = $acl.GetOwner([Security.Principal.SecurityIdentifier]).Value
      if (($kind -eq 'read' -and $owner -ne $Admins) -or ($kind -eq 'deny' -and $owner -notin $Admins, 'S-1-5-18')) {
        Change "$kind $path`: owner $owner -> Administrators" { Icacls @($path, '/setowner', "*$Admins", '/L', '/Q') }
      }
    }
    if ($script:changes -eq $before) { Say "ok: $kind $full" }
  }
}

if ($script:changes -eq 0) { Say 'nothing to change' }
elseif (-not $Apply) { Say "$($script:changes) change(s): run again with -Apply to make them" }
