// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Web.Script.Serialization;
using Microsoft.Win32;

namespace Kelvaroq {
internal sealed class Payload {
    public string version { get; set; }
    public string sha256 { get; set; }
    public long size { get; set; }
    public long installed_bytes { get; set; }
    internal string Path;
    const string ExeName = "Kelvaroq.Payload.exe", JsonName = "Kelvaroq.Payload.json";

    internal static Payload Find(string given) {
        var assembly = Assembly.GetExecutingAssembly();
        using (var stream = assembly.GetManifestResourceStream(JsonName)) {
            if (stream != null) using (var reader = new StreamReader(stream)) return new JavaScriptSerializer().Deserialize<Payload>(reader.ReadToEnd());
        }
        if (String.IsNullOrEmpty(given) || !File.Exists(given)) return null;
        string json = System.IO.Path.ChangeExtension(given,".json");
        var p = File.Exists(json) ? new JavaScriptSerializer().Deserialize<Payload>(File.ReadAllText(json)) : new Payload();
        p.Path = given;
        if (p.size == 0) p.size = new FileInfo(given).Length;
        return p;
    }
    internal bool Embedded { get { return Path == null; } }
    internal string Extract(string folder,Action<int> progress) {
        string target = System.IO.Path.Combine(folder,"Kelvaroq-Setup.exe");
        if (Embedded) {
            using (var source = Assembly.GetExecutingAssembly().GetManifestResourceStream(ExeName))
            using (var dest = new FileStream(target,FileMode.CreateNew,FileAccess.Write,FileShare.None)) {
                var buffer = new byte[1 << 20]; long done = 0; int n;
                while ((n = source.Read(buffer,0,buffer.Length)) > 0) {
                    dest.Write(buffer,0,n); done += n;
                    if (size > 0) progress((int)(done * 100 / size));
                }
                dest.Flush(true);
            }
        } else File.Copy(Path,target);
        if (!String.IsNullOrEmpty(sha256) && !String.Equals(Hash(target),sha256,StringComparison.OrdinalIgnoreCase))
            throw new SetupProblem("failPayload");
        string mine = Signer(Assembly.GetExecutingAssembly().Location);
#if KELVAROQ_PC_BIND
        if (mine == null || Signer(target) != mine) throw new SetupProblem("failPayload");
#else
        if (mine != null && Signer(target) != mine) throw new SetupProblem("failPayload");
#endif
        return target;
    }
    static string Hash(string file) {
        using (var sha = SHA256.Create()) using (var s = File.OpenRead(file))
            return BitConverter.ToString(sha.ComputeHash(s)).Replace("-","").ToLowerInvariant();
    }
    internal static string Signer(string file) {
        return Authenticode.Signer(file);
    }
}

internal sealed class SetupProblem : Exception {
    internal readonly object[] Args;
    internal SetupProblem(string key,params object[] args) : base(key) { Args = args; }
}

internal sealed partial class Installed {
    internal const string Key = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\{15AF9981-CE1E-4BA8-A53F-A7C48E052380}_is1";
    internal string Location, Version;
    internal bool AllUsers;
    internal string Uninstaller { get { return System.IO.Path.Combine(Location,"unins000.exe"); } }

