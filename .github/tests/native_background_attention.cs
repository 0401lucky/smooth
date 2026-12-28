// Only independent native shell messages and the candidate's own UIA states.
// Never send keys/pointer, set foreground, force topmost, or capture the screen.
using System;
using System.Diagnostics;
using System.Drawing;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Automation;
using System.Windows.Forms;
[assembly: AssemblyTitle("SmoothAttentionFixture")]

static class BackgroundProbe {
    [DllImport("user32")] static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32")] static extern bool RegisterShellHookWindow(IntPtr h);
    [DllImport("user32")] static extern bool DeregisterShellHookWindow(IntPtr h);
    [DllImport("user32", CharSet=CharSet.Unicode)] static extern uint RegisterWindowMessage(string name);
    [DllImport("user32")] static extern bool FlashWindowEx(ref FlashInfo info);
    [DllImport("user32")] static extern bool IsWindow(IntPtr h);
    [StructLayout(LayoutKind.Sequential)] struct FlashInfo { public uint size; public IntPtr hwnd; public uint flags, count, timeout; }

    const string Name = "SmoothAttentionFixture";
    static int smoothPid;
    static Background first, second;
    static Form dispatcher;
    static Icon artwork;
    static IntPtr watched, sibling;
    static int flashes, siblingFlashes, redraws;
    static Exception failed;

    sealed class Listener : NativeWindow, IDisposable {
        readonly uint message = RegisterWindowMessage("SHELLHOOK");
        public Listener() {
            CreateHandle(new CreateParams { Caption = "Independent synthetic background shell listener" });
            Need(message != 0 && RegisterShellHookWindow(Handle), "independent ShellHook registration failed");
        }
        protected override void WndProc(ref Message m) {
            if(m.Msg == message) {
                if(m.WParam.ToInt64() == 0x8006) {
                    if(m.LParam == watched) Interlocked.Increment(ref flashes);
                    if(m.LParam == sibling) Interlocked.Increment(ref siblingFlashes);
                }
                if(m.WParam.ToInt64() == 6 && (m.LParam == watched || m.LParam == sibling))
                    Interlocked.Increment(ref redraws);
            }
            base.WndProc(ref m);
        }
        public void Dispose() { DeregisterShellHookWindow(Handle); DestroyHandle(); }
    }

