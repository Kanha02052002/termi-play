# Gathers the licences of every library that is built into the Windows program.
param([Parameter(Mandatory)][string]$To)
$ErrorActionPreference = 'Stop'
$target = 'x86_64-pc-windows-gnu'
$all = cargo metadata --locked --format-version 1 --filter-platform $target | ConvertFrom-Json
if ($LASTEXITCODE) { throw 'cargo metadata failed' }
# Only what ends up in the program: no build tools and nothing for tests.
$nodes = @{}
foreach ($n in $all.resolve.nodes) { $nodes[$n.id] = $n }
$seen = @{}
$next = New-Object System.Collections.Stack
$next.Push($all.resolve.root)
while ($next.Count) {
    $id = $next.Pop()
    if ($seen[$id]) { continue }
    $seen[$id] = $true
    foreach ($d in $nodes[$id].deps) { if ($d.dep_kinds | Where-Object { -not $_.kind }) { $next.Push($d.pkg) } }
}
$out = New-Object System.Text.StringBuilder
[void]$out.AppendLine("TermiPlay contains the libraries below. Each one comes with the licence that follows its name.`n")
$count = 0
foreach ($p in $all.packages | Where-Object { $seen[$_.id] -and $_.id -ne $all.resolve.root } | Sort-Object name, version) {
    $count++
    [void]$out.AppendLine(('=' * 78) + "`n$($p.name) $($p.version)   $($p.license)`nBy $(if ($p.authors) { $p.authors -join ', ' } else { 'its authors' })`nSource: https://crates.io/crates/$($p.name)/$($p.version)`n")
    Get-ChildItem -LiteralPath (Split-Path $p.manifest_path) -File | Where-Object { $_.Name -match '^(licen[cs]e|copying|notice|unlicense)' } | Sort-Object Name | ForEach-Object {
        [void]$out.AppendLine("--- $($_.Name)`n" + [IO.File]::ReadAllText($_.FullName).Trim() + "`n")
    }
}
if ($count -lt 50) { throw "Only $count libraries were found." }
[IO.File]::WriteAllText($To, $out.ToString())
Write-Host "$count libraries"
