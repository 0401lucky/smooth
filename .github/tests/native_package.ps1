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
