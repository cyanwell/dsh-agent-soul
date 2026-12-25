$ErrorActionPreference='Stop'
$root=$PSScriptRoot
Set-Location -LiteralPath $root
$net=Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319'
$csc=Join-Path $net 'csc.exe'
if(!(Test-Path -LiteralPath $csc)){throw 'Install .NET Framework 4.8 on Windows x64'}
$common=@('/nologo','/optimize+','/platform:x64','/utf8output','/codepage:65001','/r:System.dll','/r:System.Core.dll',
    '/r:System.Web.Extensions.dll','/r:System.IO.Compression.dll','/r:System.IO.Compression.FileSystem.dll',
    '/r:System.Drawing.dll','/r:System.Windows.Forms.dll',"/r:$net\WPF\UIAutomationClient.dll",
    "/r:$net\WPF\UIAutomationTypes.dll","/r:$net\WPF\WindowsBase.dll")
$stage=@(Get-ChildItem -LiteralPath .\source\stage -File -Filter '*.cs'|Sort-Object Name|ForEach-Object {$_.FullName})
$inputFiles=@(Get-ChildItem -LiteralPath .\source\input -File -Filter '*.cs'|Sort-Object Name|ForEach-Object {$_.FullName})
& $csc @common /unsafe+ /target:winexe /main:DesktopCanvas.Program /out:app\CanvasStage.exe @stage
if($LASTEXITCODE){exit $LASTEXITCODE}
& $csc @common /unsafe+ /target:exe /main:DesktopCanvas.Preview /define:OFFLINE /out:app\CanvasPreview.exe @stage
if($LASTEXITCODE){exit $LASTEXITCODE}
& $csc @common /unsafe+ /target:winexe /main:DesktopCanvas.ComposerEntry /out:app\CanvasComposer.exe "/r:$net\WPF\System.Speech.dll" @stage @inputFiles
if($LASTEXITCODE){exit $LASTEXITCODE}
& $csc @common /target:winexe /out:DesktopCanvas.exe .\source\Start.cs
if($LASTEXITCODE){exit $LASTEXITCODE}
Write-Output 'Built launcher, stage, preview and composer.'