    [System.Runtime.InteropServices.DllImport("kernel32.dll",SetLastError = true)] static extern IntPtr OpenProcess(int access,bool inherit,int id);
    [System.Runtime.InteropServices.DllImport("kernel32.dll",CharSet = System.Runtime.InteropServices.CharSet.Unicode,SetLastError = true)]
    static extern bool QueryFullProcessImageNameW(IntPtr process,int flags,StringBuilder name,ref int size);
    [System.Runtime.InteropServices.DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    static readonly string[] Programs = {"Kelvaroq","kelvaroq-desktop","kelvaroq-cli","kelvaroq-engine","kelvaroq-watch","kelvaroq-nvprofile"};
    internal List<Process> Running() {
        var found = new List<Process>();
        string prefix = Location + "\\";
        foreach (var name in Programs)
            foreach (var p in Process.GetProcessesByName(name)) {
                string path = ImagePath(p.Id);
                if (path != null && path.StartsWith(prefix,StringComparison.OrdinalIgnoreCase)) found.Add(p); else p.Dispose();
            }
        return found;
    }
    static string ImagePath(int id) {
        IntPtr handle = OpenProcess(0x1000,false,id);
        if (handle == IntPtr.Zero) return null;
        try {
            var name = new StringBuilder(1024); int size = name.Capacity;
            return QueryFullProcessImageNameW(handle,0,name,ref size) ? name.ToString(0,size) : null;
        } finally { CloseHandle(handle); }
    }
    static partial void CloseUnlistedWindow(Process process);

    internal static bool Close(List<Process> running) {
        try {
            if (Environment.GetEnvironmentVariable("KELVAROQ_SETUP_GRACEFUL") == "0")
                return running.Count == 0;
            foreach (var p in running)
                if (!p.HasExited && String.Equals(p.ProcessName,"kelvaroq-desktop",StringComparison.OrdinalIgnoreCase)) {
                    if (!p.CloseMainWindow()) CloseUnlistedWindow(p);
                }
            var until = DateTime.UtcNow.AddSeconds(20);
            foreach (var p in running)
                if (!p.WaitForExit((int)Math.Max(0,(until - DateTime.UtcNow).TotalMilliseconds))) return false;
            return true;
        } catch (Exception e) {
            if (!(e is InvalidOperationException || e is System.ComponentModel.Win32Exception)) throw;
            return false;
        } finally { foreach (var p in running) p.Dispose(); }
    }

    internal static void PrepareUpgrade(string folder,Func<List<Process>,bool> close,bool worker = false) {
        var target = new Installed { Location = Path.GetFullPath(folder).TrimEnd('\\') };
        if (!close(target.Running())) throw new SetupProblem("failInUse");
        target.RequireStopped();
        if (!worker && ProfileChecks) RequireIdleProfile();
    }

    internal void RequireStopped() {
        var remaining = Running();
        foreach (var p in remaining) p.Dispose();
        if (remaining.Count != 0) throw new SetupProblem("failInUse");
    }

    internal static bool ProfileChecks { get { return Environment.GetEnvironmentVariable("KELVAROQ_SETUP_LEDGER") != "0"; } }
    internal static string ProfileHome { get { return Path.Combine(SetupPlaces.Roaming,"Kelvaroq"); } }

    internal static string[] LockFolders() {
        string local = Path.Combine(SetupPlaces.Local,"Kelvaroq","settings");
        string temp = Path.Combine(SetupPlaces.TestMode ? SetupPlaces.Local : Path.GetTempPath(),"Kelvaroq");
        return new[]{ ProfileHome,local,temp }.Distinct(StringComparer.OrdinalIgnoreCase).ToArray();
    }

    internal static void RequireIdleProfile() {
        if (ProfileChecks && LockFolders().Any(ProfileFile.Held)) throw new SetupProblem("failOtherCopy");
    }

    internal static Installed Resolve(string scope,string target,string origin,Installed user,Installed machine) {
        if (user != null && machine != null && Environment.GetEnvironmentVariable("KELVAROQ_SETUP_SCOPE") == "0")
            throw new SetupProblem("failInUse");
        if (scope != null && scope != "machine" && scope != "user") throw new SetupProblem("failInUse");
        if ((scope == null) != (target == null) || (origin == null && target == null))
            throw new SetupProblem("failInUse");
        Func<string,string> full = path => Path.GetFullPath(path).TrimEnd('\\');
        var matches = new[]{ user, machine }.Where(item => item != null &&
            (target == null || String.Equals(full(target),full(item.Location),StringComparison.OrdinalIgnoreCase)) &&
            (origin == null || String.Equals(full(origin),full(item.Location),StringComparison.OrdinalIgnoreCase))).ToArray();
        if (matches.Length != 1 || (scope != null && matches[0].AllUsers != (scope == "machine")))
            throw new SetupProblem("failInUse");
        return matches[0];
    }

    internal static Installed Find(bool? allUsers = null) {
        foreach (var hive in new[]{RegistryHive.CurrentUser,RegistryHive.LocalMachine}) {
            if (allUsers.HasValue && allUsers.Value != (hive == RegistryHive.LocalMachine)) continue;
            try {
                using (var root = RegistryKey.OpenBaseKey(hive,RegistryView.Registry64))
                using (var key = root.OpenSubKey(Key)) {
                    if (key == null) continue;
                    string location = key.GetValue("InstallLocation") as string;
                    if (String.IsNullOrEmpty(location)) continue;
                    return new Installed { Location = location.TrimEnd('\\'), Version = key.GetValue("DisplayVersion") as string ?? "?", AllUsers = hive == RegistryHive.LocalMachine };
                }
            } catch (Exception e) { if (!(e is System.Security.SecurityException || e is UnauthorizedAccessException || e is IOException)) throw; }
        }
        return null;
    }
}

internal sealed class InstallCancellation {
    internal bool Open, Requested;
    bool undo;

    static bool AllowUndo { get { return Environment.GetEnvironmentVariable("KELVAROQ_SETUP_UNDO_NEW") == "1"; } }

