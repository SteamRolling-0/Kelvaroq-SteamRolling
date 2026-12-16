// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using System.Windows;

namespace Kelvaroq {
internal static class LogFiles {
    internal static string Folder { get { return Path.Combine(Product.Roaming,"Kelvaroq"); } }
    internal const int CrashesKept = 20;
    internal const string PipelinesShareLog = "pipelines-share.log";
    static readonly string[] Patterns = {"session.log","session-previous.log","engine.log","engine.*.log","launcher.log","precompile.log",
        "precompile-engine.log","engine-precompile.log","crash-*.txt","crash-*.dmp","launcher-crash-*.txt","quit-watch.txt",PipelinesShareLog};
    internal static void Prune(string folder) {
        try {
            if (!Directory.Exists(folder)) return;
            var reports = new DirectoryInfo(folder).GetFiles("*crash-*.txt").Where(f => f.Name.StartsWith("crash-") || f.Name.StartsWith("launcher-crash-"))
                .OrderByDescending(f => f.LastWriteTimeUtc).Skip(CrashesKept).ToList();
            foreach (var f in reports) {
                TryDelete(f.FullName);
                TryDelete(Path.ChangeExtension(f.FullName,".dmp"));
                TryDelete(Path.ChangeExtension(f.FullName,".small.dmp"));
            }
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
    }
    internal static int Clear(string folder) {
        int removed = 0;
        if (!Directory.Exists(folder)) return 0;
        foreach (string pattern in Patterns)
            foreach (string file in Directory.GetFiles(folder,pattern))
                if (TryDelete(file)) removed++;
        return removed;
    }
    static bool TryDelete(string file) {
        try { if (!File.Exists(file)) return false; File.Delete(file); return true; }
        catch (Exception e) { if (Diagnostics.Unavailable(e)) return false; throw; }
    }
    internal static long Size(string folder) {
        long total = 0;
        try {
            if (!Directory.Exists(folder)) return 0;
            foreach (string pattern in Patterns) foreach (string file in Directory.GetFiles(folder,pattern)) total += new FileInfo(file).Length;
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        return total;
    }
    internal static string LauncherCrash(Exception ex,string where) {
        try {
            string folder = Folder;
            Directory.CreateDirectory(folder);
            string path = Path.Combine(folder,"launcher-crash-" + DateTime.Now.ToString("yyyyMMdd-HHmmss",CultureInfo.InvariantCulture) + ".txt");
            var text = new StringBuilder();
            text.Append("cause: launcher\n");
            text.Append("launcher: kelvaroq ").Append(Product.Version).Append('\n');
            text.Append("where: ").Append(where).Append('\n');
            text.Append("time: ").Append(DateTime.UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture)).Append('\n');
            text.Append("windows: ").Append(Environment.OSVersion.VersionString).Append(", .NET ").Append(Environment.Version).Append('\n');
            text.Append("summary: ").Append(ex.GetType().Name).Append(": ").Append(ex.Message.Replace('\n',' ')).Append("\n\n");
            text.Append(ex);
            File.WriteAllText(path,text.ToString(),new UTF8Encoding(false));
            Prune(folder);
            return path;
        } catch (Exception) { return null; }
    }
}

internal static class Diagnostics {
    internal static bool Enabled { get { return Product.Enabled("KELVAROQ_LAUNCHER_DIAGNOSTICS"); } }
    internal static string Desktop {
        get {
            string folder = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
            if (!String.IsNullOrEmpty(folder)) return folder;
            return Path.Combine(Environment.GetEnvironmentVariable("USERPROFILE"),"Desktop");
        }
    }
    const int Limit = 48 * 1024 * 1024;
    internal const int TailMost = 4 * 1024 * 1024;
    internal static readonly Encoding Utf8 = new UTF8Encoding(false,true);

