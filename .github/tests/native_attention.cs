// Native Windows shell signals in, real compositor pixels out. See native_attention.py.
// No fabricated shell events. Only the fixture's own windows receive input.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading;
using System.Text;
using System.Windows.Automation;
using System.Windows.Forms;
[assembly: AssemblyTitle("SmoothAttentionFixture")]

static class AttentionProbe {
    [DllImport("user32")] static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32")] static extern IntPtr WindowFromPoint(Point pt);
    [DllImport("user32")] static extern IntPtr GetAncestor(IntPtr h, uint flags);
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint flags);
    [DllImport("user32")] static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    [DllImport("user32")] static extern bool GetWindowRect(IntPtr h, out Box r);
    [DllImport("user32")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32")] static extern bool IsIconic(IntPtr h);
    [DllImport("user32")] static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32")] static extern IntPtr GetWindowLongPtrW(IntPtr h,int i);
    [DllImport("user32")] static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32")] static extern IntPtr OpenInputDesktop(uint flags,bool inherit,uint access);
    [DllImport("user32")] static extern bool CloseDesktop(IntPtr h);
    [DllImport("user32",CharSet=CharSet.Unicode)] static extern bool GetUserObjectInformation(IntPtr h,int n,StringBuilder value,int bytes,out int used);
    [DllImport("dwmapi")] static extern int DwmGetWindowAttribute(IntPtr h,uint a,out int value,int bytes);
    [DllImport("user32")] static extern bool RegisterShellHookWindow(IntPtr h);
    [DllImport("user32")] static extern bool DeregisterShellHookWindow(IntPtr h);
    [DllImport("user32", CharSet=CharSet.Unicode)] static extern uint RegisterWindowMessage(string name);
    [DllImport("user32")] static extern bool FlashWindowEx(ref FlashInfo info);
    [DllImport("user32")] static extern bool SystemParametersInfo(uint action, uint param, out int value, uint change);
    [StructLayout(LayoutKind.Sequential)] struct Box { public int left, top, right, bottom; }
    [StructLayout(LayoutKind.Sequential)] struct FlashInfo { public uint size; public IntPtr hwnd; public uint flags, count, timeout; }
    const string Name = "SmoothAttentionFixture";
    static Form first, second, dispatcher;
    static Icon artwork;
    static IntPtr watched, sibling; static int flashes, siblingFlashes, redraws;
    static Exception testFailure;
    static int smoothPid;

    sealed class Listener : NativeWindow, IDisposable {
        readonly uint shell = RegisterWindowMessage("SHELLHOOK");
        public Listener() {
            CreateHandle(new CreateParams { Caption = "Smooth fixture observer" });
            Need(shell != 0 && RegisterShellHookWindow(Handle), "could not listen for documented shell notifications");
        }
        protected override void WndProc(ref Message m) {
            if (m.Msg == shell) {
                if (m.WParam.ToInt64() == 6 && m.LParam == watched) Interlocked.Increment(ref redraws);
                if (m.WParam.ToInt64() == 0x8006 && m.LParam == watched) Interlocked.Increment(ref flashes);
                if (m.WParam.ToInt64() == 0x8006 && m.LParam == sibling) Interlocked.Increment(ref siblingFlashes);
            }
            base.WndProc(ref m);
        }
        public void Dispose() { DeregisterShellHookWindow(Handle); DestroyHandle(); }
    }
    static void Need(bool ok, string why) { if (!ok) throw new Exception(why); }
    static void Until(Func<bool> ok, int ms, string why) {
        Stopwatch t = Stopwatch.StartNew();
        while (!ok()) { Need(t.ElapsedMilliseconds < ms, why); Thread.Sleep(40); }
    }
    static Form Window(string title,int lane,bool inBar) {
        // Three disjoint columns below the bar, even on a small or scaled desktop.
        var screen=Screen.PrimaryScreen.WorkingArea;
        int w=Math.Min(156,Math.Max(48,screen.Width/3-18)),h=Math.Min(96,Math.Max(48,screen.Height/4));
        int x=screen.Left+screen.Width*(2*lane+1)/6-w/2,y=screen.Top+(screen.Height-h)*2/3;
        return new Form { Text=title, AutoScaleMode=AutoScaleMode.None, StartPosition=FormStartPosition.Manual,
            Bounds=new Rectangle(x,y,w,h),ShowInTaskbar=inBar,Icon=artwork,BackColor=Color.SteelBlue };
    }
    static void Ui(Action action) { dispatcher.Invoke(action); }
    static bool OnDesktop() {
        IntPtr h=OpenInputDesktop(0,false,1);  // DESKTOP_READOBJECTS only; never switch/unlock.
        if(h==IntPtr.Zero)return false;
        try {
            var name=new StringBuilder(128); int n;
            return GetUserObjectInformation(h,2,name,name.Capacity*2,out n)
                && String.Equals(name.ToString(),"Default",StringComparison.OrdinalIgnoreCase);
        } finally { CloseDesktop(h); }
    }
    static string Kind(IntPtr h,IntPtr target,uint owner) {
        if(h==IntPtr.Zero)return "none";
        if(h==target)return "target";
        uint pid; GetWindowThreadProcessId(h,out pid);
        return pid==owner?"same-fixture":pid==smoothPid?"smooth":"other";
    }
    // Only input to a known, visible and hit-tested fixture. Never click an
    // arbitrary foreground window; never activate a requesting window by API.
    static void Click(IntPtr hwnd,uint expectedPid) {
        uint pid; GetWindowThreadProcessId(hwnd,out pid);
        Need(hwnd!=IntPtr.Zero && pid==expectedPid,"input target is not our fixture");
        Need(OnDesktop(),"No accessible ordinary input desktop; refusing any input");
        bool setup=hwnd!=watched && hwnd!=sibling;
        string role=setup?"foreground anchor":hwnd==watched?"requester A":"requester B";
        var screen=Screen.PrimaryScreen.WorkingArea;
        var elapsed=Stopwatch.StartNew(); bool raised=false,temporaryTop=false;
        bool originallyTop=(GetWindowLongPtrW(hwnd,-20).ToInt64()&8)!=0;
        const uint noActivate=0x0213;  // no move, size, activation or owner-z-order change
        Point p=Point.Empty; Box r=new Box(); string hit="none"; int cloak=-1;
        Need(SetCursorPos(screen.Right-30,screen.Bottom-30),"could not leave an earlier hover preview");
        try {
            while(elapsed.ElapsedMilliseconds<5500) {
                GetWindowThreadProcessId(hwnd,out pid);
                Need(pid==expectedPid,"lost our fixture before activation");
                bool valid=IsWindowVisible(hwnd) && !IsIconic(hwnd) && GetWindowRect(hwnd,out r)
                    && r.right-r.left>=24 && r.bottom-r.top>=24;
                if(valid && DwmGetWindowAttribute(hwnd,14,out cloak,4)==0 && cloak!=0)valid=false;
                if(valid && setup && GetForegroundWindow()==hwnd) {
                    Console.WriteLine("Own foreground anchor already active; verified HWND/PID (no click claimed)");
                    return;
                }
                if(valid) {
                    int w=r.right-r.left,h=r.bottom-r.top;
                    // Re-read after the first show, DPI transition, or Z-order update.
                    var pts=new[]{new Point(r.left+w/2,r.top+h/2),new Point(r.left+w/4,r.top+3*h/4),
                                  new Point(r.left+3*w/4,r.top+3*h/4)};
                    bool found=false;
                    foreach(var q in pts) {
                        if(!screen.Contains(q))continue;
                        var root=GetAncestor(WindowFromPoint(q),2);
                        hit=Kind(root,hwnd,pid);
                        if(root==hwnd){p=q;found=true;break;}
                    }
                    if(found && SetCursorPos(p.X,p.Y) && Cursor.Position==p
                            && GetAncestor(WindowFromPoint(p),2)==hwnd) {
                        GetWindowThreadProcessId(hwnd,out pid);
                        Need(pid==expectedPid,"refusing to click a reused fixture handle");
                        mouse_event(2,0,0,0,UIntPtr.Zero); mouse_event(4,0,0,0,UIntPtr.Zero);
                        Until(()=>GetForegroundWindow()==hwnd,2500,"fixture click did not move foreground: "+role);
                        return;
                    }
                    if(!raised && elapsed.ElapsedMilliseconds>750) {
                        raised=true;
                        Need(SetWindowPos(hwnd,IntPtr.Zero,0,0,0,0,noActivate),"could not expose our test window");
                    } else if(!temporaryTop && !originallyTop && elapsed.ElapsedMilliseconds>1600) {
                        temporaryTop=SetWindowPos(hwnd,new IntPtr(-1),0,0,0,0,noActivate);
                        Need(temporaryTop,"could not temporarily raise our test window");
                    }
                    if(setup && elapsed.ElapsedMilliseconds>3500 && SetForegroundWindow(hwnd)
                            && GetForegroundWindow()==hwnd) {
                        Console.WriteLine("Own setup anchor obtained real foreground by normal Windows request; no click claimed");
                        return;
                    }
                }
                Thread.Sleep(40);
            }
            throw new Exception(String.Format("No safe fixture activation: {0}, rect={1},{2},{3},{4}, work={5}, dpi={6}, visible={7}, minimized={8}, cloaked={9}, foreground={10}, hit={11}",
                role,r.left,r.top,r.right,r.bottom,screen,GetDpiForWindow(hwnd),IsWindowVisible(hwnd),
                IsIconic(hwnd),cloak,Kind(GetForegroundWindow(),hwnd,expectedPid),hit));
        } finally {
            if(temporaryTop)Need(SetWindowPos(hwnd,new IntPtr(-2),0,0,0,0,noActivate),
                                 "failed to restore own temporary Z-order");
        }
    }
    static Rectangle FindButton(int count, bool? marked, bool progress, bool diagnose) {
        string name = Name + ", " + count + (count == 1 ? " window" : " windows");
        if(progress) name += ", 50%";
        var buttons = new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.Button);
        var candidates = new List<Rectangle>();
        IntPtr h = IntPtr.Zero;
        while ((h = FindWindowEx(IntPtr.Zero,h,"SmoothShell",null)) != IntPtr.Zero) {
            uint pid; GetWindowThreadProcessId(h, out pid); if (pid != smoothPid || !IsWindowVisible(h)) continue;
            try {
                foreach (AutomationElement e in AutomationElement.FromHandle(h).FindAll(TreeScope.Descendants, buttons)) {
                    string label=e.Current.Name;
                    if(!label.StartsWith(Name+", ",StringComparison.Ordinal))continue;
                    var b=e.Current.BoundingRectangle;
                    bool hidden=e.Current.IsOffscreen;
                    // The accessible name can append a translated attention status.
                    bool alert = label == name + ", Requests your attention";
                    if(diagnose) {
                        // Only report known synthetic controls, no other windows' text.
                        var safe=System.Text.RegularExpressions.Regex.IsMatch(label,
                            "^SmoothAttentionFixture, [0-9]+ windows?(, [0-9]+%)?(, Requests your attention)?$")
                            ? label : Name+", (unexpected suffix)";
                        Console.Error.WriteLine("Synthetic Smooth UIA candidate: pid={0}, hwnd={1}, label={2}, rect={3}, hidden={4}",
                            pid,h,safe,b,hidden);
                    }
                    if ((label != name && !alert) || marked.HasValue && marked.Value != alert) continue;
                    if (!hidden && b.Width >= 24 && b.Width <= 160 && b.Height >= 24 && b.Height <= 160)
                        candidates.Add(new Rectangle((int)Math.Round(b.Left), (int)Math.Round(b.Top),
                                             (int)Math.Round(b.Width), (int)Math.Round(b.Height)));
                }
            } catch (ElementNotAvailableException) { /* layout changed; try again */ }
        }
        if(diagnose)Console.Error.WriteLine("Expected synthetic label {0}, attention={1}; exact visible targets={2}",name,marked,candidates.Count);
        return candidates.Count==1?candidates[0]:Rectangle.Empty;
    }
    static Rectangle Button(int count, bool? marked = null, bool progress = false) {
        Rectangle b = Rectangle.Empty;
        try {
            Until(() => !(b = FindButton(count,marked,progress,false)).IsEmpty, 12000,
                "Expected unique visible synthetic UIA button: windows="+count+", attention="+marked+", progress="+progress);
        } catch(Exception) {
            FindButton(count,marked,progress,true);
            throw;
        }
        return b;
    }
    // The previous release had a 3.4 DIP dot below the icon. Measure ONLY the sides
    // of the full button, outside both the icon and dot (in physical UIA coordinates).
    static bool ArtworkAt(int x, int y) {
        using(var b=new Bitmap(1,1)) {
            using(var g=Graphics.FromImage(b))
                g.CopyFromScreen(x,y,0,0,b.Size);
            var c=b.GetPixel(0,0);
            return Math.Abs(c.R-50)<16 && Math.Abs(c.G-165)<16 && Math.Abs(c.B-200)<16;
        }
    }
    static int EdgeX(Rectangle r) { return Math.Max(1,(int)Math.Round(r.Width*2.0/38.0)); }
    static int ArtworkEdges(Rectangle r) {
        int y=r.Top+r.Height/2;
        return (ArtworkAt(r.Left+EdgeX(r),y)?1:0) | (ArtworkAt(r.Right-1-EdgeX(r),y)?2:0);
    }
    static void StableArtwork(Rectangle r,int edges,bool hovering,string why) {
        // Inspect the real pointer and the same fully opaque image continuously
        // across multiple compositor frames; a transient frame is not a rest/hover state.
        int steady=0,last=-1; var limit=Stopwatch.StartNew();
        while(steady<5) {
            last=ArtworkEdges(r);
            bool center=ArtworkAt(r.Left+r.Width/2,r.Top+r.Height/2);
            bool inside=r.Contains(Cursor.Position);
            steady=last==edges && center && inside==hovering ? steady+1 : 0;
            Need(limit.ElapsedMilliseconds<2500,why+"; expected edge bits="+edges+", actual="+last+
                 ", center="+center+", pointer inside="+inside);
            Thread.Sleep(40);
        }
    }
    static void Hover(Rectangle r) {
        Point p=new Point(r.Left+r.Width/2,r.Top+r.Height/2);
        Need(SetCursorPos(p.X,p.Y),"could not hover own rendered button");
        uint pid; GetWindowThreadProcessId(GetAncestor(WindowFromPoint(p),2),out pid);
        Need(pid==smoothPid,"hover target is not the Smooth input window");
    }
    static double Red(Rectangle rect) {
        long sum=0; int n=0;
        using (var b=new Bitmap(rect.Width,rect.Height)) {
            using (var g=Graphics.FromImage(b)) g.CopyFromScreen(rect.Location,Point.Empty,b.Size,CopyPixelOperation.SourceCopy);
            // At 32-DIP icon size we have three DIP on either side of the
            // 38-DIP target. Sample 2 DIP in; preserve the fully opaque icon.
            int x=EdgeX(rect);
            for (int y=rect.Height*3/10; y<rect.Height*7/10; y++)
                foreach (int k in new[]{x,rect.Width-1-x}) {
                    var c=b.GetPixel(k,y); sum+=2*c.R-c.G-c.B; n++;
                }
        }
        return (double)sum/(2*n);
    }
    // Native COM inheritance order: ITaskbarList, ITaskbarList2 and ITaskbarList3.
    // The fixture uses only documented shell methods on windows it created.
    [ComImport, Guid("EA1AFB91-9E28-4B86-90E9-9E9F8A5EEFAF"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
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
    static void Overlay(IntPtr hwnd, bool on) {
        var cls=Type.GetTypeFromCLSID(new Guid("56FDF344-FD6D-11D0-958A-006097C9A090"),true);
        var bar=(Taskbar3)Activator.CreateInstance(cls);
        try {
            bar.HrInit();
            bar.SetProgressState(hwnd,on?2u:0u);  // normal progress, not error/attention
            if(on) bar.SetProgressValue(hwnd,1,2); // exactly half, even in the OS's integer encoding
            bar.SetOverlayIcon(hwnd,on?SystemIcons.Information.Handle:IntPtr.Zero,on?"Synthetic status":"");
        } finally { Marshal.FinalReleaseComObject(bar); }
    }
    static void Flash(IntPtr target) {
        var f = new FlashInfo { size=(uint)Marshal.SizeOf(typeof(FlashInfo)), hwnd=target, flags=2, count=1, timeout=800 };
        // Return value is the window's previous activation state, NOT success.
        FlashWindowEx(ref f);
    }
    static List<double> Samples(Rectangle rect, int ms) {
        var vals=new List<double>(); var t=Stopwatch.StartNew();
        do { vals.Add(Red(rect)); Thread.Sleep(50); } while(t.ElapsedMilliseconds<ms);
        return vals;
    }
    // A simple fade-in also has a large range. Require a high-low-high shape
    // in the area *outside* the app icon to prove a perceptible pulse.
    static double PulseDepth(List<double> samples) {
        double before=samples[0], depth=0;
        for (int i=1;i<samples.Count-1;i++) {
            double after=samples.Skip(i+1).Max();
            depth=Math.Max(depth,Math.Min(before,after)-samples[i]);
            before=Math.Max(before,samples[i]);
        }
        return depth;
    }
    static void Test(IntPtr a, IntPtr b, int myPid, Process anchor, bool takeoverProgress) {
        var anchorTitle="Smooth test foreground "+myPid;
        IntPtr holder=IntPtr.Zero;
        Until(()=> (holder=FindWindowEx(IntPtr.Zero,IntPtr.Zero,null,anchorTitle))!=IntPtr.Zero, 7500,"no foreground fixture");
        Click(holder,(uint)anchor.Id);
        Rectangle rect=Button(2);
        Thread.Sleep(900);  // slot movements and initial icon load
        rect=Button(2,false);
        Until(()=>ArtworkAt(rect.Left+rect.Width/2, rect.Top+rect.Height/2),7000,"actual synthetic app artwork was not visible in the selected Smooth button");
        double idle=Samples(rect,350).Average();
        int old=Volatile.Read(ref flashes);
        // A notification-area icon change is real but isn't a taskbar flash.
        using (var tray=new NotifyIcon()) {
            Ui(()=> { tray.Icon=SystemIcons.Information; tray.Visible=true; tray.Icon=SystemIcons.Application; });
            Need(Samples(rect,450).Max()<idle+12 && Volatile.Read(ref flashes)==old,"tray icon unexpectedly requested attention");
            Ui(()=>tray.Visible=false);
        }
        int initialRedraw=Volatile.Read(ref redraws);
        Ui(()=> { first.Text="Synthetic title changed"; first.Invalidate(); first.Update(); Overlay(a,true); });
        try {
            Need(Samples(rect,500).Max()<idle+12 && Volatile.Read(ref flashes)==old,"redraw, progress or overlay was mistaken for attention");
            rect=Button(2,false,takeoverProgress);
            Need(Samples(rect,350).Max()<idle+12 && Volatile.Read(ref flashes)==old,
                "the visible progress/overlay state was mistaken for attention");
            if(takeoverProgress)Console.WriteLine("Actual replacement-mode ITaskbarList3 reports 50% in the owned UIA button, no attention");
            Console.WriteLine("Real title/paint/ITaskbarList3 progress and overlay: no flash, observed shell redraws {0}",
                Volatile.Read(ref redraws)-initialRedraw);
        } finally { Ui(()=>Overlay(a,false)); }
        rect=Button(2,false); // native progress must disappear after clearing it
        if(takeoverProgress)Console.WriteLine("Actual replacement-mode progress removed from the owned UIA button");
        Flash(a);
        Until(()=>Volatile.Read(ref flashes)>old,3500,"actual FlashWindowEx did not cause HSHELL_FLASH for the test HWND");
        var wave=Samples(rect,2450);
        var still=Samples(rect,700);
        int animated;
        Need(SystemParametersInfo(0x1042,0,out animated,0) && !SystemInformation.HighContrast,"need ordinary desktop theme for red pixels");
        // On an animation-enabled desktop we must see modulation; with reduced
        // motion we require a real steady full-button mark, not a moving dot.
        Console.WriteLine("Two edges after real OS request: baseline={0:F1} wave={1:F1}..{2:F1} hold={3:F1}..{4:F1}",
            idle,wave.Min(),wave.Max(),still.Min(),still.Max());
        Need(still.Min()>Math.Max(14,idle+16),"no persistent, full-button red highlight after flash");
        Need(still.Max()-still.Min()<9,"continuous animation after settling");
        double pulse=PulseDepth(wave);
        if (animated!=0) Need(pulse>9,"no high-low-high pulse with system animation enabled");
        else Need(pulse<9,"pulsed despite reduced motion");
        Need(GetForegroundWindow()==holder,"receiving a flash stole foreground");
        Console.WriteLine("Live HSHELL_FLASH received; button={0}x{1}, idle={2:F1}, animated={3}, wave={4:F1}..{5:F1}, hold={6:F1}..{7:F1}, pulse depth={8:F1}",
            rect.Width,rect.Height,idle,animated,wave.Min(),wave.Max(),still.Min(),still.Max(),pulse);
        old=Volatile.Read(ref flashes);
        Flash(a);
        var repeat=Samples(rect,1200);
        Need(repeat.Max()-repeat.Min()<9 && repeat.Min()>idle+16,"repeated request restarted/cleared a settled full button");
        Console.WriteLine("Repeated FlashWindowEx on held mark: {0} additional OS flash event(s), remained steady",
            Volatile.Read(ref flashes)-old);
        Hover(rect);
        Thread.Sleep(250); // allow the real hover visual to settle, without a click
        Need(Samples(rect,250).Min()>idle+16 && GetForegroundWindow()==holder,
             "hover erased the full-button visual or activated the app");
        Console.WriteLine("Both edges of the held plate remained visible on centred hover of a fully opaque 32-DIP icon");
        Click(b,(uint)myPid); Thread.Sleep(240);
        Need(Red(Button(2,true))>idle+16,"activating a sibling cleared its group's attention");
        Click(a,(uint)myPid);
        Until(()=>Red(rect)<idle+10,3000,"activation of the actual requesting window did not clear the highlight");
        rect=Button(2,false);
        StableArtwork(rect,0,false,"unhovered icon did not return to its original size and leave BOTH edges clear");
        Hover(rect);
        if (animated!=0) {
            StableArtwork(rect,3,true,"ordinary hover did not restore magnification across BOTH edges after acknowledgement");
            Console.WriteLine("Cleared button restored ordinary hover magnification of the same 32-DIP icon");
        } else {
            StableArtwork(rect,0,true,"ordinary hover magnified despite reduced motion");
        }
        Click(holder,(uint)anchor.Id);
        old=Volatile.Read(ref flashes); int otherOld=Volatile.Read(ref siblingFlashes);
        Flash(a); Flash(b);
        Until(()=>Volatile.Read(ref flashes)>old && Volatile.Read(ref siblingFlashes)>otherOld,3500,"both windows did not signal through the shell");
        Button(2,true); Click(a,(uint)myPid); Thread.Sleep(250);
        Need(Red(Button(2,true))>idle+16,"activating the first requester cleared the second");
        Click(b,(uint)myPid); Button(2,false);
        Click(holder,(uint)anchor.Id); old=Volatile.Read(ref flashes);
        Flash(a); Flash(a);
        Until(()=>Volatile.Read(ref flashes)>old && Red(rect)>idle+16,3500,"second real alert not visible");
        // Close only our alerted form. The second window keeps the app button present.
        Ui(()=>first.Close()); rect=Button(1,false);
        Until(()=>Red(rect)<idle+10,3000,"closing the requesting window left a stale grouped alert");
        Need(GetForegroundWindow()==holder,"attention stole focus");
        Console.WriteLine("Sibling foreground retained highlight; requesting-window foreground and destruction cleared it; tray change remained unmarked.");
    }
    [STAThread]
    public static int Main(string[] args) {
        try {
            Need(Environment.GetEnvironmentVariable("SMOOTH_DISPOSABLE_ATTENTION")=="true" &&
                Environment.GetEnvironmentVariable("RUNNER_ENVIRONMENT")=="github-hosted","hosted test-only");
            SetProcessDpiAwarenessContext(new IntPtr(-4));
            Application.EnableVisualStyles();
            artwork=Icon.ExtractAssociatedIcon(Assembly.GetExecutingAssembly().Location);
            Need(artwork!=null,"missing synthetic artwork");
            if(args.Length==2 && args[0]=="anchor") {
                // The child cannot outlive its fixture after timeout, even on failure.
                var parent=Process.GetProcessById(int.Parse(args[1]));
                using(var f=Window("Smooth test foreground "+args[1],2,false))
                using(var timeout=new System.Windows.Forms.Timer { Interval=400 }) {
                    timeout.Tick+=(s,e)=> { if(parent.HasExited) f.Close(); }; timeout.Start(); Application.Run(f);
                }
                return 0;
            }
            bool takeoverProgress=args.Length==2 && args[1]=="--require-progress";
            Need((args.Length==1 || takeoverProgress) && int.TryParse(args[0],out smoothPid),"expected a Smooth PID");
            int pid=Process.GetCurrentProcess().Id;
            using(first=Window("Synthetic alert A",0,true))
            using(second=Window("Synthetic alert B",1,true))
            using(dispatcher=new Form())
            using(var listener=new Listener())
            using(var anchor=Process.Start(new ProcessStartInfo(Assembly.GetExecutingAssembly().Location, "anchor "+pid)
                { UseShellExecute=false, CreateNoWindow=true })) {
                first.Show(); second.Show();
                Need(dispatcher.Handle!=IntPtr.Zero,"no dispatcher"); watched=first.Handle; sibling=second.Handle;
                Thread worker=new Thread(()=> {
                    try { Test(watched,sibling,pid,anchor,takeoverProgress); }
                    catch(Exception err) { testFailure=err; }
                    finally { Ui(()=>Application.ExitThread()); }
                });
                worker.SetApartmentState(ApartmentState.MTA); worker.Start(); Application.Run(); worker.Join(4000);
                if (!anchor.HasExited) { anchor.Kill(); anchor.WaitForExit(3000); }
                if(testFailure!=null) throw testFailure;
            }
            return 0;
        } catch(Exception err) { Console.Error.WriteLine(err.ToString()); return 1; }
    }
}
