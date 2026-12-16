// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal sealed class PlayerProfile {
    public string id { get; set; }
    public string name { get; set; }
    public string kind { get; set; }
    public string point { get; set; }
    public string folder { get; set; }
    public string preset { get; set; }
    public long created { get; set; }
}

internal static class PlayerProfiles {
    internal const string DefaultId = "default";
    internal const string Player = "player", Start = "start";
    internal static readonly string[] Kinds = {Player,Start};
    internal const int Most = 20;
    static readonly Regex IdShape = new Regex(@"\A[0-9a-f]{12}\z");

    internal static string Root(Preferences p) {
        string parent = Path.GetDirectoryName(Files.Full(p.data));
        return Path.Combine(parent,Files.Names.Equals(Path.GetFileName(parent),"Kelvaroq") ? "profiles" : "Kelvaroq-profiles");
    }
    internal static string Removed(Preferences p) { return Path.Combine(Root(p),"removed"); }
    internal static string DataIn(PlayerProfile x) { return Path.Combine(x.folder,"data"); }
    internal static string HistoryIn(PlayerProfile x) { return Path.Combine(x.folder,"snapshots"); }
    internal static string IdOf(PlayerProfile x) { return x == null ? DefaultId : x.id; }

    internal static PlayerProfile InUse(Preferences p) {
        if (p.profile == null || p.profiles == null || !Product.Enabled("KELVAROQ_LAUNCHER_STORAGE")) return null;
        return p.profiles.FirstOrDefault(x => x != null && x.id == p.profile);
    }
    internal static PlayerProfile Find(Preferences p,string id) {
        return p.profiles == null ? null : p.profiles.FirstOrDefault(x => x != null && x.id == id);
    }
    internal static string DataOf(Preferences p) { var x = InUse(p); return x == null ? p.data : DataIn(x); }
    internal static string HistoryOf(Preferences p,string home) { var x = InUse(p); return x == null ? Path.Combine(home,"snapshots") : HistoryIn(x); }

    internal static void Clean(Preferences p,string home) {
        var kept = new List<PlayerProfile>();
        foreach (var x in p.profiles ?? new List<PlayerProfile>()) if (kept.Count < Most && Sound(x,p,home,kept)) kept.Add(x);
        p.profiles = kept;
        if (p.profile != null && !kept.Any(x => x.id == p.profile)) p.profile = null;
    }
    static bool Sound(PlayerProfile x,Preferences p,string home,List<PlayerProfile> kept) {
        if (x == null || x.id == null || !IdShape.IsMatch(x.id) || kept.Any(k => k.id == x.id) || x.name == null || Presets.Clean(x.name) != x.name ||
            !Kinds.Contains(x.kind) || (x.kind == Start) != (x.point != null) || (x.point != null && !StartPoints.ValidId(x.point)) ||
            (x.preset != null && Presets.Clean(x.preset) != x.preset) || x.created < 0) return false;
        string checkedPath = x.folder;
        try {
            if (FolderPath.Enabled) {
                string root = FolderPath.Root(x.folder);
                CheckSeparate(root,p,home,kept);
                foreach (string part in new[]{"data","snapshots"}) {
                    checkedPath = Path.Combine(root,part);
                    Files.SafeRoot(checkedPath);
                }
                x.folder = root;
                return true;
            }
            string folder = Files.Full(x.folder);
            if (!Files.Names.Equals(folder,x.folder)) return false;
            Files.SafeRoot(folder);
            foreach (string other in new[]{p.data,p.cache,home,AppDomain.CurrentDomain.BaseDirectory}) Files.Separate(folder,other);
            foreach (var k in kept) Files.Separate(folder,k.folder);
            return true;
        } catch (Exception e) {
            if (FolderPath.Enabled && FolderPath.Expected(e)) {
                if (p.ProfileIssue == null || x.id == p.profile)
                    p.ProfileIssue = FolderIssue.Describe(e,"profiles",checkedPath).Folder;
                if (p.DeferredProfiles.Count < Most && !p.DeferredProfiles.Any(k => k.id == x.id)) p.DeferredProfiles.Add(x);
                return false;
            }
            if (e is Problem || e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is NotSupportedException) return false;
            throw;
        }
    }
    static void CheckSeparate(string folder,Preferences p,string home,List<PlayerProfile> kept) {
        Files.Separate(folder,p.data); Files.Separate(folder,p.cache);
        FolderPath.Separate(folder,home); FolderPath.Separate(folder,Product.Base);
        foreach (var k in kept) Files.Separate(folder,k.folder);
    }
    internal static void Recover(Preferences p,string home) {
        string history = HistoryOf(p,home);
        var active = InUse(p);
        try {
            Archives.Recover(p.ActiveData,history);
        } catch (Exception e) {
            if (active == null || !(FolderPath.Expected(e) || e is InvalidOperationException || e is FormatException || e is OverflowException)) throw;
            p.ProfileIssue = new FolderIssue("profiles",history,"folderRecovery");
            p.profiles.Remove(active);
            p.DeferredProfiles.Add(active);
            p.profile = null;
            Archives.Recover(p.ActiveData,HistoryOf(p,home));
        }
    }