    internal bool Allowed(BackendRun run,Installed previous) {
        return Environment.GetEnvironmentVariable("KELVAROQ_SETUP_CANCEL") != "0" &&
            run != null && !run.Finished && !Requested &&
            (run.Phase == "prepare" || (run.Phase == "copy" && previous == null && AllowUndo && run.NewDestination));
    }

    internal void Refresh(BackendRun run,Installed previous) {
        if (!Allowed(run,previous)) Open = false;
    }

    internal void Confirm(BackendRun run,Installed previous) {
        if (!Open) return;
        Open = false;
        run.Poll();
        if (!Allowed(run,previous)) return;
        undo = run.Phase == "copy";
        Requested = undo || run.Cancel();
    }

    internal bool CanUndo(BackendRun run,Installed previous) {
        return undo && Requested && previous == null && AllowUndo && run.NewDestination &&
            run.ExitCode == 0 && run.Phase == "done";
    }
}

internal sealed class BackendRun {
    internal readonly string Folder, ProgressFile, LogFile, CancelFile, ResultFile;
    Process process;
    internal string Phase = "prepare";
    internal long Done, Total;
    internal int? ExitCode;
    internal bool Finished { get { return ExitCode.HasValue; } }

    internal BackendRun(string folder) {
        Folder = folder;
        ProgressFile = System.IO.Path.Combine(folder,"progress.txt");
        LogFile = System.IO.Path.Combine(folder,"install.log");
        CancelFile = System.IO.Path.Combine(folder,"cancel");
        ResultFile = System.IO.Path.Combine(folder,"uninstall-result.txt");
    }
    internal List<string> Locked() {
        try {
            if (!File.Exists(ResultFile)) return new List<string>();
            var lines = File.ReadAllLines(ResultFile,Encoding.UTF8).Select(l => l.Trim()).Where(l => l.Length > 0).ToList();
            return lines.Count > 0 && lines[0] == "locked" ? lines.Skip(1).ToList() : new List<string>();
        } catch (Exception e) { if (e is IOException || e is UnauthorizedAccessException) return new List<string>(); throw; }
    }
    internal string UninstallArguments() {
        return "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /PROGRESS=" + Quote(ProgressFile) +
            " /UNINSTALLRESULT=" + Quote(ResultFile) + " /LOG=" + Quote(LogFile);
    }
    internal static string NewFolder() {
        string folder = System.IO.Path.Combine(System.IO.Path.GetTempPath(),"Kelvaroq-Setup-" + Guid.NewGuid().ToString("N").Substring(0,10));
        Directory.CreateDirectory(folder);
        return folder;
    }
    internal static string Quote(string s) { return "\"" + s + "\""; }

