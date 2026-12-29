// Disposable Windows desktop test. All tray requests use the documented shell
// API for our own hidden windows and stock icons. UIA reads only the launched
// Smooth process, its status controls and exact synthetic names. No screen capture, input or IPC
// with a private application's internals is needed.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Automation;
using System.Windows.Forms;

class NativeTrayBoot {
    const string Prefix = "Smooth QA tray startup ", Early = Prefix + "ready", Late = Prefix + "deferred", After = Prefix + "new", Silent = Prefix + "passive", Targeted = Prefix + "direct";
    const uint Add = 0, Modify = 1, Delete = 2, SetVersion = 4;
    const uint Message = 1, Icon = 2, Tip = 4, State = 8, ByGuid = 0x20, ShowTip = 0x80;
    static readonly Guid lateGuid = Guid.NewGuid(); // fresh in this disposable shell
    static readonly uint recreated = RegisterWindowMessage("TaskbarCreated");
    static readonly Dictionary<uint, string> labels = new Dictionary<uint,string> { {1,Early},{2,Late},{3,After},{4,Silent},{5,Targeted} };
    static readonly HashSet<uint> alive = new HashSet<uint>();
    static readonly HashSet<uint> hidden = new HashSet<uint>();
    static Control dispatch;
    static Listener owner, readyReceiver, delayedReceiver, targetedReceiver;
    static IntPtr startingBar;
    static int bootReplay, delayedReplays, firstPhaseReplays, directReplays;
    static Exception uiError;
    static System.Windows.Forms.Timer armDelayed;
    static int finalCode;

    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
    struct Data {
        public uint size; public IntPtr window; public uint id, flags, callback; public IntPtr icon;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst=128)] public string tip;
        public uint state, mask;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst=256)] public string info;
        public uint version;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst=64)] public string title;
        public uint infoFlags; public Guid guid; public IntPtr balloon;
    }
    [DllImport("shell32.dll", CharSet=CharSet.Unicode, EntryPoint="Shell_NotifyIconW")]
    static extern bool Notify(uint operation, ref Data data);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern uint RegisterWindowMessage(string message);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr FindWindow(string cls, string name);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string name);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);

    // Broadcasts do not reach a message-only window. This is a normal tray icon
    // callback HWND. The application uses separate top-level windows to learn of
    // taskbar recreation, modelling two components finishing startup independently.
    class Listener : NativeWindow, IDisposable {
        readonly Action onRecreate;
        public Listener(bool onlyMessages, Action onRecreate) {
            this.onRecreate = onRecreate;
            CreateHandle(new CreateParams { Caption=Prefix+"fixture",
                Parent=onlyMessages ? new IntPtr(-3) : IntPtr.Zero,
                Style=unchecked((int)0x80000000), ExStyle=0x08000080 });
        }
        protected override void WndProc(ref System.Windows.Forms.Message m) {
            if ((uint)m.Msg == recreated && onRecreate != null) {
                try { onRecreate(); } catch (Exception e) { uiError = e; }
            }
            base.WndProc(ref m);
        }
        public void Dispose() { DestroyHandle(); }
    }
    static void Need(bool ok, string message) { if (!ok) throw new Exception(message); }
    static Data Packet(uint id, uint flags) {
        return new Data { size=(uint)Marshal.SizeOf(typeof(Data)), window=id==5?targetedReceiver.Handle:owner.Handle,
            id=id, flags=flags | (id==2 ? ByGuid : 0), callback=0x8000+11,
            icon=SystemIcons.Information.Handle, tip=labels[id], state=hidden.Contains(id)?1u:0u,
            mask=1, info="", title="", infoFlags=0, balloon=IntPtr.Zero, guid=id==2?lateGuid:Guid.Empty };
    }
    static void Put(uint id) {
        Data d = Packet(id, Message|Icon|Tip|State|ShowTip);
        Need(Notify(Add,ref d) || Notify(Modify,ref d), "shell refused owned tray icon registration");
        d = Packet(id,0); d.version=4;
        Need(Notify(SetVersion,ref d), "shell refused callback version");
        alive.Add(id);
    }
    static void Remove(uint id) {
        Data d=Packet(id,0);
        Need(Notify(Delete,ref d),"shell refused deletion");
        alive.Remove(id);
    }
    static void SetHidden(uint id, bool value) {
        if(value) hidden.Add(id); else hidden.Remove(id);
        Data d=Packet(id,State);
        Need(Notify(Modify,ref d),"shell refused hidden-state change");
    }
    static IntPtr Tray() { return FindWindow("Shell_TrayWnd",null); }
    static void EarlyReplay() {
        // Do not confuse unrelated idle-shell broadcasts before startup with
        // the first takeover contact. Background fixture never adjusts Z-order.
        if(Tray()==startingBar && bootReplay==0) return;
        bootReplay++;
        if(alive.Contains(1)) Put(1);
        if(alive.Contains(3)) Put(3);
        if(bootReplay==1) {
            // No deferred icon registration here. Only after this initial
            // enumeration finished does the second component start listening;
            // it will re-add solely in response to an actual later broadcast.
            armDelayed=new System.Windows.Forms.Timer { Interval=160 };
            armDelayed.Tick += delegate {
                armDelayed.Stop(); armDelayed.Dispose(); armDelayed=null;
                delayedReceiver=new Listener(false, delegate {
                    delayedReplays++;
                    if(alive.Contains(2)) Put(2);
                });
            };
            armDelayed.Start();
        }
    }
    static T OnUI<T>(Func<T> f) {
        return (T)dispatch.Invoke(new Func<T>(delegate {
            if (uiError!=null) throw uiError;
            return f();
        }));
    }
    static void OnUI(Action f) { OnUI<int>(delegate { f(); return 0; }); }
    static void Until(Func<bool> check, int ms, string message) {
        Stopwatch sw=Stopwatch.StartNew();
        do {
            if (check()) return;
            Thread.Sleep(120);
        } while (sw.ElapsedMilliseconds<ms);
        throw new TimeoutException(message);
    }
    static List<AutomationElement> Buttons(int pid,string exact) {
        var found=new List<AutomationElement>();
        var onlyThis=new AndCondition(new PropertyCondition(AutomationElement.NameProperty,exact),
            new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.Button));
        IntPtr h=IntPtr.Zero;
        while((h=FindWindowEx(IntPtr.Zero,h,"SmoothShell",null))!=IntPtr.Zero) {
            uint p; GetWindowThreadProcessId(h,out p);
            if(p!=pid || !IsWindowVisible(h)) continue;
            try {
                AutomationElement root=AutomationElement.FromHandle(h);
                if(exact=="Quick settings") {
                    // The button appends network/volume details; restrict its
                    // lookup to Smooth's own status island and never log them.
                    var group=root.FindFirst(TreeScope.Children,new AndCondition(
                        new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.Group),
                        new PropertyCondition(AutomationElement.NameProperty,"Clock and status")));
                    if(group!=null) foreach(AutomationElement e in group.FindAll(TreeScope.Children,
                        new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.Button))) {
                        if(!e.Current.IsOffscreen && e.Current.Name.StartsWith("Quick settings,",StringComparison.Ordinal))
                            found.Add(e);
                    }
                } else foreach(AutomationElement e in root.FindAll(TreeScope.Descendants,onlyThis))
                    if(!e.Current.IsOffscreen) found.Add(e);
            } catch(ElementNotAvailableException) { /* live UI rebuilt */ }
        }
        return found;
    }
    static void OneQuick(int pid) {
        AutomationElement q=null;
        Until(delegate {
            var a=Buttons(pid,"Quick settings");
            if(a.Count!=1) return false; q=a[0]; return true;
        },8000,"owned visible Quick settings button missing");
        ((InvokePattern)q.GetCurrentPattern(InvokePattern.Pattern)).Invoke();
        // This uniquely identifies the Quick page and an available tray list.
        Until(()=>Buttons(pid,"Pin icons").Count==1,9000,"Quick settings did not expose the actual background area");
    }
    static void Count(int pid,string name,int want,int timeout) {
        Until(()=>Buttons(pid,name).Count==want,timeout,
            "Visible synthetic tray button count did not reach "+want+" for "+name);
    }
    // A diagnostic run against the pinned old release may accept this precise
    // assertion (and only this assertion). A lost Quick panel, duplicate
    // icons, process death or fixture fault are not a valid old-release red.
    class DeferredRegistrationMissing : Exception {
        public DeferredRegistrationMissing() : base("Visible synthetic tray button count did not reach 1 for "+Late) {}
    }
    static void Deferred(int pid, bool cold) {
        Stopwatch sw=Stopwatch.StartNew();
        int max=0;
        do {
            int n=Buttons(pid,Late).Count;
            if(n==1) return;
            max=Math.Max(max,n);
            Thread.Sleep(120);
        } while(sw.ElapsedMilliseconds<18500);
        // A UIA/COM query exception must propagate as an infrastructure
        // failure, never be mistaken for the elapsed 18.5-second assertion.
        if(cold && max==0 && Buttons(pid,"Pin icons").Count==1 &&
           Buttons(pid,Early).Count==1 && Buttons(pid,After).Count==1 &&
           OnUI(()=>bootReplay>0 && delayedReceiver!=null && delayedReplays==0))
            throw new DeferredRegistrationMissing();
        throw new TimeoutException("Visible synthetic tray button count did not reach 1 for "+Late);
    }
    static void Phase(int pid,bool cold) {
        // The taskbar can briefly give Z order back to Explorer while the
        // replacement's 2-second maintenance timer is about to raise its
        // receiver. Observe actual shell ownership, never set Z order or
        // synthesize a second TaskbarCreated to make this assertion pass.
        int primarySamples=0;
        Until(delegate {
            uint primary;
            GetWindowThreadProcessId(Tray(),out primary);
            primarySamples=primary==pid?primarySamples+1:0;
            return primarySamples>=2;
        },6500,"the launched Smooth process did not become the stable primary tray receiver");
        Console.Error.WriteLine((cold?"COLD":"WARM")+": primary notification receiver belongs to the launched Smooth");
        Until(()=>OnUI(()=>delayedReceiver!=null),7000,"did not witness the first takeover broadcast");
        OneQuick(pid);
        Count(pid,Early,1,7000); // control: ordinary early registrant
        if(cold) {
            OnUI(()=>Put(3)); // app arrives after the host was ready
            Count(pid,After,1,5000);
        }
        Deferred(pid,cold); // the actual cold-start omission in v0.6.2
        int replies=OnUI(()=>delayedReplays);
        Need(replies > (cold ? 0 : firstPhaseReplays),"no new replay reached this component on this host");
        if(cold) firstPhaseReplays=replies;

        // A separate message-only owner cannot hear TaskbarCreated broadcasts
        // or be reached by enumerating top-level windows. Explorer still has
        // its real registration. One ordinary tooltip-only MODIFY is the
        // sole stimulus and must request a complete ADD from that live owner.
        // Contrast with the passive icon further below.
        Count(pid,Targeted,0,1800);
        int beforeRepair=OnUI(()=>directReplays);
        Need(beforeRepair==(cold?0:1), "unexpected TaskbarCreated before the direct owner requested repair");
        OnUI(delegate {
            Data partial=Packet(5,Tip);
            Need(Notify(Modify,ref partial),"Explorer did not accept the direct owner's original registration update");
        });
        Count(pid,Targeted,1,7000);
        Need(OnUI(()=>directReplays)==beforeRepair+1,"exactly one direct owner repair was expected");
        Console.Error.WriteLine((cold?"COLD":"WARM")+": single direct TaskbarCreated recovered the message-only owner's visible icon");
        if(cold) {
            // This icon remains in Explorer but does not participate in replay.
            // A tip-only update has no callback, picture or visibility evidence.
            // Its return value belongs to Windows; only assert public UI behavior.
            OnUI(delegate { Data partial=Packet(4,Tip); Notify(Modify,ref partial); });
            OnUI(delegate { Put(2); Put(2); }); // same GUID, once in the panel
            Count(pid,Late,1,3500);
            OnUI(()=>SetHidden(3,true)); Count(pid,After,0,3500);
            Count(pid,Silent,0,1800);
            OnUI(()=>SetHidden(3,false)); Count(pid,After,1,3500);
            OnUI(()=>Remove(3)); Count(pid,After,0,3500);
        } else {
            Count(pid,After,0,1800); // reopening Smooth must not resurrect the deleted icon
            Count(pid,Silent,0,1800);
            Count(pid,Early,1,3500);
        }
    }
    static void Commands() {
        try {
            Console.WriteLine("READY"); Console.Out.Flush();
            string line;
            while((line=Console.ReadLine())!=null) {
                if(line=="STOP") break;
                string[] parts=line.Split(' ');
                int pid; Need(parts.Length==2 && (parts[0]=="COLD" || parts[0]=="WARM"),"bad phase");
                Need(int.TryParse(parts[1],out pid) && pid>0,"bad process");
                Phase(pid,parts[0]=="COLD");
                Console.WriteLine("PASS "+parts[0]); Console.Out.Flush();
            }
        } catch(DeferredRegistrationMissing e) {
            Console.Error.WriteLine("Tray startup probe: "+e.Message);
            Console.WriteLine("FAIL COLD LATE_MISSING"); Console.Out.Flush();
            finalCode=42;
            // Allow the parent to restore native Explorer first, then clean
            // our still-live tray owners through the real shell. EOF or any
            // other command is a diagnostic failure.
            if(Console.ReadLine()!="STOP") finalCode=2;
        } catch(Exception e) {
            Console.Error.WriteLine("Tray startup probe: "+e.GetBaseException().Message);
            finalCode=2;
        } finally {
            dispatch.BeginInvoke(new Action(Application.ExitThread));
        }
    }
    [STAThread] static int Main() {
        if(Environment.GetEnvironmentVariable("SMOOTH_PUBLIC_TRAY_BOOT")!="true" ||
           Environment.GetEnvironmentVariable("GITHUB_REPOSITORY")!="0401lucky/smooth" ||
           Environment.GetEnvironmentVariable("RUNNER_ENVIRONMENT")!="github-hosted") return 3;
        try {
            startingBar=Tray(); Need(startingBar!=IntPtr.Zero,"no preexisting Explorer receiver");
            dispatch=new Control(); Need(dispatch.Handle!=IntPtr.Zero,"failed to create dispatcher");
            owner=new Listener(true,null); readyReceiver=new Listener(false,EarlyReplay);
            targetedReceiver=new Listener(true,delegate {
                directReplays++;
                if (alive.Contains(5)) Put(5);
            });
            Put(1); Put(2); Put(4); Put(5); // independent icons already accepted before Smooth starts
            var commands=new Thread(Commands); commands.SetApartmentState(ApartmentState.MTA); commands.IsBackground=true;
            commands.Start(); Application.Run();
        } catch(Exception e) { Console.Error.WriteLine(e.GetBaseException().Message); finalCode=2; }
        finally {
            if(armDelayed!=null) armDelayed.Dispose();
            if(delayedReceiver!=null) delayedReceiver.Dispose();
            if(readyReceiver!=null) readyReceiver.Dispose();
            foreach(uint id in new List<uint>(alive)) {
                var d=Packet(id,0);
                if(!Notify(Delete,ref d)) {
                    Console.Error.WriteLine("Native shell refused fixture cleanup for "+labels[id]);
                    finalCode=2;
                }
            }
            if(targetedReceiver!=null) targetedReceiver.Dispose();
            if(owner!=null) owner.Dispose();
            if(dispatch!=null) dispatch.Dispose();
        }
        return finalCode;
    }
}