    // Ordinary visible, unowned taskbar windows, shown without activating.
    // No WS_EX_NOACTIVATE, tool/overlay, or special privileges. They can
    // participate in the real taskbar just like another ordinary app.
    sealed class Background : Form {
        protected override bool ShowWithoutActivation { get { return true; } }
        protected override CreateParams CreateParams {
            get { var p=base.CreateParams; p.ExStyle|=0x00040000; return p; } // WS_EX_APPWINDOW
        }
    }
    static Background Open(string title,int lane) {
        Rectangle screen=Screen.PrimaryScreen.WorkingArea;
        int w=Math.Min(156,Math.Max(48,screen.Width/3-18)), h=Math.Min(96,Math.Max(48,screen.Height/4));
        var f=new Background { Text=title, AutoScaleMode=AutoScaleMode.None, StartPosition=FormStartPosition.Manual,
            Bounds=new Rectangle(screen.Left+screen.Width*(2*lane+1)/6-w/2,screen.Top+(screen.Height-h)*2/3,w,h),
            ShowInTaskbar=true, Icon=artwork, BackColor=Color.SteelBlue };
        if(lane==0) watched=f.Handle; else sibling=f.Handle;
        f.Show();
        Need(f.Visible,"own background form did not become visible");
        return f;
    }
    static void Close(ref Background window, ref IntPtr handle) {
        IntPtr old=handle;
        window.Close(); window.Dispose(); window=null; handle=IntPtr.Zero;
        Need(!IsWindow(old),"closed synthetic form did not release its HWND");
    }
    static void Need(bool ok,string why) { if(!ok) throw new Exception(why); }
    static void Ui(Action action) { dispatcher.Invoke(action); }
    static void BackgroundOnly() {
        IntPtr active=GetForegroundWindow(); // compare only our known HWNDs; never inspect others
        Need(active==IntPtr.Zero || (active!=watched && active!=sibling),"a synthetic requester became foreground; background-only conditions invalid");
    }
    static void Until(Func<bool> ok,int ms,string why) {
        var t=Stopwatch.StartNew();
        do {
            BackgroundOnly();
            if(ok()) return;
            Thread.Sleep(70);
        } while(t.ElapsedMilliseconds<ms);
        throw new Exception(why);
    }
    static bool HasState(int count,bool alerted) {
        string name=Name+", "+count+(count==1?" window":" windows")+(alerted?", Requests your attention":"");
        // Match only the exact synthetic application's expected accessible name
        // on Smooth's PID-owned surfaces; don't read other app names or titles.
        var query=new AndCondition(new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.Button),
            new PropertyCondition(AutomationElement.NameProperty,name));
        IntPtr h=IntPtr.Zero;
        while((h=FindWindowEx(IntPtr.Zero,h,"SmoothShell",null))!=IntPtr.Zero) {
            uint pid; GetWindowThreadProcessId(h,out pid);
            if(pid!=smoothPid) continue;
            try {
                if(AutomationElement.FromHandle(h).FindFirst(TreeScope.Descendants,query)!=null) return true;
            } catch(ElementNotAvailableException) { /* compositor layout changed; retry */ }
        }
        return false;
    }
    static void State(int windows,bool marked,string stage) {
        Until(()=>HasState(windows,marked) && !HasState(windows,!marked),11000,
              stage+": expected own Smooth accessible state absent (windows="+windows+", mark="+marked+")");
    }
    static void SteadyState(int windows,bool marked,int milliseconds,string stage) {
        State(windows,marked,stage);
        var t=Stopwatch.StartNew();
        do {
            BackgroundOnly();
            Need(HasState(windows,marked) && !HasState(windows,!marked),stage+": accessible state changed");
            Thread.Sleep(95);
        } while(t.ElapsedMilliseconds<milliseconds);
    }

    // Real Explorer COM progress/overlay. This is neither unread information
    // nor attention. All methods target our own synthesized taskbar item.
    [ComImport,Guid("EA1AFB91-9E28-4B86-90E9-9E9F8A5EEFAF"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface Taskbar3 {
        void HrInit(); void AddTab(IntPtr h); void DeleteTab(IntPtr h); void ActivateTab(IntPtr h); void SetActiveAlt(IntPtr h);
        void MarkFullscreenWindow(IntPtr h,[MarshalAs(UnmanagedType.Bool)]bool on);
        void SetProgressValue(IntPtr h,ulong value,ulong total); void SetProgressState(IntPtr h,uint state);
        void RegisterTab(IntPtr tab,IntPtr main); void UnregisterTab(IntPtr tab);
        void SetTabOrder(IntPtr tab,IntPtr before); void SetTabActive(IntPtr tab,IntPtr main,uint reserved);
        void ThumbBarAddButtons(IntPtr h,uint n,IntPtr buttons); void ThumbBarUpdateButtons(IntPtr h,uint n,IntPtr buttons);
        void ThumbBarSetImageList(IntPtr h,IntPtr images);
        void SetOverlayIcon(IntPtr h,IntPtr icon,[MarshalAs(UnmanagedType.LPWStr)]string description);
    }
    static void Overlay(bool on) {
        var type=Type.GetTypeFromCLSID(new Guid("56FDF344-FD6D-11D0-958A-006097C9A090"),true);
        var bar=(Taskbar3)Activator.CreateInstance(type);
        try {
            bar.HrInit(); bar.SetProgressState(watched,on?2u:0u);
            if(on) bar.SetProgressValue(watched,34,100);
            bar.SetOverlayIcon(watched,on?SystemIcons.Information.Handle:IntPtr.Zero,on?"Synthetic progress":"");
        } finally { Marshal.FinalReleaseComObject(bar); }
    }
    static void Flag(IntPtr h) {
        uint p; GetWindowThreadProcessId(h,out p);
        Need(p==(uint)Process.GetCurrentProcess().Id && (h==watched || h==sibling),"not our own synthetic requester");
        BackgroundOnly();
        var f=new FlashInfo{size=(uint)Marshal.SizeOf(typeof(FlashInfo)),hwnd=h,flags=2,count=1,timeout=800};
        FlashWindowEx(ref f); // Native FLASHW_TRAY; return value is *previous* caption state.
    }
    static void SignalOne(string stage) {
        int old=Volatile.Read(ref flashes);
        Flag(watched);
        Until(()=>Volatile.Read(ref flashes)>old,4000,stage+": independent observer received no real HSHELL_FLASH; actual OS -> product path cannot be assessed");
        Console.WriteLine(stage+": independent listener received real HSHELL_FLASH on synthetic A");
    }
    static void Test() {
        State(2,false,"initial two background windows");
        int old=Volatile.Read(ref flashes),otherOld=Volatile.Read(ref siblingFlashes),beforeRedraw=Volatile.Read(ref redraws);
        using(var tray=new NotifyIcon()) {
            Ui(()=>{ tray.Icon=SystemIcons.Information; tray.Visible=true; tray.Icon=SystemIcons.Application; });
            try { SteadyState(2,false,650,"actual NIM_CHANGE notification-area icon"); }
            finally { Ui(()=>tray.Visible=false); }
        }
        Ui(()=>{ first.Text="Synthetic title revised"; first.Invalidate(); first.Update(); Overlay(true); });
        try { SteadyState(2,false,900,"title/redraw and documented progress/overlay"); }
        finally { Ui(()=>Overlay(false)); }
        Need(Volatile.Read(ref flashes)==old && Volatile.Read(ref siblingFlashes)==otherOld,
             "an ordinary negative control caused a real shell attention request, invalid control");
        Console.WriteLine("Actual tray change, title/redraw, progress and overlay: unmarked; {0} shell redraw events",Volatile.Read(ref redraws)-beforeRedraw);

        SignalOne("Single requester");
        SteadyState(2,true,2600,"marked state remains beyond the pulse interval without physical input");
        SignalOne("Repeated requester");
        SteadyState(2,true,300,"repeated real flash stays marked");
        Ui(()=>Close(ref first,ref watched));
        State(1,false,"destroy sole requester while sibling remains");
        Console.WriteLine("Sole requesting window destroyed: remaining grouped button cleared without input");

        Ui(()=>first=Open("Synthetic alert A replacement",0));
        State(2,false,"new fixture window after destroy");
        SignalOne("Two requesters / first");
        State(2,true,"first requester marked in new group");
        otherOld=Volatile.Read(ref siblingFlashes); Flag(sibling);
        Until(()=>Volatile.Read(ref siblingFlashes)>otherOld,4000,"independent observer received no real HSHELL_FLASH for synthetic B");
        Console.WriteLine("Second real requester delivered HSHELL_FLASH on its distinct HWND");
        // Stay on the known group until Smooth has processed B, without input.
        SteadyState(2,true,650,"two requests");
        Ui(()=>Close(ref first,ref watched));
        State(1,true,"destroy first requester, second request still active");
        Ui(()=>first=Open("Synthetic neutral window",0));
        State(2,true,"unrelated new HWND does not acknowledge the surviving request");
        Ui(()=>Close(ref second,ref sibling));
        State(1,false,"destroy second requester, neutral sibling still present");
        SteadyState(1,false,900,"no stale alert after all requesting HWNDs destroyed");
        Console.WriteLine("Both distinct HWNDs requested attention; destroying one preserved the other's mark; destroying the last cleared the surviving button.");
        Console.WriteLine("Win11 actual ShellHook -> actual Smooth UIA state validated without input. Foreground acknowledgement, physical hover/click and live pixels NOT tested here.");
    }

    [STAThread]
    public static int Main(string[] args) {
        try {
            Need(Environment.GetEnvironmentVariable("SMOOTH_DISPOSABLE_BACKGROUND_ATTENTION")=="true" &&
                Environment.GetEnvironmentVariable("GITHUB_ACTIONS")=="true" &&
                Environment.GetEnvironmentVariable("GITHUB_REPOSITORY")=="0401lucky/smooth" &&
                Environment.GetEnvironmentVariable("RUNNER_ENVIRONMENT")=="github-hosted" &&
                Environment.GetEnvironmentVariable("RUNNER_ARCH")=="ARM64" &&
                Environment.GetEnvironmentVariable("GITHUB_REF")=="refs/heads/aries/arm64-input-diagnosis-061","isolated actual hosted Win11 QA only");
            Need(args.Length==1 && int.TryParse(args[0],out smoothPid),"expected own Smooth PID");
            SetProcessDpiAwarenessContext(new IntPtr(-4));
            Application.EnableVisualStyles();
            artwork=Icon.ExtractAssociatedIcon(Assembly.GetExecutingAssembly().Location);
            Need(artwork!=null,"missing synthetic fixture art");
            using(dispatcher=new Form()) using(var listener=new Listener()) {
                Need(dispatcher.Handle!=IntPtr.Zero,"no worker dispatcher");
                try {
                    first=Open("Synthetic alert A",0); second=Open("Synthetic alert B",1);
                    var worker=new Thread(()=>{
                        try { Test(); } catch(Exception ex) { failed=ex; }
                        finally { Ui(()=>Application.ExitThread()); }
                    });
                    worker.SetApartmentState(ApartmentState.MTA); worker.Start(); Application.Run(); worker.Join(4000);
                    if(failed!=null) throw failed;
                } finally {
                    if(first!=null) Close(ref first,ref watched);
                    if(second!=null) Close(ref second,ref sibling);
                    artwork.Dispose();
                }
            }
            return 0;
        } catch(Exception ex) { Console.Error.WriteLine(ex.ToString()); return 1; }
    }
}
