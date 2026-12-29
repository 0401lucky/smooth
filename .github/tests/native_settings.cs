// Real accessibility actions on the disposable Smooth instance and its own file dialogs.
// No desktop-wide input, screenshots, accounts or network settings are used.
using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Text;
using System.Windows.Automation;

internal static class NativeSettings {
    [DllImport("user32", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr parent,IntPtr after,string cls,string title);
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
    [DllImport("user32")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32")] static extern bool IsChild(IntPtr parent,IntPtr child);
    [DllImport("user32",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd,StringBuilder name,int count);
    [DllImport("user32",EntryPoint="SendMessageTimeoutW")] static extern IntPtr Send(IntPtr h,uint msg,UIntPtr w,IntPtr l,
                                                                          uint flags,uint ms,out UIntPtr value);
    [DllImport("user32",EntryPoint="SendMessageTimeoutW",CharSet=CharSet.Unicode)] static extern IntPtr ReadText(IntPtr h,uint msg,UIntPtr w,
                                                                          StringBuilder text,uint flags,uint ms,out UIntPtr value);
    static uint owner;
    static void Need(bool yes,string what) { if(!yes) throw new InvalidOperationException(what); }
    static T Until<T>(Func<T> find,string what) where T:class {
        var watch=Stopwatch.StartNew();
        do {
            try { var answer=find(); if(answer!=null) return answer; }
            catch(ElementNotAvailableException) { }
            Thread.Sleep(100);
        } while(watch.ElapsedMilliseconds<14000);
        throw new TimeoutException(what);
    }
    static AutomationElement Element(string cls,Func<AutomationElement,AutomationElement> extract) {
        for(var h=FindWindowEx(IntPtr.Zero,IntPtr.Zero,cls,null);h!=IntPtr.Zero;h=FindWindowEx(IntPtr.Zero,h,cls,null)) {
            uint pid; GetWindowThreadProcessId(h,out pid);
            if(pid!=owner || !IsWindowVisible(h)) continue;
            var result=extract(AutomationElement.FromHandle(h));
            if(result!=null) return result;
        }
        return null;
    }
    static T Pattern<T>(string name,AutomationPattern kind) where T:class {
        var found=Until(()=>Element("SmoothShell", root=>{
            foreach(AutomationElement e in root.FindAll(TreeScope.Descendants,Condition.TrueCondition)) {
                object p; var label=e.Current.Name;
                if(!e.Current.IsOffscreen && (label==name || label.StartsWith(name+", ",StringComparison.Ordinal))
                   && e.TryGetCurrentPattern(kind,out p)) return e;
            } return null;
        }),name);
        return (T)found.GetCurrentPattern(kind);
    }
    static void Search(string value) {
        Pattern<ValuePattern>("Find a setting",ValuePattern.Pattern).SetValue(value);
    }
    static void State(string name,ToggleState expected) {
        Until(()=>Pattern<TogglePattern>(name,TogglePattern.Pattern).Current.ToggleState==expected ? "ok" : null,name+" "+expected);
    }
    static void Shadows(double expected) {
        Until(()=>Math.Abs(Pattern<RangeValuePattern>("Shadows",RangeValuePattern.Pattern).Current.Value-expected)<0.1 ? "ok" : null,
              "actual Shadows slider "+expected);
    }
    static void TypeFileName(AutomationElement win,AutomationElement input,string path) {
        var h=new IntPtr(input.Current.NativeWindowHandle);
        var dialog=new IntPtr(win.Current.NativeWindowHandle);
        uint pid;GetWindowThreadProcessId(h,out pid);
        var cls=new StringBuilder(60);
        Need(pid==owner && IsChild(dialog,h) && GetClassName(h,cls,cls.Capacity)>0 && cls.ToString()=="Edit",
             "Refusing input outside the owned native filename Edit");
        Need(path.Length>0 && path.Length<255 && Path.IsPathRooted(path),"Expected bounded absolute fixture path");
        // ValuePattern.SetValue alone can leave the common dialog's filename model at
        // its suggested name. Type into this verified native Edit only. No global
        // keyboard, foreground manipulation, clipboard, or shell message to another app.
        input.SetFocus();
        UIntPtr result;
        Need(Send(h,0xb1,UIntPtr.Zero,new IntPtr(-1),2,1000,out result)!=IntPtr.Zero,"Cannot select filename"); // EM_SETSEL
        foreach(char c in path) {
            Need(c>=32 && c!=127,"Control characters not allowed");
            Need(Send(h,0x102,new UIntPtr(c),new IntPtr(1),2,1000,out result)!=IntPtr.Zero,"Typing timed out"); // WM_CHAR
        }
        // Verify both native text and the accessibility value before ever clicking Save.
        Func<string> selected=()=>{
            var native=new StringBuilder(512);
            Need(ReadText(h,0xd,new UIntPtr((uint)native.Capacity),native,2,1000,out result)!=IntPtr.Zero,"Filename readback failed"); // WM_GETTEXT
            var typed=((ValuePattern)input.GetCurrentPattern(ValuePattern.Pattern)).Current.Value;
            return String.Equals(typed,path,StringComparison.OrdinalIgnoreCase) && String.Equals(native.ToString(),path,StringComparison.OrdinalIgnoreCase) ? "selected" : null;
        };
        Until(selected,"filename model did not contain the expected synthetic absolute path");
        Thread.Sleep(250);Need(selected()!=null,"Filename was replaced by an autocomplete or default");
        Console.WriteLine("Verified owned native filename edit and UIA selection for "+Path.GetFileName(path));
    }
    static void FileDialog(string path,bool save) {
        var win=Until(()=>Element("#32770",x=>x),"Smooth-owned file dialog");
        // Native Windows IFileDialog: target the file-name edit, not its address/search bar.
        var input=Until(()=>{
            foreach(AutomationElement e in win.FindAll(TreeScope.Descendants,
                    new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.Edit))) {
                if(e.Current.IsOffscreen) continue;
                var name=e.Current.Name.TrimEnd(':'); var parent=TreeWalker.ControlViewWalker.GetParent(e);
                if(name.Equals("File name",StringComparison.OrdinalIgnoreCase) ||
                   (parent!=null && parent.Current.AutomationId=="FileNameControlHost")) return e;
            } return null;
        },"file-name edit");
        TypeFileName(win,input,path);
        var ok=Until(()=>win.FindFirst(TreeScope.Descendants,new AndCondition(
            new PropertyCondition(AutomationElement.AutomationIdProperty,"1"),
            new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.Button))),"file dialog decision button");
        Need(ok.Current.IsEnabled && ok.Current.Name==(save ? "Save" : "Open"),"Refusing unexpected file dialog action");
        ((InvokePattern)ok.GetCurrentPattern(InvokePattern.Pattern)).Invoke();
        Until(()=>Element("#32770",x=>x)==null?"closed":null,"file dialog closed");
    }
    static void Reopen(string exe) {
        using(var old=Process.GetProcessById((int)owner)) {
            Need(String.Equals(Path.GetFullPath(old.MainModule.FileName),exe,StringComparison.OrdinalIgnoreCase),
                 "Refusing to relaunch an unrelated executable");
            // The native Save/Load command deliberately closes Settings. Reopen it by the
            // same ordinary second launch a user performs, not by drawing a synthetic panel.
            using(var show=Process.Start(new ProcessStartInfo(exe){UseShellExecute=false}))
                Need(show.WaitForExit(12000) && show.ExitCode==0 && !old.HasExited,"Settings did not reopen in the old process");
        }
    }
    static void Do(string[] a) {
        owner=UInt32.Parse(a[0]); var home=Path.GetFullPath(Environment.GetEnvironmentVariable("SMOOTH_HOME"));
        var fixture=Directory.GetParent(home).FullName;
        var cfg=Path.Combine(home,"config.toml"); var good=File.ReadAllText(cfg);
        Need(good.Contains("percent = true") && String.Equals(Directory.GetParent(fixture).FullName,
             Path.GetFullPath(Environment.GetEnvironmentVariable("RUNNER_TEMP")).TrimEnd(Path.DirectorySeparatorChar),StringComparison.OrdinalIgnoreCase),
             "Refusing files outside the synthetic trial");
        Search("Show percentages");
        State("Show percentages",ToggleState.On);
        // Hold an incomplete TOML write over the watcher's debounce; the old setting must remain.
        File.WriteAllText(cfg,"[quick\npercent = ");
        Thread.Sleep(1500);
        State("Show percentages",ToggleState.On);
        var off=good.Replace("percent = true","percent = false");
        File.WriteAllText(cfg,off);
        State("Show percentages",ToggleState.Off);
        Console.WriteLine("Actual settings search, partial-write rejection and valid config hot reload passed");
        Search("VPN");
        State("VPN",ToggleState.Off); // only read the tile preference; never change a real network
        // Read opt-in states without touching account directories, starting a CLI or requesting a song.
        foreach(string label in new[]{"Lyrics","Ask Claude Code for its limits","Ask Codex for its limits","Orca"}) {
            Search(label);
            State(label,ToggleState.Off);
        }
        Search("Shadows");
        Shadows(100);
        var shadow=Pattern<RangeValuePattern>("Shadows",RangeValuePattern.Pattern);
        Need(!shadow.Current.IsReadOnly && shadow.Current.Minimum==0 && shadow.Current.Maximum==100,"Unexpected shadow slider range");
        shadow.SetValue(35); // Appearance setting of the disposable Smooth profile only.
        Shadows(35);
        var saved=Path.Combine(fixture,"export.toml");
        var imported=Path.Combine(fixture,"import.toml");
        Need(!File.Exists(saved) && !File.Exists(imported),"Fresh files required");
        Search("Settings in a file");
        Pattern<InvokePattern>("Save\u2026, Settings in a file",InvokePattern.Pattern).Invoke();
        FileDialog(saved,true);
        string exported;
        try { exported=Until(()=>File.Exists(saved)?File.ReadAllText(saved):null,"export completed"); }
        catch(TimeoutException) {
            // Inspect only three fixed synthetic candidates; no directory listing or private file contents.
            Console.Error.WriteLine("No requested export: duplicateExtension={0}, unchangedDefaultInFixture={1}, modifiedConfig={2}",
                File.Exists(saved+".toml"),File.Exists(Path.Combine(fixture,"Smooth.toml")),File.ReadAllText(cfg)!=off);
            throw;
        }
        Need(exported.Contains("[quick]") && exported.Contains("percent = false"),
             "Export did not contain the synthetic live settings");
        File.WriteAllText(imported,exported.Replace("percent = false","percent = true"));
        Reopen(Path.GetFullPath(a[1]));
        Search("Settings from a file");
        Pattern<InvokePattern>("Load\u2026, Settings from a file",InvokePattern.Pattern).Invoke();
        FileDialog(imported,false);
        Reopen(Path.GetFullPath(a[1]));
        Search("Show percentages");
        State("Show percentages",ToggleState.On);
        Until(()=>File.ReadAllText(cfg).Contains("percent = true")?"saved":null,"import persisted");
        Search("Shadows");
        Shadows(35);
        Console.WriteLine("Native shadows 100 -> 35 -> export/import 35; opt-ins stayed off; actual native Save/Load dialogs and restored settings passed");
    }
    static int Main(string[] a) {
        try { Do(a);return 0; } catch(Exception e) {Console.Error.WriteLine(e);return 1;}
    }
}
