<#
  publish-release.ps1 — 一条命令发 GitHub Release（优先 PAT REST 直连，无有效令牌或 401 时自动回退到本机 gh CLI）

  用法：
    .\tools\publish-release.ps1 -Tag v1.0.64-preview.1 -NotesFile .\notes.md -Title "AgentSoul v4 1.0.64" ^
      -Files @("dist\AgentSoul-Setup-1.0.64-preview.1.exe","dist\AgentSoul-1.0.64-preview.1-portable.zip")

  鉴权优先级（脚本内部绝不打印任何凭据，绝不调用 gh auth token）：
    1. 环境变量 GITHUB_TOKEN / GITHUB_TOKEN_FILE，或 %USERPROFILE%\.config\agent-soul\github-token（长度 ≥ 20）
    2. 无有效令牌或首次 REST 请求报 HTTP 401 时，自动回退到本机官方 gh CLI（需 gh auth status 退出码为 0）
#>
param(
  [Parameter(Mandatory=$true)][AllowEmptyString()][string]$Tag,
  [Parameter(Mandatory=$true)][AllowEmptyCollection()][string[]]$Files,
  [string]$NotesFile,
  [string]$Title,
  [string]$Repo = "cyanwell/dsh-agent-soul",
  # ★ 覆盖模式：先删同名旧附件（或 gh --clobber），再上传新的。默认 false（同名跳过），
  #   因为「重跑一次不该悄悄替换线上东西」——要替换得你明说。
  [switch]$Replace,
  [ValidateSet('preview','stable')][string]$Channel = 'preview',
  [switch]$PlanOnly
)

[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

# Validate and resolve every local input before any auth check or public API request.
if ([string]::IsNullOrWhiteSpace([string]$Tag)) { throw "Tag must not be empty or whitespace." }
if ($null -eq $Files -or $Files.Count -eq 0) { throw "At least one attachment file is required." }

$resolvedFiles = New-Object "System.Collections.Generic.List[string]"
foreach ($file in $Files) {
  if ([string]::IsNullOrWhiteSpace([string]$file)) { throw "Attachment path must not be empty." }
  if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw "Attachment file not found: $file" }
  $resolvedFile = Resolve-Path -LiteralPath $file -ErrorAction Stop
  $resolvedFiles.Add([string]$resolvedFile.ProviderPath)
}

$hasNotesFile = $PSBoundParameters.ContainsKey("NotesFile")
$resolvedNotesFile = $null
$notes = $null
if ($hasNotesFile) {
  if ([string]::IsNullOrWhiteSpace($NotesFile)) { throw "NotesFile must not be empty when specified." }
  if (-not (Test-Path -LiteralPath $NotesFile -PathType Leaf)) { throw "Notes file not found: $NotesFile" }
  $resolvedNotesFile = (Resolve-Path -LiteralPath $NotesFile -ErrorAction Stop).ProviderPath
  $notes = [System.IO.File]::ReadAllText($resolvedNotesFile, [System.Text.Encoding]::UTF8)
}

$hasTitle = $PSBoundParameters.ContainsKey("Title") -and -not [string]::IsNullOrWhiteSpace($Title)
$effectiveTitle = if ($hasTitle) { $Title } else { $Tag }
$escapedTag = [uri]::EscapeDataString([string]$Tag)

# Validate both the tag and the intended channel before reading credentials.
# Existing release metadata must also agree before editing or uploading.
$IsPreviewRelease = $Channel -eq 'preview'
$targetBranch = if ($IsPreviewRelease) { 'v4main' } else { 'ASstable' }
$semver = '^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|[a-z0-9-]*[a-z-][a-z0-9-]*)(?:\.(?:0|[1-9]\d*|[a-z0-9-]*[a-z-][a-z0-9-]*))*))?$'
if ($Tag -notmatch $semver) { throw 'Invalid SemVer release tag' }
if ($IsPreviewRelease -ne [bool]$Matches[4]) {
  throw 'Tag does not match the channel. Use vX.Y.Z-preview.1 for preview, or -Channel stable with vX.Y.Z for an approved stable release.'
}
$tagVersion = $Tag -replace '^v',''
foreach ($inputFile in $resolvedFiles) {
  $leaf = [IO.Path]::GetFileName($inputFile)
  if ($leaf -match '^(?:AgentSoul-Setup-|AgentSoul-|SHA256SUMS-)(\d+\.\d+\.\d+.*?)(?:-portable\.zip|-htmlpatch\.zip|\.exe|\.txt)$' -and $Matches[1] -cne $tagVersion) {
    throw 'A versioned attachment does not match the release tag'
  }
}
if ($PlanOnly) {
  [ordered]@{ tag=$Tag; channel=$Channel; target=$targetBranch; prerelease=$IsPreviewRelease; files=$resolvedFiles.Count; network=$false } | ConvertTo-Json -Compress
  return
}

