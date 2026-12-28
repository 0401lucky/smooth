# Is the *disposable Windows client* able to offer a normal interactive desktop?
# Independent of Smooth. No capture, enumeration of apps, titles, credentials,
# input injection, unlocking or switching desktops. The only window we operate is our own.
$ErrorActionPreference='Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:GITHUB_SERVER_URL -ne 'https://github.com' -or
    $env:GITHUB_REPOSITORY -ne '0401lucky/smooth' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or $env:RUNNER_ARCH -ne 'ARM64' -or
    $env:SMOOTH_DISPOSABLE_DESKTOP_DIAGNOSTIC -ne 'true') {throw 'Dedicated hosted fork Windows ARM64 VM only'}
$event=Get-Content -LiteralPath $env:GITHUB_EVENT_PATH -Raw | ConvertFrom-Json
if($event.repository.full_name -ne '0401lucky/smooth' -or $event.repository.private -ne $false -or
   $event.repository.default_branch -ne 'main'){throw 'Public fork only'}
$root=Join-Path $env:RUNNER_TEMP ('smooth-capability-'+[Guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
$source=@'
using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Text;
using System.Threading;
using System.Runtime.InteropServices;
using System.Windows.Forms;
static class ClientDesktop {
    [DllImport("kernel32")] static extern uint GetCurrentThreadId();
    [DllImport("kernel32")] static extern uint WTSGetActiveConsoleSessionId();
    [DllImport("user32")] static extern IntPtr GetProcessWindowStation();
    [DllImport("user32")] static extern IntPtr GetThreadDesktop(uint tid);
    [DllImport("user32")] static extern IntPtr OpenInputDesktop(uint flags,bool inherit,uint access);
    [DllImport("user32")] static extern bool CloseDesktop(IntPtr h);
    [DllImport("user32",CharSet=CharSet.Unicode)] static extern bool GetUserObjectInformation(IntPtr h,int n,StringBuilder value,int bytes,out int used);
    [DllImport("wtsapi32",CharSet=CharSet.Unicode)] static extern bool WTSQuerySessionInformation(IntPtr srv,int id,int type,out IntPtr p,out int n);
    [DllImport("wtsapi32")] static extern void WTSFreeMemory(IntPtr p);
    [DllImport("user32")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32")] static extern IntPtr WindowFromPoint(Point p);
    [DllImport("user32")] static extern IntPtr GetAncestor(IntPtr h,uint n);
    [DllImport("user32")] static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32")] static extern bool SetProcessDpiAwarenessContext(IntPtr h);
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
    [DllImport("kernel32")] static extern IntPtr OpenProcess(uint access,bool inherit,uint pid);
    [DllImport("kernel32")] static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32",CharSet=CharSet.Unicode)] static extern bool QueryFullProcessImageName(IntPtr h,uint flags,StringBuilder path,ref int len);
    static string ObjectName(IntPtr handle) {
        var b=new StringBuilder(260);int n;
        return handle!=IntPtr.Zero && GetUserObjectInformation(handle,2,b,b.Capacity*2,out n)?b.ToString():null;
    }
    // Only inspect scalar state, never marshal session names/users/other fields.
    // In the 64-bit SDK WTSINFOEXW.Data is 8-byte aligned. Cross-check both
    // SessionId and WTS_CONNECTSTATE_CLASS before interpreting SessionFlags.
    static void Session(int id,out int state,out int flag) {
        state=flag=-1; IntPtr p;int n;
        if(WTSQuerySessionInformation(IntPtr.Zero,id,8,out p,out n))try {
            if(n>=4)state=Marshal.ReadInt32(p);
        } finally { WTSFreeMemory(p); }
        if(WTSQuerySessionInformation(IntPtr.Zero,id,25,out p,out n))try {
            if(n>=20 && Marshal.ReadInt32(p,0)==1 && Marshal.ReadInt32(p,8)==id && Marshal.ReadInt32(p,12)==state)
                flag=Marshal.ReadInt32(p,16);
        } finally { WTSFreeMemory(p); }
    }
    // Check only the single window occluding our own fixture and the actual
    // foreground. Emit NO process names/paths/ids unless mapped to a known
    // OS category below; candidate OS files are signature-checked by the wrapper.
    static readonly string[] SystemPaths={
        @"SystemApps\Microsoft.LockApp_cw5n1h2txyewy\LockApp.exe",@"System32\LogonUI.exe",
        @"System32\consent.exe",@"System32\CredentialUIBroker.exe",
        @"SystemApps\Microsoft.Windows.CloudExperienceHost_cw5n1h2txyewy\CloudExperienceHostBroker.exe",
        @"System32\oobe\UserOOBEBroker.exe"
    };
    static int SystemBlocker(IntPtr window) {
        if(window==IntPtr.Zero)return -1;
        uint pid;GetWindowThreadProcessId(window,out pid);IntPtr p=OpenProcess(0x1000,false,pid);
        if(p==IntPtr.Zero)return -1;
        try {
            var b=new StringBuilder(512);int n=b.Capacity;
            if(!QueryFullProcessImageName(p,0,b,ref n))return -1;
            string win=Environment.GetFolderPath(Environment.SpecialFolder.Windows);
            for(int i=0;i<SystemPaths.Length;i++)if(String.Equals(b.ToString(),Path.Combine(win,SystemPaths[i]),StringComparison.OrdinalIgnoreCase))return i;
            return -1;
        }finally {CloseHandle(p);}
    }
    static void Result(string state){Console.WriteLine("CAPABILITY="+state);}
    sealed class Fixture:Form{protected override bool ShowWithoutActivation{get{return true;}}}
    [STAThread] public static int Main() {
        if(Environment.GetEnvironmentVariable("SMOOTH_DISPOSABLE_DESKTOP_DIAGNOSTIC")!="true" ||
           Environment.GetEnvironmentVariable("RUNNER_ENVIRONMENT")!="github-hosted")return 2;
        SetProcessDpiAwarenessContext(new IntPtr(-4));
        int s=Process.GetCurrentProcess().SessionId,state,flag;Session(s,out state,out flag);
        string station=ObjectName(GetProcessWindowStation()),thread=ObjectName(GetThreadDesktop(GetCurrentThreadId()));
        var input=OpenInputDesktop(0,false,1);string active=null;
        if(input!=IntPtr.Zero)try{active=ObjectName(input);}finally{CloseDesktop(input);}
        bool local=String.Equals(station,"WinSta0",StringComparison.OrdinalIgnoreCase),
             def=String.Equals(active,"Default",StringComparison.OrdinalIgnoreCase),
             same=thread!=null && active!=null && String.Equals(thread,active,StringComparison.OrdinalIgnoreCase);
        Console.WriteLine("Session status: active-console match={0}, WTS state={1}, WTS lock flag={2}, interactive station={3}, input readable={4}, default input={5}, thread matches input={6}",
            (uint)s==WTSGetActiveConsoleSessionId(),state,flag,station==null?"unknown":local.ToString(),active!=null,def,same);
        if(station!=null && !local){Result("unavailable-noninteractive-station");return 0;}
        if(state==4){Result("unavailable-disconnected-session");return 0;}
        if(flag==0){Result("unavailable-locked-session");return 0;}
        if(thread!=null && active!=null && (!same||!def)){Result("unavailable-other-input-desktop");return 0;}
        if(!same||!def||!local){Result("inconclusive");return 0;}
        Application.EnableVisualStyles();
        var area=Screen.PrimaryScreen.WorkingArea;
        using(var f=new Fixture()){
            f.Text="Synthetic client capability"; f.AutoScaleMode=AutoScaleMode.None;f.ShowInTaskbar=false;
            f.StartPosition=FormStartPosition.Manual;f.Bounds=new Rectangle(area.Left+area.Width/2-75,area.Top+area.Height/2-45,150,90);
            f.TopMost=true; f.Show();
            var timer=Stopwatch.StartNew();bool seenHit=false,seenFocus=false,asked=false;int repeated=0,prior=-1;
            while(timer.ElapsedMilliseconds<4000){
                Application.DoEvents();
                var a=f.RectangleToScreen(f.ClientRectangle);
                IntPtr hit=GetAncestor(WindowFromPoint(new Point(a.Left+a.Width/2,a.Top+a.Height/2)),2);
                IntPtr otherHit=GetAncestor(WindowFromPoint(new Point(a.Left+a.Width/3,a.Top+a.Height/3)),2);
                IntPtr front=GetForegroundWindow();
                bool ours=hit==f.Handle&&otherHit==f.Handle; seenHit|=ours;seenFocus|=front==f.Handle;
                if(ours&&front==f.Handle){Console.WriteLine("Independent synthetic client owns both hit points and foreground.");Result("interactive");return 0;}
                // No mouse or keyboard is injected, even on our own surface.
                if(!asked&&timer.ElapsedMilliseconds>400){asked=true;SetForegroundWindow(f.Handle);}
                int block=hit==otherHit && hit!=f.Handle && hit!=IntPtr.Zero && hit==front?SystemBlocker(hit):-1;
                repeated=block>=0 && prior==block?repeated+1:0;prior=block;
                Thread.Sleep(100);
            }
            Console.WriteLine("Independent synthetic window (no input): own hit observed={0}, own foreground observed={1}, same known OS blocker repeatedly={2}",seenHit,seenFocus,repeated>=10);
            Result(!seenHit&&!seenFocus&&repeated>=10?"candidate-os-"+prior:"inconclusive");
        }
        return 0;
    }
}
'@
try {
    $cs=Join-Path $root 'probe.cs'; $exe=Join-Path $root 'probe.exe'
    [IO.File]::WriteAllText($cs,$source)
    $csc=Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    & $csc /nologo /warnaserror+ /platform:x64 /target:exe "/out:$exe" /reference:System.Windows.Forms.dll /reference:System.Drawing.dll $cs
    if($LASTEXITCODE -ne 0){throw 'Capability fixture did not compile'}
    $lines=@(& $exe)
    if($LASTEXITCODE -ne 0){throw 'Capability fixture did not finish'}
    $lines | Where-Object {$_ -notmatch '^CAPABILITY='} | Write-Host
    $match=@($lines | Where-Object {$_ -match '^CAPABILITY='})
    if($match.Count -ne 1){throw 'Ambiguous capability result'}
    $type=$match[0].Substring(11)
    if($type -match '^candidate-os-([0-5])$'){
        # A normal foreground app (including Explorer) is never enough. Two
        # separately hit points and the foreground must be the same known OS
        # blocker for repeated observations, verified against the OS publisher.
        $i=[int]$Matches[1]
        $paths=@('SystemApps\Microsoft.LockApp_cw5n1h2txyewy\LockApp.exe','System32\LogonUI.exe',
            'System32\consent.exe','System32\CredentialUIBroker.exe',
            'SystemApps\Microsoft.Windows.CloudExperienceHost_cw5n1h2txyewy\CloudExperienceHostBroker.exe','System32\oobe\UserOOBEBroker.exe')
        $sig=Get-AuthenticodeSignature -LiteralPath (Join-Path $env:WINDIR $paths[$i])
        $type='inconclusive'
        if($sig.Status -eq 'Valid' -and $sig.SignerCertificate.Subject -match '(?:^|, )CN=Microsoft (?:Windows(?: Publisher)?|Corporation)(?:,|$)'){
            $type=@('unavailable-system-lock-ui','unavailable-system-logon-ui','unavailable-system-consent-ui',
                'unavailable-system-credential-ui','unavailable-system-setup-ui','unavailable-system-setup-ui')[$i]
        }
    }
    $allowed=@('interactive','inconclusive','unavailable-noninteractive-station','unavailable-disconnected-session',
        'unavailable-locked-session','unavailable-other-input-desktop','unavailable-system-lock-ui',
        'unavailable-system-logon-ui','unavailable-system-consent-ui','unavailable-system-credential-ui','unavailable-system-setup-ui')
    if($type -notin $allowed){throw 'Invalid capability result'}
    Write-Host "Independent client capability: $type"
    if($env:GITHUB_OUTPUT){[IO.File]::AppendAllText($env:GITHUB_OUTPUT,"input=$type`n")}
} finally {
    if(Test-Path -LiteralPath $root){Remove-Item -LiteralPath $root -Recurse -Force}
}
