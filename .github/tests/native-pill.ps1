# One throwaway GitHub-hosted Windows interactive user only; no chat clients, private data or genuine credentials.
# Run in Windows PowerShell 5.1 x64: powershell -NoProfile -Sta -File native-pill.ps1 -Exe <candidate.exe>
[CmdletBinding()]param([Parameter(Mandatory=$true)][string]$Exe)
Set-StrictMode -Version Latest;$ErrorActionPreference='Stop'
if($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_SERVER_URL -cne 'https://github.com' -or $env:GITHUB_REPOSITORY -cne '0401lucky/smooth' -or $env:RUNNER_OS -ne 'Windows' -or $env:RUNNER_ARCH -ne 'X64' -or !$env:RUNNER_TEMP -or $env:GH_TOKEN -or $env:GITHUB_TOKEN) {throw 'BLOCKED: only a clean, token-free GitHub-hosted Windows x64 interactive job of 0401lucky/smooth may run this gate.'}
if($env:GITHUB_EVENT_NAME -eq 'pull_request'){
 $ev=Get-Content -Raw -LiteralPath $env:GITHUB_EVENT_PATH|ConvertFrom-Json
 if($ev.pull_request.head.repo.full_name -cne '0401lucky/smooth'){throw 'BLOCKED: external PR checkout is not a trusted fixture.'}
}elseif($env:GITHUB_EVENT_NAME -notin @('push','workflow_dispatch')){throw 'BLOCKED: unexpected event for the dedicated fork job.'}
if(![Environment]::UserInteractive -or [Diagnostics.Process]::GetCurrentProcess().SessionId -eq 0){throw 'BLOCKED: no disposable interactive Windows desktop.'}
if(@(Get-Process -Name smooth -ErrorAction SilentlyContinue).Count){throw 'BLOCKED: a different Smooth instance exists; must start in a clean job or dedicated disposable account.'}
# Preflight is read-only, asks no one for permission, and precedes any synthetic toast, Windows history read, or file inspection.
try{
 $null=[Windows.UI.Notifications.Management.UserNotificationListener,Windows.UI.Notifications,ContentType=WindowsRuntime]
 $permit=[Windows.UI.Notifications.Management.UserNotificationListener]::Current.GetAccessStatus().ToString()
}catch{throw 'BLOCKED: desktop does not expose notification access status; do not prompt or inspect the store.'}
if($permit -cne 'Allowed'){throw ("BLOCKED: OS notification permission is {0} in the fresh hosted account; no fixture data or OS history was touched. Do not grant or emulate consent here." -f $permit)}
# In normal mode the application can repair its own obsolete Run value. Refuse such a desktop in advance, and verify no registration was created.
function Clean-OwnStartup {
 foreach($stem in @('Software\Microsoft\Windows\CurrentVersion\Run','Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run')){
  $k=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($stem)
  if($k){try{if($null -ne $k.GetValue('Smooth',$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)){return $false}}finally{$k.Dispose()}}
 }
 return $true
}
if(!(Clean-OwnStartup)){throw 'BLOCKED: this desktop already owns a Smooth startup record; normal launch must not repair an existing installation.'}
$source=(Resolve-Path -LiteralPath $Exe).Path
$root=Join-Path $env:RUNNER_TEMP ('smooth-notification-qa-'+[guid]::NewGuid().ToString('N'))
$null=New-Item -ItemType Directory -Path $root
$env:SMOOTH_HOME=Join-Path $root 'state';$null=New-Item -ItemType Directory -Path $env:SMOOTH_HOME
Remove-Item Env:\SMOOTH_TEST -ErrorAction SilentlyContinue
# No --try and no SMOOTH_TEST: both intentionally disable system notifications in the production binary.
$env:CLAUDE_CONFIG_DIR=Join-Path $root 'no-agent-config'
$env:CODEX_HOME=Join-Path $root 'no-agent-config'
$null=New-Item -ItemType Directory -Path $env:CODEX_HOME
# LOCALAPPDATA stays the pristine hosted user's real directory; redirecting it would bypass the toast-tag path being tested.
$copy=Join-Path $root 'smooth.exe'
Copy-Item -LiteralPath $source -Destination $copy
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase
$refs=@([System.Windows.Automation.AutomationElement].Assembly.Location,[System.Windows.Automation.AutomationProperty].Assembly.Location,[System.Windows.Point].Assembly.Location,'System.dll','System.Core.dll')
Add-Type -Path (Join-Path $PSScriptRoot 'NativePillFixture.cs') -ReferencedAssemblies $refs
$null=[Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime]
$null=[Windows.UI.Notifications.ToastNotification,Windows.UI.Notifications,ContentType=WindowsRuntime]
$null=[Windows.Data.Xml.Dom.XmlDocument,Windows.Data.Xml.Dom.XmlDocument,ContentType=WindowsRuntime]
$cfg=@'
[general]
language = 'en'
welcomed = true
updates = false
replace_taskbar = false
win_key = false
alt_tab = false
media_keys = false
clips_key = false
search_key = false
[switcher]
same_app = false
[pill]
brightness = false
changes = false
keys = false
music = false
lyrics = false
[bar]
reserve_space = false
on_alert = false
badges = false
order = ['pill','apps','status']
left = []
right = []
[home]
media = false
new_songs = false
# Home notifications would turn on Win+N in normal mode; only the pill reads this source.
notifications = false
[status]
hidden = ['weather']
[alerts]
in_pill = true
only_ours = false
card = 'off'
quiet_shared = false
do_not_disturb = false
codes = false
shots = false
downloads = false
flashing = false
over_full = true
seconds = 15
[ai]
t3 = false
wsl = false
codex = false
claude = false
claude_code = false
ask_claude = false
ask_codex = false
[feeds]
clipboard = false
'@
[IO.File]::WriteAllText((Join-Path $env:SMOOTH_HOME 'config.toml'),$cfg)
$owned=@();$recorders=@();$senders=@();$process=$null;$script:ownedCandidate=$null
function Wait-For([scriptblock]$What,[int]$Millis,[string]$Why){
 $timer=[Diagnostics.Stopwatch]::StartNew()
 do{if(& $What){return};Start-Sleep -Milliseconds 90}while($timer.ElapsedMilliseconds -lt $Millis)
 throw "FAIL/BLOCKED: $Why ($Millis ms)"
}
function Note($emitter,[string]$tag,[string]$title,[string]$body) {
 $doc=New-Object Windows.Data.Xml.Dom.XmlDocument
 $doc.LoadXml("<toast><visual><binding template='ToastGeneric'><text>$title</text><text>$body</text></binding></visual><audio silent='true'/></toast>")
 $n=[Windows.UI.Notifications.ToastNotification]::new($doc)
 $n.Tag=$tag;$n.SuppressPopup=$true
 $emitter.Show($n)
}
function Has-Own([string]$sender,[string]$tag){
 # Windows history is explicitly restricted to our new, randomly named AUMID.
 return @([Windows.UI.Notifications.ToastNotificationManager]::History.GetHistory($sender)|Where-Object {$_.Tag -ceq $tag}).Count -eq 1
}
function Boot-Normal {
 $own=Start-Process -PassThru -FilePath $copy;$script:ownedCandidate=$own
 Wait-For {if($own.HasExited){throw 'BLOCKED: candidate exited before its normal shell started'};[SmoothIndependent.OwnedPill]::Surface($own.Id)} 12000 'normal-mode candidate shell unavailable'
 if([SmoothIndependent.OwnedPill]::ExplorerSnapshot() -cne $baseline -or !(Clean-OwnStartup)){throw 'FAIL: Windows taskbar/work area or the application startup record changed in the no-takeover fixture.'}
 return $own
}
function Quit-Normal($own){
 if(!$own){return}
 if(!$own.HasExited){$quit=Start-Process -PassThru -FilePath $copy -ArgumentList '--quit';if(!$quit.WaitForExit(13000) -or !$own.WaitForExit(7000)){throw 'FAIL: candidate did not shut down normally.'}}
 if($own.ExitCode -ne 0){throw 'FAIL: candidate stopped abnormally.'}
 Wait-For {[SmoothIndependent.OwnedPill]::ExplorerSnapshot() -ceq $baseline -and (Clean-OwnStartup)} 10000 'original Explorer taskbar/work area and clean app startup registration were not preserved'
}
$baseline=[SmoothIndependent.OwnedPill]::ExplorerSnapshot()
if(!$baseline){throw 'BLOCKED: no visible baseline Explorer taskbar; cannot prove clean restoration on this desktop.'}
try{
 foreach($idx in 0,1){
  $id=[guid]::NewGuid();$name='SmoothFixture.'+$id.ToString('N');$senders+=@($name)
  $class='HKCU:\Software\Classes\CLSID\'+$id.ToString('B')
  $aumid='HKCU:\Software\Classes\AppUserModelId\'+$name
  foreach($key in @($class,$aumid)){
   if(Test-Path -LiteralPath $key){throw 'BLOCKED: own fixture ID is not unique'}
   $null=New-Item -Path $key;$owned+=@($key)
  }
  Set-Item -LiteralPath $class -Value 'Electron Notification Activator'
  $null=New-ItemProperty -LiteralPath $aumid -Name 'CustomActivator' -Value $id.ToString('B') -PropertyType String
  $null=New-ItemProperty -LiteralPath $aumid -Name 'DisplayName' -Value "Smooth QA $idx" -PropertyType String
  $recorders+=@([SmoothIndependent.Recorder]::new($id,$name))
 }
 $emitter=@($senders | ForEach-Object {[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($_)})
 foreach($e in $emitter){if($e.Setting.ToString() -ne 'Enabled'){throw 'BLOCKED: hosted desktop does not support enabled toasts for our disposable sender.'}}
 $nonce=[guid]::NewGuid().ToString('N').Substring(0,12)
 # The external read-only status is a conservative preflight, NOT proof that this exact unpackaged candidate can read.
 # Verify that the ordinary, production-gated candidate sees a first synthetic toast, without calling RequestAccess.
 $process=Boot-Normal;Start-Sleep -Milliseconds 5500
 $preTitle="Gate $nonce";$preBody="Before timing $nonce"
 Note $emitter[0] 'qa-pre' $preTitle $preBody
 Wait-For {[SmoothIndependent.OwnedPill]::Find($process.Id,$preTitle,$preBody,$false)} 18000 'positive-control lone synthetic toast not seen by this exact candidate; native permission/source/interactive UI is unproven, DO NOT infer success or change OS permissions'
 Quit-Normal $process;$process=$null
 $oldTitle="Archived $nonce";$oldBody="Historical $nonce"
 Note $emitter[0] 'qa-old' $oldTitle $oldBody
 Wait-For {Has-Own $senders[0] 'qa-old'} 8000 'Windows did not register the old synthetic toast'
 $process=Boot-Normal
 $cold=[Diagnostics.Stopwatch]::StartNew()
 while($cold.ElapsedMilliseconds -lt 10000){
  if([SmoothIndependent.OwnedPill]::Find($process.Id,$oldTitle,$oldBody,$false)){throw 'FAIL: archived notification was replayed as new on cold start'};Start-Sleep -Milliseconds 120
 }
 foreach($case in @(@(0,'qa-first','alpha'),@(0,'qa-second','beta'),@(1,'qa-second','gamma'))){
  $idx=$case[0];$tag=$case[1];$title='Synthetic '+$case[2]+' '+$nonce;$body='Target '+$case[2]+' '+$nonce
  # >2 catch-up ticks: no opening Quick/Home, forced rescan, or second toast during the observed wait.
  Start-Sleep -Milliseconds 8500
  if([SmoothIndependent.OwnedPill]::ExplorerSnapshot() -cne $baseline){throw 'FAIL: unexpected takeover of native taskbar/work area during the test.'}
  $before=@($recorders[0].Count,$recorders[1].Count)
  $clock=[Diagnostics.Stopwatch]::StartNew()
  Note $emitter[$idx] $tag $title $body
  Wait-For {[SmoothIndependent.OwnedPill]::Find($process.Id,$title,$body,$true)} 6250 'a lone post-idle notification did not produce a clickable pill for the candidate PID'
  if($clock.ElapsedMilliseconds -gt 6500){throw 'FAIL: pill missed hard 6.5 s budget'}
  $ms=$clock.ElapsedMilliseconds
  Wait-For {$recorders[$idx].Count -gt $before[$idx]} 5200 'candidate did not call the named sender; focusing some window is not enough'
  if($recorders[$idx].Received()[-1] -cne "type=click&tag=$tag"){throw 'FAIL: synthetic click reached wrong notification'}
  Start-Sleep -Milliseconds 800
  if($recorders[$idx].Count -ne ($before[$idx]+1) -or $recorders[1-$idx].Count -ne $before[1-$idx]){throw 'FAIL: duplicate or misrouted activation'}
  Write-Host ("PASS synthetic sender {0} tag {1} pill+click elapsed={2}ms, exactly one expected callback" -f $idx,$tag,$ms)
 }
 Quit-Normal $process;$process=$null
 Write-Host 'PASS: existing OS access + real normal-mode positive control + restored Explorer, clean cold startup, three lone post-idle toasts, two distinct tags, same tag in another synthetic sender. Not a Win10/WeChat/Discord real-device test.'
}finally{
 if(!$process){$process=$script:ownedCandidate}
 if($process -and !$process.HasExited){try{Quit-Normal $process}catch{Write-Warning 'Normal teardown did not finish; fixture failure must not be reported as a pass'};if(!$process.HasExited){$process.Kill();$null=$process.WaitForExit(3000)}}
 foreach($name in $senders){try{[Windows.UI.Notifications.ToastNotificationManager]::History.Clear($name)}catch{}}
 foreach($r in $recorders){$r.Dispose()}
 foreach($key in $owned){Remove-Item -LiteralPath $key -Recurse -Force}
 if([SmoothIndependent.OwnedPill]::ExplorerSnapshot() -cne $baseline -or !(Clean-OwnStartup)){Write-Warning 'Native Explorer/startup registration not restored; this run is not evidence of a pass.'}
 # A normal stop also ends its own short-lived guard; do not remove an in-use image or kill another process by name.
 Wait-For {@(Get-Process -Name smooth -ErrorAction SilentlyContinue|Where-Object {$_.Path -eq $copy}).Count -eq 0} 12000 'a guard still owns the private candidate executable'
 # Only a newly created fixture tree is removed; no user paths or notifications are enumerated or cleared globally.
 if($root -and ($root.StartsWith($env:RUNNER_TEMP+[IO.Path]::DirectorySeparatorChar))){Remove-Item -LiteralPath $root -Recurse -Force}
}