function Get-GhHttpErrorDetails($ErrorRecord) {
  $exception = $ErrorRecord.Exception
  $response = $null
  while ($exception -and -not $response) {
    $responseProperty = $exception.PSObject.Properties["Response"]
    if ($responseProperty) { $response = $responseProperty.Value }
    $exception = $exception.InnerException
  }
  if (-not $response) { return @{ StatusCode = $null; Body = $null } }

  $statusCode = $null
  try { $statusCode = [int]$response.StatusCode } catch {}
  $body = ""
  $stream = $null
  $reader = $null
  try {
    $stream = $response.GetResponseStream()
    if ($null -ne $stream) {
      $reader = New-Object System.IO.StreamReader($stream, [System.Text.Encoding]::UTF8)
      $body = $reader.ReadToEnd()
    }
  } catch {
    $body = "<响应正文读取失败: $($_.Exception.Message)>"
  } finally {
    if ($null -ne $reader) { $reader.Dispose() }
    elseif ($null -ne $stream) { $stream.Dispose() }
    $response.Close()
  }
  return @{ StatusCode = $statusCode; Body = $body }
}

function Invoke-GhRestMethod {
  param(
    [string]$Method,
    [string]$Uri,
    [hashtable]$Headers,
    [object]$Body,
    [string]$ContentType,
    [string]$InFile,
    [int]$TimeoutSec,
    [switch]$Allow404,
    [switch]$Allow401
  )
  $irmArguments = @{ Method = $Method; Uri = $Uri; Headers = $Headers; ErrorAction = "Stop" }
  if ($PSBoundParameters.ContainsKey("Body")) { $irmArguments.Body = $Body }
  if ($PSBoundParameters.ContainsKey("ContentType")) { $irmArguments.ContentType = $ContentType }
  if ($PSBoundParameters.ContainsKey("InFile")) { $irmArguments.InFile = $InFile }
  if ($TimeoutSec -gt 0) { $irmArguments.TimeoutSec = $TimeoutSec }
  try {
    return Invoke-RestMethod @irmArguments
  } catch {
    $httpError = Get-GhHttpErrorDetails $_
    if ($httpError.StatusCode -eq 404 -and $Allow404) { return [pscustomobject]@{ __GhNotFound = $true } }
    if ($httpError.StatusCode -eq 401 -and $Allow401) { return [pscustomobject]@{ __GhUnauthorized = $true } }
    if ($null -ne $httpError.StatusCode) {
      throw ($Method + " " + $Uri + " -> HTTP " + $httpError.StatusCode + " " + $httpError.Body)
    }
    throw
  }
}

function Resolve-GhExecutable {
  $cmd = Get-Command gh -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($cmd -and -not [string]::IsNullOrWhiteSpace($cmd.Source) -and (Test-Path -LiteralPath $cmd.Source -PathType Leaf)) {
    return $cmd.Source
  }
  $fallback = "C:\Program Files\GitHub CLI\gh.exe"
  if (Test-Path -LiteralPath $fallback -PathType Leaf) {
    return $fallback
  }
  return $null
}

