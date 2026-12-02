<#
  publish-release.ps1 — 一条命令发 GitHub Release（PAT 直连，不走 gh）

  为什么不用 gh：
    · gh 要求 token 带 read:org scope，我们只需要 repo
    · 这台机器 github.com 的 POST（device flow 换 token）不通；api.github.com 与 uploads.github.com 通

  用法：
    .\tools\publish-release.ps1 -Tag 1.0.64 -NotesFile .\notes.md -Title "AgentSoul v4 1.0.64" ^
      -Files @("dist\AgentSoul-Setup-1.0.64.exe","dist\AgentSoul-1.0.64-portable.zip")

  令牌：支持环境变量 GITHUB_TOKEN / GITHUB_TOKEN_FILE，或 %USERPROFILE%\.config\agent-soul\github-token（只当前用户可读，脚本内部不打印内容）
#>
param(
  [Parameter(Mandatory=$true)][AllowEmptyString()][string]$Tag,
  [Parameter(Mandatory=$true)][AllowEmptyCollection()][string[]]$Files,
  [string]$NotesFile,
  [string]$Title,
  [string]$Repo = "cyanwell/dsh-agent-soul",
  # ★ 覆盖模式：先删同名旧附件，再上传新的。默认 false（同名跳过），
  #   因为「重跑一次不该悄悄替换线上东西」——要替换得你明说。
  [switch]$Replace
)

[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$token = $env:GITHUB_TOKEN
if ([string]::IsNullOrWhiteSpace($token)) {
  $tokenPath = if ($env:GITHUB_TOKEN_FILE) { $env:GITHUB_TOKEN_FILE } else { Join-Path $env:USERPROFILE ".config\agent-soul\github-token" }
  if (-not (Test-Path $tokenPath)) { throw "找不到令牌文件: $tokenPath（或设置 GITHUB_TOKEN / GITHUB_TOKEN_FILE）" }
  $token = [System.IO.File]::ReadAllText($tokenPath).Trim()
}
if ($token.Length -lt 20) { throw "令牌文件内容不像 token（长度 $($token.Length)）" }

$headers = @{
  Authorization = "token $token"
  "User-Agent" = "agent-soul-release"
  Accept = "application/vnd.github+json"
}

# Validate and resolve every local input before any public API request.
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
$notes = $null
if ($hasNotesFile) {
  if ([string]::IsNullOrWhiteSpace($NotesFile)) { throw "NotesFile must not be empty when specified." }
  if (-not (Test-Path -LiteralPath $NotesFile -PathType Leaf)) { throw "Notes file not found: $NotesFile" }
  $resolvedNotesFile = (Resolve-Path -LiteralPath $NotesFile -ErrorAction Stop).ProviderPath
  $notes = [System.IO.File]::ReadAllText($resolvedNotesFile, [System.Text.Encoding]::UTF8)
}

$escapedTag = [uri]::EscapeDataString([string]$Tag)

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
    [switch]$Allow404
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
    if ($null -ne $httpError.StatusCode) {
      throw ($Method + " " + $Uri + " -> HTTP " + $httpError.StatusCode + " " + $httpError.Body)
    }
    throw
  }
}

# 1. 取 release（没有就建）
$releaseLookup = Invoke-GhRestMethod -Method Get -Uri "https://api.github.com/repos/$Repo/releases/tags/$escapedTag" -Headers $headers -Allow404
if ($releaseLookup -and $releaseLookup.__GhNotFound) {
  Write-Output "release 不存在，创建中…"
  $payload = @{ tag_name = $Tag; name = $(if ($Title) { $Title } else { $Tag }); draft = $false; prerelease = $false } | ConvertTo-Json -Compress
  $release = Invoke-GhRestMethod -Method Post -Uri "https://api.github.com/repos/$Repo/releases" -Headers $headers -Body $payload -ContentType "application/json; charset=utf-8"
  Write-Output ("已创建 release id=" + $release.id)
} else {
  $release = $releaseLookup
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
