using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading.Tasks;
using Microsoft.Win32.SafeHandles;

namespace Kelvaroq {
internal sealed class FolderConflict {
    internal const string Variable = "KELVAROQ_FOLDER_CONFLICT_HELP";
    internal static bool Enabled { get { return Product.Enabled(Variable); } }
    internal static bool Interactive(bool plainStart,bool headless,bool userInteractive) {
        return plainStart && !headless && userInteractive;
    }

    internal readonly string First, Second, Advice, Options, Language;
    internal bool CanChoose { get { return Advice == "folderConflictChoose"; } }
    readonly string original;
    FolderConflict(string first,string second,string advice,string raw,string options,string language) {
        First = first; Second = second; Advice = advice; original = raw; Options = options; Language = language;
    }

    internal static Preferences Load(string home,bool interactive,bool redirected,Func<FolderConflict,string> choose,
        Func<string,bool> confirm,out string setAside,Func<FolderIssue,string,bool> useLocal = null) {
        string aside = null;
        setAside = null;
        try {
            var prefs = Task.Run(() => Preferences.LoadOrRecover(home,out aside)).GetAwaiter().GetResult();
            setAside = aside;
            return prefs;
        } catch (Problem failure) {
            if (FolderPath.Enabled && !redirected && useLocal != null && failure.Message == "unsafePath" &&
                failure.Folder != null && failure.Folder.Suggestion != null && Product.Enabled("KELVAROQ_LAUNCHER_STORAGE") &&
                Environment.GetEnvironmentVariable("KELVAROQ_CACHE_DIR") == null && Environment.GetEnvironmentVariable("KELVAROQ_DATA_DIR") == null)
                try { return OfferLocal(home,failure,useLocal); }
                catch (Exception e) {
                    if (e is Problem || !Expected(e)) throw;
                    throw failure;
                }
            if (failure.Message != "overlap" || !interactive || !Enabled) throw;
            FolderConflict issue;
            try {
                string raw = Files.ReadOptional(Path.Combine(home,"settings"),Files.Json.MaxJsonLength);
                var saved = raw == null ? new Preferences() : Files.Json.Deserialize<Preferences>(raw);
                if (saved == null) throw new Problem("overlap");
                issue = Diagnose(saved,home,raw,redirected);
            } catch (Exception e) {
                if (!Expected(e)) throw;
                throw new Problem("overlap");
            }
            if (issue == null) throw;
            string path = choose(issue);
            if (!issue.CanChoose || path == null) return null;
            return issue.SelectCache(home,path,confirm);
        }
    }

    static Preferences OfferLocal(string home,Problem failure,Func<FolderIssue,string,bool> accept) {
        string file = Path.Combine(home,"settings");
        var issue = failure.Folder;
        string raw = Files.ReadOptional(file,Files.Json.MaxJsonLength);
        if (raw == null) throw failure;
        var doc = Files.Json.Deserialize<Dictionary<string,object>>(raw);
        if (!doc.ContainsKey(issue.Role) || doc[issue.Role] as string != issue.PathName ||
            doc.Keys.Distinct(Files.Names).Count() != doc.Count || Files.Json.Serialize(doc) != raw) throw failure;
        doc[issue.Role] = issue.Suggestion;
        string changed = Files.Json.Serialize(doc);
        var next = Files.Json.Deserialize<Preferences>(changed);
        if (next.schema_version != 2 || next.profiles == null || next.library == null) throw failure;
        int count = next.profiles.Count;
        string active = next.profile;
        for (int pass = 0; pass < 2; pass++) {
            next.Validate(home);
            if (Directory.Exists(issue.Suggestion) || File.Exists(issue.Suggestion))
                throw FolderIssue.Describe(new Problem("destinationExists"),issue.Role,issue.Suggestion);
            if (next.profiles.Count != count || next.profile != active ||
                (issue.Role == "cache" ? next.cache : next.data) != issue.Suggestion) throw failure;
            Files.Separate(issue.Suggestion,PlayerProfiles.Root(next));
            foreach (var game in next.library) FolderPath.Separate(issue.Suggestion,Installation.Select(game.path).Root);
            if (!String.IsNullOrEmpty(next.executable) && Library.Find(next,next.executable) == null)
                FolderPath.Separate(issue.Suggestion,Installation.Select(next.executable).Root);
            if (pass == 0 && !accept(issue,next.language)) return null;
        }
        try {
            Files.NoLinks(file);
            Files.WriteAtomic(file,changed,raw);
        } catch (Exception e) {
            if (!Expected(e)) throw;
            throw new Problem("folderConflictWrite");
        }
        return Preferences.Load(home);
    }