function Invoke-GhCli {
  param(
    [Parameter(Mandatory=$true)][string]$GhExe,
    [Parameter(Mandatory=$true)][string[]]$Arguments
  )
  $prevEap = $ErrorActionPreference
  $ErrorActionPreference = "Continue"
  try {
    $raw = & $GhExe @Arguments 2>&1
    $exitCode = $LASTEXITCODE
  } finally {
    $ErrorActionPreference = $prevEap
  }
  $stdoutLines = New-Object "System.Collections.Generic.List[string]"
  $stderrLines = New-Object "System.Collections.Generic.List[string]"
  foreach ($item in @($raw)) {
    if ($item -is [System.Management.Automation.ErrorRecord]) {
      $stderrLines.Add([string]$item.ToString())
    } elseif ($null -ne $item) {
      $stdoutLines.Add([string]$item)
    }
  }
  return [pscustomobject]@{
    ExitCode = $exitCode
    StdOut = ($stdoutLines -join "`n").Trim()
    StdErr = ($stderrLines -join "`n").Trim()
  }
}

# 0. 检查本地令牌（不打印内容）；无令牌或长度不足时不抛错，后续自动回退到 gh CLI
$token = $env:GITHUB_TOKEN
if ([string]::IsNullOrWhiteSpace($token)) {
  $tokenPath = if ($env:GITHUB_TOKEN_FILE) { $env:GITHUB_TOKEN_FILE } else { Join-Path $env:USERPROFILE ".config\agent-soul\github-token" }
  if (Test-Path -LiteralPath $tokenPath -PathType Leaf) {
    $token = [System.IO.File]::ReadAllText($tokenPath).Trim()
  }
}
$hasValidToken = (-not [string]::IsNullOrWhiteSpace($token)) -and ($token.Length -ge 20)

$useGhCli = $false
$headers = $null
$releaseLookup = $null

if ($hasValidToken) {
  $headers = @{
    Authorization = "token $token"
    "User-Agent" = "agent-soul-release"
    Accept = "application/vnd.github+json"
  }
  # 首次 REST 探测 Release；若令牌报 HTTP 401 则自动回退到 gh CLI
  $releaseLookup = Invoke-GhRestMethod -Method Get -Uri "https://api.github.com/repos/$Repo/releases/tags/$escapedTag" -Headers $headers -Allow404 -Allow401
  if ($releaseLookup -and $releaseLookup.PSObject.Properties["__GhUnauthorized"] -and $releaseLookup.__GhUnauthorized) {
    Write-Output "REST 令牌返回 HTTP 401，自动回退到本机 gh CLI…"
    $useGhCli = $true
  }
} else {
  $useGhCli = $true
}

