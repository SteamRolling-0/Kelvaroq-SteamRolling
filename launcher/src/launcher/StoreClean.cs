// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class StoreClean {
    internal static bool Enabled { get { return Product.Enabled("KELVAROQ_STORE_CLEAN"); } }
    internal static bool Automatic = true;
    internal const int KeepDownloadDays = 7;
    internal const int SetupTempHours = 24;
    internal const string BackupPrefix = ".kelvaroq-backup-", SetupPrefix = "Kelvaroq-Setup-";
    static readonly Regex SetupName = new Regex(@"\AKelvaroq-Setup-[0-9a-f]{10}\z",RegexOptions.CultureInvariant);
    static readonly string[] SetupFiles = {"Kelvaroq-Setup.exe","install.log","progress.txt","cancel","uninstall-result.txt","valid","invalid"};
    static readonly Regex RunName = new Regex(@"\A[0-9]{8}-[0-9]{6}(-[0-9a-f]{32})?\z",RegexOptions.CultureInvariant);

    internal static string TempForTests;
    internal sealed class Places {
        internal string Home, Logs, Updates, Install, Cache, Data, Temp;
        internal string Version;
        internal static Places Of(Preferences prefs,string home) {
            return new Places { Home = home, Logs = LogFiles.Folder, Updates = Updater.Root, Install = Product.Base.TrimEnd('\\'),
                Cache = prefs.ActiveCache, Data = prefs.ActiveData, Temp = (TempForTests ?? Path.GetTempPath()).TrimEnd('\\'), Version = Product.Version };
        }
    }

    internal sealed class Done {
        internal int Removed, Kept;
        internal long Bytes;
        internal bool Busy;
        internal readonly List<string> Lines = new List<string>();
        internal void Add(Done other) { Removed += other.Removed; Kept += other.Kept; Bytes += other.Bytes; Lines.AddRange(other.Lines); }
    }

    static bool Expected(Exception e) {
        return e is IOException || e is UnauthorizedAccessException || e is Problem || e is ArgumentException || e is NotSupportedException || e is System.Security.SecurityException;
    }
    static string Full(string path) {
        try { return String.IsNullOrWhiteSpace(path) ? null : Files.Full(path); }
        catch (Exception e) { if (Expected(e)) return null; throw; }
    }
    static bool Link(string path) { return (File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0; }
    internal static bool Guarded(string root,string entry) {
        if (Leftovers.Saved(root,entry)) return true;
        string name = Path.GetFileName(entry.TrimEnd('\\'));
        return Files.Names.Equals(name,"settings") || Files.Names.Equals(name,"send-consent.json") || Files.Names.Equals(name,"session.lock")
            || name.IndexOf(".unreadable-",StringComparison.OrdinalIgnoreCase) >= 0 || Files.Names.Equals(name,"graphics.json");
    }

    internal static bool Remove(string path,string root,string kind,Done done,bool copies = false) {
        string at = Full(path), top = Full(root);
        string shown = Product.Shown(at ?? path ?? "?");
        try {
            if (at == null || top == null || !Files.Within(at,top) || Files.Names.Equals(at,top)) throw new Problem("unsafePath");
            Files.NoLinks(at);
            bool folder = Directory.Exists(at);
            if (!folder && !File.Exists(at)) return true;
            var entries = folder ? Files.Tree(at).ToList() : new List<string>();
            if (Guarded(top,at) || (!copies && entries.Any(e => Guarded(top,e)))) throw new Problem("unsafePath");
            long bytes = 0; bool all = true;
            foreach (string file in (folder ? entries.Where(File.Exists).ToList() : new List<string>{ at })) {
                try {
                    long size = new FileInfo(file).Length;
                    File.SetAttributes(file,FileAttributes.Normal);
                    File.Delete(file);
                    bytes += size;
                } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; all = false; }
            }
            if (folder) {
                foreach (string sub in entries.Where(Directory.Exists).OrderByDescending(e => e.Length))
                    try { if (!Directory.EnumerateFileSystemEntries(sub).Any()) Directory.Delete(sub); }
                    catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; }
                try { if (!Directory.EnumerateFileSystemEntries(at).Any()) Directory.Delete(at); else all = false; }
                catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; all = false; }
            }
            done.Bytes += bytes;
            if (all) done.Removed++; else done.Kept++;
            done.Lines.Add("Storage: " + kind + " " + shown + (all ? " removed" : " partly removed (files in use)") + ", " + Mb(bytes) + " MB freed");
            return all;
        } catch (Exception e) {
            if (!Expected(e)) throw;
            done.Kept++;
            done.Lines.Add("Storage: " + kind + " " + shown + " left in place, " + e.GetType().Name + ": " + e.Message);
            return false;
        }
    }
    static string Mb(long bytes) { return (bytes >> 20).ToString(CultureInfo.InvariantCulture); }

    sealed class Journal { internal string Tag, State, Backup; internal bool Unreadable; }
    static Journal ReadJournal(string folder) {
        string file = Path.Combine(folder,"update.json");
        if (!File.Exists(file)) return null;
        try {
            Files.NoLinks(file);
            var r = Files.Json.Deserialize<UpdateRecord>(File.ReadAllText(file));
            if (r == null) return new Journal { Unreadable = true };
            return new Journal { Tag = r.tag, State = r.state, Backup = r.backup };
        } catch (Exception e) {
            if (Expected(e) || e is InvalidOperationException || e is FormatException) return new Journal { Unreadable = true };
            throw;
        }
    }
    static bool Holds(Journal j) { return j != null && (j.Unreadable || j.State != "done"); }
    internal static bool Updating(string updates) {
        try {
            foreach (string folder in UpdateFolders(updates)) {
                var j = ReadJournal(folder);
                if (j != null && (j.Unreadable || j.State == "applying" || j.State == "applied" || j.State == "confirmed")) return true;
                if (Switching(folder)) return true;
            }
            return false;
        } catch (Exception e) { if (Expected(e)) return true; throw; }
    }
    static List<string> UpdateFolders(string updates) {
        var found = new List<string>();
        if (String.IsNullOrEmpty(updates) || !Directory.Exists(updates)) return found;
        found.Add(updates.TrimEnd('\\'));
        foreach (string sub in Directory.EnumerateDirectories(updates)) {
            string name = Path.GetFileName(sub);
            if (name.Length == 24 && name.All(Uri.IsHexDigit) && !Link(sub)) found.Add(sub);
        }
        return found;
    }
    static bool Switching(string folder) {
        string file = Path.Combine(folder,VersionSwitch.JournalName);
        if (!File.Exists(file)) return false;
        try {
            Files.NoLinks(file);
            var r = Files.Json.Deserialize<SwitchRecord>(File.ReadAllText(file));
            return r == null || r.state == "planned" || r.state == "switching" || r.state == "switched" || r.state == "confirmed";
        } catch (Exception e) {
            if (Expected(e) || e is InvalidOperationException || e is FormatException) return true;
            throw;
        }
    }
    internal static List<string> StaleKept(Places p) {
        var found = new List<string>();
        if (String.IsNullOrEmpty(p.Install) || !Directory.Exists(p.Install) || Updating(p.Updates)) return found;
        var kept = KeptVersion.Find(p.Install,p.Version);
        foreach (string folder in KeptVersion.Folders(p.Install))
            if (kept == null || !Files.Names.Equals(Full(folder) ?? folder,Full(kept.Folder) ?? kept.Folder)) found.Add(folder);
        return found;
    }
    internal static List<string> StaleDownloads(Places p,DateTime now) {
        var found = new List<string>();
        if (String.IsNullOrEmpty(p.Updates) || !Directory.Exists(p.Updates)) return found;
        string own = null;
        try { own = new UpdateStore(p.Updates,p.Install).Root; } catch (ArgumentException) {}
        var current = ReleaseNumber.Parse(p.Version);
        var recent = TimeSpan.FromDays(KeepDownloadDays);
        foreach (string folder in UpdateFolders(p.Updates)) {
            var journal = ReadJournal(folder);
            if (journal != null && journal.Unreadable) continue;
            bool mine = Files.Names.Equals(folder,p.Updates.TrimEnd('\\')) || (own != null && Files.Names.Equals(folder,own));
            foreach (string sub in Directory.EnumerateDirectories(folder)) {
                string name = Path.GetFileName(sub);
                if (Link(sub)) continue;
                if (Files.Names.Equals(name,"helper")) { if (!Holds(journal) && !Switching(folder)) found.Add(sub); continue; }
                var number = Release.Number(name);
                if (number == null || name != "v" + number) continue;
                if (Holds(journal) && journal.Tag == name) continue;
                bool newer = current != null && number > current;
                if (newer || !mine) {
                    bool young;
                    try { young = now - Newest(sub) < recent; } catch (Exception e) { if (!Expected(e)) throw; young = true; }
                    if (young) continue;
                }
                found.Add(sub);
            }
        }
        return found;
    }
    static DateTime Newest(string folder) {
        var last = Directory.GetLastWriteTimeUtc(folder);
        foreach (string entry in Files.Tree(folder)) { var t = File.GetLastWriteTimeUtc(entry); if (t > last) last = t; }
        return last;
    }
    internal static List<string> StaleBackups(Places p) {
        var found = new List<string>();
        if (String.IsNullOrEmpty(p.Install) || !Directory.Exists(p.Install)) return found;
        var held = new HashSet<string>(Files.Names);
        foreach (string folder in UpdateFolders(p.Updates)) {
            var j = ReadJournal(folder);
            if (j == null) continue;
            if (j.Unreadable) return found;
            if (j.State != "done" && j.Backup != null) { string b = Full(j.Backup); if (b != null) held.Add(b); }
        }
        foreach (string sub in Directory.EnumerateDirectories(p.Install,BackupPrefix + "*")) {
            string name = Path.GetFileName(sub);
            if (ReleaseNumber.Parse(name.Substring(BackupPrefix.Length)) == null || Link(sub) || held.Contains(Full(sub) ?? sub)) continue;
            found.Add(sub);
        }
        return found;
    }
    internal static List<string> StaleSetups(Places p,DateTime now) {
        var found = new List<string>();
        if (String.IsNullOrEmpty(p.Temp) || !Directory.Exists(p.Temp)) return found;
        foreach (string sub in Directory.EnumerateDirectories(p.Temp,SetupPrefix + "*")) {
            try {
                if (!SetupName.IsMatch(Path.GetFileName(sub)) || Link(sub)) continue;
                var entries = Directory.GetFileSystemEntries(sub);
                if (entries.Any(e => Directory.Exists(e) || !SetupFiles.Contains(Path.GetFileName(e),Files.Names))) continue;
                var last = entries.Select(File.GetLastWriteTimeUtc).Concat(new[]{ Directory.GetLastWriteTimeUtc(sub) }).Max();
                if (now - last >= TimeSpan.FromHours(SetupTempHours)) found.Add(sub);
            } catch (Exception e) { if (!Expected(e)) throw; }
        }
        return found;
    }

    internal static List<string> EarlierLayout(string cache) {
        var found = new List<string>();
        if (String.IsNullOrEmpty(cache) || !Directory.Exists(cache)) return found;
        string images = Path.Combine(cache,"images"), pipelines = Path.Combine(cache,"pipelines");
        var image = new Regex(@"\A[a-z]+-image-[0-9a-f]{16}\.dll\z",RegexOptions.CultureInvariant);
        if (Directory.Exists(images) && !Link(images))
            found.AddRange(Directory.EnumerateFiles(images).Where(f => image.IsMatch(Path.GetFileName(f)) && !Path.GetFileName(f).StartsWith("kelvaroq-",StringComparison.Ordinal)));
        if (Directory.Exists(pipelines) && !Link(pipelines)) {
            foreach (string name in new[]{"host-pipelines.bin","early-pipelines.txt","precompile.lock"})
                if (File.Exists(Path.Combine(pipelines,name))) found.Add(Path.Combine(pipelines,name));
            string warm = Path.Combine(pipelines,"warm-v1");
            if (Directory.Exists(warm)) found.Add(warm);
        }
        return found;
    }

    internal sealed class Cap {
        internal string Kind, Folder;
        internal Regex Pattern;
        internal bool Folders, Copies;
        internal int Count, MinAgeDays;
        internal long Bytes;
    }
    internal static List<Cap> Capped(Places p) {
        string logs = p.Logs, outbox = String.IsNullOrEmpty(p.Logs) ? null : Path.Combine(p.Logs,"outbox");
        return new List<Cap> {
            new Cap { Kind = "crash dumps", Folder = logs, Pattern = Named(@"crash-[^\\/]*\.dmp"), Count = 2 * LogFiles.CrashesKept, Bytes = 512L << 20 },
            new Cap { Kind = "unsent reports", Folder = outbox, Pattern = Named(@"[^\\/]+\.kvseal"), Count = 10, Bytes = 256L << 20, MinAgeDays = 1 },
            new Cap { Kind = "unfinished reports", Folder = outbox, Pattern = Named(@"[^\\/]+\.kvseal\.part"), Count = 0, MinAgeDays = 1 },
            new Cap { Kind = "benchmark runs", Folder = Benchmark.Runs(p.Home), Pattern = RunName, Folders = true, Copies = true,
                Count = 100, Bytes = 2L << 30, MinAgeDays = 7 },
            new Cap { Kind = "measured sessions", Folder = Path.Combine(p.Home,MeasuredSession.Folder), Pattern = RunName, Folders = true, Copies = true,
                Count = 20, Bytes = 1L << 30, MinAgeDays = 7 },
        };
    }
    static Regex Named(string name) { return new Regex(@"\A" + name + @"\z",RegexOptions.CultureInvariant); }
    internal static List<string> Over(Cap cap,DateTime now) {
        var over = new List<string>();
        if (String.IsNullOrEmpty(cap.Folder) || !Directory.Exists(cap.Folder) || Link(cap.Folder)) return over;
        var entries = new List<KeyValuePair<string,long>>();
        var times = new Dictionary<string,DateTime>(Files.Names);
        foreach (string entry in cap.Folders ? Directory.EnumerateDirectories(cap.Folder) : Directory.EnumerateFiles(cap.Folder)) {
            string name = Path.GetFileName(entry);
            if (!cap.Pattern.IsMatch(name) || Link(entry)) continue;
            long size;
            try { size = cap.Folders ? Files.Size(entry) : new FileInfo(entry).Length; times[entry] = cap.Folders ? Newest(entry) : File.GetLastWriteTimeUtc(entry); }
            catch (Exception e) { if (!Expected(e)) throw; continue; }
            entries.Add(new KeyValuePair<string,long>(entry,size));
        }
        long total = 0; int kept = 0;
        foreach (var e in entries.OrderByDescending(x => times[x.Key]).ThenByDescending(x => x.Key,StringComparer.Ordinal)) {
            bool young = cap.MinAgeDays > 0 && now - times[e.Key] < TimeSpan.FromDays(cap.MinAgeDays);
            if (young || (kept < cap.Count && (kept == 0 || total + e.Value <= cap.Bytes))) { kept++; total += e.Value; continue; }
            over.Add(e.Key);
        }
        over.Reverse();
        return over;
    }

    internal static Done Run(Places p,Func<bool> busy,DateTime now,Action<string> log) {
        var done = new Done();
        if (log == null) log = line => {};
        if (busy != null && busy()) { done.Busy = true; log("Storage: nothing removed, an engine is running"); return done; }
        Each(Full(p.Updates),() => StaleDownloads(p,now),"update download",done);
        Each(Full(p.Install),() => StaleBackups(p),"previous files of an update",done);
        Each(Full(p.Install),() => StaleKept(p),"kept version no longer kept",done);
        Each(Full(p.Temp),() => StaleSetups(p,now),"installer's temporary folder",done);
        Each(Full(p.Cache),() => EarlierLayout(p.Cache),"shader cache of the earliest layout",done);
        foreach (var cap in Capped(p)) {
            string root = Full(cap.Folder);
            if (root == null) continue;
            var part = new Done();
            List<string> over;
            try { over = Over(cap,now); } catch (Exception e) { if (!Expected(e)) throw; continue; }
            foreach (string entry in over) Remove(entry,root,cap.Kind,part,cap.Copies);
            if (part.Removed + part.Kept > 0) {
                var refused = part.Lines.Where(l => l.Contains(" left in place, ")).ToList();
                part.Lines.Clear();
                part.Lines.Add("Storage: " + cap.Kind + " in " + Product.Shown(root) + ", " + part.Removed + " of the oldest removed past the cap ("
                    + Mb(part.Bytes) + " MB freed)" + (part.Kept > 0 ? ", " + part.Kept + " left" : ""));
                part.Lines.AddRange(refused);
            }
            done.Add(part);
        }
        foreach (string line in done.Lines) log(line);
        return done;
    }
    static void Each(string root,Func<List<string>> find,string kind,Done done) {
        if (root == null) return;
        List<string> found;
        try { found = find(); } catch (Exception e) { if (!Expected(e)) throw; return; }
        foreach (string entry in found) Remove(entry,root,kind,done);
    }

    internal static readonly string[] Kinds = {"shaders","oldShaders","updates","logs","benches","saves","install"};
    internal sealed class Kind { internal string Key; internal long Bytes, Freeable; internal bool Measured; }
    internal static List<Kind> Measure(Places p,DateTime now) {
        var kinds = Kinds.Select(k => new Kind { Key = k }).ToList();
        Func<string,Kind> of = k => kinds.First(x => x.Key == k);
        Action<string,Func<long>> size = (k,f) => {
            try { of(k).Bytes = f(); of(k).Measured = true; }
            catch (Exception e) { if (!Expected(e)) throw; }
        };
        long old = 0;
        size("oldShaders",() => old = CacheKeeper.OldSize(p.Cache));
        of("oldShaders").Freeable = old;
        size("shaders",() => {
            long earlier = Sum(EarlierLayout(p.Cache));
            of("shaders").Freeable = earlier;
            return Math.Max(0,SizeOf(p.Cache) - old);
        });
        size("install",() => SizeOf(p.Install));
        size("saves",() => SizeOf(p.Data));
        size("updates",() => {
            long backups = Sum(StaleBackups(p)) + Sum(StaleKept(p)), setups = Sum(StaleSetups(p,now));
            of("updates").Freeable = Sum(StaleDownloads(p,now)) + backups + setups;
            return SizeOf(p.Updates) + backups + setups;
        });
        var caps = Capped(p);
        foreach (string k in new[]{"logs","benches"}) {
            string kind = k;
            size(kind,() => {
                long all = kind == "logs" ? LogFiles.Size(p.Logs) : 0, free = 0;
                foreach (var cap in caps.Where(c => (c.Folders ? "benches" : "logs") == kind)) {
                    all += SizeMatching(cap, kind == "logs" && Files.Names.Equals(Full(cap.Folder) ?? "",Full(p.Logs) ?? "?"));
                    free += Sum(Over(cap,now));
                }
                of(kind).Freeable = free;
                return all;
            });
        }
        return kinds;
    }
    static long SizeOf(string folder) { return !String.IsNullOrEmpty(folder) && Directory.Exists(folder) ? Files.Size(folder) : 0; }
    static long Sum(IEnumerable<string> entries) {
        long n = 0;
        foreach (string e in entries) n += Directory.Exists(e) ? Files.Size(e) : File.Exists(e) ? new FileInfo(e).Length : 0;
        return n;
    }
    static long SizeMatching(Cap cap,bool counted) {
        if (counted || String.IsNullOrEmpty(cap.Folder) || !Directory.Exists(cap.Folder)) return 0;
        long n = 0;
        foreach (string entry in cap.Folders ? Directory.EnumerateDirectories(cap.Folder) : Directory.EnumerateFiles(cap.Folder))
            if (cap.Pattern.IsMatch(Path.GetFileName(entry)) && !Link(entry))
                n += cap.Folders ? Files.Size(entry) : new FileInfo(entry).Length;
        return n;
    }
}
}
