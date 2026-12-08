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
$text = @"
HeMiDock – third party notices

HeMiDock uses the components below. Their licenses are kept by their authors; the full texts are linked, and the
license of ManagedShell, on whose code parts of HeMiDock are based, is printed in full at the end of this file.

- ManagedShell – the notification area, the windows of apps and the app bar follow its code
  https://github.com/cairoshell/ManagedShell – Apache License 2.0 (notice and full text below)

Rust crates in HeMiDock.exe:

"@
foreach ($c in $crates) { $text += "- $($c.name) $($c.version) – $($c.license)`n  $($c.repository)`n" }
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
