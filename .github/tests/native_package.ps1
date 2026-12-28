# Read only the caller's registrations of known Microsoft products. Do not install or
# register anything, query other users, or enumerate the desktop's app/file inventory.
param([Parameter(Mandatory=$true)][string] $Harness)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This probe is reserved for a disposable GitHub-hosted runner.'
}
$exe = (Get-Item -LiteralPath $Harness).FullName
$test = 'apps::package_icon::review_tests::hosted_registered_package_matches_its_publisher_art'
$listed = @(& $exe --list --ignored)
if ($LASTEXITCODE -ne 0 -or "$($test): test" -notin $listed) { throw 'Missing registered-package pixel test.' }
# A different app's light variant does not prove that the Terminal tile works
# in light mode. Require both themes from the SAME registered Terminal, using
# its documented app-list logo and a fixed target size as the pixel oracle.
$terminal = @(Get-AppxPackage -Name Microsoft.WindowsTerminal | Where-Object { $_.PackageFamilyName -ceq 'Microsoft.WindowsTerminal_8wekyb3d8bbwe' })
if ($terminal.Count -eq 0) {
    $message = 'Registered Windows Terminal light/dark pair NOT VERIFIED: Windows Terminal is not registered for this disposable runner user.'
    Write-Warning $message
    Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY -Value $message
} else {
    if ($terminal.Count -ne 1) { throw 'Expected a single current-user Windows Terminal registration.' }
    $pkg = $terminal[0]
    $manifest = Get-AppxPackageManifest -Package $pkg.PackageFullName
    $visual = $manifest.SelectSingleNode("/*[local-name()='Package']/*[local-name()='Applications']/*[local-name()='Application' and @Id='App']/*[local-name()='VisualElements']")
    if (!$visual -or $visual.GetAttribute('Square44x44Logo').Replace('\','/') -ine 'Images/Square44x44Logo.png') {
        throw 'Terminal manifest changed: review the independent publisher-art oracle.'
    }
    $dir = Join-Path $pkg.InstallLocation 'Images'
    $prefix = 'Square44x44Logo'
    $plain = Join-Path $dir "$prefix.targetsize-32_altform-unplated.png"
    if (!(Test-Path -LiteralPath $plain -PathType Leaf)) { throw 'Terminal no longer ships the expected 32px unplated art: review the oracle.' }
    $lightFiles = @(Get-ChildItem -LiteralPath $dir -File -Filter "$prefix*.png" | Where-Object { $_.Name -match '[._]altform-lightunplated([._]|$)' })
    $light = $plain
    if ($lightFiles.Count -gt 0) {
        $exact = @($lightFiles | Where-Object { $_.Name -iin @("$prefix.targetsize-32_altform-lightunplated.png", "$prefix.altform-lightunplated_targetsize-32.png") })
        if ($exact.Count -ne 1) { throw 'New Terminal light-only layout: review the 32px oracle rather than guessing.' }
        $light = $exact[0].FullName
    }
    $env:SMOOTH_PROBE_APP = 'Microsoft.WindowsTerminal_8wekyb3d8bbwe!App'
    $env:SMOOTH_PROBE_SIZE = '32'
    foreach ($dark in $true, $false) {
        $theme = if ($dark) { 'dark' } else { 'light' }
        $env:SMOOTH_PROBE_DARK = $dark.ToString().ToLowerInvariant()
        $env:SMOOTH_PROBE_ART = if ($dark) { $plain } else { $light }
        $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $env:SMOOTH_PROBE_ART).Hash
        $leaf = [IO.Path]::GetFileName($env:SMOOTH_PROBE_ART)
        # A future publisher could replace this art with a white silhouette.
        # Unknown generic pixels are not evidence that BOTH themes should use them.
        if (!$dark -and $light -eq $plain -and $hash -ine 'fe0594fb68e2bb5d6bcd40e1e5f6548fc148b6a9de140de2db158fec649c868e') {
            $message = "Registered Windows Terminal $($pkg.Version) / light NOT VERIFIED: new generic 32px artwork (SHA256 $hash) needs independent review."
            Write-Warning $message
            Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY -Value $message
            continue
        }
        Write-Host "Windows Terminal $($pkg.Version) / $theme / 32px, $leaf (SHA256 $hash)"
        & $exe $test --ignored --exact --nocapture
        if ($LASTEXITCODE -ne 0) { throw "Registered Windows Terminal $($pkg.Version) / ${theme}: publisher artwork differs." }
        Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY -Value "Registered Windows Terminal $($pkg.Version) / $theme / 32px: dock pixels equal $leaf (SHA256 $hash)."
    }
}
$selected = @{}
foreach ($name in 'Microsoft.WindowsTerminal','Microsoft.WindowsCalculator','Microsoft.WindowsNotepad','Microsoft.Paint','Microsoft.WindowsStore','Microsoft.ScreenSketch','Microsoft.Windows.Photos','Microsoft.DesktopAppInstaller') {
    foreach ($pkg in @(Get-AppxPackage -Name $name)) {
        if ($pkg.Name -ne $name -or $pkg.PublisherId -ne '8wekyb3d8bbwe' -or !$pkg.InstallLocation) { continue }
        $manifest = Get-AppxPackageManifest -Package $pkg.PackageFullName
        foreach ($app in $manifest.SelectNodes("/*[local-name()='Package']/*[local-name()='Applications']/*[local-name()='Application']")) {
            $visual = $app.SelectSingleNode("*[local-name()='VisualElements']")
            if (!$visual) { continue }
            $logo = $visual.GetAttribute('Square44x44Logo')
            # Literal packaged PNGs only. Do not inspect PRI/localized resource tables.
            $relative = $logo.Replace('\','/')
            if (!$logo -or $relative -notmatch '^[a-zA-Z0-9. _/-]+\.png$' -or [IO.Path]::IsPathRooted($logo) -or ($relative -split '/') -contains '..') { continue }
            $asset = Join-Path $pkg.InstallLocation $logo
            $dir = Split-Path -Parent $asset
            $stem = [IO.Path]::GetFileNameWithoutExtension($asset)
            foreach ($variant in 'unplated','lightunplated') {
                if ($selected.ContainsKey($variant)) { continue }
                foreach ($px in 32,48,24,44,64,16,256) {
                    # Ask for exactly the size on disk, no reimplementation of production ranking.
                    $names = @("$stem.targetsize-${px}_altform-${variant}.png","$stem.altform-${variant}_targetsize-${px}.png")
                    $file = $names | ForEach-Object { Join-Path $dir $_ } | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
                    if (!$file) { continue }
                    $env:SMOOTH_PROBE_APP = $pkg.PackageFamilyName + '!' + $app.GetAttribute('Id')
                    $env:SMOOTH_PROBE_ART = $file
                    $env:SMOOTH_PROBE_SIZE = [string]$px
                    $env:SMOOTH_PROBE_DARK = if ($variant -eq 'unplated') { 'true' } else { 'false' }
                    & $exe $test --ignored --exact --nocapture
                    if ($LASTEXITCODE -ne 0) { throw "Installed package '$name': the $variant $($px)px artwork did not match." }
                    $message = "Checked $name / $variant / $($px)px: exact registered app, full publisher pixel equality on the dock path."
                    Write-Host $message
                    Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY -Value $message
                    $selected[$variant] = $true
                    break
                }
            }
            if ($selected.Count -eq 2) { return }
        }
    }
}
if ($selected.Count -eq 0) {
    $message = 'Registered-package probe NOT VERIFIED: no allowlisted Microsoft package with a readable exact-size unplated PNG was present; synthetic manifest tests remain mandatory.'
    Write-Warning $message
    Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY -Value $message
} else {
    Write-Host 'Only the listed publisher variant was available on this image.'
}