    internal static FolderConflict Diagnose(Preferences p,string home,string raw,bool redirected) {
        string first = "cache", second;
        if (Files.Overlap(p.data,home)) { first = "data"; second = "folderConflictProfile"; }
        else if (Files.Overlap(p.data,Product.Base)) { first = "data"; second = "folderConflictInstall"; }
        else if (Files.Overlap(p.cache,home)) second = "folderConflictProfile";
        else if (Files.Overlap(p.cache,Product.Base)) second = "folderConflictInstall";
        else if (Files.Overlap(p.cache,p.data)) second = "data";
        else return null;

        var options = new List<string>();
        foreach (string key in new[]{"KELVAROQ_CACHE_DIR","KELVAROQ_DATA_DIR"})
            if (Environment.GetEnvironmentVariable(key) != null) options.Add(key);
        if (redirected && Product.ProfileDir != null) options.Add("KELVAROQ_PROFILE_DIR");
        if (!Product.Enabled("KELVAROQ_LAUNCHER_STORAGE")) options.Add("KELVAROQ_LAUNCHER_STORAGE");
        if (!Product.Enabled(Shell.CacheChoiceVariable)) options.Add(Shell.CacheChoiceVariable);
        string advice = "folderConflictManual";
        if (options.Count != 0) advice = "folderConflictOptions";
        else if (!redirected && first == "cache" && second != "folderConflictProfile" &&
            p.schema_version == 2 && raw != null && p.library != null && !p.library.Contains(null) && Shell.CacheChoiceOffered(p) &&
            !FormerFolders.Candidate(p.data,Product.Local,"data") && CanEdit(raw,p))
            advice = "folderConflictChoose";
        return new FolderConflict(first,second,advice,raw,String.Join(", ",options),raw == null ? null : p.language);
    }

    static bool CanEdit(string raw,Preferences p) {
        if (p.profiles != null && p.profiles.Any(x => x == null || Files.Overlap(p.cache,x.folder) || Files.Overlap(p.data,x.folder)))
            return false;
        var doc = Files.Json.Deserialize<Dictionary<string,object>>(raw);
        return doc.ContainsKey("cache") && doc.ContainsKey("data") && doc.ContainsKey("schema_version") &&
            doc.Keys.Distinct(Files.Names).Count() == doc.Count && (doc["cache"] as string) == p.cache &&
            (doc["data"] as string) == p.data && Files.Json.Serialize(doc) == raw;
    }

    static bool Expected(Exception e) {
        return Diagnostics.Unavailable(e) || e is ArgumentException || e is InvalidOperationException ||
            e is NotSupportedException || e is FormatException || e is OverflowException;
    }

    [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
    static extern SafeFileHandle CreateFileW(string path,uint access,uint share,IntPtr security,uint disposition,uint flags,IntPtr template);

    static SafeFileHandle EmptyCache(Preferences next,string home,string previous) {
        string path = next.cache;
        Files.SafeRoot(path);
        Files.Separate(path,previous);
        Files.Separate(path,PlayerProfiles.Root(next));
        int profiles = next.profiles == null ? 0 : next.profiles.Count;
        string active = next.profile;
        next.Validate(home);
        if (next.profiles.Count != profiles || next.profile != active) throw new Problem("unsafePath") { FolderReason = "folderProfiles" };
        foreach (var game in next.library) Files.Separate(path,Installation.Select(game.path).Root);
        if (!String.IsNullOrEmpty(next.executable) && Library.Find(next,next.executable) == null)
            Files.Separate(path,Installation.Select(next.executable).Root);
        const uint addFile = 2, addSubdirectory = 4, readAttributes = 0x80, shareRead = 1, openExisting = 3;
        const uint directory = 0x02000000, openReparse = 0x00200000;
        var held = CreateFileW(path,addFile | addSubdirectory | readAttributes,shareRead,IntPtr.Zero,openExisting,
            directory | openReparse,IntPtr.Zero);
        try {
            if (held.IsInvalid) throw new Problem("unsafePath") { FolderReason = "folderAccess" };
            if (!ProfileFile.Matches(held,path)) throw new Problem("unsafePath") { FolderReason = "folderLink" };
            if (Directory.EnumerateFileSystemEntries(path).Any()) throw new Problem("unsafePath") { FolderReason = "folderOccupied" };
            return held;
        } catch { held.Dispose(); throw; }
    }

    Preferences SelectCache(string home,string path,Func<string,bool> confirm) {
        string file = Path.Combine(home,"settings");
        string error = "folderConflictInvalid";
        try {
            var doc = Files.Json.Deserialize<Dictionary<string,object>>(original);
            string previous = (string)doc["cache"];
            if (FolderPath.Enabled) {
                path = FolderPath.Root(path);
                Files.Separate(path,FolderPath.Root(previous));
            }
            else if (!Confined.Plain(path)) throw new Problem("unsafePath");
            doc["cache"] = Files.Full(path);
            string changed = Files.Json.Serialize(doc);
            var next = Files.Json.Deserialize<Preferences>(changed);
            using (var held = EmptyCache(next,home,previous)) {
                if (!confirm(next.cache)) return null;
                Files.SafeRoot(next.cache); Files.SafeRoot(next.data);
                if (!ProfileFile.Matches(held,next.cache)) throw new Problem("unsafePath") { FolderReason = "folderLink" };
                if (Directory.EnumerateFileSystemEntries(next.cache).Any()) throw new Problem("unsafePath") { FolderReason = "folderOccupied" };
                error = "folderConflictWrite";
                Files.NoLinks(file);
                Files.WriteAtomic(file,changed,original);
                error = "folderConflictReload";
                var loaded = Preferences.Load(home);
                if (loaded.cache != next.cache || loaded.profile != next.profile || loaded.profiles.Count != next.profiles.Count)
                    throw new Problem(error);
                return loaded;
            }
        } catch (Exception e) {
            if (!Expected(e)) throw;
            var problem = new Problem(error);
            if (FolderPath.Enabled && error == "folderConflictInvalid")
                problem.Folder = FolderIssue.Describe(e,"cache",path).Folder;
            throw problem;
        }
    }
}
}
