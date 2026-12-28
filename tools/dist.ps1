# Collects what is needed to go on with the work on another computer into one folder.
# pwsh tools\dist.ps1 [-Out FOLDER]      by default `dist` beside the folder `openck`
param([string]$Out)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$root = Split-Path $repo -Parent
if (-not $Out) { $Out = Join-Path $root 'dist' }
$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)
$mark = Join-Path $Out '.openck-dist'
if ("$Out\".StartsWith("$repo\", 'OrdinalIgnoreCase') -or "$repo\".StartsWith("$Out\", 'OrdinalIgnoreCase')) { throw "Папка не может быть внутри openck или содержать её: $Out" }
# The copy is made equal to the source, so a folder of somebody else's is never touched.
if ((Test-Path $Out) -and (Get-ChildItem $Out -Force | Select-Object -First 1) -and -not (Test-Path $mark)) { throw "Папка занята, и создал её не этот скрипт: $Out" }
$samples = Join-Path $root 'ck-experiments'
$exes = 'openck-editor.exe', 'openck.exe' | ForEach-Object { Join-Path $repo "target\release\$_" }
foreach ($p in @($samples) + $exes) { if (-not (Test-Path $p)) { throw "Нет $p (программы собирает cargo build --release --workspace)" } }

function Copy-Tree([string]$From, [string]$To, [string[]]$Skip) {
    $a = @($From, $To, '/MIR', '/MT:8', '/R:1', '/W:1', '/NFL', '/NDL', '/NJH', '/NJS', '/NP')
    if ($Skip) { $a += '/XD'; $a += $Skip }
    robocopy @a | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "Не скопировалось: $From (robocopy $LASTEXITCODE)" }
}

New-Item -ItemType Directory -Force $Out | Out-Null
Set-Content $mark 'Made by tools/dist.ps1; the next run replaces everything here.'
Copy-Tree $repo (Join-Path $Out 'openck') @((Join-Path $repo 'target'))
Copy-Tree $samples (Join-Path $Out 'ck-experiments')
$bin = Join-Path $Out 'bin'
New-Item -ItemType Directory -Force $bin | Out-Null
Copy-Item $exes $bin -Force

Get-ChildItem $Out -Directory | ForEach-Object {
    $f = Get-ChildItem $_.FullName -Recurse -File -Force | Measure-Object Length -Sum
    '{0,-16} {1,6} файлов {2,8:N1} МБ' -f $_.Name, $f.Count, ($f.Sum / 1MB)
}
"Готово: $Out"
$global:LASTEXITCODE = 0
