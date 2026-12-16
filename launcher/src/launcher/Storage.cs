// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Web.Script.Serialization;
using System.Xml;
using System.Xml.Linq;

namespace Kelvaroq {
internal sealed class Problem : Exception {
    internal readonly object[] Args;
    internal FolderIssue Folder;
    internal string FolderReason;
    internal Problem(string key,params object[] args) : base(key) { Args = args ?? new object[0]; }
}
internal static class Files {
    internal static string Reason(Exception e) { return (e.Message ?? "").Trim().TrimEnd('.').Trim(); }
    internal static void Probe(string folder,string key) {
        try {
            Directory.CreateDirectory(folder);
            string probe = Unique(folder);
            try {
                using (var stream = new FileStream(probe,FileMode.CreateNew,FileAccess.Write,FileShare.None,4096,FileOptions.DeleteOnClose)) {
                    stream.WriteByte(1); stream.Flush(true);
                }
            } finally { if (File.Exists(probe)) File.Delete(probe); }
        } catch (Exception e) {
            if (e is IOException || e is UnauthorizedAccessException || e is System.Security.SecurityException || e is NotSupportedException || e is ArgumentException)
                throw new Problem(key,folder,Reason(e));
            throw;
        }
    }
    internal static readonly StringComparer Names = StringComparer.OrdinalIgnoreCase;
    internal static JavaScriptSerializer Json { get { return new JavaScriptSerializer { MaxJsonLength = 8 * 1024 * 1024 }; } }
    internal static string Unique(string parent) { return Path.Combine(parent, ".kelvaroq-" + Guid.NewGuid().ToString("N")); }
    internal static void Publish(string temp, string path) {
        for (int attempt = 0; ; attempt++) {
            try {
                if (File.Exists(path)) File.Replace(temp, path, null);
                else File.Move(temp, path);
                return;
            } catch (IOException) {
                if (attempt >= 5) throw;
                System.Threading.Thread.Sleep(60 * (attempt + 1));
            } catch (UnauthorizedAccessException) {
                if (attempt >= 5) throw;
                System.Threading.Thread.Sleep(60 * (attempt + 1));
            }
        }
    }
    internal static string ReadOptional(string file,int limit) {
        try {
            using (var stream = File.OpenRead(file)) {
                if (!ProfileFile.SingleFile(stream.SafeFileHandle,file) || stream.Length > limit) throw new InvalidDataException();
                using (var reader = new StreamReader(stream)) return reader.ReadToEnd();
            }
        } catch (FileNotFoundException) { return null; }
        catch (DirectoryNotFoundException) { return null; }
    }
    internal static void WriteAtomic(string path, string text, string expected = null) {
        string folder = Path.GetDirectoryName(path);
        if (expected == null) Directory.CreateDirectory(folder);
        string temp = Unique(folder);
        try {
            using (var stream = new FileStream(temp,FileMode.CreateNew,FileAccess.Write,FileShare.None)) {
                byte[] bytes = new UTF8Encoding(false).GetBytes(text);
                stream.Write(bytes,0,bytes.Length); stream.Flush(true);
            }
            if (expected == null) Publish(temp,path);
            else {
                if (ReadOptional(path,Files.Json.MaxJsonLength) != expected) throw new IOException();
                File.Replace(temp,path,null);
            }
        } finally { if (File.Exists(temp)) File.Delete(temp); }
    }
    internal static string SetAside(string path) {
        string stamp = path + ".unreadable-" + DateTime.Now.ToString("yyyyMMdd-HHmmss",System.Globalization.CultureInfo.InvariantCulture), aside = stamp;
        for (int n = 2; File.Exists(aside); n++) aside = stamp + "-" + n;
        File.Move(path,aside);
        return aside;
    }
    internal static string Full(string path) {
        if (String.IsNullOrWhiteSpace(path) || !Path.IsPathRooted(path) || path.StartsWith(@"\\?\") || path.StartsWith(@"\\.\")) throw new Problem("unsafePath");
        return Path.GetFullPath(path).TrimEnd('\\');
    }
    internal static bool Within(string path, string root) {
        return Names.Equals(path,root) || path.StartsWith(root + "\\",StringComparison.OrdinalIgnoreCase);
    }
    internal static bool Overlap(string a,string b) {
        a = Full(a); b = Full(b);
        return Within(a,b) || Within(b,a);
    }
    internal static void Separate(string a, string b) {
        if (Overlap(a,b)) throw new Problem("overlap");
    }
    internal static void NoLinks(string path,bool cloudParents = false) {
        for (var p = new DirectoryInfo(path); p != null; p = p.Parent) {
            FileAttributes flags;
            try { flags = File.GetAttributes(p.FullName); }
            catch (FileNotFoundException) { continue; }
            catch (DirectoryNotFoundException) { continue; }
            if ((flags & FileAttributes.ReparsePoint) != 0 && !(cloudParents && FolderPath.Enabled && FolderPath.Cloud(p.FullName)))
                throw new Problem("unsafePath");
        }
    }
    internal static void CopyNoLinks(string path) {
        if (BrandMarks.OnLinux && FolderPath.Enabled) FolderPath.WineLinks(path,File.GetAttributes,FolderPath.WineMount);
        else NoLinks(path);
    }
    internal static void SafeRoot(string path) {
        if (FolderPath.Enabled) {
            if (!Names.Equals(FolderPath.Root(path),path.TrimEnd('\\')))
                throw new Problem("unsafePath") { FolderReason = "folderLink" };
            return;
        }
        var p = Full(path);
        if (!Names.Equals(p, path.TrimEnd('\\')) || p.Length <= Path.GetPathRoot(path).TrimEnd('\\').Length) throw new Problem("unsafePath");
        NoLinks(p);
        foreach (var folder in new[]{Environment.SpecialFolder.Windows, Environment.SpecialFolder.ProgramFiles, Environment.SpecialFolder.ProgramFilesX86}) {
            var reserved = Environment.GetFolderPath(folder);
            if (reserved.Length > 0 && Within(p,reserved)) throw new Problem("unsafePath");
        }
        foreach (var folder in new[]{Environment.SpecialFolder.UserProfile, Environment.SpecialFolder.ApplicationData, Environment.SpecialFolder.LocalApplicationData, Environment.SpecialFolder.DesktopDirectory, Environment.SpecialFolder.MyDocuments}) {
            var reserved = Environment.GetFolderPath(folder);
            if (reserved.Length > 0 && Within(reserved,p)) throw new Problem("unsafePath");
        }
    }
    internal static IEnumerable<string> Tree(string root) {
        NoLinks(root,true);
        FileAttributes rootFlags;
        try { rootFlags = File.GetAttributes(root); }
        catch (FileNotFoundException) { yield break; }
        catch (DirectoryNotFoundException) { yield break; }
        if ((rootFlags & FileAttributes.Directory) == 0) throw new Problem("unsafePath");
        var pending = new Stack<string>(); pending.Push(root);
        while (pending.Count > 0) {
            foreach (string path in Directory.EnumerateFileSystemEntries(pending.Pop())) {
                var flags = File.GetAttributes(path);
                if ((flags & FileAttributes.ReparsePoint) != 0) throw new Problem("unsafePath");
                if ((flags & FileAttributes.Directory) != 0) pending.Push(path);
                yield return path;
            }
        }
    }
    internal static void ClearCache(string cache) {
        SafeRoot(cache);
        foreach (string part in new[]{"shaders","shared",Path.GetFileName(Engine.CacheFor(cache,"series-x")),Path.GetFileName(Engine.CacheFor(cache,"series-s"))})
            RemoveTree(Path.Combine(cache,part));
    }
    internal static void ClearConsoleCache(string cache,string console) {
        SafeRoot(cache);
        RemoveTree(Engine.CacheFor(cache,console));
        if (GameEntry.Consoles.Any(c => c != console && Engine.CacheUsed(cache,c))) return;
        RemoveTree(Path.Combine(cache,"shared"));
        RemoveTree(Path.Combine(cache,"shaders"));
    }
    internal static void ClearShaders(string cache) {
        SafeRoot(cache);
        RemoveTree(Path.Combine(cache,"shaders"));
    }
    internal static long Size(string path) { return Tree(path).Where(File.Exists).Sum(p => new FileInfo(p).Length); }
    internal static string Hash(Stream input) {
        using (var sha = SHA256.Create()) return BitConverter.ToString(sha.ComputeHash(input)).Replace("-", "").ToLowerInvariant();
    }
    internal static void RemoveTree(string path) {
        if (Directory.Exists(path)) {
            foreach (string unused in Tree(path)) {}
            Directory.Delete(path,true);
        }
    }
    internal static void ValidPart(string part) {
        string stem = part.Split('.')[0].TrimEnd(' ').ToUpperInvariant();
        if (part.Length == 0 || part.EndsWith(".") || part.EndsWith(" ") || part.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0 ||
            new[]{"CON","PRN","AUX","NUL","CONIN$","CONOUT$"}.Contains(stem) ||
            System.Text.RegularExpressions.Regex.IsMatch(stem, @"^(COM|LPT)[0-9¹²³]$")) throw new Problem("unsafePath");
    }
}

internal sealed class Installation {
    internal string Root, Image, DisplayName;
    internal static bool Protected(string path) {
        return path.IndexOf(@"\WindowsApps\",StringComparison.OrdinalIgnoreCase) >= 0 || path.EndsWith(@"\WindowsApps",StringComparison.OrdinalIgnoreCase);
    }
    internal static Installation Select(string selection) {
        if (!GameFolder.Enabled) return Pick(selection,false);
        try { return Pick(selection,true); }
        catch (Problem p) {
            if (p.Message != "noManifest") throw;
            string path = Files.Full(selection);
            if (!Directory.Exists(path)) throw;
            var found = GameFolder.Below(path);
            if (found.Count == 0) throw;
            if (found.Count > 1) throw new Problem("severalGames");
            return Pick(found[0],true);
        }
    }
    static Installation Pick(string selection,bool check) {
        string path = Files.Full(selection);
        if (Protected(path)) throw new Problem("protectedFolder");
        bool folder = Directory.Exists(path);
        bool exeName = Files.Names.Equals(Path.GetExtension(path),".exe");
        if (check && !folder && exeName && !File.Exists(path)) throw new Problem("copyMoved");
        if (!folder && (!File.Exists(path) || !exeName)) throw new Problem("selectExe");
        var parent = new DirectoryInfo(folder ? path : Path.GetDirectoryName(path));
        if (folder && !File.Exists(Path.Combine(parent.FullName,"MicrosoftGame.Config")) && File.Exists(Path.Combine(parent.FullName,"Content","MicrosoftGame.Config")))
            parent = new DirectoryInfo(Path.Combine(parent.FullName,"Content"));
        for (int level = 0; parent != null && (!folder || level <= 3); level++, parent = parent.Parent) {
            string config = Path.Combine(parent.FullName,"MicrosoftGame.Config");
            if (!File.Exists(config)) continue;
            var options = new XmlReaderSettings { DtdProcessing = DtdProcessing.Prohibit, XmlResolver = null, MaxCharactersInDocument = 4 * 1024 * 1024 };
            XDocument doc;
            try { using (var r = XmlReader.Create(config,options)) doc = XDocument.Load(r); }
            catch (XmlException) { throw new Problem("badManifest"); }
            var names = new HashSet<string>(Files.Names);
            var others = new HashSet<string>(Files.Names);
            var declared = new Dictionary<string,string>(Files.Names);
            foreach (var list in doc.Root.Elements().Where(e => e.Name.LocalName == "ExecutableList")) {
                foreach (var entry in list.Elements().Where(e => e.Name.LocalName == "Executable")) {
                    var family = (string)entry.Attribute("TargetDeviceFamily");
                    if (family != null && !Files.Names.Equals(family,"Scarlett")) { others.Add(family); continue; }
                    var name = (string)entry.Attribute("Name");
                    if (String.IsNullOrEmpty(name) || !Files.Names.Equals(Path.GetExtension(name),".exe")) throw new Problem("badManifest");
                    foreach (var part in name.Replace('/','\\').Split('\\')) if (part != ".") Files.ValidPart(part);
                    string full = Path.GetFullPath(Path.Combine(parent.FullName,name));
                    names.Add(full);
                    declared[full] = name;
                }
            }
            if (names.Count == 0) throw new Problem(others.Any(f => !Files.Names.Equals(f,"XboxOne")) ? "pcVersion" : others.Count > 0 ? "notSeries" : "badManifest");
            if (folder && names.Count > 1) throw check ? new Problem("ambiguous",parent.FullName) : new Problem("ambiguous");
            string exe = folder ? names.First() : path;
            if (!names.Contains(exe)) throw new Problem("wrongExe");
            if (!File.Exists(exe)) throw check ? new Problem("exeMissingNamed",declared[exe]) : new Problem("exeMissing");
            Files.CopyNoLinks(exe);
            return new Installation { Root = parent.FullName, Image = exe, DisplayName = GamePackage.DisplayName(doc) };
        }
        throw new Problem(check && !folder ? "exeAlone" : "noManifest");
    }
}

internal sealed class Preferences {
    public int schema_version { get; set; }
    public string language { get; set; }
    public string executable { get; set; }
    public string cache { get; set; }
    public string data { get; set; }
    public bool monitor { get; set; }
    public bool preload { get; set; }
    public bool customProfile { get; set; }
    public Dictionary<string,int> profileValues { get; set; }
    public int recent { get; set; }
    public int days { get; set; }
    public string theme { get; set; }
    public string startPage { get; set; }
    public string whilePlaying { get; set; }
    public bool stayOpenWhilePlaying { get; set; }
    public string console { get; set; }
    public string goal { get; set; }
    public string channel { get; set; }
    public string sort { get; set; }
    public bool sessionLog { get; set; }
    public bool journal { get; set; }
    public bool benchPure { get; set; }
    public string benchSave { get; set; }
    public string benchStandard { get; set; }
    public string benchWarm { get; set; }
    public int benchRuns { get; set; }
    public string warmMode { get; set; }
    public string prepLevel { get; set; }
    public bool fgAutoReset { get; set; }
    public List<string> fgAutoPending { get; set; }
    public bool arcRtReset { get; set; }
    public string whatsNewSeen { get; set; }
    public bool whatsNewOff { get; set; }
    public bool discordHidden { get; set; }
    public bool discordGameTitle { get; set; }
    public bool cardDiagnostics { get; set; }
    public bool mipTiming { get; set; }
    public bool agentOn { get; set; }
    public int agentGames { get; set; }
    public int agentMinutes { get; set; }
    public bool agentShots { get; set; }
    public bool onboarded { get; set; }
    public int tour { get; set; }
    public int tourGame { get; set; }
    public bool modsGuideSeen { get; set; }
    public double warmRate { get; set; }
    public double prepRate { get; set; }
    public double essentialRate { get; set; }
    public string lastVersion { get; set; }
    public List<GameEntry> library { get; set; }
    public List<string> mods { get; set; }
    public List<PlayerProfile> profiles { get; set; }
    public string profile { get; set; }
    public bool nvProfile { get; set; }
    public string nvProfileApplied { get; set; }
    public bool nvGlobalCache { get; set; }
    public string nvHeap { get; set; }
    public string nvGlobalCachePrevious { get; set; }
    public List<string> driverCacheFiles { get; set; }
    public long driverCacheCap { get; set; }
    public string driverCacheKey { get; set; }
    public string defenderRoot { get; set; }
    public List<string> defenderFolders { get; set; }
    public Dictionary<string,string> driverCacheAside { get; set; }
    public int streamBudget { get; set; }
    public int cardBudget { get; set; }
    public int? streamTuned { get; set; }
    public bool streamPicked { get; set; }
    internal void TakeStream(int budget) { streamBudget = budget; streamTuned = budget; streamPicked = false; }
    internal void PickStream(int budget) { streamBudget = budget; streamPicked = true; }
    public List<string> scriptHooks { get; set; }
    internal static readonly int[] StreamBudgets = {0,6000,5500,5000,4500,4000,3500,3000,2500,2000};
    internal static readonly int[] CardBudgets = {0,16384,15360,14336,13312,12288,11264,10240,9216,8192,7168,6144,5120,4096};
    internal static bool HookPath(string path) {
        if (String.IsNullOrWhiteSpace(path) || path.IndexOf(';') >= 0 || path.StartsWith(@"\\",StringComparison.Ordinal) ||
            !path.EndsWith(".dll",StringComparison.OrdinalIgnoreCase)) return false;
        try { return Path.IsPathRooted(path) && Path.GetFullPath(path) == path; } catch (Exception e) { if (e is ArgumentException || e is NotSupportedException || e is PathTooLongException) return false; throw; }
    }
    internal static readonly string[] Themes = {"system","dark","light"}, StartPages = {"library","recent"},
        Playing = {"keep","minimize"}, Channels = {"stable","preview"};
    internal static bool PreviewChannel(string channel) { return channel == "preview"; }
    public Preferences() {
        schema_version = 2; language = "en"; recent = 8; days = 14; preload = true;
        theme = "system"; startPage = "library"; whilePlaying = "keep"; console = "series-x"; channel = "stable"; sort = "recent";
        sessionLog = true; library = new List<GameEntry>(); mods = new List<string>(); nvProfile = true; nvGlobalCache = true; nvHeap = "auto"; scriptHooks = new List<string>();
        profileValues = new Dictionary<string,int>(); profiles = new List<PlayerProfile>();
        var root = Path.Combine(Product.Local,"Kelvaroq");
        cache = Environment.GetEnvironmentVariable("KELVAROQ_CACHE_DIR") ?? Path.Combine(root,"cache");
        data = Environment.GetEnvironmentVariable("KELVAROQ_DATA_DIR") ?? Path.Combine(root,"data");
    }
    internal FolderIssue ProfileIssue;
    internal readonly List<PlayerProfile> DeferredProfiles = new List<PlayerProfile>();
    internal string Snapshot() {
        if (DeferredProfiles.Count == 0) return Files.Json.Serialize(this);
        var copy = (Preferences)MemberwiseClone();
        copy.profiles = profiles.Concat(DeferredProfiles.Where(x => !profiles.Any(k => k.id == x.id))).ToList();
        return Files.Json.Serialize(copy);
    }
    static string DefaultStorage(bool isCache) {
        var defaults = new Preferences();
        string path = isCache ? defaults.cache : defaults.data;
        if (!FolderPath.Enabled) return path;
        try { return FolderPath.Root(path); }
        catch (Exception e) {
            if (!FolderPath.Expected(e)) throw;
            throw FolderIssue.Describe(e,isCache ? "cache" : "data",path);
        }
    }
    internal string ActiveData { get { return Product.Enabled("KELVAROQ_LAUNCHER_STORAGE") ? PlayerProfiles.DataOf(this) : DefaultStorage(false); } }
    internal string ActiveCache { get { return Product.Enabled("KELVAROQ_LAUNCHER_STORAGE") ? cache : DefaultStorage(true); } }
    internal void Validate(string home) {
        if (schema_version != 2 || recent < 1 || recent > 100 || days < 0 || days > 365 ||
            (language != "system" && !Locale.Codes.Contains(language))) throw new Problem("badSettings");
        if (theme == null) theme = "system";
        if (startPage == null) startPage = "library";
        if (whilePlaying == null) whilePlaying = "keep";
        if (console == null) console = "series-x";
        goal = GraphicsGoal.Clean(goal);
        if (channel == null) channel = "stable";
        if (sort == null) sort = "recent";
        if (library == null) library = new List<GameEntry>();
        mods = Mods.Clean(mods);
        if (!StreamBudgets.Contains(streamBudget)) streamBudget = 0;
        if (streamTuned.HasValue && !StreamBudgets.Contains(streamTuned.Value)) streamTuned = null;
        if (!VideoBudget.Accepts(cardBudget)) cardBudget = 0;
        scriptHooks = (scriptHooks ?? new List<string>()).Where(HookPath).Distinct(StringComparer.OrdinalIgnoreCase).Take(16).ToList();
        if (Double.IsNaN(warmRate) || Double.IsInfinity(warmRate) || warmRate < 0 || warmRate > 1e6) warmRate = 0;
        if (agentGames < 0 || agentGames > AgentPolicy.MostGames) agentGames = 0;
        if (agentMinutes < 0 || agentMinutes > AgentPolicy.MostMinutes) agentMinutes = 0;
        if (Double.IsNaN(prepRate) || Double.IsInfinity(prepRate) || prepRate < 0 || prepRate > 1e6) prepRate = 0;
        if (Double.IsNaN(essentialRate) || Double.IsInfinity(essentialRate) || essentialRate < 0 || essentialRate > 1e6) essentialRate = 0;
        if (lastVersion != null && (lastVersion.Length > 32 || Release.Number("v" + lastVersion) == null)) lastVersion = null;
        if (nvProfileApplied != null && nvProfileApplied.Length > 4096) nvProfileApplied = null;
        nvHeap = NvHeap.Valid(nvHeap);
        if (nvGlobalCachePrevious != null && !NvGlobalCache.Valid(nvGlobalCachePrevious)) nvGlobalCachePrevious = null;
        defenderFolders = DefenderExclusion.Recorded(defenderRoot,defenderFolders);
        if (defenderFolders == null) defenderRoot = null;
        if (!Themes.Contains(theme) || !StartPages.Contains(startPage) || !Playing.Contains(whilePlaying) ||
            !GameEntry.Consoles.Contains(console) || !Channels.Contains(channel) || !Library.Sorts.Contains(sort) ||
            library.Count > Library.Limit || library.Any(g => g == null)) throw new Problem("badSettings");
        foreach (var game in library) game.Validate();
        if (FolderPath.Enabled) {
            cache = FolderIssue.Storage(this,home,"cache",cache);
            data = FolderIssue.Storage(this,home,"data",data);
        } else {
            Files.SafeRoot(cache); Files.SafeRoot(data); Files.Separate(cache,data);
            foreach (var p in new[]{data,cache}) { Files.Separate(p,home); Files.Separate(p,AppDomain.CurrentDomain.BaseDirectory); }
        }
        PlayerProfiles.Clean(this,home);
    }
    internal Preferences For(GameEntry game) {
        var effective = Files.Json.Deserialize<Preferences>(Files.Json.Serialize(this));
        effective.library = new List<GameEntry>();
        effective.monitor = game.monitor; effective.preload = game.preload;
        if (game.profile == "automatic") effective.customProfile = false;
        else if (game.profile == "custom") {
            effective.customProfile = true;
            effective.profileValues = new Dictionary<string,int>(profileValues ?? new Dictionary<string,int>());
            foreach (var pair in game.profileValues ?? new Dictionary<string,int>()) effective.profileValues[pair.Key] = pair.Value;
        }
        if (game.ownMods) {
            effective.mods = Mods.Clean(game.mods);
            effective.scriptHooks = (game.scriptHooks ?? new List<string>()).Where(HookPath).Distinct(StringComparer.OrdinalIgnoreCase).Take(16).ToList();
        }
        return effective;
    }
    internal static Preferences Load(string home) {
        string file = Path.Combine(home,"settings");
        if (!File.Exists(file)) { var fresh = new Preferences(); fresh.Validate(home); return fresh; }
        var raw = File.ReadAllText(file);
        var props = Files.Json.Deserialize<Dictionary<string,object>>(raw);
        if (props == null || !props.ContainsKey("schema_version")) throw new Problem("badSettings");
        var prefs = Files.Json.Deserialize<Preferences>(raw);
        if (!props.ContainsKey("sessionLog")) prefs.sessionLog = true;
        if (!props.ContainsKey("nvProfile")) prefs.nvProfile = true;
        if (!props.ContainsKey("nvGlobalCache")) prefs.nvGlobalCache = true;
        if (prefs.schema_version == 1) { prefs.recent = 8; prefs.days = 14; prefs.schema_version = 2; prefs.Write(home); }
        prefs.Validate(home);
        return prefs;
    }
    static bool Unreadable(Exception ex) {
        if (ex is Problem) return ex.Message == "badSettings";
        return ex is ArgumentException || ex is InvalidOperationException || ex is FormatException || ex is OverflowException;
    }
    internal static Preferences LoadOrRecover(string home,out string setAside) {
        setAside = null;
        try { return Load(home); }
        catch (Exception ex) {
            if (!Unreadable(ex)) throw;
            string file = Path.Combine(home,"settings");
            var fresh = new Preferences();
            try { fresh.Validate(home); } catch (Problem) { throw ex; }
            if (!File.Exists(file)) throw;
            string stamp = Path.Combine(home,"settings.unreadable-" + DateTime.Now.ToString("yyyyMMdd-HHmmss",System.Globalization.CultureInfo.InvariantCulture));
            setAside = stamp;
            for (int n = 2; File.Exists(setAside); n++) setAside = stamp + "-" + n;
            File.Copy(file,setAside);
            fresh.Write(home);
            return fresh;
        }
    }
    internal static Preferences LoadForReport(string home) {
        try { return Load(home); }
        catch (Exception ex) { if (!Unreadable(ex)) throw; return new Preferences(); }
    }
    internal void Write(string home) {
        Validate(home); Directory.CreateDirectory(home);
        string file = Path.Combine(home,"settings"), temp = Files.Unique(home);
        try {
            using (var stream = new FileStream(temp,FileMode.CreateNew,FileAccess.Write,FileShare.None)) {
                byte[] bytes = Encoding.UTF8.GetBytes(Snapshot());
                stream.Write(bytes,0,bytes.Length); stream.Flush(true);
            }
            Files.Publish(temp,file);
        } finally { File.Delete(temp); }
    }
}

internal static class CacheKeeper {
    internal const string KeyFile = "cache-key.txt", OldFolder = "old";
    static readonly string[][] Keyed = {
        new[]{"shared","shaders"}, new[]{"shared","blobs"}, new[]{"shaders"},
        new[]{"series-x","shaders"}, new[]{"series-s","shaders"},
        new[]{"series-x","pipelines","series-x","blobs"}, new[]{"series-s","pipelines","series-s","blobs"} };
    internal static string Recorded(string cache) {
        try {
            string file = Path.Combine(cache,KeyFile);
            if (!File.Exists(file)) return null;
            string key = File.ReadAllText(file).Trim();
            return key.Length == 0 ? null : key;
        } catch (Exception e) { if (e is IOException || e is UnauthorizedAccessException) return null; throw; }
    }
    internal static string Retire(string cache,string key,bool preparedUnderKey,DateTime now) {
        if (String.IsNullOrEmpty(key) || String.IsNullOrEmpty(cache)) return null;
        string recorded = Recorded(cache);
        if (recorded == key) return null;
        var present = Keyed.Select(parts => Path.Combine(new[]{ cache }.Concat(parts).ToArray())).Where(Directory.Exists).ToList();
        string aside = null;
        if (present.Count > 0 && (recorded != null || !preparedUnderKey)) {
            Files.SafeRoot(cache);
            aside = Path.Combine(cache,OldFolder,now.ToString("yyyyMMdd-HHmmss",System.Globalization.CultureInfo.InvariantCulture));
            Directory.CreateDirectory(aside);
            string head = cache.TrimEnd('\\');
            foreach (string folder in present) Directory.Move(folder,Path.Combine(aside,folder.Substring(head.Length + 1).Replace('\\','-')));
            if (recorded != null && StoreClean.Enabled) Files.WriteAtomic(Path.Combine(aside,KeyFile),recorded + "\n");
        }
        Directory.CreateDirectory(cache);
        Restored = StoreClean.Enabled ? Restore(cache,key,aside) : null;
        Files.WriteAtomic(Path.Combine(cache,KeyFile),key + "\n");
        return aside;
    }
    [ThreadStatic] internal static string Restored;
    internal static List<string> Generations(string cache) {
        string old = Path.Combine(cache,OldFolder);
        if (!Directory.Exists(old)) return new List<string>();
        return Directory.GetDirectories(old).Where(d => (File.GetAttributes(d) & FileAttributes.ReparsePoint) == 0)
            .OrderByDescending(d => Path.GetFileName(d),StringComparer.Ordinal).ToList();
    }
    internal static List<string> Removable(string cache,ICollection<string> held) {
        return Generations(cache).Where(g => held == null || !held.Contains(Recorded(g) ?? "")).ToList();
    }
    internal static DateTime? SetAsideAt(string generation) {
        DateTime at;
        return DateTime.TryParseExact(Path.GetFileName(generation),"yyyyMMdd-HHmmss",System.Globalization.CultureInfo.InvariantCulture,
            System.Globalization.DateTimeStyles.None,out at) ? at : (DateTime?)null;
    }
    internal static string Restore(string cache,string key,string except) {
        foreach (string generation in Generations(cache)) {
            if ((except != null && Files.Names.Equals(generation,except)) || Recorded(generation) != key) continue;
            Files.NoLinks(generation);
            int moved = 0;
            foreach (var parts in Keyed) {
                string source = Path.Combine(generation,String.Join("-",parts)), target = Path.Combine(new[]{ cache }.Concat(parts).ToArray());
                if (!Directory.Exists(source) || Directory.Exists(target) || File.Exists(target)) continue;
                if ((File.GetAttributes(source) & FileAttributes.ReparsePoint) != 0) continue;
                Directory.CreateDirectory(Path.GetDirectoryName(target));
                Directory.Move(source,target);
                moved++;
            }
            if (Directory.EnumerateFileSystemEntries(generation).All(e => Files.Names.Equals(Path.GetFileName(e),KeyFile))) Files.RemoveTree(generation);
            return moved > 0 ? generation : null;
        }
        return null;
    }
    internal static bool Due(bool updating,bool preparedUnderKey,DateTime? asideAt,DateTime now,long free,long bytes) {
        if (updating) return false;
        if (preparedUnderKey || !asideAt.HasValue || now - asideAt.Value >= TimeSpan.FromDays(KeepOldDays)) return true;
        return free >= 0 && free < 2 * bytes + LowDiskMargin;
    }
    internal const int KeepOldDays = 3;
    internal const long LowDiskMargin = 4L << 30;
    internal static long OldSize(string cache) {
        string old = Path.Combine(cache,OldFolder);
        return Directory.Exists(old) ? Files.Size(old) : 0;
    }
    internal static void DeleteOld(string cache) { Files.RemoveTree(Path.Combine(cache,OldFolder)); }
}

internal static class Relocation {
    internal static void Room(string source,string dest,Func<string,long> free) {
        long bytes = Directory.Exists(source) ? Files.Size(source) : 0, need = bytes + FormerFolders.Margin;
        string parent = Path.GetDirectoryName(Files.Full(dest));
        long have = free(parent);
        if (have >= 0 && have < need) throw new Problem("moveNoRoom",Path.GetPathRoot(parent).TrimEnd('\\'),(need + (1 << 20) - 1) >> 20,have >> 20);
    }
    internal static void Move(string source, string dest, Action<int> progress, Action<bool> selectDestination) {
        Files.SafeRoot(source); Files.SafeRoot(dest); Files.Separate(source,dest);
        if (File.Exists(dest) || Directory.Exists(dest)) throw new Problem("destinationExists");
        string stage = Files.Unique(Path.GetDirectoryName(dest));
        string parked = Files.Unique(Path.GetDirectoryName(source));
        Directory.CreateDirectory(stage);
        try {
            var paths = Files.Tree(source).ToList();
            long total = paths.Where(File.Exists).Sum(p => new FileInfo(p).Length), copied = 0;
            int reported = -1;
            var buffer = new byte[131072];
            foreach (string path in paths) {
                var target = Path.Combine(stage,path.Substring(source.TrimEnd('\\').Length + 1));
                if (Directory.Exists(path)) { Directory.CreateDirectory(target); continue; }
                using (var input = File.OpenRead(path))
                using (var output = new FileStream(target,FileMode.CreateNew)) {
                    int n;
                    while ((n = input.Read(buffer,0,buffer.Length)) != 0) {
                        output.Write(buffer,0,n); copied += n;
                        int percent = (int)(copied * 100 / Math.Max(total,1));
                        if (reported != percent) { progress(percent); reported = percent; }
                    }
                    output.Flush(true); input.Position = output.Position = 0;
                    if (Files.Hash(input) != Files.Hash(output)) throw new Problem("checksum");
                }
            }
            Directory.Move(stage,dest);
            try { selectDestination(true); } catch { Directory.Move(dest,stage); throw; }
            try {
                if (Directory.Exists(source)) {
                    Directory.Move(source,parked);
                    var copiedNames = new HashSet<string>(Files.Tree(dest).Select(p => p.Substring(dest.Length)),Files.Names);
                    foreach (var original in Files.Tree(parked)) {
                        string suffix = original.Substring(parked.Length);
                        if (!copiedNames.Remove(suffix)) throw new Problem("sourceChanged");
                        string target = dest + suffix;
                        if (Directory.Exists(original) != Directory.Exists(target)) throw new Problem("sourceChanged");
                        if (File.Exists(original)) using (var a = File.OpenRead(original)) using (var b = File.OpenRead(target))
                            if (Files.Hash(a) != Files.Hash(b)) throw new Problem("sourceChanged");
                    }
                    if (copiedNames.Count != 0) throw new Problem("sourceChanged");
                }
            } catch {
                if (Directory.Exists(parked)) Directory.Move(parked,source);
                selectDestination(false);
                Directory.Move(dest,stage); throw;
            }
        } finally { Files.RemoveTree(stage); }
        try { Files.RemoveTree(parked); }
        catch (IOException) { throw new Problem("sourceCleanup"); }
        catch (UnauthorizedAccessException) { throw new Problem("sourceCleanup"); }
        progress(100);
    }
}

internal static class FormerFolders {
    internal static readonly string[] Kinds = {"data","cache"};
    internal const string BackupPrefix = "saves-before-move-";
    internal const long Margin = 512L * 1024 * 1024;
    internal static string Today(string local,string kind) { return Path.Combine(local,"Kelvaroq",kind); }
    internal sealed class Outcome {
        internal string Kind, From, To;
        internal string Result;
        internal Exception Error;
        internal string Backup, Leftover;
        internal long Free, Need;
        internal int Count;
        internal long Bytes;
        internal bool Copied;
    }
    static string Get(Preferences p,string kind) { return kind == "cache" ? p.cache : p.data; }
    static void Set(Preferences p,string kind,string path) { if (kind == "cache") p.cache = path; else p.data = path; }
    static bool Expected(Exception e) {
        return e is IOException || e is UnauthorizedAccessException || e is Problem || e is ArgumentException || e is NotSupportedException || e is System.Security.SecurityException;
    }
    internal static bool Candidate(string saved,string local,string kind) {
        try {
            string full = Files.Full(saved), parent = Path.GetDirectoryName(full);
            if (parent == null || !Files.Names.Equals(Path.GetFileName(full),kind)) return false;
            string name = Path.GetFileName(parent), grand = Path.GetDirectoryName(parent);
            return grand != null && name.Length > 0 && !Files.Names.Equals(name,"Kelvaroq") && Files.Names.Equals(grand.TrimEnd('\\'),Files.Full(local));
        } catch (Exception e) { if (Expected(e)) return false; throw; }
    }
    internal static bool Signed(string folder,string kind) {
        try {
            if (!Directory.Exists(folder)) return false;
            if (kind == "data")
                return Directory.EnumerateDirectories(folder).Any(t => Title(Path.GetFileName(t)) && Directory.Exists(Path.Combine(t,"saves")) && Benchmark.Settled(t));
            string keyFile = Path.Combine(folder,CacheKeeper.KeyFile);
            if (File.Exists(keyFile) && new FileInfo(keyFile).Length <= 256) {
                string key = File.ReadAllText(keyFile).Trim();
                if (key.Length == 64 && key.All(c => (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f'))) return true;
            }
            foreach (string console in GameEntry.Consoles) {
                string pipelines = Path.Combine(Engine.CacheFor(folder,console),"pipelines");
                if (Directory.Exists(pipelines) && Directory.EnumerateFiles(pipelines,Engine.PipelinesFile,SearchOption.AllDirectories).Any(f => Engine.Tagged(f,false))) return true;
            }
            return false;
        } catch (Exception e) { if (Expected(e)) return false; throw; }
    }
    static bool Title(string name) { return name != null && name.Length == 8 && name.All(Uri.IsHexDigit); }
    internal static bool SameDisk(string a,string b) { return Files.Names.Equals(Path.GetPathRoot(Files.Full(a)),Path.GetPathRoot(Files.Full(b))); }
    internal static long Free(string path) {
        try { return new DriveInfo(Path.GetPathRoot(Files.Full(path))).AvailableFreeSpace; }
        catch (Exception e) { if (e is ArgumentException || e is IOException || e is UnauthorizedAccessException || e is Problem) return -1; throw; }
    }
    internal static List<Outcome> Run(Preferences prefs,string home,string local,Func<bool> busy,Func<string,string,bool> sameDisk,Func<string,long> free,DateTime now) {
        var outcomes = new List<Outcome>();
        var found = new List<string>();
        foreach (string kind in Kinds) {
            string saved = Get(prefs,kind);
            if (!Candidate(saved,local,kind)) continue;
            if (Signed(saved,kind)) found.Add(kind);
            else if (Directory.Exists(saved)) Log(home,"Storage: the " + kind + " folder " + Product.Shown(saved) + " stays where it is: nothing in it is Kelvaroq's");
        }
        if (found.Count == 0) return outcomes;
        if (busy()) {
            foreach (string kind in found) outcomes.Add(new Outcome { Kind = kind, From = Get(prefs,kind), To = Today(local,kind), Result = "held" });
            Log(home,"Storage: the " + String.Join(" and ",found) + " folder" + (found.Count > 1 ? "s" : "") + " of an earlier launcher not moved yet, an engine is running"
                + Product.LiveEngines() + ": the next start tries again");
            return outcomes;
        }
        foreach (string kind in found) {
            var o = MoveOne(prefs,home,local,kind,sameDisk,free,now);
            outcomes.Add(o);
            Log(home,Line(o));
        }
        foreach (var o in outcomes.Where(x => x.Result == "moved" || x.Result == "merged")) {
            try {
                string parent = Path.GetDirectoryName(o.From);
                if (Directory.Exists(parent) && !Directory.EnumerateFileSystemEntries(parent).Any()) Directory.Delete(parent);
            } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; }
        }
        return outcomes;
    }
    static void Log(string home,string line) { if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,line); }
    internal static string Line(Outcome o) {
        string from = Product.Shown(o.From), to = Product.Shown(o.To), saves = o.Backup != null ? "saves copied first to " + Product.Shown(o.Backup) : null;
        if (o.Result == "moved" || o.Result == "merged")
            return "Storage: the " + o.Kind + " folder moved from " + from + " to " + to + " (" + (o.Result == "merged" ? "into the folder already there, " : "")
                + (o.Copied ? "copied to the other disk and checked" : "renamed on its disk") + (o.Copied || o.Result == "merged" ? ": " + o.Count + " files, " + (o.Bytes >> 20) + " MB" : "")
                + (saves != null ? "; " + saves : "") + (o.Leftover != null ? "; " + o.Leftover : "") + "), the settings name it";
        return "Storage: the " + o.Kind + " folder stays in " + from + ", not moved to " + to + ": " + Reason(o) + (saves != null ? " (" + saves + ")" : "");
    }
    static string Reason(Outcome o) {
        var p = o.Error as Problem;
        if (p != null && p.Message == "formerTaken") return "that folder already holds files of the same names";
        if (p != null && p.Message == "formerNoRoom") return (o.Free >> 20) + " MB free on its disk, " + (o.Need >> 20) + " MB needed";
        if (p != null) return p.Message + (p.Args.Length > 0 ? " (" + String.Join(", ",p.Args) + ")" : "");
        return o.Error == null ? "unknown" : o.Error.GetType().Name + ": " + o.Error.Message;
    }
    static Outcome MoveOne(Preferences prefs,string home,string local,string kind,Func<string,string,bool> sameDisk,Func<string,long> free,DateTime now) {
        string saved = Get(prefs,kind);
        var o = new Outcome { Kind = kind, From = saved, To = Today(local,kind) };
        try {
            string from = o.From = Files.Full(saved), to = o.To = Files.Full(o.To);
            Set(prefs,kind,to);
            try { prefs.Validate(home); } finally { Set(prefs,kind,saved); }
            foreach (var game in prefs.library) {
                string root;
                try { root = Installation.Select(game.path).Root; }
                catch (Exception e) { if (Expected(e)) continue; throw; }
                Files.Separate(to,root);
            }
            Action<bool> select = useNew => {
                Set(prefs,kind,useNew ? to : saved);
                try { prefs.Write(home); } catch { Set(prefs,kind,saved); throw; }
            };
            if (File.Exists(to)) throw new Problem("formerTaken",to);
            Files.SafeRoot(from); Files.SafeRoot(to); Files.Separate(from,to);
            bool rename = sameDisk(from,to), merge = Directory.Exists(to);
            o.Copied = !rename;
            int count = 0, already = 0; long bytes = 0, there = 0;
            if (merge || !rename) bytes = Measure(from,out count);
            o.Count = count; o.Bytes = bytes;
            if (merge) {
                if (Collides(from,to)) throw new Problem("formerTaken",to);
                there = Measure(to,out already);
            }
            var titles = kind == "data" ? Directory.GetDirectories(from).Where(t => Directory.Exists(Path.Combine(t,"saves"))).ToList() : new List<string>();
            long saves = 0;
            foreach (string title in titles) { int files; saves += Measure(Path.Combine(title,"saves"),out files); }
            long need = saves + (rename ? 0 : bytes + Margin), have = need > 0 ? free(to) : -1;
            if (have >= 0 && have < need) { o.Free = have; o.Need = need; throw new Problem("formerNoRoom",have,need); }
            if (titles.Count > 0) o.Backup = Backup(local,titles,now);
            if (merge) {
                o.Leftover = Merge(from,to,rename,count,bytes,already,there,select);
                o.Result = "merged";
            } else if (rename) {
                Directory.CreateDirectory(Path.GetDirectoryName(to));
                Directory.Move(from,to);
                try { select(true); } catch { Directory.Move(to,from); throw; }
                o.Result = "moved";
            } else {
                try {
                    Relocation.Move(from,to,n => {},useNew => {
                        int c = 0; long b = useNew ? Measure(to,out c) : 0;
                        if (useNew && (c != count || b != bytes)) throw new Problem("sourceChanged");
                        select(useNew);
                    });
                } catch (Problem p) {
                    if (p.Message != "sourceCleanup") throw;
                    o.Leftover = "Windows did not delete all of the former copy";
                }
                o.Result = "moved";
            }
            return o;
        } catch (Exception e) {
            if (!Expected(e)) throw;
            Set(prefs,kind,saved);
            o.Result = "kept"; o.Error = e;
            return o;
        }
    }
    static long Measure(string root,out int count) {
        count = 0; long bytes = 0;
        if (!Directory.Exists(root)) return 0;
        foreach (string path in Files.Tree(root)) {
            var info = new FileInfo(path);
            if (!info.Exists) continue;
            count++; bytes += info.Length;
        }
        return bytes;
    }
    static bool Collides(string from,string to) {
        foreach (string entry in Files.Tree(from)) {
            string target = to + entry.Substring(from.Length);
            if (File.Exists(target) || (Directory.Exists(target) && !Directory.Exists(entry))) return true;
        }
        return false;
    }
    static void CopyChecked(string source,string target,List<string> made) {
        using (var output = new FileStream(target,FileMode.CreateNew)) {
            made.Add(target);
            using (var input = File.OpenRead(source)) {
                input.CopyTo(output,131072); output.Flush(true);
                input.Position = output.Position = 0;
                if (Files.Hash(input) != Files.Hash(output)) throw new Problem("checksum");
            }
        }
    }
    static string Backup(string local,List<string> titles,DateTime now) {
        string stamp = Path.Combine(local,"Kelvaroq",BackupPrefix + now.ToString("yyyyMMdd-HHmmss",System.Globalization.CultureInfo.InvariantCulture)), folder = stamp;
        for (int n = 2; Directory.Exists(folder) || File.Exists(folder); n++) folder = stamp + "-" + n;
        try {
            var made = new List<string>();
            foreach (string title in titles) {
                string saves = Path.Combine(title,"saves"), copy = Path.Combine(folder,Path.GetFileName(title),"saves");
                Directory.CreateDirectory(copy);
                foreach (string entry in Files.Tree(saves).ToList()) {
                    string target = copy + entry.Substring(saves.Length);
                    if (Directory.Exists(entry)) Directory.CreateDirectory(target); else CopyChecked(entry,target,made);
                }
                int a, b;
                if (Measure(saves,out a) != Measure(copy,out b) || a != b) throw new Problem("checksum");
            }
            return folder;
        } catch {
            try { Files.RemoveTree(folder); } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is Problem)) throw; }
            throw;
        }
    }
    static string Merge(string from,string to,bool rename,int count,long bytes,int already,long there,Action<bool> select) {
        var renamed = new List<KeyValuePair<string,string>>();
        var made = new List<string>();
        try {
            if (rename) Rename(from,to,renamed);
            else foreach (string entry in Files.Tree(from).ToList()) {
                string target = to + entry.Substring(from.Length);
                if (!Directory.Exists(entry)) CopyChecked(entry,target,made);
                else if (!Directory.Exists(target)) { Directory.CreateDirectory(target); made.Add(target); }
            }
            int after, left;
            long size = Measure(to,out after);
            Measure(from,out left);
            if (after != already + count || size != there + bytes || (rename && left != 0)) throw new Problem("sourceChanged");
            select(true);
        } catch (Exception failure) {
            int lost = 0;
            for (int i = renamed.Count - 1; i >= 0; i--) {
                try {
                    if (Directory.Exists(renamed[i].Value)) Directory.Move(renamed[i].Value,renamed[i].Key);
                    else File.Move(renamed[i].Value,renamed[i].Key);
                } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; lost++; }
            }
            for (int i = made.Count - 1; i >= 0; i--) {
                try {
                    if (File.Exists(made[i])) File.Delete(made[i]);
                    else if (Directory.Exists(made[i]) && !Directory.EnumerateFileSystemEntries(made[i]).Any()) Directory.Delete(made[i]);
                } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; }
            }
            if (lost > 0) throw new IOException(failure.Message + " (" + lost + " entries not put back in the former folder)",failure);
            throw;
        }
        try {
            if (rename && Files.Tree(from).Any(File.Exists)) return "files left in the former folder";
            Files.RemoveTree(from);
            return null;
        } catch (Exception e) {
            if (!(e is IOException || e is UnauthorizedAccessException || e is Problem)) throw;
            return "Windows did not delete all of the former folder (" + e.Message + ")";
        }
    }
    static void Rename(string from,string to,List<KeyValuePair<string,string>> renamed) {
        foreach (string entry in Directory.GetFileSystemEntries(from)) {
            string target = Path.Combine(to,Path.GetFileName(entry));
            bool folder = Directory.Exists(entry);
            if (folder && Directory.Exists(target)) { Rename(entry,target,renamed); continue; }
            if (folder) Directory.Move(entry,target); else File.Move(entry,target);
            renamed.Add(new KeyValuePair<string,string>(entry,target));
        }
    }
}
}
