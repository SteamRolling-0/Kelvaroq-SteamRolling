// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class DriverCache {
    internal const string DirWord = @"%LOCALAPPDATA%\NVIDIA\DXCache";
    internal static string Folder { get { return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"NVIDIA","DXCache"); } }
    static readonly Regex Name = new Regex(@"\A[0-9a-f]{16}\.nvph\z",RegexOptions.CultureInvariant);
    internal static bool Ours(string name) { return name != null && Name.IsMatch(name); }
    internal const long SmallPcGiB = 8;
    internal static bool Tiered { get { return Product.Enabled("KELVAROQ_LAUNCHER_DXCAP"); } }
    internal static long Cap(long? ram) { return Cap(ram,Tiered); }
    internal static long Cap(long? ram,bool tiered) {
        if (!tiered) return (long)NvProfileTable.CacheMiB(ram) << 20;
        long gib = ram.HasValue && ram.Value > 0 ? (ram.Value + (1L << 29)) >> 30 : 0;
        return (gib == 0 || gib <= 16 ? SmallPcGiB : gib <= 32 ? 16 : 32) << 30;
    }
    internal sealed class Counted { internal int Files, Old, AllFiles; internal long Bytes, Largest, OldBytes, AllBytes; }
    internal static Counted Census(string folder) {
        var c = new Counted();
        try {
            if (!Directory.Exists(folder)) return c;
            foreach (var f in new DirectoryInfo(folder).EnumerateFiles()) {
                c.AllFiles++; c.AllBytes += f.Length;
                int at = f.Name.IndexOf(".nvph",StringComparison.Ordinal);
                if (at < 0 || !Ours(f.Name.Substring(0,at + 5))) continue;
                if (f.Name.Length == at + 5) { c.Files++; c.Bytes += f.Length; c.Largest = Math.Max(c.Largest,f.Length); }
                else if (f.Name.Substring(at + 5).StartsWith(".old",StringComparison.Ordinal)) { c.Old++; c.OldBytes += f.Length; }
            }
        } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is System.Security.SecurityException)) throw; }
        return c;
    }
    internal static List<KeyValuePair<string,long>> Listed(Dictionary<string,object> caps) {
        var found = new List<KeyValuePair<string,long>>();
        var views = caps.Get("driver_cache_views") as Dictionary<string,object>;
        if (views == null || !String.Equals(views.Get("dir") as string,DirWord,StringComparison.OrdinalIgnoreCase)) return found;
        var files = views.Get("files") as System.Collections.IEnumerable;
        if (files == null) return found;
        foreach (var item in files) {
            var file = item as Dictionary<string,object>;
            if (file == null) continue;
            string name = file.Get("name") as string, kind = file.Get("kind") as string;
            if (kind != "nvph" || !Ours(name)) continue;
            long bytes = 0;
            object size = file.Get("bytes");
            if (size is int) bytes = (int)size; else if (size is long) bytes = (long)size; else if (size is decimal) bytes = (long)(decimal)size; else if (size is double) bytes = (long)(double)size;
            if (!found.Any(f => f.Key == name)) found.Add(new KeyValuePair<string,long>(name,bytes));
        }
        return found;
    }
    internal const int KnownMost = 16;
    internal static List<string> Known(IEnumerable<string> before,IEnumerable<string> listed) { return Known(before,listed,null,0); }
    internal static List<string> Known(IEnumerable<string> before,IEnumerable<string> listed,Func<string,long> size,long cap) {
        var all = (listed ?? new string[0]).Concat(before ?? new string[0]).Where(Ours).Distinct().ToList();
        var held = new HashSet<string>(size == null ? new string[0] : all.Where(n => size(n) > cap));
        int room = Math.Max(0,KnownMost - held.Count);
        var kept = new List<string>();
        foreach (string name in all) {
            if (held.Contains(name)) kept.Add(name);
            else if (room > 0) { kept.Add(name); room--; }
        }
        return kept;
    }
    internal static List<string> ListedIn(IEnumerable<string> capsFiles) {
        var names = new List<string>();
        foreach (string file in capsFiles ?? new string[0]) {
            if (file == null) continue;
            try {
                if (!File.Exists(file)) continue;
                var caps = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(file));
                if (caps == null) continue;
                foreach (var f in Listed(caps)) if (!names.Contains(f.Key)) names.Add(f.Key);
            } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is InvalidOperationException)) throw; }
        }
        return names;
    }
    internal static List<string> Learn(IEnumerable<string> before,IEnumerable<string> capsFiles,Func<string,long> size,long cap) {
        return Known(before,ListedIn(capsFiles),size,cap);
    }
    internal static List<string> Due(IEnumerable<string> known,Func<string,long> size,long cap,bool capChanged) {
        return known.Where(Ours).Where(n => { long s = size(n); return s > 0 && (capChanged || s > cap); }).ToList();
    }
    internal enum Freeing { None, Deleted, Renamed }
    internal static Action<string> DeleteProbe;
    internal static Freeing Free(string folder,string name,Action<string> log,out long bytes,out string aside) {
        bytes = 0; aside = null;
        if (!Ours(name)) return Freeing.None;
        string from = Path.Combine(folder,name);
        long size = SizeIn(folder,name);
        if (!File.Exists(from)) return Freeing.None;
        string why;
        try {
            if (DeleteProbe != null) DeleteProbe(from);
            File.Delete(from);
            if (!File.Exists(from)) { bytes = size; return Freeing.Deleted; }
            why = "still there";
        }
        catch (IOException e) { why = Files.Reason(e); }
        catch (UnauthorizedAccessException e) { why = Files.Reason(e); }
        aside = SetAside(folder,name,log);
        if (log != null) log("Driver cache: " + name + " not deleted (" + why + ")" + (aside != null ? ", renamed " + aside + ", deleted at the next start" : ", kept"));
        return aside != null ? Freeing.Renamed : Freeing.None;
    }
    internal static string SetAside(string folder,string name,Action<string> log) {
        if (!Ours(name)) return null;
        string from = Path.Combine(folder,name);
        if (!File.Exists(from)) return null;
        for (int n = 1; n < 100; n++) {
            string to = from + ".old" + (n == 1 ? "" : n.ToString(CultureInfo.InvariantCulture));
            if (File.Exists(to)) continue;
            try { File.Move(from,to); }
            catch (IOException e) { if (log != null) log("Driver cache: " + name + " not set aside (" + Files.Reason(e) + ")"); return null; }
            catch (UnauthorizedAccessException e) { if (log != null) log("Driver cache: " + name + " not set aside (" + Files.Reason(e) + ")"); return null; }
            return Path.GetFileName(to);
        }
        return null;
    }
    static readonly Regex AsideName = new Regex(@"\A[0-9a-f]{16}\.nvph\.old([2-9]|[1-9][0-9])?\z",RegexOptions.CultureInvariant);
    internal static bool SetAsideName(string name) { return name != null && AsideName.IsMatch(name); }
    internal static long Purge(string folder,IDictionary<string,string> asideAt,Action<string> log,out int count) {
        count = 0; long freed = 0;
        FileInfo[] files;
        try { files = Directory.Exists(folder) ? new DirectoryInfo(folder).GetFiles("*.nvph.old*") : new FileInfo[0]; }
        catch (Exception e) { if (e is IOException || e is UnauthorizedAccessException || e is System.Security.SecurityException) return 0; throw; }
        foreach (var f in files) {
            if (!SetAsideName(f.Name)) continue;
            long bytes = f.Length;
            try { if (DeleteProbe != null) DeleteProbe(f.FullName); f.Delete(); }
            catch (IOException e) { if (log != null) log("Driver cache: " + f.Name + " not deleted (" + Files.Reason(e) + ")"); continue; }
            catch (UnauthorizedAccessException e) { if (log != null) log("Driver cache: " + f.Name + " not deleted (" + Files.Reason(e) + ")"); continue; }
            if (asideAt != null) asideAt.Remove(f.Name);
            count++; freed += bytes;
            if (log != null) log("Driver cache: " + f.Name + " (" + (bytes >> 20) + " MB, " + bytes + " bytes) deleted, set aside before");
        }
        return freed;
    }
    internal static long SizeIn(string folder,string name) {
        try { var f = new FileInfo(Path.Combine(folder,name)); return f.Exists ? f.Length : 0; }
        catch (Exception e) { if (e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is NotSupportedException) return 0; throw; }
    }
}
}
