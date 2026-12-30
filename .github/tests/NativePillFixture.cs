// Only for an ephemeral Windows hosted worker. Never registers a startup command or another app's ID.
using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using Microsoft.Win32;
using Microsoft.Win32.SafeHandles;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Automation;

namespace SmoothIndependent {
 [ComVisible(true),Guid("00000001-0000-0000-C000-000000000046"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
 public interface IFixtureFactory {
  [PreserveSig]int CreateInstance(IntPtr outer,ref Guid iid,out IntPtr result);
  [PreserveSig]int LockServer([MarshalAs(UnmanagedType.Bool)]bool value);
 }
 [ComVisible(true),Guid("53E31837-6600-4A81-9395-75CFFE746F94"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
 public interface IFixtureCallback {
  [PreserveSig]int Activate([MarshalAs(UnmanagedType.LPWStr)]string sender,[MarshalAs(UnmanagedType.LPWStr)]string args,IntPtr input,uint count);
 }
 [ComVisible(true),ClassInterface(ClassInterfaceType.None)]
 public sealed class Callback : IFixtureCallback {
  readonly string owner;
  internal readonly ConcurrentQueue<string> observed=new ConcurrentQueue<string>();
  public Callback(string owner) { this.owner=owner; }
  public int Activate(string sender,string args,IntPtr input,uint count) {
   observed.Enqueue((sender==owner && count==0)?args:"UNEXPECTED_SENDER_OR_INPUT");return 0;
  }
 }
 [ComVisible(true),ClassInterface(ClassInterfaceType.None)]
 public sealed class Factory : IFixtureFactory {
  readonly Callback cb;
  public Factory(Callback cb){this.cb=cb;}
  public int CreateInstance(IntPtr outer,ref Guid iid,out IntPtr result){
   result=IntPtr.Zero;if (outer!=IntPtr.Zero) return unchecked((int)0x80040110);
   var p=Marshal.GetIUnknownForObject(cb);try{return Marshal.QueryInterface(p,ref iid,out result);}finally{Marshal.Release(p);}
  }
  public int LockServer(bool value){return 0;}
 }
 public sealed class Recorder : IDisposable {
  [DllImport("ole32.dll")]static extern int CoInitializeEx(IntPtr ignored,uint model);
  [DllImport("ole32.dll")]static extern void CoUninitialize();
  [DllImport("ole32.dll")]static extern int CoRegisterClassObject(ref Guid id,[MarshalAs(UnmanagedType.IUnknown)]object value,uint context,uint flags,out uint cookie);
  [DllImport("ole32.dll")]static extern int CoRevokeClassObject(uint cookie);
  readonly ManualResetEvent ready=new ManualResetEvent(false),stop=new ManualResetEvent(false);
  readonly Callback cb;readonly Thread th;readonly Guid id;Exception error;
  public Recorder(Guid id,string sender) {
   this.id=id;cb=new Callback(sender);th=new Thread(Run){IsBackground=true};th.SetApartmentState(ApartmentState.MTA);th.Start();
   if(!ready.WaitOne(5000))throw new TimeoutException("fixture COM registration");
   if(error!=null)throw new InvalidOperationException("fixture COM registration",error);
  }
  void Run(){
   bool initialized=false;uint cookie=0;var f=new Factory(cb);
   try{int hr=CoInitializeEx(IntPtr.Zero,0);Marshal.ThrowExceptionForHR(hr);initialized=true;var name=id;
    Marshal.ThrowExceptionForHR(CoRegisterClassObject(ref name,f,4,1,out cookie));ready.Set();stop.WaitOne();
   }catch(Exception e){error=e;ready.Set();}
   finally{if(cookie!=0)CoRevokeClassObject(cookie);if(initialized)CoUninitialize();GC.KeepAlive(f);}
  }
  public int Count{get{return cb.observed.Count;}}
  public string[] Received(){return cb.observed.ToArray();}
  public void Dispose(){stop.Set();if(!th.Join(5000))throw new TimeoutException("COM fixture teardown");}
 }
 // These leaves belong only to the current fixture. Parents are owned/verified by the
 // dedicated hosted wrapper. Do not create parents, reuse any existing leaf, or recursively delete.
 public sealed class OwnedRegistryLeaf : IDisposable {
  [DllImport("advapi32.dll",CharSet=CharSet.Unicode)]
  static extern int RegCreateKeyEx(SafeRegistryHandle parent,string leaf,uint reserved,string cls,uint options,uint access,IntPtr security,out SafeRegistryHandle key,out uint disposition);
  readonly RegistryKey parent;
  RegistryKey key;
  readonly string leaf;
  readonly Dictionary<string,string> expected=new Dictionary<string,string>(StringComparer.OrdinalIgnoreCase);
  bool disposed;
  public OwnedRegistryLeaf(string branch,string leaf){
   if(branch!=@"Software\Classes\CLSID"&&branch!=@"Software\Classes\AppUserModelId")throw new ArgumentException("Unknown fixture branch");
   Guid parsed;
   if(branch.EndsWith("CLSID",StringComparison.Ordinal)){
    if(!Guid.TryParseExact(leaf,"B",out parsed))throw new ArgumentException("Fixture CLSID");
   }else if(!leaf.StartsWith("SmoothFixture.",StringComparison.Ordinal)||!Guid.TryParseExact(leaf.Substring("SmoothFixture.".Length),"N",out parsed))throw new ArgumentException("Fixture AUMID");
   this.leaf=leaf;
   using(var machine=RegistryKey.OpenBaseKey(RegistryHive.LocalMachine,RegistryView.Registry64))
   using(var exists=machine.OpenSubKey(branch+@"\"+leaf)){
    if(exists!=null)throw new InvalidOperationException("BLOCKED: machine fixture leaf already exists");
   }
   using(var user=RegistryKey.OpenBaseKey(RegistryHive.CurrentUser,RegistryView.Registry64)){
    parent=user.OpenSubKey(branch,true);
   }
   if(parent==null)throw new InvalidOperationException("BLOCKED: standard fixture parent unavailable; wrapper must own it if needed");
   SafeRegistryHandle created=null;
   try{
    uint disposition;
    int code=RegCreateKeyEx(parent.Handle,leaf,0,null,1,0x2001f,IntPtr.Zero,out created,out disposition); // REG_OPTION_VOLATILE, KEY_READ | KEY_WRITE
    if(code!=0||disposition!=1)throw new InvalidOperationException("BLOCKED: could not atomically create a new fixture-only registry leaf (error/disposition "+code+"/"+disposition+")");
    key=RegistryKey.FromHandle(created,RegistryView.Registry64);
    created=null; // RegistryKey owns SafeRegistryHandle now.
   }catch{if(created!=null)created.Dispose();parent.Dispose();throw;}
  }
  public void Write(string name,string value){
   if(disposed||expected.ContainsKey(name))throw new InvalidOperationException("Duplicate/closed fixture write");
   if(name!=""&&name!="CustomActivator"&&name!="DisplayName")throw new ArgumentException("Unexpected fixture value");
   key.SetValue(name,value,RegistryValueKind.String);expected.Add(name,value);
  }
  public void Dispose(){
   if(disposed)return;disposed=true;
   try{
    // Inspect only the exact atomically-created random key; any foreign additions are a hard failure.
    if(key.SubKeyCount!=0||key.ValueCount!=expected.Count)throw new InvalidOperationException("FAIL: unexpected registry contents in the owned fixture leaf; left untouched");
    foreach(string name in key.GetValueNames()){
     string value;
     if(!expected.TryGetValue(name,out value)||key.GetValueKind(name)!=RegistryValueKind.String||
      !String.Equals(key.GetValue(name,null,RegistryValueOptions.DoNotExpandEnvironmentNames) as string,value,StringComparison.Ordinal))
       throw new InvalidOperationException("FAIL: unexpected or changed registry value in the owned fixture leaf; left untouched");
    }
    foreach(string name in expected.Keys)key.DeleteValue(name,true);
    if(key.SubKeyCount!=0||key.ValueCount!=0)throw new InvalidOperationException("FAIL: owned fixture leaf no longer empty; left in place");
    key.Dispose();key=null;
    parent.DeleteSubKey(leaf,true); // Nonrecursive; fails if a child key appeared.
    using(var remains=parent.OpenSubKey(leaf)){if(remains!=null)throw new InvalidOperationException("FAIL: owned fixture leaf still exists");}
   }finally{if(key!=null)key.Dispose();parent.Dispose();}
  }
 }
 public static class OwnedPill {
  [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr FindWindowEx(IntPtr parent,IntPtr after,string cls,string title);
  [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
  [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll",SetLastError=true)]static extern IntPtr SendMessageTimeout(IntPtr h,uint msg,UIntPtr w,IntPtr l,uint flags,uint timeout,out UIntPtr result);
  static bool Responsive(IntPtr h){UIntPtr ignored; return SendMessageTimeout(h,0,UIntPtr.Zero,IntPtr.Zero,2,400,out ignored)!=IntPtr.Zero;} // WM_NULL, owned shell only
  [StructLayout(LayoutKind.Sequential)] private struct WorkArea { public int Left,Top,Right,Bottom; }
  [DllImport("user32.dll",SetLastError=true)]static extern bool SystemParametersInfo(uint action,uint u,ref WorkArea box,uint f);
  // Only the documented primary Windows taskbar class and screen work area; no third-party windows/titles.
  public static string ExplorerSnapshot() {
   var h=FindWindowEx(IntPtr.Zero,IntPtr.Zero,"Shell_TrayWnd",null);uint pid=0;
   if(h==IntPtr.Zero||!IsWindowVisible(h))return null;
   GetWindowThreadProcessId(h,out pid);
   try{using(var owner=Process.GetProcessById((int)pid)){if(!String.Equals(owner.ProcessName,"explorer",StringComparison.OrdinalIgnoreCase))return null;}}catch(ArgumentException){return null;}
   var area=new WorkArea();if(!SystemParametersInfo(48,0,ref area,0))return null;
   return String.Format("{0:x}/{1}/{2},{3},{4},{5}",h.ToInt64(),pid,area.Left,area.Top,area.Right,area.Bottom);
  }
  public static bool Surface(int expectedPid){
   IntPtr h=IntPtr.Zero;while((h=FindWindowEx(IntPtr.Zero,h,"SmoothShell",null))!=IntPtr.Zero){uint pid;GetWindowThreadProcessId(h,out pid);if(pid==expectedPid&&IsWindowVisible(h))return true;}return false;
  }
  // Unlike a negative Find(), a good sample requires the candidate's actual, visible idle pill
  // and a responsive shell window. Scan all owned accessibility names (including hidden spots)
  // for each independent title/body/tag/sender marker. Never log observed names.
  public static bool DeniedSample(int expectedPid,string idle,string[] forbidden){
   bool alive=false,complete=true;
   IntPtr h=IntPtr.Zero;while((h=FindWindowEx(IntPtr.Zero,h,"SmoothShell",null))!=IntPtr.Zero){
    uint pid;GetWindowThreadProcessId(h,out pid);if(pid!=expectedPid||!IsWindowVisible(h))continue;
    try{
     var root=AutomationElement.FromHandle(h);
     var group=root.FindFirst(TreeScope.Children,new AndCondition(new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.Group),new PropertyCondition(AutomationElement.NameProperty,"Pill")));
     if(group!=null && !group.Current.IsOffscreen){
      foreach(AutomationElement e in group.FindAll(TreeScope.Descendants,new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.Button))){
       var state=e.Current;
       if(!state.IsOffscreen && state.Name=="Home, "+idle && !state.BoundingRectangle.IsEmpty && state.BoundingRectangle.Width>0 && state.BoundingRectangle.Height>0 && Responsive(h))alive=true;
      }
     }
     foreach(AutomationElement e in root.FindAll(TreeScope.Descendants,Condition.TrueCondition)){
      string name=e.Current.Name??String.Empty;
      foreach(string token in forbidden)if(!String.IsNullOrEmpty(token)&&name.IndexOf(token,StringComparison.OrdinalIgnoreCase)>=0)
       throw new InvalidOperationException("FAIL: an owned synthetic sender/title/body/tag marker appeared in candidate accessibility output while access was not granted.");
     }
    }catch(ElementNotAvailableException){complete=false;}
   }
   return alive&&complete;
  }
  static AutomationElement Setting(int expectedPid,string label,bool exact){
   IntPtr h=IntPtr.Zero;while((h=FindWindowEx(IntPtr.Zero,h,"SmoothShell",null))!=IntPtr.Zero){
    uint pid;GetWindowThreadProcessId(h,out pid);if(pid!=expectedPid||!IsWindowVisible(h))continue;
    try{
     var root=AutomationElement.FromHandle(h);
     var group=root.FindFirst(TreeScope.Children,new AndCondition(new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.Group),new PropertyCondition(AutomationElement.NameProperty,"Settings")));
     if(group==null)continue;
     foreach(AutomationElement e in group.FindAll(TreeScope.Descendants,Condition.TrueCondition)){
      if(e.Current.IsOffscreen)continue;
      var name=e.Current.Name??String.Empty;
      if(name==label||(!exact&&name.StartsWith(label+", ",StringComparison.Ordinal)))return e;
     }
    }catch(ElementNotAvailableException){}
   }return null;
  }
  // Read-only application-side preflight: use the real Settings search field, not an access prompt.
  public static bool SearchSettings(int expectedPid,string text){
   try{var e=Setting(expectedPid,"Find a setting",false);object p;if(e==null||!e.TryGetCurrentPattern(ValuePattern.Pattern,out p))return false;
    ((ValuePattern)p).SetValue(text);return true;}catch(ElementNotAvailableException){return false;}
  }
  public static bool PillSelected(int expectedPid){
   try{var e=Setting(expectedPid,"Pill, Show new ones",true);object p;if(e==null||!e.TryGetCurrentPattern(SelectionItemPattern.Pattern,out p))return false;
    return ((SelectionItemPattern)p).Current.IsSelected;}catch(ElementNotAvailableException){return false;}
  }
  public static bool ReportsDenied(int expectedPid){
   try{var e=Setting(expectedPid,"Open settings, Windows is not sharing notifications, Allow access in Windows settings",true);
    // Deliberately do NOT invoke this button or open Windows permission settings.
    return e!=null&&e.Current.IsEnabled&&e.Current.ControlType==ControlType.Button;}catch(ElementNotAvailableException){return false;}
  }
  public static bool Find(int expectedPid,string title,string contents,bool invoke){
   IntPtr h=IntPtr.Zero;while((h=FindWindowEx(IntPtr.Zero,h,"SmoothShell",null))!=IntPtr.Zero){
    uint pid;GetWindowThreadProcessId(h,out pid);if(pid!=expectedPid||!IsWindowVisible(h))continue;
    try{
     var b=new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.Button);
     var root=AutomationElement.FromHandle(h);
     var group=root.FindFirst(TreeScope.Children,new AndCondition(new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.Group),new PropertyCondition(AutomationElement.NameProperty,"Pill")));
     if(group==null)continue;
     foreach(AutomationElement e in group.FindAll(TreeScope.Descendants,b)){
      // Only the fixture can have both exact synthetic words. Do not print any observed label.
      if(e.Current.IsOffscreen||e.Current.Name.IndexOf(title+". "+contents,StringComparison.Ordinal)<0)continue;
      object v;if(!e.TryGetCurrentPattern(InvokePattern.Pattern,out v))continue;
      if(invoke)((InvokePattern)v).Invoke();return true;
     }
    }catch(ElementNotAvailableException){}
   }return false;
  }
 }
}