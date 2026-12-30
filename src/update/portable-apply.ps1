# The generated header binds the verified copy and installation root.
# Run as an ordinary user with Windows PowerShell 5.1 or newer.
$ErrorActionPreference = 'Stop'
function Write-UpdateLog([string]$Message) {
  try { Add-Content -LiteralPath $logPath -Value ("[" + (Get-Date).ToString('o') + "] " + $Message) -Encoding UTF8 } catch {}
}
function Get-InstallPath([string]$Relative) {
  $dest = [IO.Path]::GetFullPath([IO.Path]::Combine($installRoot,$Relative))
  if (-not $dest.StartsWith($prefix,[StringComparison]::OrdinalIgnoreCase)) { throw 'Unexpected install path' }
  $p = $dest
  while ($p -and $p.StartsWith($prefix,[StringComparison]::OrdinalIgnoreCase)) {
    if ((Test-Path -LiteralPath $p) -and ((Get-Item -LiteralPath $p -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
      throw 'Cannot replace a redirected folder or file'
    }
    $p = [IO.Path]::GetDirectoryName($p)
  }
  return $dest
}
function Test-UserFile([string]$Name) {
  return $Name -in @('data','workspace','config.json','config.local.json','SELF.md','token.txt','.env') -or
    $Name -like '*.sqlite*' -or $Name -like '*.db*' -or $Name -like '*.key' -or $Name -like '*.dpapi'
}
function Set-InstalledFile([string]$From,[string]$Relative) {
  $to = Get-InstallPath $Relative
  $parent = [IO.Path]::GetDirectoryName($to)
  [void][IO.Directory]::CreateDirectory($parent)
  $backup = $null
  if ([IO.Directory]::Exists($to)) { throw 'Folder occupies expected file location' }
  if ([IO.File]::Exists($to)) {
    $backup = Join-Path $stageDir ('previous-' + $changes.Count)
    [IO.File]::Replace($From,$to,$backup)
  } else { [IO.File]::Move($From,$to) }
  $changes.Add(@{Path=$to; Backup=$backup; Relative=$Relative})
}
function Set-VersionPointer([string]$Relative) {
  $tmp = Join-Path $stageDir ('pointer-' + $changes.Count)
  [IO.File]::WriteAllText($tmp,($version + [Environment]::NewLine),[Text.UTF8Encoding]::new($false))
  Set-InstalledFile $tmp $Relative
}
function Copy-SharedTree([string]$From,[string]$Relative) {
  foreach ($item in Get-ChildItem -LiteralPath $From -Force) {
    if (Test-UserFile $item.Name) { continue }
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Invalid archive entry' }
    $key = Join-Path $Relative $item.Name
    if ($item.PSIsContainer) { Copy-SharedTree $item.FullName $key }
    else { Set-InstalledFile $item.FullName $key }
  }
}

if ($version -notmatch '^\d+\.\d+\.\d+(?:-[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*)?$' -or
    $expectedHash -notmatch '^[a-f0-9]{64}$' -or -not [IO.Path]::IsPathRooted($installRoot)) { throw 'Invalid update manifest' }
$base = Get-Item -LiteralPath $installRoot -Force
if (-not $base.PSIsContainer -or ($base.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Invalid installation' }
$installRoot = $base.FullName.TrimEnd('\')
$prefix = $installRoot + '\'
if ($prefix -eq [IO.Path]::GetPathRoot($prefix)) { throw 'An installation cannot be a drive root' }
$appRootDir = Get-InstallPath 'app'
$targetAppVerDir = Get-InstallPath ('app\' + $version)
$curFile = Get-InstallPath 'app\current.txt'
$rootCur = Get-InstallPath 'current.txt'
$old = if ([IO.File]::Exists($curFile)) { [IO.File]::ReadAllText($curFile).Trim() } else { '' }
$hasRoot = [IO.File]::Exists($rootCur)
$oldRoot = if ($hasRoot) { [IO.File]::ReadAllText($rootCur).Trim() } else { '' }
if (Test-Path -LiteralPath $targetAppVerDir) { throw 'Target already exists. Preserve the installation for review.' }
Write-UpdateLog "Preparing portable update $version"
$deadline = (Get-Date).AddSeconds(30)
do {
  $alive = $false
  if ($corePid -gt 0 -and (Get-Process -Id $corePid -ErrorAction SilentlyContinue)) { $alive=$true }
  foreach ($process in Get-Process -Name @('AgentSoulNative','AgentSoul','agent-soul-kernel','always-on-engine') -ErrorAction SilentlyContinue) {
    if ($process.Path -and $process.Path.StartsWith($prefix,[StringComparison]::OrdinalIgnoreCase)) { $alive=$true }
  }
  if (-not $alive) { break }
  if ((Get-Date) -ge $deadline) { throw 'The original installation is still in use' }
  Start-Sleep -Milliseconds 400
} while ($true)

[void][IO.Directory]::CreateDirectory($appRootDir)
$stageName = '.preview-' + [Guid]::NewGuid().ToString('N') + '.new'
$stageDir = Get-InstallPath $stageName
$extract = Join-Path $stageDir 'unpacked'
$prepared = Join-Path $stageDir 'application'
$changes = [Collections.Generic.List[object]]::new()
$swapped = $false
$ownsStage = $false
$preserve = $false
$lock = [IO.FileStream]::new((Get-InstallPath 'app\.release.lock'),[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None,4096,[IO.FileOptions]::DeleteOnClose)
try {
  if ((Test-Path -LiteralPath $stageDir) -or (Test-Path -LiteralPath $targetAppVerDir)) { throw 'Concurrent installation' }
  [void][IO.Directory]::CreateDirectory($stageDir)
  $ownsStage = $true
  # Hold the file through verification and extraction so a later swap cannot
  # substitute the archive after the original process exits.
  $held=[IO.File]::Open($zipPath,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
  try {
    if ((Get-FileHash -InputStream $held -Algorithm SHA256).Hash -ine $expectedHash) { throw 'Archive changed since download' }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory($zipPath,$extract)
  } finally { $held.Dispose() }
  $entries = @(Get-ChildItem -LiteralPath $extract -Force)
  $payloadRoot = $extract
  if ($entries.Count -eq 1 -and $entries[0].PSIsContainer -and $entries[0].Name -notin @('app','src')) {
    $payloadRoot = $entries[0].FullName
  }
  $bundledApp = Join-Path $payloadRoot 'app'
  $bundle = Join-Path $bundledApp $version
  if ([IO.Directory]::Exists($bundle)) {
    [IO.Directory]::Move($bundle,$prepared)
  } elseif ([IO.Directory]::Exists((Join-Path $bundledApp 'src'))) {
    [IO.Directory]::Move($bundledApp,$prepared)
  } elseif ([IO.Directory]::Exists($bundledApp)) { throw 'Bundled version does not match the selected release' }
  else {
    [void][IO.Directory]::CreateDirectory($prepared)
    foreach ($item in Get-ChildItem -LiteralPath $payloadRoot -Force) {
      if ((Test-UserFile $item.Name) -or $item.Name -in @('AgentSoulNative.exe','AgentSoul.exe','AgentSoul.exe.config','plugins','assets')) { continue }
      Copy-Item -LiteralPath $item.FullName -Destination (Join-Path $prepared $item.Name) -Recurse
    }
  }
  foreach ($entry in @('src\core-entry.mjs','src\index.mjs')) {
    if (-not [IO.File]::Exists((Join-Path $prepared $entry))) { throw 'Incomplete portable payload' }
  }
  $package = Join-Path $prepared 'package.json'
  if ([IO.File]::Exists($package)) {
    $meta = [IO.File]::ReadAllText($package) | ConvertFrom-Json
    if ($meta.version -ne $version) { throw 'Manifest version does not match the selected release' }
  }
  foreach ($fileName in @('config.json','config.local.json')) {
    $existing = Get-InstallPath $fileName
    if ([IO.File]::Exists($existing)) {
      $safeCopy = Get-InstallPath ('data\backups\pre-update-' + $stageName + '\' + $fileName)
      [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($safeCopy))
      [IO.File]::Copy($existing,$safeCopy)
    }
  }
  $current = if ([IO.File]::Exists($curFile)) { [IO.File]::ReadAllText($curFile).Trim() } else { '' }
  if ($current -ne $old) { throw 'Active version changed' }
  [IO.Directory]::Move($prepared,$targetAppVerDir)
  $swapped = $true
  foreach ($exeName in @("AgentSoulNative.exe", "AgentSoul.exe", "AgentSoul.exe.config")) {
    $binary = Join-Path $payloadRoot $exeName
    if ([IO.File]::Exists($binary)) { Set-InstalledFile $binary $exeName }
  }
  foreach ($name in @("plugins", "assets", "gsv.cpp")) {
    $incoming = Join-Path $payloadRoot $name
    if ([IO.Directory]::Exists($incoming)) { Copy-SharedTree $incoming $name }
  }
  if ($hasRoot) {
    if ([IO.File]::ReadAllText($rootCur).Trim() -ne $oldRoot) { throw 'Root pointer changed' }
    Set-VersionPointer 'current.txt'
  }
  $current = if ([IO.File]::Exists($curFile)) { [IO.File]::ReadAllText($curFile).Trim() } else { '' }
  if ($current -ne $old) { throw 'Active version changed during copy' }
  Set-VersionPointer 'app\current.txt'
  if ([IO.File]::ReadAllText($curFile).Trim() -ne $version -or
      ($hasRoot -and [IO.File]::ReadAllText($rootCur).Trim() -ne $version) -or
      -not [IO.File]::Exists((Get-InstallPath ('app\' + $version + '\src\index.mjs')))) { throw 'Activation did not verify' }
  Write-UpdateLog "Verified $version"
} catch {
  $failure = $_
  for ($i=$changes.Count-1; $i -ge 0; $i--) {
    $entry=$changes[$i]
    try {
      if ((Get-InstallPath $entry.Relative) -ne $entry.Path) { throw 'Changed destination' }
      $discard=Join-Path $stageDir ('uninstalled-' + $i)
      if ($entry.Backup) { [IO.File]::Replace($entry.Backup,$entry.Path,$discard) }
      else { [IO.File]::Move($entry.Path,$discard) }
    } catch { $preserve=$true }
  }
  if ($swapped -and -not $preserve) {
    try {
      if ((Get-InstallPath ('app\' + $version)) -ne $targetAppVerDir -or (Get-InstallPath ($stageName + '\application')) -ne $prepared) {
        throw 'Changed staging directory'
      }
      [IO.Directory]::Move($targetAppVerDir,$prepared)
    } catch { $preserve=$true }
  }
  if ($preserve) { Write-UpdateLog "Rollback needs review. Saved backup under $stageDir" }
  Write-UpdateLog ('Update failed. ' + $failure.Exception.Message)
  throw $failure
} finally {
  try {
    if ($ownsStage -and -not $preserve -and $stageName -match '^\.preview-[a-f0-9]{32}\.new$' -and
        (Get-InstallPath $stageName) -eq $stageDir -and [IO.Path]::GetDirectoryName($stageDir) -eq $installRoot) {
      $point = Get-ChildItem -LiteralPath $stageDir -Recurse -Force -Attributes ReparsePoint | Select-Object -First 1
      if ($null -eq $point) { Remove-Item -LiteralPath $stageDir -Recurse -Force }
    }
  } catch { Write-UpdateLog 'Temporary directory retained' }
  $lock.Dispose()
}
$desktopExe = Get-InstallPath 'AgentSoulNative.exe'
if ([IO.File]::Exists($desktopExe)) {
  # Only the interactive desktop client is relaunched.
  Start-Process -FilePath $desktopExe -WorkingDirectory $installRoot -WindowStyle Normal
}
Write-UpdateLog 'Portable update complete'
