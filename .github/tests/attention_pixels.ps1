# Independent, offscreen regression of the shipped renderer. The built-in fake
# desktop has three Notes windows; only #61 requested attention. No shell hooks,
# lookups of user notifications, accounts, or captures of the screen are used.
param([Parameter(Mandatory=$true)][string] $Exe)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$binary = (Get-Item -LiteralPath $Exe).FullName
$work = Join-Path ([IO.Path]::GetTempPath()) ("smooth-attention-pixels-" + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($work)
$oldHome = $env:SMOOTH_HOME

# Flatten the actual PNG layers. Never use palette metadata, attention flags,
# asset names, or the declared dimensions of a highlight to infer the result.
function Get-Canvas($dir, $view, $scale, $dark) {
    $source = [Drawing.Bitmap]::new((Join-Path $dir $view.file))
    $canvas = [Drawing.Bitmap]::new($source.Width, $source.Height)
    $g = [Drawing.Graphics]::FromImage($canvas)
    try {
        $grey = if ($dark) { 32 } else { 235 }
        $g.Clear([Drawing.Color]::FromArgb($grey, $grey, $grey))
        $g.DrawImageUnscaled($source, 0, 0)
        foreach ($sprite in $view.sprites) {
            $img = [Drawing.Bitmap]::new((Join-Path $dir $sprite.file))
            try {
                $r = $sprite.at
                $dest = [Drawing.RectangleF]::new($r[0]*$scale, $r[1]*$scale, $r[2]*$scale, $r[3]*$scale)
                $g.DrawImage($img, $dest)
            } finally { $img.Dispose() }
        }
    } finally { $g.Dispose(); $source.Dispose() }
    return $canvas
}

# Sample only the area OUTSIDE the artwork, excluding the bottom running dot:
# even an orange app logo or the old 3.4-DIP yellow point cannot satisfy this.
function Get-RedFrame($img, $view, $key, $scale) {
    $art = @($view.sprites | Where-Object { $_.key -ceq $key })
    if ($art.Count -ne 1) { throw "Missing or duplicate artwork for $key" }
    $r = $art[0].at
    $cx = $r[0] + $r[2]/2
    $cy = $r[1] + $r[3]/2
    $count = 0; $left = 0; $right = 0; $loY = 1000; $hiY = -1000
    for ($y = [math]::Max(0, [math]::Floor(($cy-18)*$scale)); $y -lt [math]::Min($img.Height, ($cy+18)*$scale); $y++) {
        $dy = ($y+0.5)/$scale - $cy
        for ($x = [math]::Max(0, [math]::Floor(($cx-19)*$scale)); $x -lt [math]::Min($img.Width, ($cx+19)*$scale); $x++) {
            $dx = ($x+0.5)/$scale - $cx
            if (([math]::Abs($dx) -lt $r[2]/2+1 -and [math]::Abs($dy) -lt $r[3]/2+1) -or
                ($dy -gt 12 -and [math]::Abs($dx) -lt 11)) { continue }
            $p = $img.GetPixel([int]$x, [int]$y)
            $redness = [int]$p.R - [int]$p.G
            # A full amber button is not a red plate behind the original amber dot.
            if ($redness -lt 18 -or ([int]$p.R - [int]$p.B) -lt 16 -or [math]::Abs([int]$p.G - [int]$p.B) -gt 6 + $redness/3) { continue }
            $count++
            if ($dx -lt -10) { $left++ }
            if ($dx -gt 10) { $right++ }
            $loY = [math]::Min($loY, $dy); $hiY = [math]::Max($hiY, $dy)
        }
    }
    $area = $scale*$scale
    return @{ area = $count/$area; l = $left/$area; r = $right/$area; height = $hiY-$loY }
}

# Frozen v0.6.0's standard warning colors, sampled from the final composed
# image beneath the same app's artwork, not from the renderer's named palette.
function Get-AmberSamples($img,$cx,$cy,$scale,$theme) {
    $want = if ($theme -eq 'dark') { @(251,191,36) } else { @(180,83,9) }
    $n = 0
    foreach ($dx in -2,-1,0,1,2) {
        $p = $img.GetPixel([int][math]::Floor(($cx+$dx)*$scale),[int][math]::Floor($cy*$scale))
        if ([math]::Abs([int]$p.R-$want[0]) -le 20 -and [math]::Abs([int]$p.G-$want[1]) -le 20 -and [math]::Abs([int]$p.B-$want[2]) -le 20) { $n++ }
    }
    return $n
}
function Assert-RunningDot($img,$view,$scale,$theme,$alert) {
    $s = @($view.sprites | Where-Object { $_.key -ceq 'dot:Notes' })
    if ($s.Count -ne 1) { throw 'Missing ordinary running indicator for open Notes' }
    $r = $s[0].at; $cx = $r[0]+$r[2]/2; $cy = $r[1]+$r[3]/2
    $amber = Get-AmberSamples $img $cx $cy $scale $theme
    if ($alert -and $amber -lt 3) { throw "Original amber running dot not visible beneath red Notes at $theme/${scale}x ($amber/5)" }
    if (!$alert) {
        $atY = [int][math]::Floor($cy*$scale)
        $p = $img.GetPixel([int][math]::Floor($cx*$scale),$atY)
        $beside = $img.GetPixel([int][math]::Floor(($r[0]-3)*$scale),$atY)
        # After a visit and a return to another app, the ordinary running dot
        # remains visible but no amber/red alert remains.
        if ($amber -ne 0 -or [math]::Abs([int]$p.R-[int]$p.B) -gt 20 -or [math]::Abs([int]$p.G-[int]$beside.G) -lt 15) {
            throw "Clearing the alert did not restore the neutral running dot at $theme/${scale}x"
        }
    }
}

# Two distinguishable, opaque halves are a canary for layers that accidentally
# draw the red plate on top of the real artwork. Check both sides, not a logo name.
function Assert-Art($canvas,$cx,$cy,$scale,$where) {
    foreach ($side in -1,1) {
        $expected = if ($side -lt 0) { @(13,199,85) } else { @(17,177,238) }
        foreach ($dy in -3,0,3) {
            $p = $canvas.GetPixel([int][math]::Floor(($cx+$side*6)*$scale),[int][math]::Floor(($cy+$dy)*$scale))
            if ([math]::Abs([int]$p.R-$expected[0]) -gt 8 -or [math]::Abs([int]$p.G-$expected[1]) -gt 8 -or [math]::Abs([int]$p.B-$expected[2]) -gt 8) {
                throw "Original artwork was covered at $where"
            }
        }
    }
}
function Get-GridSides($canvas,$slot) {
    if (!$slot) { throw 'Missing synthetic overflow cell' }
    $cx = $slot.at[0] + $slot.at[2]/2; $cy = $slot.at[1] + 30
    $n = 0
    foreach ($side in -1,1) { foreach ($dx in 20,21,22) { foreach ($dy in -8..8) {
        $p = $canvas.GetPixel([int]($cx+$side*$dx),[int]($cy+$dy))
        if ([int]$p.R-[int]$p.G -ge 18 -and [int]$p.R-[int]$p.B -ge 16) { $n++ }
    } } }
    return $n
}

try {
    $env:SMOOTH_HOME = Join-Path $work 'home'
    [void][IO.Directory]::CreateDirectory($env:SMOOTH_HOME)
    $icon = Join-Path $work 'synthetic.png'
    $bmp = [Drawing.Bitmap]::new(32,32)
    $g = [Drawing.Graphics]::FromImage($bmp)
    $teal = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(17,177,238))
    try {
        $g.Clear([Drawing.Color]::FromArgb(13,199,85))
        $g.FillRectangle($teal,16,0,16,32)
        $bmp.Save($icon,[Drawing.Imaging.ImageFormat]::Png)
    } finally { $teal.Dispose(); $g.Dispose(); $bmp.Dispose() }
    foreach ($theme in 'dark','light') {
        foreach ($scale in 1,1.25,1.5,2) {
            $s = $scale.ToString([Globalization.CultureInfo]::InvariantCulture)
            $path = Join-Path $work "$theme-$s"
            $arguments = @('--render','layers',$path,'tray-bar',"scale=$s","icon=$icon")
            if ($theme -eq 'light') { $arguments += 'light' }
            # Windows GUI subsystem: pipe stdout so PowerShell waits for exit.
            & $binary @arguments | Out-Null
            if ($LASTEXITCODE -ne 0) { throw "Renderer failed ($LASTEXITCODE)" }
            $layers = Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $path 'layers.json') | ConvertFrom-Json
            $view = $layers.'tray-bar/apps'
            if (!$view) { throw 'Missing synthetic apps island' }
            $img = Get-Canvas $path $view $scale ($theme -eq 'dark')
            try {
                $mark = Get-RedFrame $img $view 'Notes' $scale
                if ($mark.area -lt 30 -or $mark.l -lt 4 -or $mark.r -lt 4 -or $mark.height -lt 18) {
                    throw "No discernible full-button marker at ${theme}/${s}x: $($mark|ConvertTo-Json -Compress)"
                }
                Assert-RunningDot $img $view $scale $theme $true
                $art = ($view.sprites | Where-Object { $_.key -ceq 'Notes' }).at
                Assert-Art $img ($art[0]+$art[2]/2) ($art[1]+$art[3]/2) $scale "strip $theme/$s"
                foreach ($key in 'Microsoft.Windows.Explorer','MSEdge') {
                    $control = Get-RedFrame $img $view $key $scale
                    if ($control.area -gt 6) { throw "Spurious marker for $key at ${theme}/${s}x: $($control.area) DIP^2" }
                }
                Write-Host ("{0}/{1}x: Notes marker {2:N0} DIP^2 outside artwork; two neighbors unchanged" -f $theme,$s,$mark.area)
            } finally { $img.Dispose() }
            $clearPath = Join-Path $work "$theme-$s-cleared"
            $clearArgs = @('--render','layers',$clearPath,'tray-bar',"scale=$s","icon=$icon",'attention=cleared')
            if ($theme -eq 'light') { $clearArgs += 'light' }
            & $binary @clearArgs | Out-Null
            if ($LASTEXITCODE -ne 0) { throw "Cleared renderer failed ($LASTEXITCODE)" }
            $cleared = (Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $clearPath 'layers.json') | ConvertFrom-Json).'tray-bar/apps'
            $unmarked = Get-Canvas $clearPath $cleared $scale ($theme -eq 'dark')
            try {
                if ((Get-RedFrame $unmarked $cleared 'Notes' $scale).area -gt 6) { throw "Visited Notes still has a red plate at $theme/${s}x" }
                Assert-RunningDot $unmarked $cleared $scale $theme $false
                Write-Host "$theme/${s}x: original amber dot coexists with the red button; after acknowledgement only the ordinary running dot remains"
            } finally { $unmarked.Dispose() }
        }
        # The same request moves into More on a narrow taskbar. Check the real
        # Chinese strip and overflow page images at 1x, including a neutral cell.
        $path = Join-Path $work "overflow-$theme"
        $arguments = @('--render','layers',$path,'apps:5','widget-apps:5','zh-CN',"icon=$icon")
        if ($theme -eq 'light') { $arguments += 'light' }
        & $binary @arguments | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "Overflow renderer failed ($LASTEXITCODE)" }
        $layers = Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $path 'layers.json') | ConvertFrom-Json
        $bar = $layers.'apps:5'; $grid = $layers.'widget-apps:5'
        $stripImg = Get-Canvas $path $bar 1 ($theme -eq 'dark')
        $gridImg = Get-Canvas $path $grid 1 ($theme -eq 'dark')
        try {
            if (@($bar.sprites | Where-Object { $_.key -ceq 'Notes' }).Count -ne 0) { throw 'Fixture did not overflow Notes' }
            $more = Get-RedFrame $stripImg $bar 'more:' 1
            if ($more.area -lt 30 -or $more.l -lt 4 -or $more.r -lt 4 -or $more.height -lt 18) { throw 'Hidden app did not visibly highlight the More button' }
            $notes = $grid.spots | Where-Object { $_.name -ceq 'Notes' }
            $edge = $grid.spots | Where-Object { $_.name -ceq 'Microsoft Edge' }
            if ((Get-GridSides $gridImg $notes) -lt 80 -or (Get-GridSides $gridImg $edge) -gt 6) { throw 'Expected red on the Notes cell only' }
            if ((Get-AmberSamples $gridImg ($notes.at[0]+$notes.at[2]/2) ($notes.at[1]+52.5) 1 $theme) -lt 2) { throw 'Overflow Notes lost its amber marker' }
            Assert-Art $gridImg ($notes.at[0]+$notes.at[2]/2) ($notes.at[1]+30) 1 "overflow $theme"
            Write-Host "$theme overflow: More and Notes clearly marked; adjacent cell unchanged; original logo preserved"
        } finally { $stripImg.Dispose(); $gridImg.Dispose() }
    }
} finally {
    $env:SMOOTH_HOME = $oldHome
    [IO.Directory]::Delete($work, $true)
}
