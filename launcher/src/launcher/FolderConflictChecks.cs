using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class FolderConflictChecks {
    static void Need(bool ok,string detail) {
        if (!ok) throw new InvalidOperationException("folderConflict: " + detail);
    }
    static void Refuses(string reason,Action action) {
        try { action(); }
        catch (Problem p) { Need(p.Message == reason && p.Args.Length == 0,"expected " + reason); return; }
        throw new InvalidOperationException("folderConflict: missing " + reason);
    }
    static string Snapshot(string root) {
        return String.Join("\n",Files.Tree(root).OrderBy(f => f).Select(f => {
            if (Directory.Exists(f)) return f;
            using (var stream = File.OpenRead(f)) return f + File.GetLastWriteTimeUtc(f).Ticks + Files.Hash(stream);
        }));
    }
    static Preferences Load(string home,Func<FolderConflict,string> pick,Func<string,bool> confirm = null,
        bool interactive = true,bool redirected = false) {
        string aside;
        var result = FolderConflict.Load(home,interactive,redirected,pick,
            confirm ?? (path => { throw new InvalidOperationException("folderConflict: unexpected confirmation"); }),out aside);
        Need(aside == null,"settings set aside");
        return result;
    }
    static string Unexpected(FolderConflict issue) {
        throw new InvalidOperationException("folderConflict: unexpected dialog");
    }
    static void Nested(string root,string home,Preferences p) {
        string file = Path.Combine(home,"settings"), aside;
        p.cache = Path.Combine(p.data,"cache");
        File.WriteAllText(file,Files.Json.Serialize(p));
        string before = Snapshot(root);
        Refuses("overlap",() => Preferences.LoadOrRecover(home,out aside));
        Console.WriteLine("folderConflictShowsNestedCache: validation refused overlap");
        bool shown = false;
        try {
            Need(Load(home,issue => {
                shown = issue.CanChoose && issue.First == "cache" && issue.Second == "data";
                return null;
            }) == null,"cancelled startup continued");
        } catch (Problem problem) { if (problem.Message != "overlap") throw; }
        Need(Snapshot(root) == before,"nested refusal wrote files");
        if (!shown) throw new InvalidOperationException("folderConflictShowsNestedCache: missing help for cache under data");
        Console.WriteLine("folderConflictShowsNestedCache: cache and data shown, no writes");
    }
    internal static void Run(string suite,string root,string home,Preferences p) {
        string[] keys = {FolderConflict.Variable,Shell.CacheChoiceVariable,"KELVAROQ_LAUNCHER_STORAGE","KELVAROQ_DATA_DIR","KELVAROQ_CACHE_DIR"};
        var old = keys.ToDictionary(k => k,k => Environment.GetEnvironmentVariable(k));
        try {
            foreach (string key in keys) Environment.SetEnvironmentVariable(key,null);
            Need(FolderConflict.Enabled,"interactive help by default");
            Environment.SetEnvironmentVariable(FolderConflict.Variable,"1");
            if (suite == "folderConflictShowsNestedCache") { Nested(root,home,p); return; }
            var english = new Locale("en");
            var keysToShow = english.Strings.Keys.Where(k => k.StartsWith("folderConflict",StringComparison.Ordinal)).ToArray();
            Need(keysToShow.Length == 11,"missing text");
            foreach (string code in Locale.Codes) {
                var words = new Locale(code);
                foreach (string key in keysToShow)
                    Need(words.T(key,"demo").Length > 0 && (code == "en" || words.T(key,"demo") != english.T(key,"demo")),code + " " + key);
            }
            GuardCases(root,home,p);
            CacheChoice(root,home,p);
            Console.WriteLine("folderConflict: paths, startup modes, refusals, profile, consent and reopen ok");
        } finally {
            foreach (var pair in old) Environment.SetEnvironmentVariable(pair.Key,pair.Value);
        }
    }
    static void GuardCases(string root,string home,Preferences p) {
        string file = Path.Combine(home,"settings"), data = p.data;
        Need(FolderConflict.Interactive(true,false,true) && !FolderConflict.Interactive(false,false,true)
            && !FolderConflict.Interactive(true,true,true) && !FolderConflict.Interactive(true,false,false),"windowless gate");
        foreach (string cache in new[]{data,data.ToUpperInvariant() + "\\",Path.Combine(root,"container")}) {
            p.cache = cache;
            p.data = cache.EndsWith("container") ? Path.Combine(cache,"data") : data;
            File.WriteAllText(file,Files.Json.Serialize(p));
            string before = Snapshot(root);
            bool shown = false;
            Need(Load(home,issue => { shown = issue.CanChoose && issue.Second == "data"; return null; }) == null
                && shown && Snapshot(root) == before,"equal or parent cache");
        }
        p.data = data; p.cache = data + "-cache";
        p.Write(home);
        string healthy = Snapshot(root);
        Need(Load(home,Unexpected).cache == p.cache && Snapshot(root) == healthy,"common prefix or healthy profile");
        p.cache = data;
        File.WriteAllText(file,Files.Json.Serialize(p));
        string unchanged = Snapshot(root);
        Environment.SetEnvironmentVariable(FolderConflict.Variable,"0");
        Refuses("overlap",() => Load(home,Unexpected));
        Environment.SetEnvironmentVariable(FolderConflict.Variable,"1");
        Refuses("overlap",() => Load(home,Unexpected,null,false));
        Need(Load(home,issue => { Need(!issue.CanChoose,"redirected profile"); return data; },null,true,true) == null,"redirected");
        foreach (string key in new[]{"KELVAROQ_CACHE_DIR","KELVAROQ_DATA_DIR","KELVAROQ_LAUNCHER_STORAGE",Shell.CacheChoiceVariable}) {
            Environment.SetEnvironmentVariable(key,key.EndsWith("_DIR") ? data : "0");
            Need(Load(home,issue => {
                Need(!issue.CanChoose && issue.Options.Contains(key),"imposed option");
                return data;
            }) == null,"imposed folder");
            Environment.SetEnvironmentVariable(key,null);
        }
        Environment.SetEnvironmentVariable("KELVAROQ_DATA_DIR",data);
        Environment.SetEnvironmentVariable("KELVAROQ_CACHE_DIR",data);
        Need(Load(Path.Combine(root,"absent"),issue => { Need(!issue.CanChoose,"imposed defaults"); return null; }) == null,"fresh refusal");
        Environment.SetEnvironmentVariable("KELVAROQ_DATA_DIR",null);
        Environment.SetEnvironmentVariable("KELVAROQ_CACHE_DIR",null);
        Need(Snapshot(root) == unchanged,"startup or options wrote files");
        foreach (string other in new[]{home,Product.Base}) {
            p.data = Path.Combine(other,"data"); p.cache = Path.Combine(root,"cache");
            File.WriteAllText(file,Files.Json.Serialize(p));
            string before = Snapshot(root);
            Need(Load(home,issue => {
                Need(!issue.CanChoose && issue.First == "data" && issue.Second ==
                    (other == home ? "folderConflictProfile" : "folderConflictInstall"),"blocking pair");
                return null;
            }) == null && Snapshot(root) == before,"data conflict wrote files");
            p.data = data; p.cache = Path.Combine(other,"cache");
            File.WriteAllText(file,Files.Json.Serialize(p));
            before = Snapshot(root);
            Need(Load(home,issue => {
                Need(issue.First == "cache" && issue.CanChoose == (other != home) && issue.Second ==
                    (other == home ? "folderConflictProfile" : "folderConflictInstall"),"cache conflict");
                return null;
            }) == null && Snapshot(root) == before,"cache conflict wrote files");
        }
        p.data = data; p.cache = data;
        p.schema_version = 1;
        File.WriteAllText(file,Files.Json.Serialize(p));
        string legacy = Snapshot(root);
        Need(Load(home,issue => { Need(!issue.CanChoose,"legacy profile"); return null; }) == null &&
            Snapshot(root) == legacy,"implicit migration");
        p.schema_version = 2;
        p.library.Add(new GameEntry { path = Path.Combine(root,"sample.exe"), prepared = 2 });
        File.WriteAllText(file,Files.Json.Serialize(p));
        Need(Load(home,issue => { Need(!issue.CanChoose,"already prepared"); return null; }) == null,"prepared cache");
        p.library.Clear();
    }
    static void CacheChoice(string root,string home,Preferences p) {
        string file = Path.Combine(home,"settings"), selected = Path.Combine(root,"selected");
        string occupied = Path.Combine(root,"occupied"), other = Path.Combine(root,"other-profile");
        foreach (string dir in new[]{p.data,selected,occupied,other}) Directory.CreateDirectory(dir);
        File.WriteAllText(Path.Combine(p.data,"save"),"keep");
        File.WriteAllText(Path.Combine(occupied,"existing"),"keep");
        p.profile = "0123456789ab";
        p.profiles.Add(new PlayerProfile { id = p.profile, folder = other, kind = PlayerProfiles.Player, name = "Demo" });
        p.language = "fr"; p.theme = "light"; p.recent = 17;
        var doc = Files.Json.Deserialize<Dictionary<string,object>>(Files.Json.Serialize(p));
        doc["futureSetting"] = "keep";
        string original = Files.Json.Serialize(doc);
        File.WriteAllText(file,original);
        string before = Snapshot(root);
        bool asked = false;
        Need(Load(home,issue => selected,path => { asked = path == selected; return false; }) == null && asked,"declined");
        foreach (string invalid in new[]{p.data,home,other,occupied,Path.Combine(root,"missing"),"relative",Path.Combine(p.data,"save")}) {
            bool confirmed = false;
            Refuses("folderConflictInvalid",() => {
                try { Load(home,issue => invalid,path => { confirmed = true; return false; }); }
                catch (Problem e) {
                    if (FolderPath.Enabled) {
                        string why = invalid == occupied ? "folderOccupied" : invalid == "relative" ? "folderSyntax" :
                            invalid == Path.Combine(root,"missing") ? "folderAccess" : invalid == Path.Combine(p.data,"save") ? "folderFile" :
                            invalid == other ? "folderProfiles" : "overlap";
                        Need(e.Folder != null && e.Folder.PathName == invalid && e.Folder.Reason == why,"missing reason " + why);
                    }
                    throw;
                }
            });
            Need(!confirmed,"unsafe destination reached confirmation");
        }
        using (File.Open(file,FileMode.Open,FileAccess.Read,FileShare.Read))
            Refuses("folderConflictWrite",() => Load(home,issue => selected,path => true));
        Need(Snapshot(root) == before,"refusals changed the profile or storage");
        string edited = original + " ";
        Refuses("folderConflictWrite",() => Load(home,issue => selected,path => { File.WriteAllText(file,edited); return true; }));
        Need(File.ReadAllText(file) == edited,"concurrent edit lost");
        File.WriteAllText(file,original);
        var corrected = Load(home,issue => selected,path => path == selected);
        doc["cache"] = selected;
        Need(corrected != null && corrected.cache == selected && File.ReadAllText(file) == Files.Json.Serialize(doc),"cache-only change");
        var reopened = Load(home,Unexpected);
        Need(reopened.data == p.data && reopened.cache == selected && reopened.ActiveData == PlayerProfiles.DataIn(p.profiles[0]) &&
            reopened.theme == "light" && reopened.language == "fr" && reopened.recent == 17,"profile or settings changed");
        Need(!Directory.EnumerateFileSystemEntries(selected).Any() && File.ReadAllText(Path.Combine(p.data,"save")) == "keep" &&
            File.ReadAllText(Path.Combine(occupied,"existing")) == "keep","files moved");
    }
}
}
