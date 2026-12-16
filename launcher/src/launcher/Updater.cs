// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Threading;

namespace Kelvaroq {
internal sealed class UpdateRecord {
    internal bool Legacy;
    internal SharedUpdateFile SharedPlan, SharedNotice;
    public int format { get; set; }
    public string tag { get; set; }
    public string from { get; set; }
    public string install { get; set; }
    public string staged { get; set; }
    public string backup { get; set; }
    public string state { get; set; }
    public string reason { get; set; }
    public int helper { get; set; }
    public List<string> replaced { get; set; }
    public List<string> added { get; set; }
    public List<string> removed { get; set; }
    public string installer { get; set; }
    public UpdateRecord() { format = 1; replaced = new List<string>(); added = new List<string>(); removed = new List<string>(); }
}

internal static class Updater {
    internal const int ConfirmSeconds = 90;
    internal static string RootForTests;
    internal static string Root {
        get {
            if (RootForTests != null) return RootForTests;
            string local = Product.Local;
            if (String.IsNullOrEmpty(local)) local = Path.GetTempPath();
            return Path.Combine(local,"Kelvaroq","updates");
        }
    }
    internal static readonly string[] Programs = {"Kelvaroq.exe","kelvaroq-desktop.exe","kelvaroq-cli.exe","kelvaroq-nvprofile.exe","kelvaroq_simd.dll","kelvaroq_pq.dll","native\\kelvaroq-engine.exe","native\\kelvaroq-watch.exe","KelvaroqSetup.exe"};

    internal static string HashFile(string path) { using (var s = File.OpenRead(path)) return Files.Hash(s); }

