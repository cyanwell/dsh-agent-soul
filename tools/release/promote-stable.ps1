param([Parameter(Mandatory=$true)][string]$SourceSha,[Parameter(Mandatory=$true)][string]$Version,[Parameter(Mandatory=$true)][string]$AcceptanceRecord,[Parameter(Mandatory=$true)][string]$Artifact,[Parameter(Mandatory=$true)][string]$AcceptanceSummary)
$ErrorActionPreference='Stop'
$gitCmd = Get-Command git -ErrorAction SilentlyContinue
$git = if ($gitCmd) { $gitCmd.Source } else {
  $candidates = @((Join-Path $env:LOCALAPPDATA 'Programs\Git\cmd\git.exe'), 'C:\Program Files\Git\cmd\git.exe', 'C:\Program Files (x86)\Git\cmd\git.exe')
  ($candidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1)
}
if (-not $git) { throw 'git executable not found in PATH or standard install directories' }
if($Version -notmatch '^v\d+\.\d+\.\d+$'){throw 'Stable version must match vMAJOR.MINOR.PATCH'}
if($SourceSha -notmatch '^[0-9a-f]{40}$'){throw 'Provide a full source commit SHA'}
$head=(& $git rev-parse 'v4main^{commit}').Trim(); if($head -ne $SourceSha){throw 'Source SHA must equal v4main HEAD'}
if((& $git status --porcelain)){throw 'Working tree must be clean'}
if((& $git tag --list $Version)){throw "Tag already exists: $Version"}
node tools/release/test-gate.mjs; if($LASTEXITCODE){throw 'Full test gate failed'}
node .githooks/privacy-guard.mjs --check-repo; if($LASTEXITCODE){throw 'Privacy guard failed'}
if(-not (Test-Path -LiteralPath $AcceptanceRecord)){throw 'Production acceptance record missing'}
$record=Get-Content -Raw -LiteralPath $AcceptanceRecord
if($record -match '(?i)(token\s*[:=]|password\s*[:=]|[A-Z]:\\Users\\[^\\]+\\|\b\d{17,19}\b)'){throw 'Acceptance record contains likely private data'}
$hash=(Get-FileHash -Algorithm SHA256 -LiteralPath $Artifact).Hash.ToLowerInvariant()
$manifest=[ordered]@{schema='agent-soul-promotion/1';repo='cyanwell/dsh-agent-soul';targetBranch='ASstable';channel='stable';version=$Version;sourceSha=$SourceSha;artifact=[IO.Path]::GetFileName($Artifact);artifactSha256=$hash;acceptanceSummary=$AcceptanceSummary;checks=@('test-gate:passed','privacy-guard:passed','production-acceptance:present')}
$manifest | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8 promotion-manifest.json
Write-Host 'Manifest written. Promote verified v4main SHA into same-repo ASstable branch and publish non-prerelease Stable Release after CI passes.'
