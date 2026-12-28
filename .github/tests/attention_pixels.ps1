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
            if (([int]$p.R - [int]$p.G) -lt 18 -or ([int]$p.R - [int]$p.B) -lt 16) { continue }
            $count++
            if ($dx -lt -10) { $left++ }
            if ($dx -gt 10) { $right++ }
            $loY = [math]::Min($loY, $dy); $hiY = [math]::Max($hiY, $dy)
        }
    }
    $area = $scale*$scale
    return @{ area = $count/$area; l = $left/$area; r = $right/$area; height = $hiY-$loY }
}

try {
    $env:SMOOTH_HOME = Join-Path $work 'home'
    [void][IO.Directory]::CreateDirectory($env:SMOOTH_HOME)
    foreach ($theme in 'dark','light') {
        foreach ($scale in 1,1.25,1.5,2) {
            $s = $scale.ToString([Globalization.CultureInfo]::InvariantCulture)
            $path = Join-Path $work "$theme-$s"
            $arguments = @('--render','layers',$path,'tray-bar',"scale=$s")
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
                foreach ($key in 'Microsoft.Windows.Explorer','MSEdge') {
                    $control = Get-RedFrame $img $view $key $scale
                    if ($control.area -gt 6) { throw "Spurious marker for $key at ${theme}/${s}x: $($control.area) DIP^2" }
                }
                Write-Host ("{0}/{1}x: Notes marker {2:N0} DIP^2 outside artwork; two neighbors unchanged" -f $theme,$s,$mark.area)
            } finally { $img.Dispose() }
        }
    }
} finally {
    $env:SMOOTH_HOME = $oldHome
    [IO.Directory]::Delete($work, $true)
}
