# build-aux.ps1 —— 除了壳（AgentSoul.exe）之外，本项目用 csc 编的**辅助 exe**
#
# 用法： powershell -NoProfile -ExecutionPolicy Bypass -File build\build-aux.ps1
#
# ★ 编译约束与 build.ps1 相同：/langversion:5，禁插值字符串 / ?. / nameof / 表达式体 / out var。

$ErrorActionPreference = "Stop"
$build = $PSScriptRoot
$csc = "C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
if (-not (Test-Path $csc)) { throw ("找不到 csc：" + $csc) }

function Build-One([string]$name, [string]$outName, [string[]]$refs, [string]$target = "exe", [string[]]$extraArgs = @()) {
    $src = Join-Path $build ($name + ".cs")
    if (-not (Test-Path $src)) { throw ("缺源码：" + $src) }
    $out = Join-Path $build $outName
    $args = @("/nologo", ("/target:" + $target), "/platform:x64", "/langversion:5", "/utf8output", ("/out:" + $out))
    foreach ($e in $extraArgs) { $args += $e }
    foreach ($r in $refs) { $args += ("/r:" + $r) }
    $args += $src
    & $csc $args
    if ($LASTEXITCODE -ne 0) { throw ("csc 失败：" + $name + " exit=" + $LASTEXITCODE) }
    $fi = Get-Item $out
    # Some Windows PowerShell hosts inherit a module path from PowerShell 7
    # that lacks Get-FileHash. The .NET stream path also works in that case.
    $digest = [System.Security.Cryptography.SHA256]::Create()
    try {
        $stream = [System.IO.File]::OpenRead($out)
        try { $hex = [System.BitConverter]::ToString($digest.ComputeHash($stream)).Replace("-", "") }
        finally { $stream.Dispose() }
    } finally { $digest.Dispose() }
    Write-Host ("  {0,-20} {1,10} B  sha256={2}" -f $outName, $fi.Length, $hex.Substring(0,16))
    return $out
}

Write-Output "编译辅助 exe（$(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')）"

# ── SecretStore.exe —— 唯一读 DPAPI 秘密的组件 ───────────────────────────
Build-One "SecretStore" "SecretStore.exe" @("System.dll") "exe" | Out-Null

# ── setup-stub.exe —— 图形/静默安装器的无载荷版本（/target:winexe 双击无黑框，附图标与 DPI manifest）──────
$setupExtra = @()
$ico = Join-Path (Join-Path $build "assets") "agentsoul.ico"
$manifest = Join-Path $build "AgentSoul.manifest"
if (Test-Path $ico) { $setupExtra += ("/win32icon:" + $ico) }
if (Test-Path $manifest) { $setupExtra += ("/win32manifest:" + $manifest) }

Build-One "Setup" "setup-stub.exe" @(
    "System.dll", "System.Drawing.dll", "System.Windows.Forms.dll",
    "System.IO.Compression.dll", "System.IO.Compression.FileSystem.dll"
) "winexe" $setupExtra | Out-Null

Write-Output ""
Write-Output "完成。"
Write-Output "  SecretStore.exe → 复制到安装根的 runtime\（make-dist 会做）"
Write-Output "  setup-stub.exe  → make-dist 会拼 MAGIC + zip 生成 AgentSoul-Setup-<ver>.exe"