    internal void Start(string exe,string arguments,bool waitForDone) {
        Start(new ProcessStartInfo(exe,arguments) { UseShellExecute = false, WorkingDirectory = System.IO.Path.GetDirectoryName(exe) },waitForDone);
    }
    internal void Start(ProcessStartInfo start,bool waitForDone) {
        this.waitForDone = waitForDone;
        try {
            process = Process.Start(start);
            if (process == null) throw new SetupProblem("failError",1);
        } catch (System.ComponentModel.Win32Exception e) {
            if (e.NativeErrorCode == 1223 && start.Verb == "runas") { ExitCode = 2; return; }
            throw new SetupProblem("failStart",e.Message);
        }
    }
    bool waitForDone;
    DateTime? exitedAt;
    internal void Poll() {
        try {
            if (File.Exists(ProgressFile)) {
                string line;
                using (var s = new FileStream(ProgressFile,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete))
                using (var r = new StreamReader(s)) line = r.ReadLine();
                var words = (line ?? "").Trim().Split(' ');
                long d, t;
                if (words[0].Length > 0) {
                    Phase = words[0];
                    NewDestination = words.Length == 4 && words[3] == "new";
                }
                if (words.Length >= 3 && Int64.TryParse(words[1],out d) && Int64.TryParse(words[2],out t)) { Done = d; Total = t; }
            }
        } catch (IOException) {} catch (UnauthorizedAccessException) {}
        if (process != null && process.HasExited && !exitedAt.HasValue) exitedAt = DateTime.UtcNow;
        if (!exitedAt.HasValue) return;
        int code = process.ExitCode;
        if (waitForDone && code == 0 && Phase != "done" && DateTime.UtcNow - exitedAt.Value < TimeSpan.FromMinutes(15)) return;
        ExitCode = code == 0 && waitForDone && Phase != "done" ? 1 : code;
    }
    internal bool NewDestination { get; private set; }
    internal bool Cancel() {
        try { File.WriteAllText(CancelFile,"cancel"); return true; }
        catch (IOException) { return false; }
        catch (UnauthorizedAccessException) { return false; }
    }
    internal string LockedBy() {
        foreach (var line in LogTail(400)) {
            int at = line.IndexOf("RestartManager found an application using one of our files:",StringComparison.Ordinal);
            if (at >= 0) return line.Substring(at + 60).Trim();
        }
        return null;
    }
    internal IEnumerable<string> LogTail(int lines) {
        try {
            if (!File.Exists(LogFile)) return new string[0];
            using (var s = new FileStream(LogFile,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete))
            using (var r = new StreamReader(s,Encoding.Default)) {
                var all = r.ReadToEnd().Replace("\r","").Split('\n').Where(l => l.Trim().Length > 0).ToList();
                return all.Skip(Math.Max(0,all.Count - lines)).ToList();
            }
        } catch (IOException) { return new string[0]; }
    }
}

internal static class DriverCacheGiveBack {
    internal static string SettingsFile { get { return System.IO.Path.Combine(SetupPlaces.Roaming,"Kelvaroq","settings"); } }
    internal static string Previous(string settingsFile) {
        try {
            if (!File.Exists(settingsFile)) return null;
            var props = new JavaScriptSerializer().Deserialize<Dictionary<string,object>>(File.ReadAllText(settingsFile));
            object value;
            return props != null && props.TryGetValue("nvGlobalCachePrevious",out value) ? Valid(value as string) : null;
        } catch (Exception e) {
            if (e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is InvalidOperationException || e is System.Security.SecurityException) return null;
            throw;
        }
    }
    internal static string Valid(string value) {
        string v = (value ?? "").Trim();
        if (v == "none") return v;
        uint parsed;
        return v.StartsWith("0x",StringComparison.OrdinalIgnoreCase) && v.Length >= 3 && v.Length <= 10
            && UInt32.TryParse(v.Substring(2),NumberStyles.AllowHexSpecifier,CultureInfo.InvariantCulture,out parsed) ? v : null;
    }
    internal static string Arguments(string previous,bool elevate) { return "global --global-cache restore=" + previous + (elevate ? " --elevate" : ""); }
    internal static void Run(Installed installed,bool elevate) {
        if (SetupPlaces.TestMode || installed == null) return;
        string previous = Previous(SettingsFile);
        if (previous == null) return;
        string tool = System.IO.Path.Combine(installed.Location,"kelvaroq-nvprofile.exe");
        if (!File.Exists(tool)) return;
        try {
            using (var p = Process.Start(new ProcessStartInfo(tool,Arguments(previous,elevate)) { UseShellExecute = false, CreateNoWindow = true, WorkingDirectory = installed.Location })) {
                if (p != null && !p.WaitForExit(180000)) { try { p.Kill(); } catch (InvalidOperationException) {} catch (System.ComponentModel.Win32Exception) {} }
            }
        } catch (Exception e) { if (!(e is System.ComponentModel.Win32Exception || e is InvalidOperationException || e is IOException)) throw; }
    }
}

internal static class SetupPlaces {
    static string Profile { get { string d = Environment.GetEnvironmentVariable("KELVAROQ_PROFILE_DIR"); return String.IsNullOrWhiteSpace(d) || !System.IO.Path.IsPathRooted(d) ? null : d.Trim(); } }
    internal static bool TestMode { get { return Profile != null; } }
    internal static bool Diagnostics { get { return Environment.GetEnvironmentVariable("KELVAROQ_SETUP_DIAGNOSTICS") != "0"; } }
    internal static void Refusal(string reason) {
        if (!Diagnostics || String.IsNullOrEmpty(Roaming)) return;
        try {
            var directory = Directory.CreateDirectory(System.IO.Path.Combine(Roaming,"Kelvaroq"));
            string file = System.IO.Path.Combine(directory.FullName,"launcher.log");
            if ((directory.Attributes & FileAttributes.ReparsePoint) != 0 ||
                File.Exists(file) && (File.GetAttributes(file) & FileAttributes.ReparsePoint) != 0) return;
            File.AppendAllText(file,DateTime.UtcNow.ToString("s",CultureInfo.InvariantCulture) +
                "Z raison exacte - setup: " + reason + "\n");
        } catch (Exception e) {
            if (!(e is IOException || e is UnauthorizedAccessException || e is System.Security.SecurityException)) throw;
        }
    }

