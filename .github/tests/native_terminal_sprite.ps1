# Check the shipped shell's actual taskbar artwork, separately from the WIC/registration probe.
# The built-in renderer draws a fake dock (no real windows or user profile). Supply one control
# sprite with Microsoft's original file directly, then compare the registered app's drawn sprite.
param([Parameter(Mandatory=$true)][string] $Exe)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Run on a disposable hosted runner.'
}
$pkg = @(Get-AppxPackage -Name Microsoft.WindowsTerminal | Where-Object PackageFamilyName -ceq 'Microsoft.WindowsTerminal_8wekyb3d8bbwe')
if (!$pkg.Count) { Write-Warning 'Terminal not registered here: native dock sprite comparison not verified.'; return }
if ($pkg.Count -ne 1) { throw 'Ambiguous Windows Terminal registration.' }
$term = $pkg[0]
$root = Join-Path $term.InstallLocation 'Images'
$base = 'Square44x44Logo'
$generic = Join-Path $root "$base.targetsize-256_altform-unplated.png"
if (!(Test-Path -LiteralPath $generic -PathType Leaf)) { throw 'Review the publisher control: expected the 256px unplated asset.' }
$lightForm = @(Get-ChildItem -LiteralPath $root -File -Filter "$base*.png" | Where-Object Name -match '[._]altform-lightunplated([._]|$)')
$light = $generic
if ($lightForm.Count) {
    $specific = @($lightForm | Where-Object { $_.Name -iin @("$base.targetsize-256_altform-lightunplated.png","$base.altform-lightunplated_targetsize-256.png") })
    if ($specific.Count -ne 1) { throw 'Review the independently selected light 256px control for this Terminal package.' }
    $light = $specific[0].FullName
}
Add-Type -AssemblyName System.Drawing
$binary = (Get-Item -LiteralPath $Exe).FullName
$tmp = Join-Path $env:RUNNER_TEMP ("terminal-dock-" + [guid]::NewGuid())
$oldHome = $env:SMOOTH_HOME
try {
    $null = New-Item -ItemType Directory -Path $tmp
    $env:SMOOTH_HOME = $tmp
    foreach ($theme in 'dark','light') {
        $out = Join-Path $tmp $theme
        $control = if ($theme -eq 'light') { $light } else { $generic }
        # A future standard-only recolour may legitimately defer to Shell on light surfaces.
        # Use the independent published asset only when it is an established light control.
        $known = (Get-FileHash -LiteralPath $control -Algorithm SHA256).Hash -ieq 'c4b38aa70967f629c51d9b567dd8ca4417bf44887ad3b51d877966fba2d21d97'
        if ($theme -eq 'light' -and !$lightForm.Count -and !$known) {
            Write-Warning 'New standard-only Terminal artwork: light sprite NOT VERIFIED until independently reviewed.'
            continue
        }
        $argv = @('--render','layers',$out,'apps','attention=cleared',"icon=$control")
        if ($theme -eq 'light') { $argv += 'light' }
        & $binary @argv | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "Dock renderer failed: $LASTEXITCODE" }
        $v = (Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $out 'layers.json') | ConvertFrom-Json).apps
        $target = @($v.sprites | Where-Object key -ceq 'Microsoft.WindowsTerminal_8wekyb3d8bbwe!App')
        $oracle = @($v.sprites | Where-Object key -ceq 'Notes')
        if ($target.Count -ne 1 -or $oracle.Count -ne 1) { throw 'Missing or ambiguous application artwork in the rendered dock.' }
        $a = [Drawing.Bitmap]::new((Join-Path $out $target[0].file))
        try {
            $b = [Drawing.Bitmap]::new((Join-Path $out $oracle[0].file))
            try {
                if ($a.Size -ne $b.Size) { throw 'Publisher and dock sprites differ in size.' }
                $visible = 0
                $opaque = 0
                for ($y=0; $y -lt $a.Height; $y++) {
                    for ($x=0; $x -lt $a.Width; $x++) {
                        $p = $a.GetPixel($x,$y)
                        if ($p.ToArgb() -ne $b.GetPixel($x,$y).ToArgb()) { throw "Wrong $theme Terminal dock pixel at ($x,$y)." }
                        if ($p.A -ne 0) { $visible++ }
                        if ($p.A -eq 255) { $opaque++ }
                    }
                }
                if (!$visible) { throw 'Both sprites were blank.' }
                if ($known) {
                    $area = $a.Width * $a.Height
                    $corners = @($a.GetPixel(0,0), $a.GetPixel(($a.Width-1),0), $a.GetPixel(0,($a.Height-1)), $a.GetPixel(($a.Width-1),($a.Height-1)))
                    if (@($corners | Where-Object A -gt 1).Count -or (($area-$visible)*20 -lt $area) -or $opaque*20 -lt $area) {
                        throw "Expected transparent corners, a clear margin and an opaque Terminal glyph on $theme, not a square tile."
                    }
                }
                Write-Host "Terminal $($term.Version) / ${theme}: full $($a.Width)x$($a.Height) application sprite equals the rendered publisher control ($visible visible pixels)."
            } finally { $b.Dispose() }
        } finally { $a.Dispose() }
    }
} finally {
    $env:SMOOTH_HOME = $oldHome
    if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Recurse -Force }
}
