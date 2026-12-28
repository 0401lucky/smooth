// Hosted test VM only. Drive Smooth's actual context menu and a shell-launched,
// no-self-activation app. Never inspect installed browsers or user profiles.
using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Automation;
using System.Windows.Forms;
[assembly: AssemblyTitle("SmoothSyntheticFocus")]
static class LaunchSmoke {
    const string Name = "SmoothSyntheticFocus";
    static readonly string Exe = Assembly.GetExecutingAssembly().Location;
    static string FileAt(string name) { return Path.Combine(Path.GetDirectoryName(Exe),name); }
    [DllImport("user32")] static extern bool SetProcessDpiAwarenessContext(IntPtr c);
    [DllImport("user32")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32")] static extern IntPtr WindowFromPoint(Point p);
    [DllImport("user32")] static extern IntPtr GetAncestor(IntPtr h,uint flags);
    [DllImport("user32")] static extern bool IsWindowVisible(IntPtr h);
    [StructLayout(LayoutKind.Sequential)] struct Box { public int left,top,right,bottom; }
    [DllImport("user32")] static extern bool GetWindowRect(IntPtr h,out Box b);
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
    [DllImport("user32",CharSet=CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr parent,IntPtr next,string cls,string title);
    [DllImport("user32")] static extern bool SetCursorPos(int x,int y);
    [DllImport("user32")] static extern void mouse_event(uint f,uint x,uint y,uint data,UIntPtr extra);
    [StructLayout(LayoutKind.Sequential)] struct Flash { public uint size; public IntPtr hwnd; public uint flags,count,interval; }
    [DllImport("user32")] static extern bool FlashWindowEx(ref Flash f);
    static uint Pid(IntPtr h) { uint pid; GetWindowThreadProcessId(h,out pid); return pid; }
    static void Need(bool ok,string why) { if(!ok) throw new Exception(why); }
    static void Wait(Func<bool> test,string why) {
        var timer=Stopwatch.StartNew(); while(!test()) { Need(timer.ElapsedMilliseconds<8500,why); Thread.Sleep(25); }
    }
    // A re-launched app deliberately does not request or take focus itself.
    sealed class Passive : Form { protected override bool ShowWithoutActivation { get { return true; } } }
    static void Child(bool isNew,bool guard) {
        using(var supervisor=Process.GetProcessById(int.Parse(File.ReadAllText(FileAt("focus.lease"))))) {
            Need(!supervisor.HasExited && String.Equals(supervisor.MainModule.FileName,Exe,StringComparison.OrdinalIgnoreCase),"no owning fixture");
            if(isNew) {
                File.WriteAllText(FileAt("new.ready"),"");
                Wait(()=>File.Exists(FileAt("new.show")),"owner didn't confirm the old window's flash");
            }
            using(Form form=guard?new Form():new Passive())
            using(var life=new System.Windows.Forms.Timer { Interval=200 }) {
                form.Text=Name+(guard?" guard ":isNew?" new ":" old ")+supervisor.Id; form.ShowInTaskbar=!guard;
                var area=Screen.PrimaryScreen.WorkingArea;
                form.StartPosition=FormStartPosition.Manual; form.AutoScaleMode=AutoScaleMode.None;
                form.Bounds=new Rectangle(area.Left+(guard?area.Width/2:40),area.Top+area.Height*(isNew?2:3)/5,210,95);
                // A small unrelated guard in the lower half must not end up behind the
                // hosted runner's console or an open hover preview during initial setup.
                form.TopMost=guard;
                life.Tick+=(s,e)=>{if(supervisor.HasExited || !File.Exists(FileAt("focus.lease")))form.Close();};
                life.Start(); Application.Run(form);
            }
        }
    }
    static Point? Item(uint smooth,string label) {
        IntPtr w=IntPtr.Zero;
        while((w=FindWindowEx(IntPtr.Zero,w,"SmoothShell",null))!=IntPtr.Zero) {
            if(Pid(w)!=smooth)continue;
            try {
                var hit=AutomationElement.FromHandle(w).FindFirst(TreeScope.Descendants,new PropertyCondition(AutomationElement.NameProperty,label));
                if(hit==null)continue;
                var b=hit.Current.BoundingRectangle;
                if(!b.IsEmpty && b.Width>5 && b.Height>5)return new Point((int)(b.X+b.Width/2),(int)(b.Y+b.Height/2));
            } catch(ElementNotAvailableException) { /* layout refreshed; retry */ }
        }
        return null;
    }
    static void Choose(uint smooth,string label,bool right) {
        Point? p=null;
        Wait(()=>{p=Item(smooth,label);return p.HasValue;}, "missing Smooth command: "+label);
        Point at=p.Value;
        Need(SetCursorPos(at.X,at.Y) && Pid(WindowFromPoint(at))==smooth,"refusing to click outside this Smooth instance");
        mouse_event(right?8u:2u,0,0,0,UIntPtr.Zero); mouse_event(right?16u:4u,0,0,0,UIntPtr.Zero);
    }
    static void FocusGuard(IntPtr holder,uint guard) {
        // A HWND exists before its window is shown. Use actual physical bounds,
        // never assumed WinForms/device coordinates, and never click through.
        Wait(()=>IsWindowVisible(holder) && Pid(holder)==guard,"foreground fixture not visible");
        if(GetForegroundWindow()==holder)return;
        Point at=Point.Empty;
        Wait(()=>{
            Box b; if(!GetWindowRect(holder,out b) || b.right-b.left<30 || b.bottom-b.top<30)return false;
            foreach(int y in new[]{2,3}) foreach(int x in new[]{2,1,3}) {
                var p=new Point(b.left+(b.right-b.left)*x/4,b.top+(b.bottom-b.top)*y/4);
                if(GetAncestor(WindowFromPoint(p),2)==holder && Pid(WindowFromPoint(p))==guard) { at=p;return true; }
            }
            return false;
        },"no unoccluded point of our foreground fixture");
        Need(SetCursorPos(at.X,at.Y) && GetAncestor(WindowFromPoint(at),2)==holder && Pid(WindowFromPoint(at))==guard,
             "guard hit changed; refusing to click through");
        mouse_event(2,0,0,0,UIntPtr.Zero); mouse_event(4,0,0,0,UIntPtr.Zero);
        Wait(()=>GetForegroundWindow()==holder,"could not establish the initial foreground");
    }
    static void Run(uint smooth) {
        Need(Environment.GetEnvironmentVariable("RUNNER_ENVIRONMENT")=="github-hosted" &&
             Environment.GetEnvironmentVariable("GITHUB_REPOSITORY")=="0401lucky/smooth" &&
             Environment.GetEnvironmentVariable("SMOOTH_DISPOSABLE_ATTENTION")=="true","isolated fork runner only");
        int mine=Process.GetCurrentProcess().Id;
        string button=Name+", 1 window";
        File.WriteAllText(FileAt("focus.lease"),mine.ToString());
        using(var seed=Process.Start(Exe,"seed"))
        using(var guard=Process.Start(Exe,"guard")) try {
            IntPtr old=IntPtr.Zero, fresh=IntPtr.Zero;
            Wait(()=> (old=FindWindowEx(IntPtr.Zero,IntPtr.Zero,null,Name+" old "+mine))!=IntPtr.Zero && Pid(old)==(uint)seed.Id,"no fixture seed window");
            IntPtr holder=IntPtr.Zero;
            Wait(()=> (holder=FindWindowEx(IntPtr.Zero,IntPtr.Zero,null,Name+" guard "+mine))!=IntPtr.Zero && Pid(holder)==(uint)guard.Id,"no foreground test fixture");
            FocusGuard(holder,(uint)guard.Id);
            Choose(smooth,button,true);
            Choose(smooth,"New window",false);
            Wait(()=>File.Exists(FileAt("new.ready")), "actual New window command did not shell-launch the fixture");
            Need(GetForegroundWindow()!=old,"the existing window unexpectedly took focus during launch");
            var flash=new Flash { size=(uint)Marshal.SizeOf(typeof(Flash)), hwnd=old, flags=2, count=1, interval=500 };
            FlashWindowEx(ref flash); // previous title activation, not a success flag
            Wait(()=>{ Need(GetForegroundWindow()!=old,"the old flashing window stole launch focus");return Item(smooth,button+", Requests your attention").HasValue; },
                 "actual old-window flash didn't mark Smooth's task while the new process was launching");
            File.WriteAllText(FileAt("new.show"),"");
            Wait(()=>{Need(GetForegroundWindow()!=old,"focus handed to old same-app window"); fresh=FindWindowEx(IntPtr.Zero,IntPtr.Zero,null,Name+" new "+mine);
                        return fresh!=IntPtr.Zero && GetForegroundWindow()==fresh;}, "the new explicit launch target did not receive the keyboard");
            using(var started=Process.GetProcessById((int)Pid(fresh))) {
                Need(started.Id!=seed.Id && String.Equals(started.MainModule.FileName,Exe,StringComparison.OrdinalIgnoreCase),"new foreground isn't the requested synthetic app");
            }
        } finally {
            File.Delete(FileAt("focus.lease")); // both children also exit if this supervisor dies
            seed.WaitForExit(2500); guard.WaitForExit(2500);
        }
    }
    [STAThread] public static int Main(string[] args) { try {
        SetProcessDpiAwarenessContext(new IntPtr(-4));
        if(args.Length==2 && args[0]=="run")Run(uint.Parse(args[1]));
        else if(args.Length==0 || (args.Length==1 && (args[0]=="seed" || args[0]=="guard")))Child(args.Length==0,args.Length==1 && args[0]=="guard");
        else return 2;
        return 0;
    } catch(Exception e) { File.WriteAllText(FileAt("focus-result.txt"),e.Message); return 1; } }
}
