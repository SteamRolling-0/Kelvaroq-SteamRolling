// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class PlayerSettings {
    internal const int Format = 1, MostItems = 200, MostText = 256, MostKey = 96;
    internal const string Masked = "\u2022\u2022\u2022";
    static readonly Regex Secret = new Regex(@"token|secret|passw|credential|link|url|address|source|handle|pseudo|email|cookie|signature",
        RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
    static readonly Regex UserFolder = new Regex(@"(?i)\b[A-Z]:[\\/]Users[\\/][^\\/:*?""<>|\r\n]+",RegexOptions.CultureInvariant);

    internal sealed class Inputs {
        internal Preferences Prefs;
        internal GameEntry Game;
        internal string GraphicsFile, OverlayFile;
        internal string EngineFolder, EngineRevision, EngineTree, CacheKey;
        internal string NvGlobal;
        internal NvRead NvRead;
        internal string NvAction;
        internal IDictionary<string,string> Environment;
        internal string GameRoot, Channel, NvState;
        internal long? Ram;
    }

    internal static string Scrub(string text,string gameRoot) { return Scrub(text,gameRoot,MostText,false); }
    internal static string Scrub(string text,string gameRoot,int most,bool lines) {
        if (text == null) return null;
        string s = text;
        if (!String.IsNullOrEmpty(gameRoot) && gameRoot.TrimEnd('\\').Length > 3) s = Regex.Replace(s,Regex.Escape(gameRoot.TrimEnd('\\')),"<game>",RegexOptions.IgnoreCase);
        foreach (var pair in new[]{
                new KeyValuePair<Environment.SpecialFolder,string>(Environment.SpecialFolder.LocalApplicationData,"%LOCALAPPDATA%"),
                new KeyValuePair<Environment.SpecialFolder,string>(Environment.SpecialFolder.ApplicationData,"%APPDATA%"),
                new KeyValuePair<Environment.SpecialFolder,string>(Environment.SpecialFolder.UserProfile,"%USERPROFILE%") }) {
            string folder = Environment.GetFolderPath(pair.Key);
            if (folder.Length > 3) s = Regex.Replace(s,Regex.Escape(folder.TrimEnd('\\')),pair.Value,RegexOptions.IgnoreCase);
        }
        s = UserFolder.Replace(s,"%USERPROFILE%");
        foreach (string name in new[]{ Environment.UserName, Environment.MachineName })
            if (!String.IsNullOrEmpty(name) && name.Length >= 3) s = Regex.Replace(s,DiagnosticPrivacy.WordPattern(name),"<name>",RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
        if (lines) s = s.Replace("\r\n","\n").Replace('\r','\n');
        s = new string(s.Select(c => lines && c == '\n' ? c : Char.IsControl(c) || CharUnicodeInfo.GetUnicodeCategory(c) == UnicodeCategory.Format ? ' ' : c).ToArray());
        if (s.Length > most) s = s.Substring(0,most);
        if (s.Length > 0 && Char.IsHighSurrogate(s[s.Length - 1])) s = s.Substring(0,s.Length - 1);
        return s;
    }

    internal static Dictionary<string,object> Toml(string text) {
        var found = new Dictionary<string,object>();
        string section = null;
        foreach (string raw in (text ?? "").Split('\n')) {
            string line = raw.Trim();
            if (line.Length == 0 || line.StartsWith("#")) continue;
            if (line.StartsWith("[") && line.EndsWith("]")) { section = line.Trim('[',']').Trim(); continue; }
            int eq = line.IndexOf('=');
            if (eq <= 0) continue;
            string key = line.Substring(0,eq).Trim(), value = line.Substring(eq + 1).Trim();
            int hash = value.StartsWith("\"") ? -1 : value.IndexOf(" #",StringComparison.Ordinal);
            if (hash > 0) value = value.Substring(0,hash).Trim();
            object v;
            double d;
            if (value.Length >= 2 && value.StartsWith("\"") && value.EndsWith("\"")) v = value.Substring(1,value.Length - 2);
            else if (value == "true" || value == "false") v = value == "true";
            else if (Double.TryParse(value,NumberStyles.Float,CultureInfo.InvariantCulture,out d)) v = d;
            else v = value;
            found[(section != null ? section + "." : "") + key] = v;
        }
        return found;
    }

    internal static void Flatten(object value,string key,Dictionary<string,object> into,int depth = 0) {
        if (into.Count >= MostItems || depth > 6) return;
        var map = value as IDictionary;
        if (map != null) {
            foreach (DictionaryEntry e in map) Flatten(e.Value,key == null ? Convert.ToString(e.Key,CultureInfo.InvariantCulture) : key + "." + e.Key,into,depth + 1);
            return;
        }
        if (value is string || value == null || value is bool || value is ValueType) { if (key != null) into[key] = value; return; }
        var list = value as IEnumerable;
        if (list != null) {
            int i = 0;
            foreach (var item in list) { if (i >= 20) break; Flatten(item,(key ?? "") + "[" + i + "]",into,depth + 1); i++; }
        }
    }

    internal static Dictionary<string,object> Group(string id,IDictionary<string,object> values,IDictionary<string,object> defaults,string gameRoot,bool nullDefault = false) {
        var items = new List<object>();
        foreach (var pair in values.OrderBy(p => p.Key,StringComparer.Ordinal)) {
            if (items.Count >= MostItems) break;
            string key = pair.Key.Length > MostKey ? pair.Key.Substring(0,MostKey) : pair.Key;
            object value = Secret.IsMatch(key) ? Masked : Clean(pair.Value,gameRoot);
            var item = new Dictionary<string,object> { {"key",key}, {"value",value} };
            object fallback;
            if (defaults != null && defaults.TryGetValue(pair.Key,out fallback)) item["default"] = Secret.IsMatch(key) ? Masked : Clean(fallback,gameRoot);
            else if (nullDefault) item["default"] = null;
            items.Add(item);
        }
        return new Dictionary<string,object> { {"id",id}, {"items",items} };
    }
    static object Clean(object value,string gameRoot) {
        if (value == null || value is bool) return value;
        if (value is string) return Reduced((string)value,gameRoot);
        if (value is int || value is long || value is double || value is decimal || value is float) return value;
        return Reduced(Convert.ToString(value,CultureInfo.InvariantCulture),gameRoot);
    }
    static string Reduced(string text,string gameRoot) {
        string s = DiagnosticPrivacy.MaskAddresses(DiagnosticPrivacy.Folders(Scrub(text,gameRoot)));
        if (s != null && s.Length > MostText) s = s.Substring(0,Char.IsHighSurrogate(s[MostText - 1]) ? MostText - 1 : MostText);
        return s;
    }
    internal const string Folder = "[folder]";
    internal static string EnvValue(string key,string value) {
        if (value == null) return null;
        if (String.Equals(key,"KELVAROQ_LOAD_DLLS",StringComparison.OrdinalIgnoreCase))
            return String.Join(";",value.Split(';').Select(p => p.Trim()).Where(p => p.Length > 0).Select(p => p.Split('\\','/').Last()).Where(p => p.Length > 0));
        if (DiagnosticPrivacy.IsPath(value)) return Folder;
        return SafeEnv.IsMatch(value.Trim()) ? value.Trim() : "[set]";
    }
    static readonly System.Text.RegularExpressions.Regex SafeEnv = new System.Text.RegularExpressions.Regex(@"^(?:-?\d{1,9}(?:\.\d{1,4})?|on|off|true|false|auto|yes|no|[\w\-]{1,40}\.(?:dll|asi)(?:;[\w\-]{1,40}\.(?:dll|asi)){0,15})$",System.Text.RegularExpressions.RegexOptions.IgnoreCase);

    static Dictionary<string,object> ReadJson(string path) {
        try { return path != null && File.Exists(path) ? Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path)) : null; }
        catch (Exception e) { if (e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is InvalidOperationException) return null; throw; }
    }
    static string ReadText(string path) {
        try { return path != null && File.Exists(path) ? File.ReadAllText(path) : null; }
        catch (Exception e) { if (e is IOException || e is UnauthorizedAccessException) return null; throw; }
    }

    internal static Dictionary<string,object> Build(Inputs i) {
        var groups = new List<object>();
        var p = i.Prefs ?? new Preferences();
        string root = i.GameRoot;
        var game = new Dictionary<string,object>();
        Flatten(ReadJson(i.GraphicsFile),null,game);
        var gameDefaults = new Dictionary<string,object>();
        try {
            string scratch = Path.Combine(Path.GetTempPath(),"kelvaroq-defaults-" + Guid.NewGuid().ToString("N").Substring(0,8));
            Directory.CreateDirectory(scratch);
            try { GraphicsSettings.Defaults().Save(scratch,"launcher"); Flatten(ReadJson(GraphicsSettings.PathIn(scratch)),null,gameDefaults); }
            finally { try { Directory.Delete(scratch,true); } catch (IOException) {} catch (UnauthorizedAccessException) {} }
        } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is Problem)) throw; }
        groups.Add(Group("game",game,gameDefaults,root));
        groups.Add(SettingsChanged.Group(i.GraphicsFile != null ? GraphicsSettings.LoadFile(i.GraphicsFile) : null));
        groups.Add(Group("overlay",Toml(ReadText(i.OverlayFile)),null,root));
        var fresh = new Preferences();
        Func<Preferences,Dictionary<string,object>> launcher = x => new Dictionary<string,object> {
            {"preparation_mode",x.warmMode}, {"preload",x.preload}, {"console_default",x.console}, {"stream_budget_mb",x.streamBudget},
            {"stream_budget_from",x.streamPicked ? "player" : x.streamTuned.HasValue ? "table" : "unknown"},
            {"card_budget_mb",x.cardBudget}, {"custom_profile",x.customProfile}, {"session_log",x.sessionLog},
            {"language",x.language}, {"nvidia_profile",x.nvProfile}, {"nvidia_global_cache",x.nvGlobalCache},
            {"driver_cache_cap_applied_mb",x.driverCacheCap >> 20} };
        var mine = launcher(p);
        if (i.Game != null) mine["console"] = i.Game.console;
        if (i.Channel != null) mine["channel"] = i.Channel;
        mine["driver_cache_cap_mb"] = DriverCache.Cap(i.Ram) >> 20;
        var census = DriverCache.Census(DriverCache.Folder);
        mine["driver_cache_nvph"] = census.Files + " files, " + (census.Bytes >> 20) + " MB, the largest " + (census.Largest >> 20) + " MB";
        mine["driver_cache_set_aside"] = census.Old + " files, " + (census.OldBytes >> 20) + " MB";
        int n = 0;
        foreach (string name in p.driverCacheFiles ?? new List<string>()) {
            if (n >= 8) break;
            mine["driver_cache_file[" + n + "]"] = name + " " + (DriverCache.SizeIn(DriverCache.Folder,name) >> 20) + " MB"; n++;
        }
        if (p.customProfile && p.profileValues != null) foreach (var v in p.profileValues) mine["profile." + v.Key] = v.Value;
        groups.Add(Group("launcher",mine,launcher(fresh),root));
        var nvidia = new Dictionary<string,object> { {"state",i.NvState} };
        foreach (var s in NvProfile.Recommended) nvidia[s.Key] = "0x" + s.Value.ToString(s.Qword ? "X16" : "X8",CultureInfo.InvariantCulture);
        if (!String.IsNullOrEmpty(i.NvGlobal)) nvidia["global_shader_cache"] = i.NvGlobal;
        if (p.nvGlobalCachePrevious != null) nvidia["global_shader_cache_before"] = p.nvGlobalCachePrevious;
        var expected = new Dictionary<string,object>();
        var read = i.NvRead;
        nvidia["driver.present"] = read == null ? "unknown" : read.Present ? "yes" : "no";
        nvidia["driver.engine_exe"] = read == null ? "unknown" : read.Engine;
        nvidia["driver.verdict"] = read == null ? "unread" : read.Verdict(NvProfile.Recommended);
        foreach (var s in NvProfile.Recommended) {
            nvidia["driver." + s.Key] = read == null ? "unknown" : read.Value(s);
            expected["driver." + s.Key] = NvRead.Hexed(s,s.Value);
        }
        if (read != null && read.At > DateTime.MinValue) nvidia["driver.read_at"] = read.At.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture);
        if (i.NvAction != null) nvidia["driver.check"] = i.NvAction;
        groups.Add(Group("nvidia",nvidia,expected,root));
        var env = new Dictionary<string,object>();
        if (i.Environment != null)
            foreach (var pair in i.Environment)
                if (pair.Key != null && pair.Key.StartsWith("KELVAROQ_",StringComparison.OrdinalIgnoreCase)) env[pair.Key.ToUpperInvariant()] = EnvValue(pair.Key,pair.Value);
        groups.Add(Group("env",env,null,root,true));
        var versions = new Dictionary<string,object> { {"launcher",Product.Version}, {"engine",i.EngineRevision}, {"engine_tree",i.EngineTree}, {"cache_digest",i.CacheKey} };
        try {
            string manifests = i.EngineFolder == null ? null : Path.Combine(i.EngineFolder,"manifest");
            if (manifests != null && Directory.Exists(manifests))
                foreach (string file in Directory.GetFiles(manifests,"*.kvm").OrderBy(f => f,StringComparer.Ordinal).Take(8))
                    using (var s = File.OpenRead(file)) versions["manifest." + Path.GetFileName(file)] = Files.Hash(s).Substring(0,16);
        } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; }
        groups.Add(Group("versions",versions,null,root));
        return new Dictionary<string,object> { {"format",Format}, {"groups",groups} };
    }
}
}
