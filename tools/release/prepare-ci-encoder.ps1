# The public checkout has no ONNX assets. Pin the last published Windows
# runtime and unpack just the encoder, outside the source and payload tree.
[CmdletBinding()]
param(
  [Parameter(Mandatory=$true)][string]$Destination,
  [string]$Archive
)
$ErrorActionPreference = 'Stop'
$hash = 'c51067644063dbd6fd9a294883a719436fccc63e7279539fb04bab561663fed7'
$uri = 'https://github.com/cyanwell/dsh-agent-soul/releases/download/v4.6.2/AgentSoul-4.6.2-portable.zip'
$root = [IO.Path]::GetFullPath($Destination)
if (Test-Path -LiteralPath $root) { throw 'Expected a fresh encoder directory' }
if (!$Archive) {
  if (!$env:RUNNER_TEMP) { throw 'Provide the pinned release ZIP outside a CI runner' }
  $Archive = Join-Path $env:RUNNER_TEMP ('agent-soul-ci-' + [guid]::NewGuid().ToString('N') + '.zip')
  Invoke-WebRequest -Uri $uri -UseBasicParsing -OutFile $Archive -TimeoutSec 180
}
if ((Get-FileHash -LiteralPath $Archive -Algorithm SHA256).Hash -ne $hash) {
  throw 'Release archive did not match the pinned SHA-256'
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path -LiteralPath $Archive).Path)
$prefix = 'models/bge-small-zh/'
$boundary = $root + [IO.Path]::DirectorySeparatorChar
$count = 0
try {
  [void][IO.Directory]::CreateDirectory($root)
  foreach ($entry in $zip.Entries) {
    if (!$entry.FullName.StartsWith($prefix, [StringComparison]::Ordinal) -or !$entry.Name) { continue }
    $relative = $entry.FullName.Substring($prefix.Length)
    if ($relative -match '[:\\]' -or $relative.Split('/') -contains '..') { throw 'Invalid encoder member' }
    $target = [IO.Path]::GetFullPath([IO.Path]::Combine($root, $relative))
    if (!$target.StartsWith($boundary, [StringComparison]::OrdinalIgnoreCase)) { throw 'Invalid extraction path' }
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target))
    [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $target, $false)
    $count++
  }
} finally { $zip.Dispose() }
foreach ($name in @('onnx/model_quantized.onnx','tokenizer.json','node_modules/@huggingface/transformers/package.json','node_modules/onnxruntime-node/package.json')) {
  if (!(Test-Path -LiteralPath (Join-Path $root $name) -PathType Leaf)) { throw "Missing encoder dependency $name" }
}
Write-Output "Prepared $count verified BGE runtime files"
