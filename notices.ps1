# Writes assets\ThirdPartyNotices.txt (shown by "Licenses" in About): the crates in the exe from `cargo metadata`, without
# build and test dependencies and without proc macros, which run only while compiling. Run it after a change of dependencies.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$meta = cargo metadata --format-version 1 --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
$packages = @{}; foreach ($p in $meta.packages) { $packages[$p.id] = $p }
$nodes = @{}; foreach ($n in $meta.resolve.nodes) { $nodes[$n.id] = $n }
$macro = { param($p) @($p.targets | Where-Object { $_.kind -contains 'proc-macro' }).Count -gt 0 }
$seen = @{}; $todo = New-Object System.Collections.Stack
foreach ($id in $meta.workspace_members) { $todo.Push($id) }
while ($todo.Count) {
    $id = $todo.Pop()
    foreach ($d in $nodes[$id].deps) {
        $normal = @($d.dep_kinds | Where-Object { $null -eq $_.kind }).Count -gt 0
        if ($normal -and -not $seen.ContainsKey($d.pkg) -and -not (& $macro $packages[$d.pkg])) { $seen[$d.pkg] = $true; $todo.Push($d.pkg) }
    }
}
$crates = $seen.Keys | Where-Object { $meta.workspace_members -notcontains $_ } | ForEach-Object { $packages[$_] } | Sort-Object name
$line = '=' * 114

# the copyright notice of a crate: from its license files; a line without a name gets the authors (no e-mails), and
# without any, "the <crate> developers"
function Get-Copyright($c) {
    $dir = Split-Path $c.manifest_path
    $files = Get-ChildItem $dir -File | Where-Object { $_.Name -match '(?i)^(licen[cs]e|copying)' }
    $lines = foreach ($f in $files) {
        Get-Content $f.FullName -Encoding utf8 | Where-Object { $_ -match '^\s*Copyright\s*(\(c\)|©|\d)' -and $_ -notmatch '\[yyyy\]' } | ForEach-Object { $_.Trim() }
    }
    $who = (@($c.authors | ForEach-Object { ($_ -replace '<[^>]*>', '').Trim() }) | Where-Object { $_ }) -join ' and '
    if (-not $who) { $who = "the $($c.name) developers" }
    $first = @($lines | Select-Object -Unique) | Select-Object -First 1
    if (-not $first) { return "Copyright (c) $who" }
    if ($first -match '(\d|\(c\)|©)\s*\.?$') { return "$first $who" }
    $first
}
# MIT is chosen wherever a crate offers it; the others are printed with their own license file
$mitCrates = @($crates | Where-Object { $_.license -match '\bMIT\b' })
$ownCrates = @($crates | Where-Object { $_.license -notmatch '\bMIT\b' })

$text = @"
HeMiDock – third party notices

HeMiDock uses the components below. Their licenses are kept by their authors. The Rust crates are used under the MIT
license (the one offered for crates licensed "MIT OR Apache-2.0" or "Unlicense OR MIT"), the others under their own
license; their copyright notices and the license texts follow the list. The license of ManagedShell, on whose code
parts of HeMiDock are based, is printed in full at the end of this file.

- ManagedShell – the notification area, the windows of apps and the app bar follow its code
  https://github.com/cairoshell/ManagedShell – Apache License 2.0 (notice and full text below)

Rust crates in HeMiDock.exe:

"@
foreach ($c in $crates) { $text += "- $($c.name) $($c.version) – $($c.license)`n  $($c.repository)`n" }
$text += @"


$line
Rust crates – copyright notices
$line


"@
foreach ($c in $crates) { $text += "$($c.name): $(Get-Copyright $c)`n" }
if ($mitCrates.Count) {
    $text += @"

$line
MIT License (all crates above$(if ($ownCrates.Count) { ' except ' + (($ownCrates | ForEach-Object { $_.name }) -join ', ') }))
$line

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the Software without restriction, including without limitation the
rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit
persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the
Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE
WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

"@
}
foreach ($c in $ownCrates) {
    $file = Get-ChildItem (Split-Path $c.manifest_path) -File | Where-Object { $_.Name -match '(?i)^(licen[cs]e|copying)' } | Select-Object -First 1
    if (-not $file) { throw "$($c.name): no license file to print" }
    $text += @"

$line
$($c.license) License ($($c.name))
$line

"@
    $text += (Get-Content $file.FullName -Raw -Encoding utf8).Trim() + "`n"
}
$text += @"

$line
ManagedShell – NOTICE
$line

HeMiDock includes code based on ManagedShell
https://github.com/cairoshell/ManagedShell
Copyright (c) the ManagedShell contributors
Licensed under the Apache License, Version 2.0 (full text below).

The Rust version of HeMiDock (2026-12) carries over the behaviour of the parts the .NET version took from ManagedShell
(ManagedShell.Interop, ManagedShell.Common, ManagedShell.WindowsTray, ManagedShell.WindowsTasks, ManagedShell.UWPInterop,
ExplorerHelper and AppBarManager), written again in Rust: the notification area, the windows of apps and the app bar.

$line
ManagedShell – LICENSE (Apache License 2.0)
$line

"@
$text += (Get-Content assets\ManagedShell-LICENSE.txt -Raw -Encoding utf8)
[IO.File]::WriteAllText("$PSScriptRoot\assets\ThirdPartyNotices.txt", $text.Replace("`r`n", "`n"), (New-Object Text.UTF8Encoding $false))
"$($crates.Count) crates written to assets\ThirdPartyNotices.txt"
