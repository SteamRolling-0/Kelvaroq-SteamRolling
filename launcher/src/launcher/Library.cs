// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Xml;
using System.Xml.Linq;

namespace Kelvaroq {
internal sealed class GameEntry {
    public string path { get; set; }
    public string title { get; set; }
    public long added { get; set; }
    public long lastPlayed { get; set; }
    public long playSeconds { get; set; }
    public string shaders { get; set; }
    public int pipelines { get; set; }
    public string console { get; set; }
    public string goal { get; set; }
    public string profile { get; set; }
    public Dictionary<string,int> profileValues { get; set; }
    public bool monitor { get; set; }
    public bool preload { get; set; }
    public string lastProfile { get; set; }
    public bool ownMods { get; set; }
    public List<string> mods { get; set; }
    public List<string> scriptHooks { get; set; }
    public int prepared { get; set; }
    public int gamesSincePrep { get; set; }
    public string gamesKey { get; set; }
    public PrepLast prepLast { get; set; }
    public int waiting { get; set; }
    public int manifestTotal { get; set; }
    internal int manifestShared;
    public bool manifestRefused { get; set; }
    public int manifestBuildable { get; set; }
    public int manifestWaiting { get; set; }
    public int fullLeft { get; set; }
    public bool fullWanted { get; set; }
    public bool fullChecked { get; set; }
    public int essentialTotal { get; set; }
    public double benchFps { get; set; }
    public long benchAt { get; set; }
    public bool benchPartial { get; set; }
    public bool benchFg { get; set; }
    public string shaderBuild { get; set; }
    public string shaderDriver { get; set; }
    public string shaderCache { get; set; }
    public bool autoPrepare { get; set; }
    public string staleBy { get; set; }
    public Dictionary<string,WarmRetry> prepRetries { get; set; }
    public bool outputOffered { get; set; }
    public bool prepPartial { get; set; }
    internal bool PartlyPrepared { get { return shaders == "ready" && (prepPartial || prepFailed > 0 || (!WarmRetry.Enabled && prepMissing > 0)); } }
    public int prepMissing { get; set; }
    public int prepFailed { get; set; }
    public long prepAt { get; set; }
    public long worldAt { get; set; }
    public long prepCheckedWorldAt { get; set; }
    internal bool WorldSincePrep { get {
        return prepMissing > 0 && worldAt > prepAt && (!WarmRetry.Enabled || worldAt > prepCheckedWorldAt);
    } }
    public MfgFallback mfgFallback { get; set; }
    public MfgFallback routeFallback { get; set; }
    public GameEntry() {
        shaders = "never"; console = "series-x"; profile = "default"; preload = true;
        profileValues = new Dictionary<string,int>();
    }
    internal static readonly string[] Consoles = {"series-x","series-s"};
    internal static readonly string[] Profiles = {"default","automatic","custom"};
    internal static readonly string[] ShaderStates = {"never","needed","ready"};
    internal DateTime? LastPlayed { get { return lastPlayed > 0 ? (DateTime?)new DateTime(lastPlayed,DateTimeKind.Utc) : null; } }
    internal string Title { get {
        if (!String.IsNullOrWhiteSpace(title)) return title;
        return GameFolder.Enabled ? GameFolder.FallbackTitle(path) : Path.GetFileNameWithoutExtension(path ?? "");
    } }
    internal void Validate() {
        if (String.IsNullOrWhiteSpace(path) || !Path.IsPathRooted(path) || playSeconds < 0 || lastPlayed < 0 || added < 0 || pipelines < 0 || prepared < 0 ||
            (shaderBuild != null && shaderBuild.Length > 128) || (shaderDriver != null && shaderDriver.Length > 128) || (shaderCache != null && shaderCache.Length > 128) ||
            (title != null && title.Length > 256) || !Consoles.Contains(console) || !Profiles.Contains(profile) ||
            !ShaderStates.Contains(shaders) || (lastProfile != null && lastProfile != "automatic" && lastProfile != "custom"))
            throw new Problem("badSettings");
        if (profileValues == null) profileValues = new Dictionary<string,int>();
        goal = GraphicsGoal.Clean(goal);
        if (staleBy != "engine" && staleBy != "driver") staleBy = null;
        if (mfgFallback != null && !mfgFallback.Valid) mfgFallback = null;
        if (routeFallback != null && !routeFallback.Valid) routeFallback = null;
    }
}

internal static class Library {
    internal const int Limit = 500;
    internal static readonly string[] Sorts = {"recent","title","time"};
    internal static GameEntry Find(Preferences p,string path) {
        return p.library.FirstOrDefault(g => Files.Names.Equals(g.path,path));
    }
    internal static bool Migrate(Preferences p) {
        if (p.library == null) p.library = new List<GameEntry>();
        if (GameFolder.Enabled) return GameFolder.Migrate(p) | GameFolder.Tidy(p);
        if (String.IsNullOrEmpty(p.executable) || Find(p,p.executable) != null) return false;
        p.library.Add(new GameEntry { path = p.executable, added = DateTime.UtcNow.Ticks, monitor = p.monitor, preload = p.preload, console = p.console });
        return true;
    }
    internal static List<GameEntry> View(IEnumerable<GameEntry> games,string sort,string query,CultureInfo culture) {
        var found = games.Where(g => Matches(g.Title,query,culture));
        if (sort == "title") found = found.OrderBy(g => g.Title,StringComparer.Create(culture,true));
        else if (sort == "time") found = found.OrderByDescending(g => g.playSeconds).ThenBy(g => g.Title,StringComparer.Create(culture,true));
        else found = found.OrderByDescending(g => g.lastPlayed).ThenByDescending(g => g.added);
        return found.ToList();
    }
    internal static bool Matches(string title,string query,CultureInfo culture) {
        if (String.IsNullOrWhiteSpace(query)) return true;
        return query.Trim().Split((char[])null,StringSplitOptions.RemoveEmptyEntries).All(word =>
            culture.CompareInfo.IndexOf(title ?? "",word,CompareOptions.IgnoreCase | CompareOptions.IgnoreNonSpace) >= 0);
    }
    internal static GameEntry Recent(IEnumerable<GameEntry> games) {
        return games.Where(g => g.lastPlayed > 0).OrderByDescending(g => g.lastPlayed).FirstOrDefault();
    }
}

internal sealed class GamePackage {
    internal string Root, Title, Publisher, Splash, Square, Store;
    internal Color? Backdrop;
    internal static XmlReaderSettings Safe {
        get { return new XmlReaderSettings { DtdProcessing = DtdProcessing.Prohibit, XmlResolver = null, MaxCharactersInDocument = 4 * 1024 * 1024 }; }
    }
    static string Visual(XDocument doc,string name) {
        var visuals = doc.Root.Elements().FirstOrDefault(e => e.Name.LocalName == "ShellVisuals");
        return visuals == null ? null : (string)visuals.Attributes().FirstOrDefault(a => Files.Names.Equals(a.Name.LocalName,name));
    }
    internal static string DisplayName(XDocument doc) {
        string name = Readable(Visual(doc,"DefaultDisplayName"));
        return name != null && GameFolder.Enabled && GameFolder.ExecutableName(doc,name) ? null : name;
    }
    internal static GamePackage Read(string root) {
        string config = Path.Combine(root,"MicrosoftGame.Config");
        XDocument doc;
        try { using (var r = XmlReader.Create(config,Safe)) doc = XDocument.Load(r); }
        catch (XmlException) { throw new Problem("badManifest"); }
        var identity = doc.Root.Elements().FirstOrDefault(e => e.Name.LocalName == "Identity");
        Func<string,string> attr = name => Visual(doc,name);
        var package = new GamePackage { Root = root };
        package.Title = DisplayName(doc) ?? FolderTitle(root) ?? IdentityTitle(identity) ?? (GameFolder.Enabled ? GameFolder.RootTitle(root) : "");
        package.Publisher = Readable(attr("PublisherDisplayName"));
        package.Splash = Asset(root,attr("SplashScreenImage"));
        package.Square = Asset(root,attr("Square480x480Logo")) ?? Asset(root,attr("Square150x150Logo"));
        package.Store = Asset(root,attr("StoreLogo")) ?? Asset(root,attr("Square44x44Logo"));
        package.Backdrop = Colour(attr("BackgroundColor"));
        return package;
    }
    static string Readable(string s) {
        if (String.IsNullOrWhiteSpace(s) || s.TrimStart().StartsWith("ms-resource:",StringComparison.OrdinalIgnoreCase)) return null;
        s = Regex.Replace(s.Trim(),@"\s+"," ");
        return s.Length > 120 ? s.Substring(0,120) : s;
    }
    internal static string FolderTitle(string root) {
        var dir = new DirectoryInfo(root.TrimEnd('\\'));
        if (Files.Names.Equals(dir.Name,"Content") && dir.Parent != null && dir.Parent.Parent != null) dir = dir.Parent;
        if (dir.Parent == null) return null;
        return Readable(dir.Name.Replace('_',' '));
    }
    static string IdentityTitle(XElement identity) {
        var name = identity == null ? null : (string)identity.Attribute("Name");
        if (String.IsNullOrWhiteSpace(name)) return null;
        return Readable(name.Split('.').Last());
    }
    static Color? Colour(string value) {
        if (value == null || !Regex.IsMatch(value.Trim(),@"\A#[0-9a-fA-F]{6}\z")) return null;
        return (Color)ColorConverter.ConvertFromString(value.Trim());
    }
    static readonly string[] Images = {".png",".jpg",".jpeg",".bmp"};
    internal static string Asset(string root,string relative) {
        if (String.IsNullOrWhiteSpace(relative) || relative.Length > 260 || relative.Contains(":") || relative.StartsWith("\\") || relative.StartsWith("/")) return null;
        var parts = relative.Replace('/','\\').Split('\\').Where(p => p.Length > 0 && p != ".").ToArray();
        if (parts.Length == 0) return null;
        try { foreach (var part in parts) { if (part == "..") return null; Files.ValidPart(part); } }
        catch (Problem) { return null; }
        string full = Path.Combine(root,String.Join("\\",parts));
        if (!Images.Contains(Path.GetExtension(full).ToLowerInvariant())) return null;
        try {
            if (File.Exists(full)) return full;
            string dir = Path.GetDirectoryName(full), stem = Path.GetFileNameWithoutExtension(full), ext = Path.GetExtension(full);
            if (!Directory.Exists(dir)) return null;
            return Directory.EnumerateFiles(dir,stem + ".*" + ext)
                .Select(f => new { f, n = Qualifier(Path.GetFileNameWithoutExtension(f).Substring(stem.Length)) })
                .Where(x => x.n > 0).OrderByDescending(x => x.n).Select(x => x.f).FirstOrDefault();
        } catch (IOException) { return null; }
          catch (UnauthorizedAccessException) { return null; }
    }
    static int Qualifier(string suffix) {
        var m = Regex.Match(suffix,@"\A\.(?:scale|targetsize)-([0-9]{1,4})\z",RegexOptions.IgnoreCase);
        return m.Success ? Int32.Parse(m.Groups[1].Value,CultureInfo.InvariantCulture) : 0;
    }
}

internal sealed class Art {
    internal ImageSource Wide, Logo;
    internal Color? Backdrop;
    internal bool Ready;
    internal PlayTint Tint;
    internal static readonly Art None = new Art { Ready = true };
}

internal static class Covers {
    const long MaxBytes = 24L << 20;
    internal static BitmapSource Load(string path,int width) {
        if (path == null) return null;
        try {
            Files.CopyNoLinks(path);
            var info = new FileInfo(path);
            if (!info.Exists || info.Length == 0 || info.Length > MaxBytes) return null;
            byte[] bytes = File.ReadAllBytes(path);
            int pixels;
            using (var probe = new MemoryStream(bytes)) {
                var frame = BitmapDecoder.Create(probe,BitmapCreateOptions.DelayCreation | BitmapCreateOptions.IgnoreColorProfile,BitmapCacheOption.None).Frames[0];
                if (frame.PixelWidth < 8 || frame.PixelHeight < 8 || frame.PixelWidth > 16384 || frame.PixelHeight > 16384) return null;
                pixels = frame.PixelWidth;
            }
            var image = new BitmapImage();
            using (var stream = new MemoryStream(bytes)) {
                image.BeginInit();
                image.CacheOption = BitmapCacheOption.OnLoad;
                image.CreateOptions = BitmapCreateOptions.IgnoreColorProfile;
                image.DecodePixelWidth = Math.Min(width,pixels);
                image.StreamSource = stream;
                image.EndInit();
            }
            image.Freeze();
            return image;
        } catch (Exception e) {
            if (e is OutOfMemoryException) throw;
            return null;
        }
    }
    internal static Art For(GamePackage package) {
        var art = new Art { Ready = true, Backdrop = package.Backdrop };
        art.Wide = Load(package.Splash,1280);
        if (art.Wide == null) art.Logo = Load(package.Square,512) ?? Load(package.Store,256);
        art.Tint = TintOf(art);
        return art;
    }
    internal static PlayTint TintOf(Art art) {
        try {
            var tint = PlayTint.From((art.Wide ?? art.Logo) as BitmapSource);
            if (tint == null && art.Wide == null && art.Backdrop.HasValue) tint = PlayTint.FromColor(art.Backdrop.Value);
            return tint;
        } catch (Exception e) {
            if (e is OutOfMemoryException) throw;
            return null;
        }
    }
}
}
