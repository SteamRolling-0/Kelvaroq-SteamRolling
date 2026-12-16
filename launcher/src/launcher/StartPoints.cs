// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal sealed class StartPoint {
    internal string Id, Origin, Name, Situation, Title;
    internal string Folder;
    internal string Archive;
    internal StartPointChannel.Entry Remote;
    internal DateTime Added;
}

internal static class StartPoints {
    internal const string OriginBenchmark = "benchmark", OriginTeam = "team", OriginOwn = "own";
    internal const string OwnFormat = "kelvaroq-start-point";
    internal const int MostSituation = 160, MostOwn = 50;
    static readonly Regex IdShape = new Regex(@"\A(?:benchmark|team-[a-z0-9][a-z0-9-]{0,39}|own-[0-9a-f]{12})\z");
    internal static bool ValidId(string id) { return id != null && IdShape.IsMatch(id); }
    internal static string Folder(string home) { return Path.Combine(home,"start-points"); }
    static bool Hex8(string name) { return name != null && name.Length == 8 && name.All(Uri.IsHexDigit); }

    internal static List<StartPoint> List(string home,string bundled,StartPointChannel.Catalog catalog,string language) {
        var list = new List<StartPoint>();
        if (bundled != null && Benchmark.HasGameSave(bundled))
            list.Add(new StartPoint { Id = OriginBenchmark, Origin = OriginBenchmark, Folder = bundled, Title = Benchmark.TitleIn(bundled) });
        if (catalog != null) foreach (var e in catalog.Points)
            list.Add(new StartPoint { Id = "team-" + e.Id, Origin = OriginTeam, Remote = e, Title = e.Title,
                Name = StartPointChannel.Localized(e.Name,language), Situation = StartPointChannel.Localized(e.Situation,language) });
        list.AddRange(Mine(home));
        return list;
    }
    internal static List<StartPoint> Mine(string home) {
        var found = new List<StartPoint>();
        string folder = Folder(home);
        if (!Directory.Exists(folder)) return found;
        foreach (string file in Directory.GetFiles(folder,"own-*.json")) {
            try {
                string id = Path.GetFileNameWithoutExtension(file), archive = Path.ChangeExtension(file,".zip");
                if (!ValidId(id) || !File.Exists(archive) || new FileInfo(file).Length > 16384) continue;
                var doc = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(file));
                object format, name, situation, title, created;
                if (doc == null || !doc.TryGetValue("format",out format) || format as string != OwnFormat || !doc.TryGetValue("name",out name) ||
                    Presets.Clean(name as string) == null) continue;
                var point = new StartPoint { Id = id, Origin = OriginOwn, Archive = archive, Name = Presets.Clean((string)name) };
                if (doc.TryGetValue("situation",out situation)) point.Situation = Situation(situation as string);
                if (doc.TryGetValue("title",out title) && Hex8(title as string)) point.Title = (string)title;
                DateTime when;
                if (doc.TryGetValue("created",out created) && DateTime.TryParse(created as string,CultureInfo.InvariantCulture,
                    DateTimeStyles.AdjustToUniversal | DateTimeStyles.AssumeUniversal,out when)) point.Added = when;
                found.Add(point);
            } catch (Exception e) { if (!(e is ArgumentException || e is InvalidOperationException || Diagnostics.Unavailable(e))) throw; }
        }
        return found.OrderByDescending(p => p.Added).ThenBy(p => p.Name,StringComparer.CurrentCultureIgnoreCase).ToList();
    }
    internal static string Situation(string text) {
        var kept = new string((text ?? "").Select(c => Char.IsControl(c) ? ' ' : c).ToArray()).Trim();
        if (kept.Length > MostSituation) kept = kept.Substring(0,MostSituation).TrimEnd();
        return kept.Length == 0 ? null : kept;
    }
    internal static PlayerProfile ProfileFor(Preferences p,string pointId) {
        return (p.profiles ?? new List<PlayerProfile>()).FirstOrDefault(x => x.kind == PlayerProfiles.Start && x.point == pointId);
    }

    internal static StartPoint SaveOwn(string home,string data,string build,string name,string situation,DateTime now) {
        string clean = Presets.Clean(name);
        if (clean == null) throw new Problem("startNameEmpty");
        if (Mine(home).Count >= MostOwn) throw new Problem("startsFull",MostOwn);
        if (!Benchmark.HasGameSave(data)) throw new Problem("startNoSaves");
        string stage = Files.Unique(Path.GetTempPath()) + ".start", folder = Folder(home);
        try {
            TakeSaves(data,stage);
            Check(stage);
            Directory.CreateDirectory(folder);
            string id = "own-" + Guid.NewGuid().ToString("N").Substring(0,12);
            string archive = Path.Combine(folder,id + ".zip"), made = Archives.Write(stage,folder,build,"startPoint",clean);
            File.Move(made,archive);
            var point = new StartPoint { Id = id, Origin = OriginOwn, Archive = archive, Name = clean, Situation = Situation(situation),
                Title = Directory.GetDirectories(stage).Select(Path.GetFileName).FirstOrDefault(Hex8), Added = now.ToUniversalTime() };
            var doc = new Dictionary<string,object> { {"format",OwnFormat}, {"version",1}, {"name",point.Name}, {"situation",point.Situation},
                {"title",point.Title}, {"created",point.Added.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture)} };
            try { Files.WriteAtomic(Path.ChangeExtension(archive,".json"),Files.Json.Serialize(doc)); }
            catch { File.Delete(archive); throw; }
            return point;
        } finally {
            try { Files.RemoveTree(stage); } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is Problem)) throw; }
        }
    }
    internal static void RemoveOwn(string home,StartPoint point) {
        if (point == null || point.Origin != OriginOwn || !ValidId(point.Id)) throw new Problem("unsafePath");
        string archive = Path.Combine(Folder(home),point.Id + ".zip");
        File.Delete(Path.ChangeExtension(archive,".json"));
        File.Delete(archive);
    }

    internal static PlayerProfile Open(StartPoint point,bool again,Preferences p,string home,string build,Func<bool> held,DateTime now,Func<StartPoint,string> fetch) {
        if (held()) throw new Problem("savesHeld");
        var x = ProfileFor(p,point.Id);
        bool made = x == null;
        if (made) x = PlayerProfiles.Create(p,home,PlayerProfiles.Free(p,point.Name ?? point.Id),PlayerProfiles.Start,point.Id,null,now);
        try {
            if (made || again) {
                string archive = point.Archive;
                if (point.Folder == null && archive == null) archive = fetch(point);
                Fill(point,archive,x,p,p.ActiveData,build,held);
            }
            PlayerProfiles.Switch(p,home,x.id,build,held,now);
            return x;
        } catch {
            if (made && p.profile != x.id) {
                p.profiles.Remove(x);
                try { p.Write(home); Files.RemoveTree(x.folder); }
                catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is Problem)) throw; }
            }
            throw;
        }
    }
    internal static void Fill(StartPoint point,string archive,PlayerProfile into,Preferences p,string settingsFrom,string build,Func<bool> held) {
        if (held()) throw new Problem("savesHeld");
        if (into.kind != PlayerProfiles.Start) throw new Problem("unsafePath");
        string data = PlayerProfiles.DataIn(into), history = PlayerProfiles.HistoryIn(into);
        Files.NoLinks(into.folder,true);
        Directory.CreateDirectory(into.folder);
        string stage = Files.Unique(into.folder), staged = Path.Combine(stage,"data");
        Directory.CreateDirectory(staged);
        try {
            if (point.Folder != null) TakeSaves(point.Folder,staged);
            else {
                if (archive == null) throw new Problem("startNoSaves");
                string raw = Path.Combine(stage,"archive");
                Directory.CreateDirectory(raw);
                try { Archives.Inspect(archive,raw); } catch (InvalidDataException) { throw new Problem("badArchive"); }
                if (point.Origin == OriginTeam) OnlySaves(raw);
                TakeSaves(raw,staged);
            }
            Check(staged);
            if (settingsFrom != null) Settle(staged,settingsFrom);
            if (held()) throw new Problem("savesHeld");
            if (Directory.Exists(data) && Directory.EnumerateFileSystemEntries(data).Any()) {
                Archives.Write(data,history,build,"beforeStart",null);
                Archives.Prune(history,p);
            }
            string aside = Path.Combine(stage,"before");
            if (Directory.Exists(data)) Directory.Move(data,aside);
            try { Directory.Move(staged,data); }
            catch { if (Directory.Exists(aside) && !Directory.Exists(data)) Directory.Move(aside,data); throw; }
        } finally {
            try { Files.RemoveTree(stage); } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is Problem)) throw; }
        }
    }
    static void TakeSaves(string from,string dest) {
        Directory.CreateDirectory(dest);
        foreach (string title in Directory.GetDirectories(from).Where(t => Hex8(Path.GetFileName(t)))) {
            string saves = Path.Combine(title,"saves");
            if (!Directory.Exists(saves)) continue;
            Copy(saves,Path.Combine(dest,Path.GetFileName(title).ToUpperInvariant(),"saves"),p => {
                foreach (string part in p.Split('\\'))
                    if (part.EndsWith(".new",StringComparison.OrdinalIgnoreCase) || part.EndsWith(".gone",StringComparison.OrdinalIgnoreCase)) return false;
                return true;
            });
        }
    }
    static void Copy(string from,string to,Func<string,bool> keep) {
        Directory.CreateDirectory(to);
        foreach (string entry in Files.Tree(from).ToList()) {
            string rel = entry.Substring(from.TrimEnd('\\').Length + 1);
            if (!keep(rel)) continue;
            string target = Path.Combine(to,rel);
            if (Directory.Exists(entry)) Directory.CreateDirectory(target);
            else { Directory.CreateDirectory(Path.GetDirectoryName(target)); File.Copy(entry,target,false); }
        }
    }
    static void OnlySaves(string raw) {
        foreach (string entry in Files.Tree(raw).Where(File.Exists)) {
            var parts = entry.Substring(raw.TrimEnd('\\').Length + 1).Split('\\');
            if (parts.Length < 3 || !Hex8(parts[0]) || !Files.Names.Equals(parts[1],"saves")) throw new Problem("startNotSaves");
        }
    }
    static void Check(string staged) {
        bool any = false;
        foreach (string title in Directory.GetDirectories(staged))
            foreach (var slot in SaveFiles.Scan(Path.Combine(title,"saves"),false,false)) {
                if (slot.Name == null || !slot.Name.StartsWith("SARC",StringComparison.Ordinal)) continue;
                if (slot.Damaged) { SaveFiles.Scan(slot.Folder,true,false); throw new Problem("saveMissing",SaveFiles.Shown(slot.Name)); }
                any = true;
            }
        if (!any || !Benchmark.HasGameSave(staged)) throw new Problem("startNoSaves");
    }
    static void Settle(string staged,string from) {
        foreach (string title in Directory.GetDirectories(staged)) {
            string id = Path.GetFileName(title), saves = Path.Combine(title,"saves"), mine = Path.Combine(from,id,"saves");
            if (Directory.Exists(mine) && !Directory.EnumerateDirectories(saves,"SettingsProfileSettings~*",SearchOption.AllDirectories).Any())
                foreach (string profile in Directory.EnumerateDirectories(mine,"SettingsProfileSettings~*",SearchOption.AllDirectories).ToList()) {
                    string target = Path.Combine(saves,profile.Substring(mine.Length).TrimStart('\\'));
                    if (!Directory.Exists(target)) Copy(profile,target,p => true);
                }
            string settings = Path.Combine(from,id,"storage","settings"), into = Path.Combine(title,"storage","settings");
            if (Directory.Exists(settings) && !Directory.Exists(into)) Copy(settings,into,p => true);
        }
    }
}
}
