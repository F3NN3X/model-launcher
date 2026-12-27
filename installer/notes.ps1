# Writes the notes of a release: the section of its version in CHANGELOG.md.
#   installer\notes.ps1 -Version X.Y.Z
param(
    [Parameter(Mandatory)] [string] $Version,
    [string] $Changelog = "$PSScriptRoot\..\CHANGELOG.md",
    [string] $Out = "$PSScriptRoot\..\target\notes.md"
)
$ErrorActionPreference = 'Stop'

$inside = $false
$notes = foreach ($line in Get-Content $Changelog -Encoding utf8) {
    if ($line.StartsWith('## ')) {
        if ($inside) { break }
        $inside = $line.StartsWith("## [$Version]")
    }
    # The addresses of the headings are at the end of the file.
    elseif ($inside -and $line -notmatch '^\[[^\]]+\]: ') { $line }
}
if (-not ($notes -match '^- ')) { throw "CHANGELOG.md has no section for $Version" }

New-Item -ItemType Directory -Force (Split-Path $Out) | Out-Null
$text = ($notes -join "`n").Trim() + "`n"
[IO.File]::WriteAllText((Join-Path (Resolve-Path (Split-Path $Out)).Path (Split-Path $Out -Leaf)), $text)