    internal static List<string> Shipped(string install) {
        var list = new List<string>();
        try {
            string path = Path.Combine(install,UpdateManifest.FileList);
            if (!File.Exists(path)) return list;
            var data = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path,Encoding.UTF8));
            object files;
            if (data == null || !data.TryGetValue("files",out files) || !(files is System.Collections.ArrayList)) return list;
            foreach (var entry in (System.Collections.ArrayList)files) {
                var name = entry as string;
                if (name != null && name != UpdateManifest.FileList && UpdateManifest.SafePath(name)) list.Add(UpdateManifest.Local(name));
            }
        } catch (Exception e) { if (!(e is ArgumentException || e is InvalidOperationException || Diagnostics.Unavailable(e))) throw; }
        return list;
    }

    internal static int LockedRetries = 20;
    internal sealed class LockedFile : IOException {
        internal readonly string File;
        internal LockedFile(string file,Exception inner) : base(file,inner) { File = file; }
    }
    internal static void Retry(string file,Action action) {
        for (int attempt = 0; ; attempt++) {
            try { action(); return; }
            catch (Exception e) {
                if (!(e is IOException || e is UnauthorizedAccessException) || e is FileNotFoundException || e is DirectoryNotFoundException) throw;
                if (attempt + 1 >= LockedRetries) throw new LockedFile(file,e);
                Thread.Sleep(500);
            }
        }
    }

    internal static bool Writable(string install) {
        try { Files.Probe(install,"updateFolderUnwritable"); return true; } catch (Problem) { return false; }
    }

    static IEnumerable<string> Relative(string folder) {
        string root = Path.GetFullPath(folder).TrimEnd('\\') + "\\";
        return Files.Tree(folder).Where(File.Exists).Select(f => Path.GetFullPath(f).Substring(root.Length));
    }

    internal static void Apply(UpdateRecord r,UpdateStore store) {
        store.Require(r);
        if (r.Legacy || r.installer != null || store.Ready(r.tag) == null) throw new Problem("updatePackage");
        var files = Relative(r.staged).Where(f => !Files.Names.Equals(f,UpdateStore.Marker)).ToList();
        if (files.Any(f => !UpdateManifest.SafePath(f.Replace('\\','/')))) throw new Problem("updatePackage");
        r.replaced = files.Where(f => File.Exists(Path.Combine(r.install,f))).ToList();
        r.added = files.Where(f => !File.Exists(Path.Combine(r.install,f))).ToList();
        r.removed = r.removed.Where(f => File.Exists(Path.Combine(r.install,f)) && !files.Contains(f,Files.Names)).ToList();
        r.state = "applying"; store.Save(r);
        if (Directory.Exists(r.backup)) Directory.Delete(r.backup,true);
        foreach (var f in r.replaced.Concat(r.removed)) {
            string target = Path.Combine(r.backup,f);
            Directory.CreateDirectory(Path.GetDirectoryName(target));
            Retry(f,() => File.Move(Path.Combine(r.install,f),target));
        }
        foreach (var f in files) {
            string target = Path.Combine(r.install,f);
            Directory.CreateDirectory(Path.GetDirectoryName(target));
            Retry(f,() => File.Copy(Path.Combine(r.staged,f),target,true));
        }
        r.state = "applied"; store.Save(r);
    }
    internal static void Rollback(UpdateRecord r,UpdateStore store,string reason) {
        store.Require(r);
        foreach (var f in r.added) {
            string target = Path.Combine(r.install,f);
            if (File.Exists(target)) Retry(f,() => File.Delete(target));
        }
        foreach (var f in r.replaced.Concat(r.removed)) {
            string saved = Path.Combine(r.backup,f), target = Path.Combine(r.install,f);
            if (!File.Exists(saved)) continue;
            if (File.Exists(target)) Retry(f,() => File.Delete(target));
            Directory.CreateDirectory(Path.GetDirectoryName(target));
            Retry(f,() => File.Move(saved,target));
        }
        try { if (Directory.Exists(r.backup)) Directory.Delete(r.backup,true); } catch (IOException) {}
        r.state = "rolledback"; r.reason = reason; store.Save(r);
    }
    static void Commit(UpdateRecord r,UpdateStore store) {
        if (r == null || r.Legacy) throw new Problem("updatePackage");
        store.Require(r);
        bool kept = false;
        try { kept = KeptVersion.Keep(r,store); } catch (Exception e) { if (!(Diagnostics.Unavailable(e) || e is ArgumentException)) throw; }
        if (!kept) try { if (r.backup != null && Directory.Exists(r.backup)) Directory.Delete(r.backup,true); } catch (IOException) {} catch (UnauthorizedAccessException) {}
        try { KeptVersion.Promote(store,r.tag); } catch (Exception e) { if (!(Diagnostics.Unavailable(e) || e is ArgumentException)) throw; }
        try { string folder = store.Folder(r.tag); if (Directory.Exists(folder)) Directory.Delete(folder,true); } catch (IOException) {} catch (UnauthorizedAccessException) {}
        r.state = "done"; store.Save(r);
    }
    internal static void Confirm(UpdateStore store,string version) {
        var r = store.Pending();
        if (r == null || r.tag != "v" + version) return;
        if (r.state == "applied") { r.state = "confirmed"; store.Save(r); }
        else if (r.state == "staged" && r.installer != null) Commit(r,store);
    }
    internal static bool RecoverIfInterrupted(UpdateStore store,string opening = null) {
        var r = store.Pending();
        if (r == null || (r.state != "applying" && r.state != "applied") || Alive(r.helper)) return false;
        if (UpdateStore.Resume && r.state == "applied" && r.tag == "v" + opening) return false;
        Rollback(r,store,"interrupted");
        return true;
    }
    internal static bool Alive(int pid) {
        if (pid <= 0) return false;
        try { using (var p = Process.GetProcessById(pid)) return !p.HasExited; } catch (ArgumentException) { return false; } catch (InvalidOperationException) { return false; }
    }

    internal static string Run(UpdateStore store,string tag,int launcher,Func<string,Process> start,TimeSpan confirm) {
        if (store.Ready(tag) == null) return "nothing";
        WaitExit(launcher,TimeSpan.FromSeconds(60));
        var r = store.Ready(tag);
        if (r == null || r.installer != null) return "nothing";
        r.helper = Process.GetCurrentProcess().Id; store.Save(r);
        string main = Path.Combine(r.install,"Kelvaroq.exe");
        var until = DateTime.UtcNow.AddSeconds(30);
        while (!Free(main) && DateTime.UtcNow < until) Thread.Sleep(200);
        try { Apply(r,store); }
        catch (Exception e) {
            if (!(e is IOException || e is UnauthorizedAccessException)) throw;
            var locked = e as LockedFile;
            string reason = locked != null ? "locked:" + locked.File : "apply: " + Files.Reason(e);
            try { Rollback(r,store,reason); }
            catch (IOException) { Thread.Sleep(1500); Rollback(r,store,reason); }
            Restart(start,r.install);
            return "rolledback";
        }
        Process started = null;
        try { started = start(r.install); } catch (Exception e) { if (!(e is System.ComponentModel.Win32Exception || e is IOException)) throw; }
        var deadline = DateTime.UtcNow + confirm;
        string outcome = null;
        while (outcome == null) {
            var now = store.Load();
            if (now != null && now.tag == tag && now.state == "confirmed") outcome = "confirmed";
            else if (started == null || started.HasExited && !Confirmed(store,tag)) outcome = "exited";
            else if (DateTime.UtcNow > deadline) outcome = "timeout";
            else Thread.Sleep(250);
        }
        if (outcome == "confirmed") { Commit(r,store); return "confirmed"; }
        KillTree(started);
        StopFolder(r.install);
        try { Rollback(r,store,outcome); }
        catch (IOException) { Thread.Sleep(1500); Rollback(r,store,outcome); }
        Restart(start,r.install);
        return "rolledback";
    }
    static bool Confirmed(UpdateStore store,string tag) { var r = store.Load(); return r != null && r.tag == tag && r.state == "confirmed"; }
    internal static void Restart(Func<string,Process> start,string install) {
        try { var p = start(install); if (p != null) p.Dispose(); } catch (Exception e) { if (!(e is System.ComponentModel.Win32Exception || e is IOException)) throw; }
    }
    internal static void WaitExit(int pid,TimeSpan limit) {
        if (pid <= 0) return;
        try { using (var p = Process.GetProcessById(pid)) p.WaitForExit((int)limit.TotalMilliseconds); } catch (ArgumentException) {} catch (InvalidOperationException) {}
    }
    internal static bool Free(string file) {
        if (!File.Exists(file)) return true;
        try { using (new FileStream(file,FileMode.Open,FileAccess.ReadWrite,FileShare.None)) return true; }
        catch (IOException) { return false; } catch (UnauthorizedAccessException) { return false; }
    }
    internal static void KillTree(Process p) {
        ProcessTree.Quit(p,Product.EngineNames,ProcessTree.QuitWait,Say);
        ProcessTree.Kill(p,10000);
    }
    static void Say(string line) { if (Diagnostics.Enabled) Diagnostics.LauncherLog(LogFiles.Folder,"Update: " + line); }
    internal static void StopFolder(string install) {
        string root = Path.GetFullPath(install).TrimEnd('\\');
        foreach (var engine in Product.EngineNames) ProcessTree.QuitFile(Path.Combine(root,"native",engine),ProcessTree.QuitWait,Say);
        foreach (var file in new[]{"Kelvaroq.exe","kelvaroq-desktop.exe","kelvaroq-cli.exe",@"native\kelvaroq-engine.exe",@"native\kelvaroq-watch.exe"})
            ProcessTree.StopFile(Path.Combine(root,file),10000);
    }

    internal static int Helper(string expected,int launcher,string tag) {
        var store = new UpdateStore(Root,expected);
        if (!Files.Names.Equals(store.Helper,Product.Base.TrimEnd('\\'))) return 2;
        string outcome = Run(store,tag,launcher,install => Process.Start(new ProcessStartInfo(Path.Combine(install,"Kelvaroq.exe")) { UseShellExecute = false, WorkingDirectory = install }),
            TimeSpan.FromSeconds(ConfirmSeconds));
        return outcome == "confirmed" ? 0 : 2;
    }

    internal static string Signer(string path) { return Authenticode.Signer(path); }
}

