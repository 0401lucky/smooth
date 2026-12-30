# Run only on the fork's empty, disposable GitHub-hosted Windows desktop. No
# mock feed, updater patch, real user settings, global clicks or real accounts.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3.0
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_SERVER_URL -ne 'https://github.com' -or $env:GITHUB_REPOSITORY -ne '0401lucky/smooth' -or
    $env:GITHUB_EVENT_NAME -ne 'workflow_dispatch' -or $env:GITHUB_REF -ne 'refs/heads/main' -or
    $env:RUNNER_OS -ne 'Windows' -or $env:RUNNER_ARCH -ne 'X64' -or $env:GH_TOKEN -or $env:GITHUB_TOKEN) {
    throw 'Requires a fresh public-fork hosted Windows desktop without credentials in this step'
}
$root = Join-Path $env:RUNNER_TEMP 'published-smooth-upgrade'
$fixture = Get-Content -LiteralPath "$root/fixture.json" -Raw | ConvertFrom-Json
$old = Join-Path $root ("Smooth-v" + $fixture.old + '.exe')
if ((Get-FileHash $old).Hash -ne $fixture.old_sha) { throw 'The verified source changed' }

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class SmoothWindows {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr h, out uint id);
    [DllImport("user32.dll")]
    static extern bool IsWindowVisible(IntPtr h);
    public static uint Owner(IntPtr h) { uint p; GetWindowThreadProcessId(h, out p); return p; }
    public static IntPtr Host(string home) { return FindWindowEx(IntPtr.Zero, IntPtr.Zero, "SmoothShellHost", home); }
    public static bool HasHost() { return Host(null) != IntPtr.Zero; }
    public static bool ExplorerVisible() {
        var h = FindWindowEx(IntPtr.Zero, IntPtr.Zero, "Shell_TrayWnd", null);
        return h != IntPtr.Zero && IsWindowVisible(h);
    }
    public static IntPtr[] For(uint pid) {
        var ws = new List<IntPtr>();
        IntPtr h = IntPtr.Zero;
        while ((h = FindWindowEx(IntPtr.Zero, h, "SmoothShell", null)) != IntPtr.Zero) {
            if (Owner(h) == pid) ws.Add(h);
        }
        return ws.ToArray();
    }
}
'@
$reg = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Smooth'
if ([SmoothWindows]::HasHost() -or !( [SmoothWindows]::ExplorerVisible() ) -or (Test-Path -LiteralPath $reg) -or
    (Get-Process -Name smooth -ErrorAction SilentlyContinue)) { throw 'Desktop/install registry is not clean' }