if ($useGhCli) {
  $ghExe = Resolve-GhExecutable
  if ([string]::IsNullOrWhiteSpace($ghExe)) {
    throw "未配置有效 GITHUB_TOKEN（或令牌文件），且本机找不到 gh CLI（请安装 GitHub CLI 或设置 GITHUB_TOKEN）"
  }

  # 仅通过 gh auth status 校验登录状态（严禁调用 gh auth token 或打印任何凭据）
  $authRes = Invoke-GhCli -GhExe $ghExe -Arguments @("auth", "status")
  if ($authRes.ExitCode -ne 0) {
    throw ("gh auth status 校验失败（退出码 " + $authRes.ExitCode + "），请先运行 gh auth login 或配置 GITHUB_TOKEN")
  }
  Write-Output ("使用本机 gh CLI 发布（" + $ghExe + "）")

  # 1. 探测 Release 是否已存在
  $viewRes = Invoke-GhCli -GhExe $ghExe -Arguments @("release", "view", $Tag, "--repo", $Repo, "--json", "id,name,assets,isPrerelease,isDraft")
  $existing = @{}
  if ($viewRes.ExitCode -ne 0) {
    if ($viewRes.StdErr -match "release not found") {
      Write-Output "release 不存在，创建中…"
      $createArgs = New-Object "System.Collections.Generic.List[string]"
      foreach ($a in @("release", "create", $Tag, "--repo", $Repo, "--title", $effectiveTitle)) { $createArgs.Add($a) }
      $createArgs.Add("--target")
      $createArgs.Add($targetBranch)
      if ($IsPreviewRelease) {
        $createArgs.Add("--prerelease")
        $createArgs.Add("--latest=false")
      }
      if ($hasNotesFile) {
        $createArgs.Add("--notes-file")
        $createArgs.Add($resolvedNotesFile)
      } else {
        # 兼容 Windows PowerShell 5.1 参数传递（避免独立空字符串参数被吞）
        $createArgs.Add("--notes=")
      }
      $createRes = Invoke-GhCli -GhExe $ghExe -Arguments $createArgs.ToArray()
      if ($createRes.ExitCode -ne 0) {
        throw ("gh release create 失败（退出码 " + $createRes.ExitCode + "）: " + $createRes.StdErr)
      }
      Write-Output ("已创建 release: " + $effectiveTitle + " (tag " + $Tag + ")")
    } else {
      throw ("gh release view 失败（退出码 " + $viewRes.ExitCode + "）: " + $viewRes.StdErr)
    }
  } else {
    $ghRelease = $null
    if (-not [string]::IsNullOrWhiteSpace($viewRes.StdOut)) {
      $ghRelease = $viewRes.StdOut | ConvertFrom-Json
    }
    if (!$ghRelease -or $null -eq $ghRelease.isPrerelease -or $ghRelease.isDraft -or
        [bool]$ghRelease.isPrerelease -ne $IsPreviewRelease) { throw 'Existing GitHub release has a different channel or is a draft' }
    $relName = if ($ghRelease -and $ghRelease.name) { [string]$ghRelease.name } else { $Tag }
    $relId = if ($ghRelease -and $ghRelease.id) { [string]$ghRelease.id } else { "unknown" }
    Write-Output ("找到已存在的 release: " + $relName + " (id " + $relId + ")")

    if ($ghRelease -and $ghRelease.assets) {
      foreach ($a in @($ghRelease.assets)) {
        if ($a -and $a.name) { $existing[[string]$a.name] = $true }
      }
    }

    # 2. 已存在且传了 -NotesFile 或 -Title 时更新说明/标题
    if ($hasNotesFile -or $hasTitle) {
      $editArgs = New-Object "System.Collections.Generic.List[string]"
      foreach ($a in @("release", "edit", $Tag, "--repo", $Repo)) { $editArgs.Add($a) }
      if ($hasTitle) {
        $editArgs.Add("--title")
        $editArgs.Add($Title)
      }
      if ($hasNotesFile) {
        $editArgs.Add("--notes-file")
        $editArgs.Add($resolvedNotesFile)
      }
      $editRes = Invoke-GhCli -GhExe $ghExe -Arguments $editArgs.ToArray()
      if ($editRes.ExitCode -ne 0) {
        throw ("gh release edit 失败（退出码 " + $editRes.ExitCode + "）: " + $editRes.StdErr)
      }
      if ($hasNotesFile) { Write-Output ("已更新说明（" + $notes.Length + " 字符）") }
      if ($hasTitle) { Write-Output ("已更新标题：" + $Title) }
    }
  }

  # 3. 上传附件（同名默认跳过，传 -Replace 或不存在时 --clobber 上传）
  Write-Output ("  现有附件 " + $existing.Count + " 个: " + (($existing.Keys) -join ', '))
  foreach ($f in $resolvedFiles) {
    $name = Split-Path $f -Leaf
    if ($existing.ContainsKey($name) -and -not $Replace) {
      Write-Output ("已存在，跳过: " + $name + "（要覆盖请加 -Replace）")
      continue
    }
    if ($existing.ContainsKey($name) -and $Replace) {
      Write-Output ("  覆盖上传: " + $name + " (--clobber)")
    }
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $uploadRes = Invoke-GhCli -GhExe $ghExe -Arguments @("release", "upload", $Tag, $f, "--repo", $Repo, "--clobber")
    if ($uploadRes.ExitCode -ne 0) {
      throw ("gh release upload 失败 " + $name + "（退出码 " + $uploadRes.ExitCode + "）: " + $uploadRes.StdErr)
    }
    $existing[$name] = $true
    Write-Output ("上传成功 " + $name + "  " + [math]::Round($sw.Elapsed.TotalSeconds, 1) + "s")
  }

  Write-Output ("完成: https://github.com/$Repo/releases/tag/$Tag")
  exit 0
}