internal static class ProcessTree {
    const int Terminate = 0x0001, QueryLimited = 0x1000, Synchronize = 0x00100000;
    const uint WaitTimeout = 0x102;
    [StructLayout(LayoutKind.Sequential,CharSet = CharSet.Unicode)]
    struct Entry {
        public int size, usage, id; public IntPtr heap; public int module, threads, parent, priority, flags;
        [MarshalAs(UnmanagedType.ByValTStr,SizeConst = 260)] public string exe;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Basic { public IntPtr status, peb, affinity, priority, id, parent; }
    [DllImport("kernel32.dll",SetLastError = true)] static extern IntPtr CreateToolhelp32Snapshot(int flags,int id);
    [DllImport("kernel32.dll",CharSet = CharSet.Unicode)] static extern bool Process32FirstW(IntPtr snapshot,ref Entry entry);
    [DllImport("kernel32.dll",CharSet = CharSet.Unicode)] static extern bool Process32NextW(IntPtr snapshot,ref Entry entry);
    [DllImport("kernel32.dll",SetLastError = true)] static extern IntPtr OpenProcess(int access,bool inherit,int id);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll")] static extern bool GetProcessTimes(IntPtr process,out long created,out long exited,out long kernel,out long user);
    [DllImport("kernel32.dll")] static extern bool TerminateProcess(IntPtr process,uint code);
    [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr handle,uint milliseconds);
    [DllImport("kernel32.dll",CharSet = CharSet.Unicode)] static extern bool QueryFullProcessImageNameW(IntPtr process,int flags,StringBuilder name,ref int size);
    [DllImport("ntdll.dll")] static extern int NtQueryInformationProcess(IntPtr process,int infoClass,ref Basic info,int size,out int returned);

