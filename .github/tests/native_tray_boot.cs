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
    const string Prefix = "Smooth QA tray startup ", Early = Prefix + "ready", Late = Prefix + "deferred", After = Prefix + "new", Silent = Prefix + "passive", Targeted = Prefix + "direct", Discovered = Prefix + "message only";
    const uint Add = 0, Modify = 1, Delete = 2, SetVersion = 4;
    const uint Message = 1, Icon = 2, Tip = 4, State = 8, ByGuid = 0x20, ShowTip = 0x80;
    static readonly Guid lateGuid = Guid.NewGuid(); // fresh in this disposable shell
    static readonly uint recreated = RegisterWindowMessage("TaskbarCreated");
    static readonly Dictionary<uint, string> labels = new Dictionary<uint,string> { {1,Early},{2,Late},{3,After},{4,Silent},{5,Targeted},{6,Discovered} };
    static readonly HashSet<uint> alive = new HashSet<uint>();
    static readonly HashSet<uint> hidden = new HashSet<uint>();
    static Control dispatch;
    static Listener owner, readyReceiver, delayedReceiver, targetedReceiver, discoveryReceiver;
    static IntPtr startingBar;
    static int delayedReplays, phaseDelayedStart, directReplays;
    static int directSweeps, discoveryReplays, phaseDiscoveryStart, phaseDirectSweeps;
    static int phaseDiscoveryAccepted, phaseDiscoveryProxyBefore, phaseDiscoveryProxyAfter;
    static long phaseFirstAt, phaseDiscoveryAt, phaseDirectAt;
    // Match the product's bounded lifecycle: first recovery after an 8-second
    // grace on the existing 2-second receiver timer, then the existing 2.5-second
    // delivery allowance. A WARM UI may open before that first recovery is due.
    const int RecoveryGraceMs=8000, ReceiverTickMs=2000, DeliveryMs=2500;
    const int SweepDeadlineMs=RecoveryGraceMs+ReceiverTickMs+DeliveryMs;
    static bool directReady;
    static bool armed, firstRoutedWhileExplorerPrimary, initialRegistrations;
    static int phaseAnnouncements, rawAnnouncements;
    static uint firstProxyPid;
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
    [DllImport("user32.dll")] static extern bool IsWindow(IntPtr h);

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
        return new Data { size=(uint)Marshal.SizeOf(typeof(Data)), window=id==5?targetedReceiver.Handle:id==6?discoveryReceiver.Handle:owner.Handle,
            id=id, flags=flags | (id==2 ? ByGuid : 0), callback=0x8000+11,
            icon=SystemIcons.Information.Handle, tip=labels[id], state=hidden.Contains(id)?1u:0u,
            mask=1, info="", title="", infoFlags=0, balloon=IntPtr.Zero, guid=id==2?lateGuid:Guid.Empty };
    }
    static void Put(uint id, bool requireAdd=false) {
        Data d = Packet(id, Message|Icon|Tip|State|ShowTip);
        bool added=Notify(Add,ref d);
        Need(added || (!requireAdd && Notify(Modify,ref d)), "shell refused owned tray icon registration: "+labels[id]);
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
    static uint ReceiverPid() {
        uint pid; GetWindowThreadProcessId(Tray(),out pid); return pid;
    }
    static uint OtherTrayPid() {
        IntPtr h=IntPtr.Zero;
        while((h=FindWindowEx(IntPtr.Zero,h,"Shell_TrayWnd",null))!=IntPtr.Zero) {
            if(h==startingBar) continue;
            uint pid; GetWindowThreadProcessId(h,out pid);
            if(pid!=0) return pid;
        }
        return 0;
    }
    static long Since(long start,long end) {
        return start<0 || end<start ? -1 : (end-start)*1000/Stopwatch.Frequency;
    }
    static void Arm(bool cold) {
        Need(Tray()==startingBar && OtherTrayPid()==0,"fixture arm needs restored original Explorer receiver");
        Need(initialRegistrations && alive.Contains(1) && alive.Contains(2) &&
             IsWindow(readyReceiver.Handle) && IsWindow(owner.Handle),"owned pre-registered icons and listener must be live");
        Need(!armed,"fixture already armed");
        phaseAnnouncements=0; rawAnnouncements=0; firstProxyPid=0; phaseDelayedStart=delayedReplays;
        phaseDiscoveryStart=discoveryReplays; phaseDirectSweeps=directSweeps; directReady=false;
        phaseFirstAt=phaseDiscoveryAt=phaseDirectAt=-1;
        phaseDiscoveryAccepted=phaseDiscoveryProxyBefore=phaseDiscoveryProxyAfter=0;
        firstRoutedWhileExplorerPrimary=false; armed=true;
        Console.Error.WriteLine((cold?"COLD":"WARM")+": armed own listener before launch");
    }
    static void EarlyReplay() {
        if(!armed) return;
        rawAnnouncements++;
        uint alternative=OtherTrayPid();
        if(alternative==0) return; // isolate unrelated native-shell announcements
        bool first=phaseAnnouncements++==0;
        if(first) phaseFirstAt=Stopwatch.GetTimestamp();
        IntPtr before=Tray();
        if(alive.Contains(1)) Put(1);
        IntPtr after=Tray();
        if(first) {
            firstProxyPid=alternative;
            // Both observations bracket the documented native registration call.
            // Never force the receiving window to the top or send an extra TBC.
            firstRoutedWhileExplorerPrimary=before==startingBar && after==startingBar;
            Console.Error.WriteLine("Observed TaskbarCreated with replacement receiver present; ready icon registration accepted, original Explorer primary before and after registration: "+firstRoutedWhileExplorerPrimary);
        }
        if(alive.Contains(3)) Put(3);
        if(delayedReceiver==null && armDelayed==null) {
            // Listener starts after the first actual announcement. The
            // deferred icon never proactively ADDs in this path.
            armDelayed=new System.Windows.Forms.Timer { Interval=160 };
            armDelayed.Tick += delegate {
                armDelayed.Stop(); armDelayed.Dispose(); armDelayed=null;
                delayedReceiver=new Listener(false, delegate {
                    if(!armed || OtherTrayPid()==0) return;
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
        try {
            Until(()=>Buttons(pid,name).Count==want,timeout,
                "Visible synthetic tray button count did not reach "+want+" for "+name);
        } catch(TimeoutException) {
            ReportFixture(pid);
            throw;
        }
    }
    static void ReportFixture(int pid) {
        // Report only this probe's six known controls in our verified Smooth
        // process, including offscreen ones to distinguish missing registration
        // from panel geometry. Never dump arbitrary window names or UI text.
        try {
            Console.Error.WriteLine(OnUI(()=>String.Format(
                "Synthetic recovery: pid={0}, primary={1}, firstProxy={2}, elapsedMs={3}, firstDiscoveryMs={4}, firstDirectMsgMs={5}, discoveryCallbacks={6}, nativeRegistrationsAccepted={7}, directSweeps={8}, proxyBefore/After={9}/{10}, discoveryOwnerLive={11}, directOwnerLive={12}",
                pid,ReceiverPid(),firstProxyPid,Since(phaseFirstAt,Stopwatch.GetTimestamp()),
                Since(phaseFirstAt,phaseDiscoveryAt),Since(phaseFirstAt,phaseDirectAt),
                discoveryReplays-phaseDiscoveryStart,phaseDiscoveryAccepted,directSweeps-phaseDirectSweeps,
                phaseDiscoveryProxyBefore,phaseDiscoveryProxyAfter,IsWindow(discoveryReceiver.Handle),IsWindow(targetedReceiver.Handle))));
            var known=new HashSet<string>(labels.Values);
            var totals=new Dictionary<string,int>();
            foreach(string label in known)totals[label]=0;
            IntPtr h=IntPtr.Zero;
            while((h=FindWindowEx(IntPtr.Zero,h,"SmoothShell",null))!=IntPtr.Zero) {
                uint p;GetWindowThreadProcessId(h,out p);
                if(p!=pid || !IsWindowVisible(h))continue;
                try {
                    foreach(AutomationElement e in AutomationElement.FromHandle(h).FindAll(TreeScope.Descendants,
                        new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.Button))) {
                        string label=e.Current.Name;
                        if(!known.Contains(label))continue;
                        totals[label]++;
                        Console.Error.WriteLine("Synthetic tray control: pid={0}, hwnd={1}, label={2}, offscreen={3}, rect={4}",
                            p,h,label,e.Current.IsOffscreen,e.Current.BoundingRectangle);
                    }
                } catch(ElementNotAvailableException) { /* diagnostic snapshot changed */ }
            }
            foreach(string label in known)
                Console.Error.WriteLine("Synthetic tray count (including offscreen): {0} = {1}",label,totals[label]);
        } catch(Exception error) {
            Console.Error.WriteLine("Synthetic diagnostic incomplete: "+error.GetType().Name);
        }
    }
    static void RequireDiscoveryNotification(int pid) {
        // The product must send genuine notifications to BOTH owned message-only
        // HWNDs before the first recovery window expires. Do not start the
        // display check at Recovered(), whose early WARM completion is unrelated
        // to when the product is allowed to do that sweep.
        try {
            while(true) {
                var probe=OnUI(()=>new {
                    current=Since(phaseFirstAt,Stopwatch.GetTimestamp()),
                    discovered=Since(phaseFirstAt,phaseDiscoveryAt),
                    direct=Since(phaseFirstAt,phaseDirectAt),
                    accepted=phaseDiscoveryAccepted,
                    replay=discoveryReplays>phaseDiscoveryStart,
                    sweep=directSweeps>phaseDirectSweeps,
                    own=firstProxyPid==pid && IsWindow(discoveryReceiver.Handle) && IsWindow(targetedReceiver.Handle)
                });
                Need(probe.own && probe.current>=0,"missing actual starting announcement or owned message-only clients");
                if(probe.replay && probe.sweep && probe.accepted>0) {
                    Need(probe.discovered>=0 && probe.discovered<=SweepDeadlineMs && probe.direct>=0 && probe.direct<=SweepDeadlineMs,
                        "native message-only callback arrived beyond the bounded first recovery window");
                    Console.Error.WriteLine("Actual message-only callbacks: discovery {0}ms, direct {1}ms after starting announcement; native ADD or complete MODIFY accepted; budget {2}ms",
                        probe.discovered,probe.direct,SweepDeadlineMs);
                    return;
                }
                Need(probe.current<SweepDeadlineMs,"bounded first message-only recovery did not notify both owned clients");
                Thread.Sleep(120);
            }
        } catch {
            ReportFixture(pid);
            throw;
        }
    }
    // Distinct, exact old-release failure classifications. None excuses
    // a dead fixture, missing UI/control, arbitrary timeout, or duplicates.
    class StartupRegistrationMissing : Exception {
        public readonly string Marker;
        public StartupRegistrationMissing(string marker,string detail) : base(detail) { Marker=marker; }
    }
    static void Recovered(int pid, bool cold) {
        Stopwatch sw=Stopwatch.StartNew();
        int maxEarly=0, maxLate=0, controlledSamples=0;
        do {
            int ready=Buttons(pid,Early).Count, deferred=Buttons(pid,Late).Count;
            maxEarly=Math.Max(maxEarly,ready); maxLate=Math.Max(maxLate,deferred);
            if(ready==1 && deferred==1) {
                Need(OnUI(()=>phaseAnnouncements>0 && firstProxyPid==pid && delayedReceiver!=null &&
                     delayedReplays>phaseDelayedStart),"icons appeared without the intended replay lifecycle");
                Console.Error.WriteLine((cold?"COLD":"WARM")+": ready/deferred registered exactly once after actual replay");
                return;
            }
            if(cold && ReceiverPid()==pid && Buttons(pid,"Pin icons").Count==1 &&
               Buttons(pid,After).Count==1) controlledSamples++;
            Thread.Sleep(120);
        } while(sw.ElapsedMilliseconds<18500);
        bool controlled=cold && controlledSamples>=2 && ReceiverPid()==pid &&
            Buttons(pid,"Pin icons").Count==1 && Buttons(pid,After).Count==1 &&
            OnUI(()=>armed && initialRegistrations && alive.Contains(1) && alive.Contains(2) &&
                 IsWindow(readyReceiver.Handle) && IsWindow(owner.Handle));
        if(controlled && maxLate==0 && maxEarly==1 && Buttons(pid,Early).Count==1 &&
           OnUI(()=>phaseAnnouncements>0 && firstProxyPid==pid && delayedReceiver!=null && delayedReplays==0))
            throw new StartupRegistrationMissing("LATE_MISSING","Only deferred tray icon absent for 18.5s; early and new icon present");
        if(controlled && maxEarly==0 && maxLate==0 &&
           OnUI(()=>phaseAnnouncements>0 && firstProxyPid==pid && firstRoutedWhileExplorerPrimary &&
                delayedReceiver!=null && delayedReplays==0))
            throw new StartupRegistrationMissing("EARLY_REPLAY_BEFORE_RECEIVER","Both pre-registered icons absent for 18.5s; first announcement/accepted native replay occurred while Explorer was still primary, new icon present");
        if(controlled && maxEarly==0 && maxLate==0 &&
           OnUI(()=>rawAnnouncements==0 && phaseAnnouncements==0 && delayedReceiver==null && delayedReplays==0))
            throw new StartupRegistrationMissing("STARTUP_ANNOUNCEMENT_MISSING","Both pre-registered icons absent for 18.5s; armed live listener received no TaskbarCreated, new icon present");
        throw new TimeoutException("Ready/deferred tray controls did not reach exactly one; max ready="+maxEarly+", max deferred="+maxLate+", controlled samples="+controlledSamples+
            ", startup announcements="+OnUI(()=>phaseAnnouncements)+", raw="+OnUI(()=>rawAnnouncements));
    }
    static void Phase(int pid,bool cold) {
        // The taskbar can briefly give Z order back to Explorer while the
        // replacement's 2-second maintenance timer is about to raise its
        // receiver. Observe actual shell ownership, never set Z order or
        // synthesize a second TaskbarCreated to make this assertion pass.
        int primarySamples=0;
        Until(delegate {
            primarySamples=ReceiverPid()==pid?primarySamples+1:0;
            return primarySamples>=2;
        },6500,"the launched Smooth process did not become the stable primary tray receiver");
        Console.Error.WriteLine((cold?"COLD":"WARM")+": primary notification receiver belongs to the launched Smooth");
        if(cold) {
            // Positive new-registration control before opening Quick, so the
            // panel is available even when both pre-registered icons are lost.
            OnUI(delegate {
                Need(armed && ReceiverPid()==pid,"not the launched primary receiver before new ADD");
                Put(3,true);
                Need(ReceiverPid()==pid,"primary receiver changed during new ADD");
            });
            Console.Error.WriteLine("COLD: ordinary new icon ADD accepted by the active receiver");
        }
        OneQuick(pid);
        if(cold) Count(pid,After,1,5000);
        Recovered(pid,cold);

        // A new upstream feature: a message-only window cannot receive a broadcast or be
        // visited by EnumWindows. It must nevertheless be reached through the bounded
        // post-start sweep. This separate client actually responds at all times.
        RequireDiscoveryNotification(pid);
        Count(pid,Discovered,1,7000);
        Console.Error.WriteLine((cold?"COLD":"WARM")+": explicit HWND_MESSAGE sweep recovered an independently registered icon");

        // Another real message-only client was alive before launch, but its component
        // was not ready to answer the sweep. After a tip-only update accepted by Explorer,
        // Smooth must repair this missed registration with an actual ADD. Hold off only this
        // one client's voluntary ADD, not the product's discovery feature which just passed.
        // The passive icon below never answers at all; it must never be fabricated.
        Count(pid,Targeted,0,1800);
        Count(pid,Silent,0,1800);
        int beforeRepair=OnUI(()=>directReplays);
        Need(beforeRepair==(cold?0:1), "the previously missed client must not be invented or re-registered before its stimulus");
        int beforeOther=OnUI(()=>discoveryReplays);
        OnUI(delegate {
            Need(armed && ReceiverPid()==pid && !directReady,"unexpected direct replay phase or receiver");
            directReady=true;
            Data partial=Packet(5,Tip);
            Need(Notify(Modify,ref partial),"Explorer did not accept the direct owner's original registration update");
        });
        Count(pid,Targeted,1,7000);
        Need(OnUI(()=>directReplays)==beforeRepair+1,"exactly one direct owner repair was expected");
        Need(OnUI(()=>discoveryReplays)==beforeOther,"a broad sweep instead of the targeted repair would disturb the other icon");
        // Let the asynchronous publication and callback settle: one visible icon is not proof
        // against a second delayed ADD or obsolete callback. Do not synthesize extra messages.
        Stopwatch exact=Stopwatch.StartNew();
        do {
            Need(Buttons(pid,Targeted).Count==1 && Buttons(pid,Discovered).Count==1,
                 "duplicate or missing message-only tray button after repair");
            Need(OnUI(()=>directReplays)==beforeRepair+1 && OnUI(()=>discoveryReplays)==beforeOther,
                 "the targeted repair must not repeat or re-register the other live message window");
            Thread.Sleep(120);
        } while(exact.ElapsedMilliseconds<1000);
        Console.Error.WriteLine((cold?"COLD":"WARM")+": one tooltip-only MODIFY repaired only the missing message-only owner, no broad sweep or duplicate");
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
                if(parts.Length==2 && parts[0]=="ARM" && (parts[1]=="COLD" || parts[1]=="WARM")) {
                    OnUI(()=>Arm(parts[1]=="COLD"));
                    Console.WriteLine("ARMED "+parts[1]); Console.Out.Flush();
                    continue;
                }
                int pid; Need(parts.Length==2 && (parts[0]=="COLD" || parts[0]=="WARM"),"bad phase");
                Need(int.TryParse(parts[1],out pid) && pid>0,"bad process");
                try { Phase(pid,parts[0]=="COLD"); }
                finally { dispatch.Invoke(new Action(()=>armed=false)); }
                Console.WriteLine("PASS "+parts[0]); Console.Out.Flush();
            }
        } catch(StartupRegistrationMissing e) {
            Console.Error.WriteLine("Tray startup probe: "+e.Message);
            Console.WriteLine("FAIL COLD "+e.Marker); Console.Out.Flush();
            finalCode=42;
            if(Console.ReadLine()!="STOP") finalCode=2;
        } catch(Exception e) {
            Console.Error.WriteLine("Tray startup probe: "+e.GetBaseException().Message);
            Console.WriteLine("FAIL FIXTURE"); Console.Out.Flush();
            finalCode=2;
            // Even a failed infrastructure assertion must keep its icon
            // owners alive until native Explorer is restored by the parent.
            Console.ReadLine();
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
                if (!armed || OtherTrayPid()==0) return;
                if (!directReady) {
                    if(phaseDirectAt<0)phaseDirectAt=Stopwatch.GetTimestamp();
                    directSweeps++;
                    return;
                }
                directReplays++;
                if (alive.Contains(5)) Put(5);
            });
            discoveryReceiver=new Listener(true,delegate {
                if (!armed || OtherTrayPid()==0) return;
                discoveryReplays++;
                if (alive.Contains(6)) {
                    if(phaseDiscoveryAt<0)phaseDiscoveryAt=Stopwatch.GetTimestamp();
                    phaseDiscoveryProxyBefore=(int)ReceiverPid();
                    Put(6);
                    phaseDiscoveryProxyAfter=(int)ReceiverPid();
                    phaseDiscoveryAccepted++;
                }
            });
            Put(1,true); Put(2,true); Put(4,true); Put(5,true); Put(6,true);
            Need(Tray()==startingBar && OtherTrayPid()==0,"native receiver changed during initial registration");
            initialRegistrations=true;
            Console.Error.WriteLine("Five independent native icon ADD/SETVERSION registrations accepted by the original Explorer before Smooth launch");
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
            if(discoveryReceiver!=null) discoveryReceiver.Dispose();
            if(owner!=null) owner.Dispose();
            if(dispatch!=null) dispatch.Dispose();
        }
        return finalCode;
    }
}