    internal static void RecordLaunch(string home,Preferences prefs,ProcessStartInfo command) {
        var text = new StringBuilder("Session started | profile=" + (prefs.customProfile ? "Custom" : "Automatic"));
        foreach (var rule in ProfileRule.Rules) {
            var raw = command.EnvironmentVariables[rule.Key];
            int value;
            if (raw != null) text.Append("\n" + rule.Key + "=" + (Int32.TryParse(raw,out value) ?
                value.ToString(CultureInfo.InvariantCulture) : "[private]"));
        }
        LauncherLog(home,text.ToString());
    }
    internal static void LauncherLog(string home,string message) {
        string path = Path.Combine(home,"launcher.log");
        try {
            Files.NoLinks(path);
            if (File.Exists(path) && new FileInfo(path).Length > 65536) File.Delete(path);
            File.AppendAllText(path,DateTime.UtcNow.ToString("s",CultureInfo.InvariantCulture) + "Z " + message + "\n");
        } catch (Exception e) { if (!Unavailable(e)) throw; }
    }
    internal static bool Unavailable(Exception e) {
        return e is IOException || e is UnauthorizedAccessException || e is Problem || e is System.Security.SecurityException;
    }
    internal sealed class Parts {
        internal static readonly string[] Names = {"engine","benchmark","crash","shaders","launcher","monitor","system"};
        internal readonly HashSet<string> Included = new HashSet<string>(Names);
        internal static string Of(string entry) {
            if (entry == "logs/session.log" || entry == "logs/session-previous.log" || entry == "logs/quit-watch.txt"
                || entry == "logs/gpu-markers.txt" || entry == "logs/gpu-markers-previous.txt"
                || entry == "logs/stalls.log" || entry == "logs/" + Shell.RunningMark) return "engine";
            if (entry.StartsWith("logs/benchmark/",StringComparison.Ordinal)) return "benchmark";
            if (entry.StartsWith("logs/crash-",StringComparison.Ordinal)) return "crash";
            if (entry == "logs/precompile.log" || entry == "logs/precompile-engine.log" || entry == "logs/engine-precompile.log" || entry == "logs/precompiled-v1.txt"
                || entry == "logs/" + LogFiles.PipelinesShareLog) return "shaders";
            if (entry == "logs/monitor.csv") return "monitor";
            if (entry == "logs/launcher.log") return "launcher";
            return "system";
        }
        internal bool Has(string entry) { return Included.Contains(Of(entry)); }
    }
    internal static Dictionary<string,int> Available(string home,Preferences p,string app) {
        var inventory = new Inventory();
        inventory.Scan(home,p,app);
        var counts = Parts.Names.ToDictionary(n => n,n => 0);
        foreach (var log in inventory.Logs) counts[Parts.Of(log.Name)]++;
        if (inventory.LastPresents != null) counts["benchmark"]++;
        counts["system"] = 1;
        return counts;
    }
    internal static string Export(string home,Preferences prefs,string folder,Locale locale,bool dark,Parts parts = null,Hardware known = null,string checks = null) {
        string profile = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        if (String.IsNullOrEmpty(profile)) profile = Environment.GetEnvironmentVariable("USERPROFILE");
        var privacy = new DiagnosticPrivacy(profile,Environment.UserName,Environment.MachineName);
        var hardware = known ?? (Hardware.Enabled ? Hardware.Detect() : new Hardware());
        var system = DiagnosticSystem.Describe(prefs,hardware,Product.Build(),locale,dark,privacy);
        string gpu;
        return Write(home,prefs,Product.Base,folder,system,privacy,Limit,parts,checks,WindowsEvents.Read,out gpu);
    }
    internal static byte[] Tail(Stream stream,long length,out bool cut) {
        cut = length > TailMost;
        if (!cut) return new BinaryReader(stream).ReadBytes((int)length);
        stream.Seek(length - TailMost,SeekOrigin.Begin);
        var bytes = new BinaryReader(stream).ReadBytes(TailMost);
        int start = Array.IndexOf(bytes,(byte)10);
        if (start < 0 || start + 1 >= bytes.Length) return new byte[0];
        var whole = new byte[bytes.Length - start - 1];
        Array.Copy(bytes,start + 1,whole,0,whole.Length);
        return whole;
    }
    internal static void Reveal(string path,Locale locale,bool cli = false) {
        try { Process.Start(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows),"explorer.exe"),"/select,\"" + path + "\""); }
        catch (System.ComponentModel.Win32Exception) { }
        string message = locale.T("diagnosticReady",path) + "\n" + locale.T("reportUnavailable");
        if (cli && Console.IsOutputRedirected && Console.OpenStandardOutput() != Stream.Null) {
            Console.WriteLine(message);
            return;
        }
        MessageBox.Show(message,"Kelvaroq",MessageBoxButton.OK,MessageBoxImage.Information);
    }