    [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
    static extern bool CreateDirectoryW(string name,IntPtr security);

    internal static string Claim(Preferences p,string home,Func<string> generate) {
        string root = Root(p), folder = root;
        try {
            Files.SafeRoot(root);
            CheckSeparate(root,p,home,new List<PlayerProfile>());
            Directory.CreateDirectory(root);
            for (int attempt = 0; attempt < 16; attempt++) {
                string id = generate();
                if (!IdShape.IsMatch(id) || Find(p,id) != null || p.DeferredProfiles.Any(k => k.id == id)) continue;
                folder = Path.Combine(root,id);
                CheckSeparate(folder,p,home,p.profiles);
                Files.SafeRoot(root);
                if (CreateDirectoryW(folder,IntPtr.Zero)) return folder;
                int error = Marshal.GetLastWin32Error();
                if (error != 183 && error != 80) throw new IOException();
            }
            throw new Problem("destinationExists");
        } catch (Exception e) {
            if (!FolderPath.Expected(e)) throw;
            throw FolderIssue.Describe(e,"profiles",folder);
        }
    }
    internal static bool Taken(Preferences p,string name,string except) {
        return (p.profiles ?? new List<PlayerProfile>()).Any(x => x.id != except &&
            String.Compare(x.name,name,CultureInfo.CurrentCulture,CompareOptions.IgnoreCase | CompareOptions.IgnoreNonSpace) == 0);
    }
    internal static string Free(Preferences p,string name) {
        string clean = Presets.Clean(name);
        if (clean == null) return null;
        string free = clean;
        for (int n = 2; Taken(p,free,null); n++) {
            string suffix = " " + n.ToString(CultureInfo.InvariantCulture);
            free = Presets.Clean(clean.Substring(0,Math.Min(clean.Length,Presets.MostName - suffix.Length)).TrimEnd() + suffix);
        }
        return free;
    }

    internal static PlayerProfile Create(Preferences p,string home,string name,string kind,string point,string preset,DateTime now) {
        string clean = Presets.Clean(name);
        if (clean == null) throw new Problem("profileNameEmpty");
        if (Taken(p,clean,null)) throw new Problem("profileNameTaken",clean);
        if (p.profiles == null) p.profiles = new List<PlayerProfile>();
        if (p.profiles.Count >= Most) throw new Problem("profilesFull",Most);
        string id, folder;
        if (FolderPath.Enabled) {
            folder = Claim(p,home,() => Guid.NewGuid().ToString("N").Substring(0,12));
            id = Path.GetFileName(folder);
        } else {
            do id = Guid.NewGuid().ToString("N").Substring(0,12); while (Find(p,id) != null || id == DefaultId);
            folder = Path.Combine(Root(p),id);
            if (Directory.Exists(folder) || File.Exists(folder)) throw new Problem("unsafePath");
        }
        var x = new PlayerProfile { id = id, name = clean, kind = kind, point = point, folder = folder, preset = Presets.Clean(preset),
            created = new DateTimeOffset(now.ToUniversalTime()).ToUnixTimeSeconds() };
        if (!FolderPath.Enabled) Directory.CreateDirectory(DataIn(x));
        try {
            if (FolderPath.Enabled) {
                Files.SafeRoot(DataIn(x));
                Directory.CreateDirectory(DataIn(x));
            }
            p.profiles.Add(x);
            p.Write(home);
            if (Find(p,id) == null) throw new Problem("unsafePath");
        } catch (Exception failure) {
            p.profiles.RemoveAll(k => k.id == id);
            p.DeferredProfiles.Remove(x);
            try { Files.RemoveTree(folder); } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is Problem)) throw; }
            if (FolderPath.Enabled && FolderPath.Expected(failure)) throw FolderIssue.Describe(failure,"profiles",folder);
            throw;
        }
        return x;
    }
    internal static void Rename(Preferences p,string home,string id,string name) {
        var x = Find(p,id);
        if (x == null) throw new Problem("profileMissing");
        string clean = Presets.Clean(name);
        if (clean == null) throw new Problem("profileNameEmpty");
        if (Taken(p,clean,id)) throw new Problem("profileNameTaken",clean);
        string before = x.name;
        x.name = clean;
        try { p.Write(home); } catch { x.name = before; throw; }
    }
    internal static string Remove(Preferences p,string home,string id,string build,Func<bool> held) {
        var x = Find(p,id);
        if (x == null) throw new Problem("profileMissing");
        if (p.profile == id) throw new Problem("profileBusy");
        if (held()) throw new Problem("savesHeld");
        string data = DataIn(x), copy = null;
        Files.NoLinks(x.folder,true);
        if (Directory.Exists(data) && Directory.EnumerateFileSystemEntries(data).Any()) copy = Archives.Write(data,Removed(p),build,"profileRemoved",x.name);
        p.profiles.Remove(x);
        try { p.Write(home); } catch { p.profiles.Add(x); throw; }
        Files.RemoveTree(x.folder);
        Files.RemoveTree(ProfileGraphics.Folder(home,x.id));
        return copy;
    }

    internal static void Switch(Preferences p,string home,string targetId,string build,Func<bool> held,DateTime now) {
        if (held()) throw new Problem("savesHeld");
        var from = InUse(p);
        var to = targetId == DefaultId ? null : Find(p,targetId);
        if (targetId != DefaultId && to == null) throw new Problem("profileMissing");
        if (IdOf(from) == IdOf(to)) return;
        string data = DataOf(p), history = HistoryOf(p,home);
        if (Directory.Exists(data) && Directory.EnumerateFileSystemEntries(data).Any()) {
            Archives.Write(data,history,build,"beforeSwitch",null);
            Archives.Prune(history,p);
        }
        if (to != null) {
            Files.NoLinks(to.folder,true);
            if (FolderPath.Enabled) Files.SafeRoot(DataIn(to));
            Directory.CreateDirectory(DataIn(to));
        }
        var exchange = ProfileGraphics.Exchange(home,IdOf(from),IdOf(to),to == null ? null : to.preset,now);
        string before = p.profile, after = to == null ? null : to.id;
        bool written = false;
        try {
            if (held()) throw new Problem("savesHeld");
            p.profile = after;
            p.Write(home);
            written = true;
            if (p.profile != after) throw new Problem("profileMissing");
        } catch {
            p.profile = before;
            if (written) try { p.Write(home); } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is Problem)) throw; }
            exchange.Undo();
            throw;
        }
    }
}
}