    internal static string Local { get { return Profile != null ? System.IO.Path.Combine(Profile,"Local") : Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData); } }
    internal static string Roaming { get { return Profile != null ? System.IO.Path.Combine(Profile,"Roaming") : Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData); } }
    internal static int HandoffStatus(bool silent) {
        const int Pending = 997;
        return silent && Environment.GetEnvironmentVariable("KELVAROQ_SETUP_QUIET_STATUS") != "0" ? Pending : 0;
    }

    internal static bool CanRemoveProfile {
        get { return !Elevated && Environment.GetEnvironmentVariable("KELVAROQ_REMOVE_PROFILE") == "1"; }
    }
    internal static void RemoveProfile() {
        if (!CanRemoveProfile) throw new SetupProblem("failInUse");
        foreach (var root in new[]{Roaming,Local}) {
            if (!Path.IsPathRooted(root)) throw new SetupProblem("failInUse");
            var folder = new DirectoryInfo(Path.Combine(root,"Kelvaroq"));
            if (folder.Exists) RemoveFolder(folder);
        }
        LegacyFiles.Remove();
    }
    static void RemoveFolder(DirectoryInfo folder) {
        if ((folder.Attributes & FileAttributes.ReparsePoint) != 0) throw new SetupProblem("failInUse");
        foreach (var child in folder.GetDirectories()) RemoveFolder(child);
        foreach (var file in folder.GetFiles()) file.Delete();
        folder.Delete();
    }

    internal static string DefaultFolder(bool allUsers) {
        return allUsers ? System.IO.Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),"Kelvaroq")
                        : System.IO.Path.Combine(Local,"Programs","Kelvaroq");
    }
    internal static string Shown(string path) {
        foreach (var pair in new[]{ new KeyValuePair<string,string>(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"%LOCALAPPDATA%"),
                                    new KeyValuePair<string,string>(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),"%APPDATA%"),
                                    new KeyValuePair<string,string>(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),"%USERPROFILE%") }) {
            if (String.IsNullOrEmpty(pair.Key) || String.IsNullOrEmpty(path)) continue;
            if (path.StartsWith(pair.Key + "\\",StringComparison.OrdinalIgnoreCase) || String.Equals(path,pair.Key,StringComparison.OrdinalIgnoreCase))
                return pair.Value + path.Substring(pair.Key.Length);
        }
        return path;
    }
    internal static long Free(string folder) {
        try { return new DriveInfo(System.IO.Path.GetPathRoot(System.IO.Path.GetFullPath(folder))).AvailableFreeSpace; }
        catch (Exception e) { if (e is ArgumentException || e is IOException || e is UnauthorizedAccessException) return -1; throw; }
    }
    internal static string Shortcut(bool desktop,bool allUsers) {
        var folder = desktop ? (allUsers ? Environment.SpecialFolder.CommonDesktopDirectory : Environment.SpecialFolder.DesktopDirectory)
                             : (allUsers ? Environment.SpecialFolder.CommonPrograms : Environment.SpecialFolder.Programs);
        return System.IO.Path.Combine(Environment.GetFolderPath(folder),"Kelvaroq.lnk");
    }
    internal static void RemoveShortcuts(bool desktop,bool startMenu,bool allUsers) {
        foreach (var pair in new[]{ new KeyValuePair<bool,bool>(true,desktop), new KeyValuePair<bool,bool>(false,startMenu) }) {
            if (!pair.Value) continue;
            string path = Shortcut(pair.Key,allUsers);
            if (File.Exists(path)) File.Delete(path);
        }
    }
    internal static int WindowsBuild {
        get {
            try {
                using (var key = Registry.LocalMachine.OpenSubKey(@"SOFTWARE\Microsoft\Windows NT\CurrentVersion")) {
                    int build; return key != null && Int32.TryParse(key.GetValue("CurrentBuildNumber") as string,out build) ? build : 0;
                }
            } catch (Exception e) { if (e is System.Security.SecurityException || e is UnauthorizedAccessException || e is IOException) return 0; throw; }
        }
    }
    internal const int MinimumBuild = 19044;
    internal static bool Elevated {
        get { using (var id = System.Security.Principal.WindowsIdentity.GetCurrent()) return new System.Security.Principal.WindowsPrincipal(id).IsInRole(System.Security.Principal.WindowsBuiltInRole.Administrator); }
    }
    internal static string Size(long bytes,CultureInfo culture) {
        double v = bytes; string[] units = {"o","Ko","Mo","Go","To"}; int u = 0;
        if (culture.TwoLetterISOLanguageName != "fr") units = new[]{"B","KB","MB","GB","TB"};
        while (v >= 1024 && u < units.Length - 1) { v /= 1024; u++; }
        return v.ToString(u >= 2 ? "0.#" : "0",culture) + " " + units[u];
    }
}
}