# ── 原有 PAT REST 直连路径 ────────────────────────────────────────────────────
# 1. 取 release（没有就建）
if ($releaseLookup -and $releaseLookup.PSObject.Properties["__GhNotFound"] -and $releaseLookup.__GhNotFound) {
  Write-Output "release 不存在，创建中…"
  $body = @{ tag_name = $Tag; name = $effectiveTitle; draft = $false; prerelease = $IsPreviewRelease; target_commitish = $targetBranch }
  if ($IsPreviewRelease) { $body.make_latest = 'false' }
  $payload = $body | ConvertTo-Json -Compress
  $release = Invoke-GhRestMethod -Method Post -Uri "https://api.github.com/repos/$Repo/releases" -Headers $headers -Body $payload -ContentType "application/json; charset=utf-8"
  Write-Output ("已创建 release id=" + $release.id)
} else {
  $release = $releaseLookup
  if (!$release -or $null -eq $release.prerelease -or $release.draft -or
      [bool]$release.prerelease -ne $IsPreviewRelease) { throw 'Existing GitHub release has a different channel or is a draft' }
  Write-Output ("找到已存在的 release: " + $release.name + " (id " + $release.id + ")")
}

# 2. 更新说明
if ($hasNotesFile) {
  $payload = @{ body = $notes } | ConvertTo-Json -Compress
  $null = Invoke-GhRestMethod -Method Patch -Uri ("https://api.github.com/repos/$Repo/releases/" + $release.id) -Headers $headers -Body $payload -ContentType "application/json; charset=utf-8"
  Write-Output ("已更新说明（" + $notes.Length + " 字符）")
}

# 3. 上传附件（同名跳过）
$existing = @{}
# Invoke-RestMethod 可能返回数组或单个对象；统一为数组后再遍历。
$assetsResponse = Invoke-GhRestMethod -Method Get -Uri ("https://api.github.com/repos/$Repo/releases/" + $release.id + "/assets") -Headers $headers
$assets = @($assetsResponse)
foreach ($a in $assets) { if ($a -and $a.name) { $existing[$a.name] = $true } }
Write-Output ("  现有附件 " + $existing.Count + " 个: " + (($existing.Keys) -join ', '))

foreach ($f in $resolvedFiles) {
  $name = Split-Path $f -Leaf
  if ($existing.ContainsKey($name)) {
    if (-not $Replace) {
      Write-Output ("已存在，跳过: " + $name + "（要覆盖请加 -Replace）")
      continue
    }
    # 覆盖：按名字找到旧附件 id，删掉再传
    $old = $assets | Where-Object { $_.name -eq $name } | Select-Object -First 1
    if ($old) {
      Write-Output ("  覆盖：先删旧附件 " + $name + " (" + $old.size + " B, id " + $old.id + ")")
      $null = Invoke-GhRestMethod -Method Delete -Uri ("https://api.github.com/repos/$Repo/releases/assets/" + $old.id) -Headers $headers
      $assets = @($assets | Where-Object { $_.id -ne $old.id })
      $null = $existing.Remove($name)
    }
  }
  $url = "https://uploads.github.com/repos/$Repo/releases/" + $release.id + "/assets?name=" + [uri]::EscapeDataString($name)
  $sw = [Diagnostics.Stopwatch]::StartNew()
  $filePath = $f
  $upload = Invoke-GhRestMethod -Method Post -Uri $url -Headers $headers -InFile $filePath -ContentType "application/octet-stream" -TimeoutSec 1800
  if (-not $upload -or [string]::IsNullOrWhiteSpace([string]$upload.name) -or $null -eq $upload.id) {
    throw ("上传失败 " + $name + "：响应缺少 name 或 id")
  }
  if ([string]$upload.name -ne $name) { throw ("上传失败 " + $name + "：响应 name 不匹配") }
  $existing[$name] = $true
  $assets += $upload
  Write-Output ("上传成功 " + $name + "  " + [math]::Round($sw.Elapsed.TotalSeconds,1) + "s")
}

Write-Output ("完成: https://github.com/$Repo/releases/tag/$Tag")