    sealed class Held { internal int Id; internal IntPtr Handle; internal long Created; }
    static long Created(IntPtr handle) {
        long created, exited, kernel, user;
        return GetProcessTimes(handle,out created,out exited,out kernel,out user) ? created : -1;
    }
    static List<KeyValuePair<int,int>> Snapshot() {
        var all = new List<KeyValuePair<int,int>>();
        IntPtr snapshot = CreateToolhelp32Snapshot(2,0);
        if (snapshot == IntPtr.Zero || snapshot == new IntPtr(-1)) return all;
        try {
            var e = new Entry { size = Marshal.SizeOf(typeof(Entry)) };
            for (bool more = Process32FirstW(snapshot,ref e); more; more = Process32NextW(snapshot,ref e)) all.Add(new KeyValuePair<int,int>(e.id,e.parent));
        } finally { CloseHandle(snapshot); }
        return all;
    }
    static List<Held> Descendants(IntPtr root,int rootId) {
        var found = new List<Held>();
        long rootCreated = Created(root);
        if (rootCreated < 0) return found;
        var all = Snapshot();
        var parents = new Queue<Held>(); parents.Enqueue(new Held { Id = rootId, Handle = root, Created = rootCreated });
        var seen = new HashSet<int> { rootId };
        while (parents.Count > 0) {
            var parent = parents.Dequeue();
            foreach (var pair in all) {
                if (pair.Value != parent.Id || seen.Contains(pair.Key)) continue;
                IntPtr h = OpenProcess(Terminate | QueryLimited | Synchronize,false,pair.Key);
                if (h == IntPtr.Zero) continue;
                var info = new Basic(); int returned;
                long created = Created(h);
                bool child = NtQueryInformationProcess(h,0,ref info,Marshal.SizeOf(typeof(Basic)),out returned) == 0 &&
                    info.parent.ToInt64() == parent.Id && created >= parent.Created && WaitForSingleObject(h,0) == WaitTimeout;
                if (!child) { CloseHandle(h); continue; }
                seen.Add(pair.Key);
                var held = new Held { Id = pair.Key, Handle = h, Created = created };
                found.Add(held); parents.Enqueue(held);
            }
        }
        return found;
    }
    internal static List<int> Of(Process root) {
        var tree = Descendants(root.Handle,root.Id);
        foreach (var p in tree) CloseHandle(p.Handle);
        return tree.Select(p => p.Id).ToList();
    }
    internal static void Kill(Process root,int wait) {
        if (root == null) return;
        List<Held> tree = null;
        try {
            if (root.HasExited) return;
            tree = Descendants(root.Handle,root.Id);
            TerminateProcess(root.Handle,1);
            foreach (var p in tree) TerminateProcess(p.Handle,1);
            var until = DateTime.UtcNow.AddMilliseconds(wait);
            root.WaitForExit(wait);
            foreach (var p in tree) WaitForSingleObject(p.Handle,(uint)Math.Max(0,(until - DateTime.UtcNow).TotalMilliseconds));
        } catch (Exception e) { if (!(e is InvalidOperationException || e is System.ComponentModel.Win32Exception)) throw; }
        finally { if (tree != null) foreach (var p in tree) CloseHandle(p.Handle); }
    }
    internal const int QuitWait = 30000;
    internal static string QuitEvent(int engine) { return @"Local\Kelvaroq-Quit-" + engine.ToString(CultureInfo.InvariantCulture); }
    internal static string SkipShadersEvent(int engine) { return @"Local\Kelvaroq-SkipShaders-" + engine.ToString(CultureInfo.InvariantCulture); }
    internal static int SkipShaders(Process root,string[] names) {
        if (root == null) return 0;
        List<Held> tree = null;
        int set = 0;
        try {
            if (root.HasExited) return 0;
            tree = Descendants(root.Handle,root.Id);
            foreach (var h in tree) {
                string image = Image(h.Handle);
                if (image == null || !names.Any(n => Files.Names.Equals(Path.GetFileName(image),n))) continue;
                EventWaitHandle skip;
                try {
                    if (EventWaitHandle.TryOpenExisting(SkipShadersEvent(h.Id),System.Security.AccessControl.EventWaitHandleRights.Modify,out skip))
                        using (skip) { skip.Set(); set++; }
                } catch (Exception e) { if (!(e is UnauthorizedAccessException || e is IOException)) throw; }
            }
        } catch (Exception e) {
            if (!(e is InvalidOperationException || e is System.ComponentModel.Win32Exception)) throw;
        } finally { if (tree != null) foreach (var p in tree) CloseHandle(p.Handle); }
        return set;
    }
    static string Image(IntPtr handle) {
        var name = new StringBuilder(1024); int size = name.Capacity;
        return QueryFullProcessImageNameW(handle,0,name,ref size) ? name.ToString(0,size) : null;
    }
    static string Ask(int id) {
        try {
            System.Threading.EventWaitHandle quit;
            if (System.Threading.EventWaitHandle.TryOpenExisting(QuitEvent(id),System.Security.AccessControl.EventWaitHandleRights.Modify,out quit))
                using (quit) { quit.Set(); return "quit event"; }
        } catch (Exception e) { if (!(e is UnauthorizedAccessException || e is IOException)) throw; }
        try { using (var p = Process.GetProcessById(id)) if (p.CloseMainWindow()) return "window close"; }
        catch (Exception e) { if (!(e is ArgumentException || e is InvalidOperationException || e is System.ComponentModel.Win32Exception)) throw; }
        return null;
    }
    static string Quit(List<Held> engines,int wait,Action<string> say) {
        var asked = new List<Held>();
        foreach (var e in engines) {
            string how = Ask(e.Id);
            if (how == null) continue;
            asked.Add(e);
            say("Asked the engine (process " + e.Id.ToString(CultureInfo.InvariantCulture) + ") to quit: " + how);
        }
        if (asked.Count == 0) return "none";
        var started = DateTime.UtcNow;
        var until = started.AddMilliseconds(wait);
        foreach (var e in asked) WaitForSingleObject(e.Handle,(uint)Math.Max(0,(until - DateTime.UtcNow).TotalMilliseconds));
        var left = asked.Where(e => WaitForSingleObject(e.Handle,0) == WaitTimeout).ToList();
        if (left.Count == 0) {
            say("The engine ended " + (DateTime.UtcNow - started).TotalSeconds.ToString("0.0",CultureInfo.InvariantCulture) + " s after the quit request");
            return "quit";
        }
        say("The engine did not end within " + (wait / 1000).ToString(CultureInfo.InvariantCulture) + " s of the quit request; ended");
        foreach (var e in left) TerminateProcess(e.Handle,1);
        foreach (var e in left) WaitForSingleObject(e.Handle,5000);
        return "killed";
    }
    internal static string Quit(Process root,string[] names,int wait,Action<string> say) {
        if (root == null) return "none";
        List<Held> tree = null;
        try {
            if (root.HasExited) return "none";
            tree = Descendants(root.Handle,root.Id);
            var all = new List<Held> { new Held { Id = root.Id, Handle = root.Handle } };
            all.AddRange(tree);
            var engines = all.Where(h => { string image = Image(h.Handle); return image != null && names.Any(n => Files.Names.Equals(Path.GetFileName(image),n)); }).ToList();
            return Quit(engines,wait,say);
        } catch (Exception e) {
            if (!(e is InvalidOperationException || e is System.ComponentModel.Win32Exception)) throw;
            return "none";
        } finally { if (tree != null) foreach (var p in tree) CloseHandle(p.Handle); }
    }
    internal static string QuitFile(string path,int wait,Action<string> say) {
        var held = new List<Held>();
        try {
            int self;
            using (var me = Process.GetCurrentProcess()) self = me.Id;
            var ids = new List<int>();
            foreach (var p in Process.GetProcessesByName(Path.GetFileNameWithoutExtension(path))) { ids.Add(p.Id); p.Dispose(); }
            foreach (int id in ids) {
                if (id == self) continue;
                IntPtr h = OpenProcess(Terminate | QueryLimited | Synchronize,false,id);
                if (h == IntPtr.Zero) continue;
                if (Files.Names.Equals(Image(h),path) && WaitForSingleObject(h,0) == WaitTimeout) held.Add(new Held { Id = id, Handle = h });
                else CloseHandle(h);
            }
            return Quit(held,wait,say);
        } finally { foreach (var h in held) CloseHandle(h.Handle); }
    }
    internal static void StopFile(string path,int wait) {
        int self;
        using (var me = Process.GetCurrentProcess()) self = me.Id;
        var ids = new List<int>();
        foreach (var p in Process.GetProcessesByName(Path.GetFileNameWithoutExtension(path))) { ids.Add(p.Id); p.Dispose(); }
        foreach (int id in ids) {
            if (id == self) continue;
            IntPtr h = OpenProcess(Terminate | QueryLimited | Synchronize,false,id);
            if (h == IntPtr.Zero) continue;
            try {
                var name = new StringBuilder(1024); int size = name.Capacity;
                if (QueryFullProcessImageNameW(h,0,name,ref size) && Files.Names.Equals(name.ToString(0,size),path)) {
                    TerminateProcess(h,1);
                    WaitForSingleObject(h,(uint)Math.Max(0,wait));
                }
            } finally { CloseHandle(h); }
        }
    }
}
}
