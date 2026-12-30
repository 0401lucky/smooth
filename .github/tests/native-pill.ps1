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
# Preflight is read-only and asks no one for permission. Only our random AUMID-specific sender history is ever used by the fixture.
try{
 $null=[Windows.UI.Notifications.Management.UserNotificationListener,Windows.UI.Notifications,ContentType=WindowsRuntime]
 $permit=[Windows.UI.Notifications.Management.UserNotificationListener]::Current.GetAccessStatus().ToString()
}catch{throw 'BLOCKED: desktop does not expose notification access status; do not prompt or inspect the store.'}
if($permit -cnotin @('Allowed','Denied','Unspecified')){throw 'BLOCKED: unexpected notification access state; do not request consent.'}
$denied=$permit -cne 'Allowed'
function Summary([string]$Message){
 if($env:GITHUB_STEP_SUMMARY){Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY -Value $Message -Encoding UTF8}
 Write-Host $Message
}
if($denied){Summary "UNVERIFIED: Allowed system-toast display, cold-start behavior with Allowed access, post-idle timing, and exact COM click callbacks. Hosted preflight reports $permit; running the real candidate's non-granted privacy path instead. No consent request or permission change."}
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
$idle='Idle QA '+[guid]::NewGuid().ToString('N').Substring(0,12)
if($denied){$cfg=$cfg.Replace("[pill]","[pill]`nat_rest = 'words'`nwords = '$idle'")}
[IO.File]::WriteAllText((Join-Path $env:SMOOTH_HOME 'config.toml'),$cfg)
$owned=@();$recorders=@();$senders=@();$displayNames=@();$process=$null;$script:ownedCandidate=$null;$result=$null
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
function Has-OwnPayload([string]$sender,[string]$tag,[string]$title,[string]$body){
 # This is the sending app's own normal toast history, not UserNotificationListener or the notification store.
 $items=@([Windows.UI.Notifications.ToastNotificationManager]::History.GetHistory($sender)|Where-Object {$_.Tag -ceq $tag})
 if($items.Count -ne 1){return $false}
 $xml=$items[0].Content.GetXml()
 return $xml.Contains($title) -and $xml.Contains($body)
}
function Check-NonGranted {
 $current=[Windows.UI.Notifications.Management.UserNotificationListener]::Current.GetAccessStatus().ToString()
 if($current -cnotin @('Denied','Unspecified')){throw 'FAIL/BLOCKED: permission changed during the negative gate; do not interpret it as denied evidence.'}
}
function Observe-NonGranted($own,[string[]]$markers,[int]$Millis,$case=$null){
 $watch=[Diagnostics.Stopwatch]::StartNew();$lastGood=0L;$samples=0;$confirmed=$false;$historyUnavailable=$false
 do{
  if($own.HasExited){throw 'FAIL: candidate stopped during the non-granted observation.'}
  if([SmoothIndependent.OwnedPill]::ExplorerSnapshot() -cne $baseline -or !(Clean-OwnStartup)){throw 'FAIL: candidate changed the taskbar/work area or startup registration.'}
  Check-NonGranted
  if([SmoothIndependent.OwnedPill]::DeniedSample($own.Id,$idle,$markers)){if($watch.ElapsedMilliseconds-$lastGood -gt 2500){throw 'FAIL/BLOCKED: candidate UI inspection stalled; no continuous observation.'};$samples++;$lastGood=$watch.ElapsedMilliseconds}
  elseif(($watch.ElapsedMilliseconds-$lastGood) -gt 1000){throw 'FAIL/BLOCKED: the actual responsive idle pill could not be observed continuously; absence of an inaccessible UI is not a privacy pass.'}
  # Poll own-history confirmation while observing the real UI, not in a blind waiting period.
  # Catch only this strictly sender-specific history call, never UI/source/restoration assertions.
  if($case -and !$confirmed -and !$historyUnavailable -and $watch.ElapsedMilliseconds -lt 8000){
   try{$confirmed=Has-OwnPayload $senders[$case.Index] $case.Tag $case.Title $case.Body}
   catch{$historyUnavailable=$true;Write-Warning 'Own sender history unavailable; no global access attempted.'}
  }
  Start-Sleep -Milliseconds 90
 }while($watch.ElapsedMilliseconds -lt $Millis)
 if($samples -lt 10 -or ($watch.ElapsedMilliseconds-$lastGood) -gt 1000){throw 'FAIL/BLOCKED: insufficient live candidate UI observations.'}
 Write-Host ("Observed the candidate's responsive, visible idle pill; {0} complete samples spanning {1} ms." -f $samples,$watch.ElapsedMilliseconds)
 return $confirmed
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
  $id=[guid]::NewGuid();$name='SmoothFixture.'+$id.ToString('N')
  # The helper uses an atomic REG_CREATED_NEW_KEY disposition and owns only these two random leaves.
  # Do not clear an AUMID's history until the corresponding unique leaf has actually been created.
  $class=[SmoothIndependent.OwnedRegistryLeaf]::new('Software\Classes\CLSID',$id.ToString('B'))
  $owned+=@($class)
  $aumid=[SmoothIndependent.OwnedRegistryLeaf]::new('Software\Classes\AppUserModelId',$name)
  $owned+=@($aumid);$senders+=@($name)
  $class.Write('','Electron Notification Activator')
  $aumid.Write('CustomActivator',$id.ToString('B'))
  $display=if($denied){'QA Sender '+$id.ToString('N').Substring(0,12)}else{"Smooth QA $idx"}
  $displayNames+=@($display)
  $aumid.Write('DisplayName',$display)
  $recorders+=@([SmoothIndependent.Recorder]::new($id,$name))
 }
 if($denied){
  $markers=@($senders)+@($displayNames)
  $cases=@()
  foreach($idx in 0,1){
   $tag='qa-den-'+[guid]::NewGuid().ToString('N').Substring(0,8)
   $title='QA Title '+[guid]::NewGuid().ToString('N').Substring(0,12)
   $body='QA Body '+[guid]::NewGuid().ToString('N').Substring(0,12)
   $markers+=@($tag,$title,$body,$title.Substring(9),$body.Substring(8),$displayNames[$idx].Substring(10))
   $cases+=@([pscustomobject]@{Index=$idx;Tag=$tag;Title=$title;Body=$body})
  }
  $process=Boot-Normal
  Wait-For {[SmoothIndependent.OwnedPill]::DeniedSample($process.Id,$idle,$markers)} 12000 'real candidate did not render a responsive idle pill bearing the dedicated config marker'
  # Startup is past at least two production 1.5 s polling turns. No extra UI/refresh during stimulation.
  $null=Observe-NonGranted $process $markers 4000
  $accepted=0
  foreach($case in $cases){
   $idx=$case.Index;$sent=$false
   try{
    $e=[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($senders[$idx])
    if($e.Setting.ToString() -eq 'Enabled'){
     Note $e $case.Tag $case.Title $case.Body
     $sent=$true
    }
   }catch{Write-Warning ('Own normal toast could not be submitted (sender '+$idx+'); no global access attempted.')}
   # At least 10 seconds of live UI observation beyond the 8-second sender-history deadline.
   # This also checks exposure during the own-history wait, not just after it.
   $stimulus=if($sent){$case}else{$null}
   $confirmed=Observe-NonGranted $process $markers 18000 $stimulus
   if($confirmed){$accepted++;Write-Host "Own sender ${idx}: exact synthetic tag and payload confirmed in normal Windows sender history."}
   else{Write-Warning ('Own sender-history confirmation unavailable (sender '+$idx+'); no suppression evidence for this stimulus.')}
   if($recorders[0].Count -ne 0 -or $recorders[1].Count -ne 0){throw 'FAIL: unexpected synthetic COM activation while access was not granted.'}
  }
  # The external process's status alone cannot prove the candidate's permission. Open its genuine
  # Settings via ordinary second launch, read the pill selection and the application-side denial row.
  # Search is in-app, ephemeral, and does not toggle any feature or request/open Windows consent.
  $show=Start-Process -PassThru -FilePath $copy
  if(!$show.WaitForExit(10000) -or $show.ExitCode -ne 0 -or $process.HasExited){throw 'FAIL: ordinary second launch did not open the existing candidate settings.'}
  Wait-For {[SmoothIndependent.OwnedPill]::SearchSettings($process.Id,'Show new ones')} 10000 'candidate settings search unavailable'
  Wait-For {[SmoothIndependent.OwnedPill]::PillSelected($process.Id)} 7000 'candidate does not report Show new ones = Pill; disabled source cannot prove privacy'
  Wait-For {[SmoothIndependent.OwnedPill]::SearchSettings($process.Id,'Windows is not sharing notifications')} 7000 'candidate settings search cannot inspect its denied state'
  Wait-For {[SmoothIndependent.OwnedPill]::ReportsDenied($process.Id)} 7000 'candidate itself did not report Windows is not sharing notifications; external status alone is insufficient'
  Check-NonGranted
  if($recorders[0].Count -ne 0 -or $recorders[1].Count -ne 0){throw 'FAIL: unexpected sender callback during the non-granted gate.'}
  Quit-Normal $process;$process=$null
  if($accepted -eq $cases.Count){
   $result='PASS (non-granted path only): two exact synthetic sender tags and payloads accepted in own Windows histories; real normal-mode, source-enabled candidate continuously responsive across subsequent polling turns, no synthetic title/body/tag/sender exposure or callback, candidate settings reported denial, clean Explorer/startup teardown. Allowed display/timing/callback UNVERIFIED.'
  }else{
   $result="PASS (non-granted startup/status/liveness only): candidate source selected and its own denial row confirmed, live idle pill and no observed synthetic marker or callback; $accepted/$($cases.Count) normal own-history stimuli confirmed. Suppression for each unconfirmed stimulus and Allowed display/timing/callback UNVERIFIED (native sender unavailable)."
  }
 }else{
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
 $result='PASS (Allowed path): existing OS access + real normal-mode positive control + restored Explorer, clean cold startup, three lone post-idle toasts, two distinct tags, same tag in another synthetic sender. Not a Win10/WeChat/Discord real-device test.'
 }
}finally{
 $teardownFailed=$false
 if(!$process){$process=$script:ownedCandidate}
 if($process -and !$process.HasExited){try{Quit-Normal $process}catch{$teardownFailed=$true;Write-Warning 'Normal teardown did not finish; fixture failure must not be reported as a pass'};if(!$process.HasExited){$process.Kill();$null=$process.WaitForExit(3000)}}
 foreach($name in $senders){try{[Windows.UI.Notifications.ToastNotificationManager]::History.Clear($name)}catch{}}
 foreach($r in $recorders){try{$r.Dispose()}catch{$teardownFailed=$true;Write-Warning 'Owned COM recorder teardown failed.'}}
 foreach($key in $owned){try{$key.Dispose()}catch{$teardownFailed=$true;Write-Warning 'Owned registry leaf cleanup failed; unexpected contents are never removed recursively.'}}
 if([SmoothIndependent.OwnedPill]::ExplorerSnapshot() -cne $baseline -or !(Clean-OwnStartup)){$teardownFailed=$true;Write-Warning 'Native Explorer/startup registration not restored; this run is not evidence of a pass.'}
 # A normal stop also ends its own short-lived guard; do not remove an in-use image or kill another process by name.
 Wait-For {@(Get-Process -Name smooth -ErrorAction SilentlyContinue|Where-Object {$_.Path -eq $copy}).Count -eq 0} 12000 'a guard still owns the private candidate executable'
 # Only a newly created fixture tree is removed; no user paths or notifications are enumerated or cleared globally.
 if($root -and ($root.StartsWith($env:RUNNER_TEMP+[IO.Path]::DirectorySeparatorChar))){Remove-Item -LiteralPath $root -Recurse -Force}
 if($teardownFailed){throw 'FAIL: normal teardown or native Explorer/startup restoration failed.'}
}
if(!$result){throw 'FAIL: no complete native assertion path.'}
Summary $result
