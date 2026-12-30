# Normal, same-Windows-user protection of OUR synthetic fixture only. Never run on a personal/company desktop.
[CmdletBinding()]param([Parameter(Mandatory=$true)][string]$Exe)
Set-StrictMode -Version Latest;$ErrorActionPreference='Stop'
if($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_SERVER_URL -cne 'https://github.com' -or $env:GITHUB_REPOSITORY -cne '0401lucky/smooth' -or $env:RUNNER_OS -ne 'Windows' -or $env:RUNNER_ARCH -ne 'X64' -or !$env:RUNNER_TEMP -or $env:GH_TOKEN -or $env:GITHUB_TOKEN){throw 'BLOCKED: clean disposable, token-free Windows x64 job of this fork required.'}
if($env:GITHUB_EVENT_NAME -eq 'pull_request'){
 $ev=Get-Content -Raw -LiteralPath $env:GITHUB_EVENT_PATH|ConvertFrom-Json
 if($ev.pull_request.head.repo.full_name -cne '0401lucky/smooth'){throw 'BLOCKED: external PR checkout is not a trusted fixture.'}
}elseif($env:GITHUB_EVENT_NAME -notin @('push','workflow_dispatch')){throw 'BLOCKED: unexpected event for the dedicated fork job.'}
if(![Environment]::UserInteractive -or [Diagnostics.Process]::GetCurrentProcess().SessionId -eq 0 -or @(Get-Process -Name smooth -ErrorAction SilentlyContinue).Count){throw 'BLOCKED: job/user must start on a clean interactive Windows desktop.'}
# The host always registers its clipboard listener; Ev::Clipboard is gated by feeds.clipboard, not trial or hands_off.
# The positive application-write/reopen assertions below would fail if a future revision disabled it.
if([Threading.Thread]::CurrentThread.ApartmentState -ne 'STA'){throw 'BLOCKED: start Windows PowerShell with -Sta.'}
$src=(Resolve-Path -LiteralPath $Exe).Path
$root=Join-Path $env:RUNNER_TEMP ('smooth-stash-qa-'+[guid]::NewGuid().ToString('N'))
$null=New-Item -ItemType Directory -Path $root
$exeCopy=Join-Path $root 'smooth.exe';Copy-Item -LiteralPath $src -Destination $exeCopy
# Disable special portable storage without touching any real account files; use the product's DEFAULT path calculation.
Remove-Item Env:\SMOOTH_HOME -ErrorAction SilentlyContinue
$env:LOCALAPPDATA=Join-Path $root 'synthetic-local-appdata';$env:APPDATA=Join-Path $root 'synthetic-roaming'
$env:CODEX_HOME=Join-Path $root 'no-codex';$env:CLAUDE_CONFIG_DIR=Join-Path $root 'no-claude'
$env:SMOOTH_TEST='1'
$homePath=Join-Path $env:LOCALAPPDATA 'Smooth';$stash=Join-Path $homePath 'stash.json'
foreach($dir in @($homePath,$env:APPDATA,$env:CODEX_HOME,$env:CLAUDE_CONFIG_DIR)){$null=New-Item -ItemType Directory -Force -Path $dir}
$prefix=[Text.Encoding]::ASCII.GetBytes("Smooth sealed 1`n")
Add-Type -AssemblyName System.Drawing,System.Windows.Forms,System.Security
$old='A blue kite was already in the notebook';$new='The yellow kite was copied after the update';$later='A red paper sail after restarting'
$oldRows=@{items=@(@{id=43;at=[DateTimeOffset]::UtcNow.ToUnixTimeSeconds();pinned=$true;kind=@{Text=$old}});next=43}
[IO.File]::WriteAllText($stash,($oldRows|ConvertTo-Json -Depth 5 -Compress))
[IO.File]::WriteAllText((Join-Path $homePath 'config.toml'),@'
[general]
language = 'en'
welcomed = true
updates = false
replace_taskbar = false
win_key = false
alt_tab = false
media_keys = false
clips_key = false
[bar]
reserve_space = false
[home]
notifications = false
[alerts]
in_pill = false
codes = false
shots = false
[feeds]
clipboard = true
skip_secrets = true
[ai]
t3 = false
wsl = false
codex = false
claude = false
claude_code = false
ask_claude = false
ask_codex = false
'@)
function Read-Synthetic([string]$file) {
 if(!(Test-Path -LiteralPath $file)){return}
 $bytes=[IO.File]::ReadAllBytes($file);if($bytes.Length -le $prefix.Length){return}
 for($i=0;$i -lt $prefix.Length;$i++){if($bytes[$i] -ne $prefix[$i]){return}}
 $payload=[byte[]]::new($bytes.Length-$prefix.Length);[Array]::Copy($bytes,$prefix.Length,$payload,0,$payload.Length)
 # Only our own dummy bytes, all in this process's freshly created fixture directory; use the normal same-user OS API.
 return ,([Security.Cryptography.ProtectedData]::Unprotect($payload,$null,[Security.Cryptography.DataProtectionScope]::CurrentUser))
}
function List-Has([string[]]$desired,[bool]$checkPicture){
 $b=Read-Synthetic $stash;if($null -eq $b){return $false}
 $v=ConvertFrom-Json ([Text.Encoding]::UTF8.GetString($b))
 $texts=@($v.items | ForEach-Object {if($_.kind.PSObject.Properties['Text']){$_.kind.Text}})
 foreach($word in $desired){if($texts -cnotcontains $word){return $false}}
 if($checkPicture){
  $images=@($v.items|ForEach-Object {if($_.kind.PSObject.Properties['Image']){$_.kind.Image}})
  if($images.Count -ne 1){return $false}
  $pictures=([IO.Path]::GetFullPath((Join-Path $homePath 'stash'))).TrimEnd('\')+'\'
  $file=[IO.Path]::GetFullPath([string]$images[0]);if(!$file.StartsWith($pictures,[StringComparison]::OrdinalIgnoreCase)){throw 'Unexpected image path; refusing to read anything outside our fixture'}
  $png=Read-Synthetic $file;if($null -eq $png){return $false}
  $stream=[IO.MemoryStream]::new([byte[]]$png);$img=$null
  try{$img=[Drawing.Bitmap]::new($stream);if($img.Width -ne 14 -or $img.Height -ne 11 -or $img.GetPixel(2,2).G -lt 110){return $false}}
  finally{if($img){$img.Dispose()};$stream.Dispose()}
 }
 return $true
}
function Wait-For([scriptblock]$Check,[string]$Why,[int]$ms=15000){$w=[Diagnostics.Stopwatch]::StartNew();do{if(& $Check){return};Start-Sleep -Milliseconds 150}while($w.ElapsedMilliseconds -lt $ms);throw "FAIL/BLOCKED: $Why"}
function Boot { $p=Start-Process -FilePath $exeCopy -ArgumentList '--try' -PassThru;Start-Sleep -Milliseconds 3500;if($p.HasExited){throw 'FAIL/BLOCKED: own candidate never started'};return $p}
function Quit-Our($p){if(!$p -or $p.HasExited){return};$q=Start-Process -FilePath $exeCopy -ArgumentList '--quit' -PassThru;if(!$q.WaitForExit(13000) -or !$p.WaitForExit(7000) -or $p.ExitCode -ne 0){throw 'FAIL: the candidate did not stop normally'}}
$p=$null;$paint=$null
try{
 [Windows.Forms.Clipboard]::Clear();$p=Boot
 [Windows.Forms.Clipboard]::SetText($new)
 Wait-For {List-Has @($old,$new) $false} 'ordinary text copy did not protect and preserve both the legacy and the current item'
 $paint=[Drawing.Bitmap]::new(14,11);$brush=[Drawing.Graphics]::FromImage($paint)
 try{$brush.Clear([Drawing.Color]::FromArgb(255,30,160,70))}finally{$brush.Dispose()}
 [Windows.Forms.Clipboard]::SetImage($paint)
 Wait-For {List-Has @($old,$new) $true} 'a new synthetic bitmap and history did not reopen under the same OS user'
 Quit-Our $p;$first=$p.Id
 [Windows.Forms.Clipboard]::Clear();$p=Boot;if($p.Id -eq $first){throw 'FAIL: unusual PID reuse; cannot prove separate instance.'}
 [Windows.Forms.Clipboard]::SetText($later)
 # Requires candidate itself to have read the previously protected history and then written a new whole snapshot.
 Wait-For {List-Has @($old,$new,$later) $true} 'post-restart write dropped earlier text, picture, or user protection'
 Quit-Our $p
 Write-Host 'PASS: actual Shell clipboard write, legacy ordinary text + new synthetic text/picture, candidate restart and update through default storage with ordinary same-user Windows protection.'
}finally{
 if($p -and !$p.HasExited){try{Quit-Our $p}catch{$p.Kill();$null=$p.WaitForExit(2500)}}
 [Windows.Forms.Clipboard]::Clear();if($paint){$paint.Dispose()}
 if($root.StartsWith($env:RUNNER_TEMP+[IO.Path]::DirectorySeparatorChar)){Remove-Item -LiteralPath $root -Recurse -Force}
}