    sealed class Source {
        internal string Path, Name;
        internal DateTime Modified;
    }
    sealed class Inventory {
        static readonly string[] BenchFiles = {"scenario.jsonl","results.json","summary.csv","bench-end.json","bench-plan.json",
                                               "bench-settings.json","bench-time.json","bench-notice.json"};
        internal readonly List<Source> Logs = new List<Source>();
        internal readonly List<string> Skips = new List<string>();
        internal string LastPresents;
        int crash;
        void Add(string path,string name) {
            if (!File.Exists(path)) return;
            try {
                Files.NoLinks(path);
                if (InInstallation(Path.GetDirectoryName(Path.GetFullPath(path)))) { Skips.Add(name + " (installation directory)"); return; }
                Logs.Add(new Source { Path = path, Name = "logs/" + name, Modified = File.GetLastWriteTimeUtc(path) });
            } catch (Exception e) { if (!Unavailable(e)) throw; Skips.Add(name + " (inaccessible or linked)"); }
        }
        internal void Scan(string home,Preferences p,string app) {
            foreach (string name in new[]{"launcher.log","session.log","session-previous.log","precompile.log","precompile-engine.log","engine-precompile.log",
                                          "engine.log","engine.1.log","engine.2.log","engine.3.log","engine.4.log","quit-watch.txt",LogFiles.PipelinesShareLog})
                Add(Path.Combine(home,name),name);
            bool engine = GpuMarkers.EngineRuns();
            foreach (string name in GpuMarkers.Names) {
                if (!engine) Add(Path.Combine(home,name),name);
                else if (File.Exists(Path.Combine(home,name))) Skips.Add(name + " (a game is running)");
            }
            if (!engine) Add(Path.Combine(home,Shell.RunningMark),Shell.RunningMark);
            Add(Path.Combine(p.ActiveData,"stalls.log"),"stalls.log");
            try {
                if (Directory.Exists(home))
                    foreach (var report in new DirectoryInfo(home).GetFiles("*crash-*.txt").OrderByDescending(f => f.LastWriteTimeUtc).Take(LogFiles.CrashesKept))
                        Add(report.FullName,"crash-" + (++crash).ToString("D4",CultureInfo.InvariantCulture) + ".log");
            } catch (Exception e) { if (!Unavailable(e)) throw; }
            try {
                string runs = Benchmark.Runs(home);
                if (Directory.Exists(runs)) {
                    var last = new DirectoryInfo(runs).GetDirectories().Where(d => (d.Attributes & FileAttributes.ReparsePoint) == 0)
                        .OrderByDescending(d => d.Name,StringComparer.Ordinal).FirstOrDefault();
                    if (last != null) {
                        foreach (string name in BenchFiles) Add(Path.Combine(last.FullName,name),"benchmark/" + name);
                        Add(Path.Combine(last.FullName,"data","stalls.log"),"benchmark/stalls.log");
                        string presents = Path.Combine(last.FullName,"presents.csv");
                        try {
                            if (File.Exists(presents)) {
                                Files.NoLinks(presents);
                                if (InInstallation(last.FullName)) Skips.Add("benchmark/presents.csv (installation directory)");
                                else LastPresents = presents;
                            }
                        } catch (Exception e) { if (!Unavailable(e)) throw; Skips.Add("benchmark/presents.csv (inaccessible or linked)"); }
                        Add(Benchmark.HookLog(last.FullName),"benchmark/shvi.log");
                        for (int k = 1; k <= Benchmark.MostRuns; k++) {
                            string own = Benchmark.RoundFolder(last.FullName,k);
                            if (Directory.Exists(own) && (File.GetAttributes(own) & FileAttributes.ReparsePoint) == 0)
                                Add(Path.Combine(own,"results.json"),"benchmark/run-" + k.ToString(CultureInfo.InvariantCulture) + "/results.json");
                        }
                    }
                }
            } catch (Exception e) { if (!Unavailable(e)) throw; Skips.Add("Benchmark run (inaccessible or linked)"); }
            Add(Path.Combine(p.ActiveCache,"pipelines","precompiled-v1.txt"),"precompiled-v1.txt");
            var pending = new Stack<string>();
            pending.Push(p.ActiveData);
            while (pending.Count > 0) {
                string dir = pending.Pop();
                if (!Directory.Exists(dir)) continue;
                try {
                    Files.NoLinks(dir);
                    if (InInstallation(dir)) { Skips.Add("Installation directory (excluded)"); continue; }
                    foreach (var file in Directory.EnumerateFiles(dir)) {
                        var name = Path.GetFileName(file);
                        if (name.EndsWith(".crash.log",StringComparison.OrdinalIgnoreCase) || Files.Names.Equals(name,"crashes.log"))
                            Add(file,"crash-" + (++crash).ToString("D4",CultureInfo.InvariantCulture) + ".log");
                    }
                    foreach (var sub in Directory.EnumerateDirectories(dir)) {
                        if ((File.GetAttributes(sub) & FileAttributes.ReparsePoint) == 0)
                            pending.Push(sub);
                        else Skips.Add("Linked data directory (excluded)");
                    }
                } catch (Exception e) { if (!Unavailable(e)) throw; Skips.Add("Data directory (inaccessible or linked)"); }
            }
            try {
                Files.NoLinks(app);
                if (!Directory.Exists(app) || InInstallation(app)) return;
                var recent = new DirectoryInfo(app).EnumerateFiles("kelvaroq-*-*.csv")
                    .Where(f => (f.Attributes & FileAttributes.ReparsePoint) == 0 &&
                        Regex.IsMatch(f.Name,@"^kelvaroq-[0-9]+-[0-9]+\.csv$",RegexOptions.IgnoreCase))
                    .OrderByDescending(f => f.LastWriteTimeUtc).ThenBy(f => f.Name).FirstOrDefault();
                if (recent != null) Add(recent.FullName,"monitor.csv");
            } catch (Exception e) { if (!Unavailable(e)) throw; Skips.Add("Monitor export (inaccessible or linked)"); }
        }
    }
    internal static bool InInstallation(string folder) {
        for (var d = new DirectoryInfo(folder); d != null; d = d.Parent)
            if (File.Exists(Path.Combine(d.FullName,"MicrosoftGame.Config"))) return true;
        return false;
    }
    internal const int PresentsMost = 8 << 20;
    static readonly System.Text.RegularExpressions.Regex PresentLine =
        new System.Text.RegularExpressions.Regex(@"^([0-9]{1,20}),([0-9]{1,20}),([0-9A-Fa-f]{1,16}),([01])$",System.Text.RegularExpressions.RegexOptions.CultureInvariant);
    internal static byte[] Presents(string path,int most,out int kept,out int total) {
        kept = 0; total = 0;
        const string Header = "qpc_ticks,qpc_hz,swap_chain,generated";
        var lines = new LinkedList<string>();
        var chains = new Dictionary<string,int>(StringComparer.OrdinalIgnoreCase);
        long bytes = Header.Length + 1;
        using (var stream = new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete))
        using (var reader = new StreamReader(stream,Encoding.ASCII,false)) {
            string line;
            while ((line = reader.ReadLine()) != null) {
                var m = PresentLine.Match(line.Trim());
                if (!m.Success) continue;
                int chain;
                if (!chains.TryGetValue(m.Groups[3].Value,out chain)) { chain = chains.Count + 1; chains[m.Groups[3].Value] = chain; }
                string clean = m.Groups[1].Value + "," + m.Groups[2].Value + "," + chain.ToString("X16",CultureInfo.InvariantCulture) + "," + m.Groups[4].Value;
                lines.AddLast(clean); bytes += clean.Length + 1; total++;
                while (bytes > most && lines.Count > 0) { bytes -= lines.First.Value.Length + 1; lines.RemoveFirst(); }
            }
        }
        if (lines.Count == 0) return null;
        kept = lines.Count;
        var text = new StringBuilder(Header).Append('\n');
        foreach (string l in lines) text.Append(l).Append('\n');
        return Encoding.ASCII.GetBytes(text.ToString());
    }
    static void Put(ZipArchive zip,string name,byte[] bytes) {
        using (var stream = zip.CreateEntry(name,CompressionLevel.Fastest).Open())
            stream.Write(bytes,0,bytes.Length);
    }
    static string Publish(string temp,string folder) {
        var stamp = DateTime.Now;
        for (;;) {
            string path = Path.Combine(folder,"kelvaroq-diagnostics-" + stamp.ToString("yyyyMMdd-HHmmss",CultureInfo.InvariantCulture) + ".zip");
            try { File.Move(temp,path); return path; }
            catch (IOException) { if (!File.Exists(path)) throw; stamp = stamp.AddSeconds(1); }
        }
    }
    internal static string Write(string home,Preferences p,string app,string folder,string system,DiagnosticPrivacy privacy,int limit,Parts parts = null,string checks = null) {
        string gpu;
        return Write(home,p,app,folder,system,privacy,limit,parts,checks,null,out gpu);
    }
    internal static string Write(string home,Preferences p,string app,string folder,string system,DiagnosticPrivacy privacy,int limit,Parts parts,string checks,
                                 Func<DateTime,string,DiagnosticPrivacy,WindowsEvents.Found> events,out string gpu) {
        gpu = null;
        folder = Path.GetFullPath(folder);
        Directory.CreateDirectory(folder);
        var inventory = new Inventory();
        inventory.Scan(home,p,app);
        var left = new List<string>();
        if (parts != null) {
            foreach (var item in inventory.Logs.Where(l => !parts.Has(l.Name))) left.Add(item.Name);
            inventory.Logs.RemoveAll(l => !parts.Has(l.Name));
        }
        bool describe = parts == null || parts.Included.Contains("system");
        string temp = Files.Unique(folder);
        try {
            using (var file = new FileStream(temp,FileMode.CreateNew,FileAccess.Write,FileShare.None))
            using (var zip = new ZipArchive(file,ZipArchiveMode.Create)) {
                var contents = new List<string> { "README.txt" };
                if (describe) {
                    contents.Add("system.txt"); contents.Add("config/settings.json");
                    Put(zip,"system.txt",Utf8.GetBytes(privacy.Identities(system)));
                    Put(zip,"config/settings.json",Utf8.GetBytes(privacy.Settings(p)));
                    if (!File.Exists(Path.Combine(home,"settings"))) inventory.Skips.Add("Saved settings missing; config/settings.json shows defaults");
                    if (!String.IsNullOrEmpty(checks)) { contents.Add("config/pc-check.txt"); Put(zip,"config/pc-check.txt",Utf8.GetBytes(privacy.Identities(checks))); }
                    try {
                        string games = Path.Combine(home,"games");
                        if (Directory.Exists(games))
                            foreach (var dir in Directory.GetDirectories(games).Take(64))
                                foreach (string name in new[]{"graphics.json","capabilities.json",OverlayKey.FileName,
                                        MfgUnlocker.Folder + "/" + MfgUnlocker.ConfigName,MfgUnlocker.Folder + "/" + MfgUnlocker.StatusName}) {
                                    string path = Path.Combine(dir,name.Replace('/',Path.DirectorySeparatorChar));
                                    if (!File.Exists(path) || new FileInfo(path).Length > 262144) continue;
                                    string entry = "config/games/" + Path.GetFileName(dir) + "/" + name;
                                    contents.Add(entry);
                                    Put(zip,entry,Utf8.GetBytes(privacy.Identities(File.ReadAllText(path))));
                                }
                    } catch (Exception e) { if (!Unavailable(e)) throw; inventory.Skips.Add("Game settings not read"); }
                    if (events != null) {
                        string why;
                        DateTime moment = WindowsEvents.Moment(home,inventory.Logs.Where(l => Parts.Of(l.Name) == "crash"
                            && Regex.IsMatch(Path.GetFileName(l.Path),@"^crash-.*\.txt$",RegexOptions.IgnoreCase | RegexOptions.CultureInvariant)).Select(l => l.Path).ToList(),out why);
                        var found = events(moment,why,privacy);
                        Put(zip,WindowsEvents.Entry,Utf8.GetBytes(found.Text));
                        contents.Add(WindowsEvents.Entry + "  (" + found.Count.ToString(CultureInfo.InvariantCulture) + " events around "
                            + WindowsEvents.Iso(moment) + ")");
                        gpu = found.Header;
                    }
                } else {
                    left.Add("system.txt"); left.Add("config/settings.json");
                    if (events != null) left.Add(WindowsEvents.Entry);
                }
                long remaining = limit;
                foreach (var item in inventory.Logs.OrderByDescending(s => s.Modified).ThenBy(s => s.Name,StringComparer.Ordinal)) {
                    if (contents.Count >= 4096) { inventory.Skips.Add(item.Name + " (entry limit)"); continue; }
                    byte[] clean;
                    bool cut = false; long whole = 0;
                    try {
                        Files.NoLinks(item.Path);
                        using (var stream = new FileStream(item.Path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete)) {
                            long length = stream.Length;
                            if (Math.Min(length,TailMost) > remaining) { inventory.Skips.Add(item.Name + " (size limit)"); continue; }
                            var bytes = Tail(stream,length,out cut);
                            clean = privacy.Log(bytes,(int)remaining,cut || item.Name == "logs/session.log" || item.Name == "logs/session-previous.log");
                            whole = length;
                        }
                    } catch (Exception e) {
                        if (!Unavailable(e) && !(e is DecoderFallbackException) && !(e is InvalidDataException)) throw;
                        inventory.Skips.Add(item.Name + " (unreadable, linked or non-text)");
                        continue;
                    }
                    if (clean == null) { inventory.Skips.Add(item.Name + " (redacted size limit)"); continue; }
                    Put(zip,item.Name,clean);
                    remaining -= clean.Length;
                    contents.Add(item.Name + "  (" + item.Modified.ToString("u",CultureInfo.InvariantCulture) + ", " + clean.Length + " bytes"
                        + (cut ? ", the end of " + whole.ToString(CultureInfo.InvariantCulture) : "") + ")");
                }
                if (inventory.LastPresents != null && (parts == null || parts.Included.Contains("benchmark"))) {
                    try {
                        int kept, total;
                        byte[] frames = Presents(inventory.LastPresents,PresentsMost,out kept,out total);
                        if (frames == null) inventory.Skips.Add("benchmark/presents.csv (no frame line)");
                        else {
                            using (var stream = zip.CreateEntry("logs/benchmark/presents.csv",CompressionLevel.Optimal).Open()) stream.Write(frames,0,frames.Length);
                            contents.Add("logs/benchmark/presents.csv  (" + (kept < total ? "the last " + kept + " of " + total : kept.ToString(CultureInfo.InvariantCulture))
                                + " frames, " + frames.Length + " bytes before compression)");
                        }
                    } catch (Exception e) { if (!Unavailable(e)) throw; inventory.Skips.Add("benchmark/presents.csv (unreadable)"); }
                } else if (inventory.LastPresents != null) left.Add("logs/benchmark/presents.csv");
                var manifest = new StringBuilder("Kelvaroq diagnostics\n\nArchive entries\n" + String.Join("\n",contents) +
                    "\n\nCrash files have numbered names. Logs retain diagnostic words and measurements. Private text is masked.\n" +
                    "Log bytes included: " + (limit - remaining) + " / " + limit + "\nSkipped:\n");
                foreach (var reason in inventory.Skips.Take(4096)) manifest.AppendLine(reason);
                if (inventory.Skips.Count > 4096) manifest.AppendLine((inventory.Skips.Count - 4096) + " additional skips");
                if (inventory.Skips.Count == 0) manifest.AppendLine("None");
                if (left.Count > 0) manifest.Append("Left out by the person who made this report:\n" + String.Join("\n",left.Take(4096)) + "\n");
                Put(zip,"README.txt",Utf8.GetBytes(manifest.ToString()));
            }
            return Publish(temp,folder);
        } finally { File.Delete(temp); }
    }
}
}