function Wait-For([scriptblock]$Condition, [string]$What, [int]$Seconds=25) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        $value = & $Condition
        if ($value) { return $value }
        Start-Sleep -Milliseconds 175
    } while ($clock.Elapsed.TotalSeconds -lt $Seconds)
    throw "Timed out: $What"
}
function Host-Process([string]$Path) {
    $hwnd = [SmoothWindows]::Host($env:SMOOTH_HOME)
    if ($hwnd -eq [IntPtr]::Zero) { return }
    $proc = Get-Process -Id ([SmoothWindows]::Owner($hwnd)) -ErrorAction SilentlyContinue
    if ($proc -and $proc.Path -eq $Path) { return $proc }
}
function Button([int]$OwnerId, [string[]]$Labels) {
    foreach ($hwnd in [SmoothWindows]::For($OwnerId)) {
        try {
            $screen = [Windows.Automation.AutomationElement]::FromHandle($hwnd)
            $controls = $screen.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
            foreach ($c in $controls) {
                if ($c.Current.IsOffscreen) { continue }
                $n = $c.Current.Name
                # About is also the name of a group; select only the invokable control.
                foreach ($label in $Labels) {
                    if ($n -ne $label -and !$n.StartsWith($label + ', ', [StringComparison]::Ordinal)) { continue }
                    $pattern = $null
                    if ($c.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
                        return $pattern
                    }
                }
            }
        } catch [Windows.Automation.ElementNotAvailableException] { continue }
    }
}
function Click-Button([int]$OwnerId, [string[]]$Labels, [int]$Seconds=25) {
    $button = Wait-For { Button $OwnerId $Labels } ($Labels -join ' or ') $Seconds
    $button.Invoke()
}
function Run-Case([bool]$Installed) {
    $mode = if ($Installed) { 'installed' } else { 'portable' }
    $dir = Join-Path $root $mode
    $env:SMOOTH_TEST='1'
    $env:SMOOTH_HOME="$dir\state"
    $env:LOCALAPPDATA="$dir\local"
    $env:APPDATA="$dir\roaming"
    $env:CLAUDE_CONFIG_DIR="$dir\empty"
    $programs="$env:APPDATA\Microsoft\Windows\Start Menu\Programs"
    foreach ($p in @($dir,$env:SMOOTH_HOME,$env:LOCALAPPDATA,$env:APPDATA,$programs,$env:CLAUDE_CONFIG_DIR)) {
        [void][IO.Directory]::CreateDirectory($p)
    }
    $portable = "$dir\smooth.exe"
    Copy-Item -LiteralPath $old -Destination $portable
    $cfg=Join-Path $env:SMOOTH_HOME 'config.toml'
    $todo=Join-Path $env:SMOOTH_HOME 'todos.json'
    [IO.File]::WriteAllText($cfg, @'
[general]
language = "en"
updates = false
welcomed = true
replace_taskbar = false
win_key = false
alt_tab = false
media_keys = false
clips_key = false
search_key = false
week_starts_monday = false
[bar]
reserve_space = false
[home]
notifications = false
[alerts]
in_pill = false
codes = false
shots = false
[feeds]
clipboard = false
[ai]
t3 = false
codex = false
claude = false
claude_code = false
'@)
    # Both records remain relevant on the current runner date, including if this workflow is run months later.
    $fixtureDay = (Get-Date).Date.AddDays(7)
    $fixtureEvent = ([DateTimeOffset]($fixtureDay.AddHours(12))).ToUnixTimeSeconds()
    $todoSeed = ConvertTo-Json -Compress -Depth 4 -InputObject @(
        @{text='Upgrade fixture only';done=$false;day=@{y=$fixtureDay.Year;m=$fixtureDay.Month;d=$fixtureDay.Day}})
    [IO.File]::WriteAllText($todo, $todoSeed)
    # These v0.6.4 stores can survive the swap without being rewritten.
    # Include only synthetic data; search text is not part of the ranking format.
    $keep=@{}
    if ([version]$fixture.old -ge [version]'0.6.4') {
        $eventSeed = ConvertTo-Json -Compress -InputObject @(@{title='Upgrade fixture event';start=$fixtureEvent})
        $files=@{'app-picks-v1.json'='{"picks":{"42":{"times":3,"last":1767225600}}}';
                 'events.json'=$eventSeed}
        foreach ($name in $files.Keys) {
            $path=Join-Path $env:SMOOTH_HOME $name
            [IO.File]::WriteAllText($path,$files[$name])
            $keep[$path]=(Get-FileHash -LiteralPath $path).Hash
        }
    }
    # For v0.6.3+ exercise the installed app in Simplified Chinese (as on the user's
    # desktop), and the portable copy in English. Older published controls stay testable.
    $chinese = $Installed -and ([version]$fixture.old -ge [version]'0.6.3')
    $labels = if ($chinese) { $fixture.zh } else { $fixture.en }
    if ($chinese) {
        [IO.File]::WriteAllText($cfg, ([IO.File]::ReadAllText($cfg)).Replace('language = "en"', 'language = "zh-CN"'))
    }
    $stateHash=(Get-FileHash $cfg).Hash
    $exe = if ($Installed) { "$env:LOCALAPPDATA\Programs\Smooth\smooth.exe" } else { $portable }
    try {
        if ($Installed) {
            $install = Start-Process -FilePath $portable -ArgumentList '--install' -PassThru
            if (!$install.WaitForExit(18000) -or $install.ExitCode -ne 0) { throw 'Old release installer did not exit successfully' }
        } else {
            [void](Start-Process -FilePath $exe -ArgumentList '--try' -PassThru)
        }
        $before = Wait-For { Host-Process $exe } 'frozen old executable at expected path'
        [void]$before.Handle  # Retain this process identity/exit status across the replacement.
        if ((Get-FileHash $exe).Hash -ne $fixture.old_sha) { throw 'Old running image path did not hold the public binary' }
        if ($Installed) {
            $registration = Get-ItemProperty -LiteralPath $reg
            $link = (New-Object -ComObject WScript.Shell).CreateShortcut("$programs\Smooth.lnk")
            if ($registration.DisplayVersion -ne $fixture.old -or $registration.DisplayIcon -ne $exe -or $link.TargetPath -ne $exe) {
                throw 'Wrong installed app or Start shortcut before updating'
            }
        }
        # A second normal launch opens Settings in the existing process. UIA is
        # restricted to its own HWNDs; never search desktop titles or other apps.
        $show = Start-Process -FilePath $exe -PassThru
        if (!$show.WaitForExit(12000) -or $show.ExitCode -ne 0) { throw 'Settings did not open' }
        Click-Button $before.Id @($labels.about)
        Click-Button $before.Id @($labels.check)
        # Require both old & new displayed in the accessible label, not just a newer flag.
        Click-Button $before.Id @($labels.detail) 45
        Click-Button $before.Id @($labels.install)
        if (!$before.WaitForExit(65000) -or $before.ExitCode -ne 0) { throw 'Old binary did not complete the GUI update' }
        $memory=Join-Path $env:SMOOTH_HOME 'update-0401lucky-smooth.json'
        $after=Wait-For {
            $p=Host-Process $exe
            if (!$p -or $p.Id -eq $before.Id -or !(Test-Path $memory)) { return }
            $m=Get-Content $memory -Raw | ConvertFrom-Json
            if ($m.ran -eq $fixture.new -and !$m.failed) { $p }
        } 'new process in place, successful update record' 35
        # The old binary watches the new one for 20 seconds; do not mistake an
        # attempted restart that rolls back for a successful update.
        [void]$after.Handle
        $after.Refresh()
        if ($after.WaitForExit(22000) -or !(Host-Process $exe) -or (Get-FileHash $exe).Hash -ne $fixture.new_sha) {
            throw 'Handover rolled back or restarted at a different location'
        }
        $saved=@(Get-Content $todo -Raw | ConvertFrom-Json)
        if ($saved.Count -ne 1 -or $saved[0].text -ne 'Upgrade fixture only' -or $saved[0].done -or
            $saved[0].day.y -ne $fixtureDay.Year -or $saved[0].day.m -ne $fixtureDay.Month -or $saved[0].day.d -ne $fixtureDay.Day -or
            (Get-FileHash $cfg).Hash -ne $stateHash -or !( [SmoothWindows]::ExplorerVisible() )) {
            throw 'Synthetic settings/list or Explorer taskbar did not survive the update'
        }
        foreach ($path in $keep.Keys) {
            if ((Get-FileHash -LiteralPath $path).Hash -ne $keep[$path]) { throw 'An existing synthetic event or app-ranking store changed during upgrade' }
        }
        if ($Installed) {
            $updatedRegistration = Get-ItemProperty -LiteralPath $reg
            $updatedLink = (New-Object -ComObject WScript.Shell).CreateShortcut("$programs\Smooth.lnk")
            if ($updatedRegistration.DisplayVersion -ne $fixture.new -or $updatedRegistration.DisplayIcon -ne $exe -or
                $updatedRegistration.UninstallString -ne ('"{0}" --uninstall' -f $exe) -or $updatedLink.TargetPath -ne $exe -or
                (Get-FileHash $portable).Hash -ne $fixture.old_sha) {
                throw 'Installed app registration, Start shortcut or original download did not survive the upgrade'
            }
        }
        Write-Host "$mode $($fixture.old) -> $($fixture.new): actual $($labels.about)/$($labels.install), public bytes, fresh process at original path, synthetic settings retained"
    } finally {
        # Close only the Smooth instance with our private home and executable.
        if ((Test-Path -LiteralPath $exe) -and (Host-Process $exe)) {
            $quit=Start-Process -FilePath $exe -ArgumentList '--quit' -PassThru
            if (!$quit.WaitForExit(15000) -or $quit.ExitCode -ne 0) { throw 'Could not close own Smooth process' }
            [void](Wait-For { [SmoothWindows]::Host($env:SMOOTH_HOME) -eq [IntPtr]::Zero } 'own shell stopped')
        }
    }
}
Run-Case $false
Run-Case $true
