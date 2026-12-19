<#
.SYNOPSIS
  Sets up the remote worker's dedicated Windows account (docs/ai/remote-workers/plan.md §5): a local,
  non-admin account that reaches only the folders granted to it.

.DESCRIPTION
  Run it yourself, elevated, from an admin account: never from the worker or a main. Dry run by
  default: it prints each change it would make; -Apply makes them. Run again, it changes nothing.

  -Create makes the account if it is missing (local, in Users, never in Administrators); its password
  is asked, or given as -Password. An account in Administrators, or not a local one, is refused.

  Each folder must exist and neither be nor hold a link. Read folders: this account may read; every write is denied
  (also delete, its permissions and owner), and Administrators own all it holds, so the account
  cannot give itself write (the owners of a deny folder's files are left as they are). Write folders: it may change them (Modify). Deny folders (your own
  working trees, say): it reaches nothing in them. The account's own explicit entries under each
  folder are removed first. Refused: a drive's root, Windows, Program Files, the Users folder, a
  profile's root, and any folder holding worker data (an `ottospace` folder under a profile's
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
$profiles = Get-CimInstance Win32_UserProfile | ForEach-Object { $_.LocalPath.TrimEnd('\') }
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
  if ($full -match '^[A-Za-z]:$' -or $full.StartsWith('\\')) { Refuse "$full is a drive's root or a share" }
  foreach ($n in $never) { if ($full -ieq $n) { Refuse "$full is a system or profile folder" } }
  foreach ($d in $workerData) {
    if ((Inside $full $d) -or (Inside $d $full)) { Refuse "$full holds worker data or is in it ($d)" }
  }
  # icacls /T would carry its changes through a link to wherever it points.
  $link = Get-ChildItem -LiteralPath $full -Recurse -Force -Attributes ReparsePoint -ErrorAction SilentlyContinue |
    Select-Object -First 1
  if ($link) { Refuse "$full holds a link or junction ($($link.FullName)): remove it first" }
  return $full
}

# What each kind sets on the folder itself, inherited by all it holds: (kind, rights, inheritance).
$want = @{
  read  = @(@('Allow', 'ReadAndExecute'), @('Deny', 'Write, Delete, DeleteSubdirectoriesAndFiles, ChangePermissions, TakeOwnership'))
  write = @(@('Allow', 'Modify'))
  deny  = @(@('Deny', 'FullControl'))
}
# The same as icacls sets it, one call each.
$grants = @{
  read  = @(@('/grant:r', '*{0}:(OI)(CI)RX'), @('/deny', '*{0}:(OI)(CI)(W,DE,DC,WDAC,WO)'))
  write = @(, @('/grant:r', '*{0}:(OI)(CI)M'))
  deny  = @(, @('/deny', '*{0}:(OI)(CI)F'))
}

function Explicit([string] $path, [string] $sid) {
  if (-not $sid) { return @() }
  (Get-Acl -LiteralPath $path).Access | Where-Object {
    $id = try { $_.IdentityReference.Translate([Security.Principal.SecurityIdentifier]).Value } catch { $null }
    -not $_.IsInherited -and $id -eq $sid
  } | ForEach-Object {
    $ok = $_.InheritanceFlags -eq 'ContainerInherit, ObjectInherit' -and $_.PropagationFlags -eq 'None'
    "$($_.AccessControlType)|$($_.FileSystemRights)|$ok"
  } | Sort-Object
}

function Expected([string] $kind) {
  $want[$kind] | ForEach-Object {
    $rights = [Security.AccessControl.FileSystemRights] $_[1]
    if ($_[0] -eq 'Allow') { $rights = $rights -bor [Security.AccessControl.FileSystemRights]::Synchronize }
    "$($_[0])|$rights|True"
  } | Sort-Object
}

$seen = @{}
foreach ($kind in 'read', 'write', 'deny') {
  $list = switch ($kind) { 'read' { $Read } 'write' { $Write } 'deny' { $Deny } }
  foreach ($p in $list) {
    $full = Folder $p
    if ($seen.ContainsKey($full.ToLowerInvariant())) { Refuse "$full is named twice" }
    $seen[$full.ToLowerInvariant()] = $kind
    $owner = (Get-Acl -LiteralPath $full).GetOwner([Security.Principal.SecurityIdentifier]).Value
    # A read folder's owner could rewrite its DACL: Administrators own it. Not a deny folder's
    # (your own files keep theirs).
    $needOwner = $kind -eq 'read' -and $owner -ne $Admins
    $done = $sid -and -not $needOwner -and ((Explicit $full $sid) -join ';') -eq ((Expected $kind) -join ';')
    if ($done) { Say "ok: $kind $full"; continue }
    Change "$kind $full for $Account" {
      Icacls @($full, '/remove', "*$sid", '/T', '/C', '/Q')
      if ($kind -eq 'read') { Icacls @($full, '/setowner', "*$Admins", '/T', '/C', '/Q') }
      foreach ($g in $grants[$kind]) { Icacls @($full, $g[0], ($g[1] -f $sid)) }
    }
    if (-not $Apply) {
      Say "  icacls $full /remove *<$Account> /T /C /Q"
      if ($kind -eq 'read') { Say "  icacls $full /setowner *$Admins /T /C /Q" }
      foreach ($g in $grants[$kind]) { Say "  icacls $full $($g[0]) $($g[1] -f "<$Account>")" }
    }
  }
}

if ($script:changes -eq 0) { Say 'nothing to change' }
elseif (-not $Apply) { Say "$($script:changes) change(s): run again with -Apply to make them" }
