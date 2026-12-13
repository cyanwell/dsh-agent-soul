param([string]$Source='dev',[string]$Target='v4main')
$ErrorActionPreference='Stop'
$gitCmd = Get-Command git -ErrorAction SilentlyContinue
$git = if ($gitCmd) { $gitCmd.Source } else {
  $candidates = @((Join-Path $env:LOCALAPPDATA 'Programs\Git\cmd\git.exe'), 'C:\Program Files\Git\cmd\git.exe', 'C:\Program Files (x86)\Git\cmd\git.exe')
  ($candidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1)
}
if (-not $git) { throw 'git.exe unavailable' }
if((& $git status --porcelain)){throw 'Working tree must be clean'}
if($Source -ne 'dev' -or $Target -ne 'v4main'){throw 'Only dev to v4main synchronization is permitted'}
& $git fetch origin $Source $Target
if($LASTEXITCODE){throw 'Fetch failed'}
$base=& $git merge-base "origin/$Source" "origin/$Target"
if($LASTEXITCODE){throw 'Unable to determine merge base'}
& $git merge-tree $base "origin/$Target" "origin/$Source" | Out-Null
if($LASTEXITCODE){throw 'Merge conflict detected'}
$sha=(& $git rev-parse "origin/$Source").Trim()
$check=Invoke-RestMethod "https://api.github.com/repos/cyanwell/dsh-agent-soul/commits/$sha/check-runs" -Headers @{Accept='application/vnd.github+json'}
if($check.check_runs.Count -eq 0 -or @($check.check_runs | Where-Object {$_.conclusion -ne 'success'}).Count){throw 'Source CI is not green'}
& $git switch $Target; if($LASTEXITCODE){throw 'Switch failed'}
& $git pull --ff-only origin $Target; if($LASTEXITCODE){throw 'Target fast-forward failed'}
& $git merge --no-ff --no-commit "origin/$Source"; if($LASTEXITCODE){throw 'Controlled merge failed'}
Write-Host "Reviewed merge staged for commit: $sha. Push via reviewed PR."
