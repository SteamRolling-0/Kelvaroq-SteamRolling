// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class Presets {
    internal const string Format = "kelvaroq-preset";
    internal const int Version = 1, MostName = 40, Most = 50;
    internal static readonly HashSet<string> Left = new HashSet<string>(new[]{"format","version","updated_by","updated_at","language","console_request","recommended"});
    static readonly Dictionary<string,string[]> Machine = new Dictionary<string,string[]> {
        {"display",new[]{"monitor"}}, {"audio",new[]{"device","device_name"}} };

    internal const int MostBytes = 64 * 1024;
    static bool Num(object v,out double d) {
        d = 0;
        if (v is int) d = (int)v; else if (v is long) d = (long)v; else if (v is decimal) d = (double)(decimal)v; else if (v is double) d = (double)v; else return false;
        return !Double.IsNaN(d) && !Double.IsInfinity(d);
    }
    static Func<object,bool> Word(params string[] allowed) { return v => v is string && allowed.Contains((string)v); }
    static Func<object,bool> WordOrNull(params string[] allowed) { return v => v == null || (v is string && allowed.Contains((string)v)); }
    static Func<object,bool> IntIn(params long[] allowed) { return v => { double d; return Num(v,out d) && d == Math.Floor(d) && allowed.Contains((long)d); }; }
    static Func<object,bool> IntInOrNull(int[] allowed) { var whole = IntIn(Longs(allowed)); return v => v == null || whole(v); }
    static Func<object,bool> IntRange(long least,long most) { return v => { double d; return Num(v,out d) && d == Math.Floor(d) && d >= least && d <= most; }; }
    static Func<object,bool> NumRange(double least,double most) { return v => { double d; return Num(v,out d) && d >= least && d <= most; }; }
    static readonly Func<object,bool> BoolOrNull = v => v == null || v is bool;
    static Func<object,bool> NumRangeOrNull(double least,double most) { var number = NumRange(least,most); return v => v == null || number(v); }
    static long[] Longs(IEnumerable<int> values) { return values.Select(x => (long)x).ToArray(); }
    static readonly Dictionary<string,Func<object,bool>> Fields = new Dictionary<string,Func<object,bool>> {
        {"frame_rate_cap",IntIn(Longs(GraphicsSettings.Caps))},
        {"upscaler",Word(GraphicsSettings.Upscalers.Concat(new[]{GraphicsSettings.Auto,"native"}).ToArray())}, {"dlss_mode",Word(GraphicsSettings.DlssModes)},
        {"render_scale",IntRange(GraphicsSettings.RenderScaleLeast,100)}, {"frame_generation",Word(GraphicsSettings.FrameGenerations)},
        {"frame_generation_multiplier",IntIn(Longs(GraphicsSettings.Multipliers))}, {"frame_generator",WordOrNull(GraphicsSettings.FrameGenerators.Where(x => x != null).ToArray())},
        {"reflex",Word(GraphicsSettings.Reflexes)}, {"anti_lag",v => v is bool},
        {"ray_tracing_mode",WordOrNull("console","dxr","off")}, {"sharpen",NumRange(0,1)}, {"dlss_preset",Word(GameMenu.Presets)},
        {"sharpen_dlss",NumRangeOrNull(0,1)}, {"sharpen_fsr",NumRangeOrNull(0,1)}, {"sharpen_xess",NumRangeOrNull(0,1)},
        {"dlss_sharpener",Word(GraphicsSettings.DlssSharpeners)},
        {"texture_budget",Word(GraphicsSettings.TextureBudgets)}, {"rt_off_light",Word(GraphicsSettings.RtOffLights)},
        {"anisotropic_filtering",Word(GraphicsSettings.Anisotropies)},
        {"alias_share",Word(GraphicsSettings.AliasShares)}, {"vram_limit_mb",IntIn(Longs(GameMenu.Limits))}, {"mfg_unlocker",BoolOrNull},
        {"dlss_fg_rtx2030",BoolOrNull}, {"xefg_mfg",BoolOrNull}, {"frame_generation_auto",BoolOrNull},
        {"frame_rate_cap_frames",WordOrNull(GraphicsSettings.CapFramesWords)},
        {"vignette",BoolOrNull}, {"depth_of_field",BoolOrNull}, {"heat_haze",BoolOrNull},
        {"dark_edges",BoolOrNull}, {"aim_vignette",BoolOrNull}, {"speed_vignette",BoolOrNull},
        {"texture_detail",v => IntRange(0,2)(v) || Word(GraphicsSettings.TextureDetailWords)(v)},
        {"draw_distance",IntInOrNull(GraphicsSettings.DrawDistances)}, {"crowd_density",IntInOrNull(GraphicsSettings.Densities)}, {"traffic_density",IntInOrNull(GraphicsSettings.Densities)},
        {"process_priority",Word(GraphicsSettings.ProcessPriorities)}, {"cpu_placement",Word(GraphicsSettings.CpuPlacements)},
        {"efficient_cores",Word(GraphicsSettings.EfficientCoreUses)}, {"pipeline_workers",IntIn(Longs(GraphicsSettings.PipelineWorkerCounts))}, {"keep_awake",v => v is bool},
        {"vendor_latency",v => v is bool},
        {"frame_warp",v => v is bool}, {"frame_warp_reach",IntIn(Longs(GraphicsSettings.FrameWarpReaches))}, {"frame_warp_edges",Word(GraphicsSettings.FrameWarpEdgeFills)} };
    static readonly Dictionary<string,Func<object,bool>> DisplayFields = new Dictionary<string,Func<object,bool>> {
        {"mode",Word(GraphicsSettings.DisplayModes)}, {"width",IntRange(320,16384)}, {"height",IntRange(320,16384)},
        {"tearing",v => v is bool}, {"refresh",NumRange(1,1000)}, {"shape",Word(OutputShapes.Shapes)}, {"lines",IntRange(720,2160)}, {"wide_ui",Word(OutputShapes.WideUis)}, {"aspect",Word(GraphicsSettings.Aspects)},
        {"hdr",Word(GraphicsSettings.HdrModes)}, {"hdr_peak",IntInOrNull(GraphicsSettings.HdrPeaks)},
        {"hdr_paper_white",IntInOrNull(GraphicsSettings.HdrPaperWhites)}, {"hdr_black",IntInOrNull(GraphicsSettings.HdrBlacks)} };
    static readonly Dictionary<string,Func<object,bool>> AudioFields = new Dictionary<string,Func<object,bool>> {
        {"channels",Word(GraphicsSettings.AudioChannels)}, {"volume",IntRange(0,100)}, {"mute_unfocused",v => v is bool}, {"latency",Word(GraphicsSettings.AudioLatencies)} };
    static string Choice(object v) {
        double d;
        if (v is string) return (string)v;
        return Num(v,out d) && d == Math.Floor(d) && d >= 0 ? ((long)d).ToString(CultureInfo.InvariantCulture) : null;
    }
    internal static KeyValuePair<string,string>? Refused(Dictionary<string,object> settings) {
        if (settings == null || settings.Count == 0) return new KeyValuePair<string,string>("presetBadEmpty","");
        foreach (var pair in settings) {
            Func<object,bool> ok;
            if (pair.Key == "title_settings") {
                var picks = pair.Value as Dictionary<string,object>;
                if (picks == null || picks.Count > 128) return new KeyValuePair<string,string>("presetBadValue",pair.Key);
                foreach (var pick in picks) {
                    var s = GameMenu.Settings.FirstOrDefault(x => x.Key == pick.Key);
                    if (s == null) return new KeyValuePair<string,string>("presetBadKey","title_settings." + pick.Key);
                    string said = Choice(pick.Value);
                    if (said == null || s.Choices == null || !s.Choices.Contains(said)) return new KeyValuePair<string,string>("presetBadValue","title_settings." + pick.Key);
                }
            } else if (pair.Key == "display" || pair.Key == "audio") {
                var inner = pair.Value as Dictionary<string,object>;
                if (inner == null) return new KeyValuePair<string,string>("presetBadValue",pair.Key);
                var known = pair.Key == "display" ? DisplayFields : AudioFields;
                foreach (var field in inner) {
                    if (!known.TryGetValue(field.Key,out ok)) return new KeyValuePair<string,string>("presetBadKey",pair.Key + "." + field.Key);
                    if (!ok(field.Value)) return new KeyValuePair<string,string>("presetBadValue",pair.Key + "." + field.Key);
                }
                if (pair.Key == "display" && inner.ContainsKey("width") != inner.ContainsKey("height")) return new KeyValuePair<string,string>("presetBadValue","display.width");
            } else {
                if (!Fields.TryGetValue(pair.Key,out ok)) return new KeyValuePair<string,string>("presetBadKey",pair.Key);
                if (pair.Key == "vram_limit_mb" && VideoBudget.Wide)
                    ok = v => (v is int || v is long) && VideoBudget.Accepts(Convert.ToInt64(v));
                if (!ok(pair.Value)) return new KeyValuePair<string,string>("presetBadValue",pair.Key);
            }
        }
        return null;
    }
    internal static Dictionary<string,object> Shared(Dictionary<string,object> settings) {
        var shared = new Dictionary<string,object>();
        foreach (var pair in settings ?? new Dictionary<string,object>()) {
            object value = pair.Value;
            var inner = value as Dictionary<string,object>;
            if (inner != null && (pair.Key == "display" || pair.Key == "audio" || pair.Key == "title_settings")) {
                var kept = new Dictionary<string,object>();
                foreach (var field in inner) {
                    var one = new Dictionary<string,object> { {pair.Key,new Dictionary<string,object> { {field.Key,field.Value} }} };
                    if (Refused(one) == null) kept[field.Key] = field.Value;
                }
                if (pair.Key == "display" && kept.ContainsKey("width") != kept.ContainsKey("height")) { kept.Remove("width"); kept.Remove("height"); }
                if (kept.Count > 0) shared[pair.Key] = kept;
                continue;
            }
            if (Refused(new Dictionary<string,object> { {pair.Key,value} }) == null) shared[pair.Key] = value;
        }
        return shared;
    }
    internal static string Export(Preset p) {
        var doc = new Dictionary<string,object> { {"format",Format}, {"version",Version}, {"name",p.Name}, {"graphics_version",p.Of}, {"settings",Shared(p.Settings)} };
        return Files.Json.Serialize(doc);
    }
    internal static Preset Import(string text) {
        if (text == null || text.Length > MostBytes) throw new Problem("presetBadFormat");
        Dictionary<string,object> doc;
        try { doc = Files.Json.Deserialize<Dictionary<string,object>>(text); }
        catch (Exception e) { if (!(e is ArgumentException || e is InvalidOperationException)) throw; doc = null; }
        object format, version, name, of, settings;
        if (doc == null || doc.Keys.Any(k => k != "format" && k != "version" && k != "name" && k != "graphics_version" && k != "settings" && k != "saved_at")
            || !doc.TryGetValue("format",out format) || format as string != Format || !doc.TryGetValue("version",out version) || !(version is int) || (int)version < 1 || (int)version > Version)
            throw new Problem("presetBadFormat");
        if (!doc.TryGetValue("name",out name) || !(name is string) || Clean((string)name) == null || ((string)name).Length > MostName * 2) throw new Problem("presetBadName");
        int graphics = GraphicsSettings.Version;
        if (doc.TryGetValue("graphics_version",out of)) { if (!(of is int) || (int)of < 1) throw new Problem("presetBadFormat"); graphics = (int)of; }
        if (graphics > GraphicsSettings.Version) throw new Problem("presetNewer");
        if (!doc.TryGetValue("settings",out settings) || !(settings is Dictionary<string,object>)) throw new Problem("presetBadFormat");
        var refused = Refused((Dictionary<string,object>)settings);
        if (refused.HasValue) throw new Problem(refused.Value.Key,refused.Value.Value);
        return new Preset { Name = Clean((string)name), Of = graphics, Settings = (Dictionary<string,object>)settings };
    }
    internal sealed class Preset {
        internal string Name, File;
        internal DateTime Saved;
        internal int Of = GraphicsSettings.Version;
        internal Dictionary<string,object> Settings = new Dictionary<string,object>();
        internal bool Merge;
    }
    internal static string Folder(string home) { return Path.Combine(home,"presets"); }
    internal static string Clean(string name) {
        var kept = new string((name ?? "").Where(c => !Char.IsControl(c)).ToArray()).Trim();
        if (kept.Length > MostName) kept = kept.Substring(0,MostName).TrimEnd();
        return kept.Length == 0 ? null : kept;
    }
    internal static List<Preset> List(string home) { return List(home,System.IO.File.ReadAllText); }
    internal static List<Preset> List(string home,Func<string,string> read) {
        var found = new List<Preset>();
        string folder = Folder(home);
        if (!Directory.Exists(folder)) return found;
        foreach (string file in Directory.GetFiles(folder,"*.json")) {
            try {
                string text = read(file);
                if (text == null) continue;
                var doc = Files.Json.Deserialize<Dictionary<string,object>>(text);
                object format, name, settings, of, saved;
                if (doc == null || !doc.TryGetValue("format",out format) || format as string != Format) continue;
                if (!doc.TryGetValue("name",out name) || Clean(name as string) == null || !doc.TryGetValue("settings",out settings) || !(settings is Dictionary<string,object>)) continue;
                var p = new Preset { Name = Clean((string)name), File = file, Settings = (Dictionary<string,object>)settings };
                if (doc.TryGetValue("graphics_version",out of) && of is int) p.Of = (int)of;
                DateTime when;
                if (doc.TryGetValue("saved_at",out saved) && DateTime.TryParse(saved as string,CultureInfo.InvariantCulture,DateTimeStyles.AdjustToUniversal | DateTimeStyles.AssumeUniversal,out when)) p.Saved = when;
                found.Add(p);
            } catch (Exception e) { if (!(e is ArgumentException || e is InvalidOperationException || Diagnostics.Unavailable(e))) throw; }
        }
        return found.OrderBy(p => p.Name,StringComparer.CurrentCultureIgnoreCase).ToList();
    }
    internal static Preset Find(IEnumerable<Preset> list,string name) { return list.FirstOrDefault(p => String.Equals(p.Name,name,StringComparison.CurrentCultureIgnoreCase)); }
    internal static Dictionary<string,object> Kept(Dictionary<string,object> graphics) {
        var kept = new Dictionary<string,object>();
        foreach (var pair in graphics ?? new Dictionary<string,object>()) if (!Left.Contains(pair.Key)) kept[pair.Key] = pair.Value;
        return kept;
    }
    internal static Preset Save(string home,string name,Dictionary<string,object> graphics,DateTime now) {
        name = Clean(name);
        if (name == null) throw new ArgumentException("name");
        var list = List(home);
        var same = Find(list,name);
        if (same == null && list.Count >= Most) throw new Problem("presetsFull",Most.ToString(CultureInfo.InvariantCulture));
        string folder = Folder(home);
        Directory.CreateDirectory(folder);
        string file = same != null ? same.File : null;
        if (file == null) {
            var stem = new string(name.Select(c => Char.IsLetterOrDigit(c) || c == ' ' || c == '-' || c == '_' ? c : '_').ToArray()).Trim();
            if (stem.Length == 0) stem = "preset";
            file = Path.Combine(folder,stem + ".json");
            for (int n = 2; System.IO.File.Exists(file); n++) file = Path.Combine(folder,stem + " " + n.ToString(CultureInfo.InvariantCulture) + ".json");
        }
        var p = new Preset { Name = name, File = file, Saved = now, Settings = Kept(graphics) };
        var doc = new Dictionary<string,object> { {"format",Format}, {"version",Version}, {"name",name}, {"graphics_version",p.Of},
            {"saved_at",now.ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture)}, {"settings",p.Settings} };
        Files.WriteAtomic(file,Files.Json.Serialize(doc));
        return p;
    }
    internal static Dictionary<string,object> Applied(Dictionary<string,object> current,Preset p,DateTime now) {
        if (p.Merge) return Merged(current,p,now);
        var next = new Dictionary<string,object>();
        foreach (var pair in current ?? new Dictionary<string,object>()) if (Left.Contains(pair.Key)) next[pair.Key] = pair.Value;
        foreach (var pair in p.Settings) if (!Left.Contains(pair.Key)) next[pair.Key] = pair.Value;
        foreach (var machine in Machine) {
            object had; var mine = current != null && current.TryGetValue(machine.Key,out had) ? had as Dictionary<string,object> : null;
            if (mine == null) continue;
            object got; var theirs = next.TryGetValue(machine.Key,out got) ? got as Dictionary<string,object> : null;
            var merged = theirs != null ? new Dictionary<string,object>(theirs) : new Dictionary<string,object>();
            foreach (string field in machine.Value) { object v; if (mine.TryGetValue(field,out v) && !merged.ContainsKey(field)) merged[field] = v; }
            if (merged.Count > 0) next[machine.Key] = merged;
        }
        next["format"] = GraphicsSettings.Format;
        if (!next.ContainsKey("version")) next["version"] = GraphicsSettings.Version;
        next["updated_by"] = "launcher"; next["updated_at"] = now.ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture);
        return next;
    }
    static Dictionary<string,object> Merged(Dictionary<string,object> current,Preset p,DateTime now) {
        var next = (Dictionary<string,object>)Overlay(current,new Dictionary<string,object>());
        foreach (var pair in p.Settings) if (!Left.Contains(pair.Key)) next[pair.Key] = Overlay(next.ContainsKey(pair.Key) ? next[pair.Key] : null,pair.Value);
        next["format"] = GraphicsSettings.Format;
        if (!next.ContainsKey("version")) next["version"] = GraphicsSettings.Version;
        next["updated_by"] = "launcher"; next["updated_at"] = now.ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture);
        return next;
    }
    static object Overlay(object under,object over) {
        var top = over as Dictionary<string,object>;
        if (top == null) return over;
        var lower = under as Dictionary<string,object>;
        var merged = lower != null ? new Dictionary<string,object>(lower) : new Dictionary<string,object>();
        foreach (var pair in top) { object had; merged[pair.Key] = Overlay(merged.TryGetValue(pair.Key,out had) ? had : null,pair.Value); }
        return merged;
    }
    internal static Dictionary<string,object> Planned(string readFrom,Preset p,DateTime now) { return Applied(Current(readFrom,p),p,now); }
    internal static void Store(string home,Dictionary<string,object> settings) {
        using (SettingsWriteLock.Hold(GraphicsSettings.FileName)) Write(GraphicsSettings.PathIn(home),settings);
    }
    internal static void Load(string home,Preset p,DateTime now) {
        string path = GraphicsSettings.PathIn(home);
        using (SettingsWriteLock.Hold(GraphicsSettings.FileName)) Write(path,Applied(Current(path,p),p,now));
    }
    internal static string WriteCopy(string gameFile,string folder,Preset p,DateTime now) {
        var applied = Applied(Current(gameFile,p),p,now);
        System.IO.Directory.CreateDirectory(folder);
        string path = GraphicsSettings.PathIn(folder);
        Write(path,applied);
        string notices = Path.Combine(Path.GetDirectoryName(gameFile),"notices-shown.json");
        if (System.IO.File.Exists(notices)) System.IO.File.Copy(notices,Path.Combine(folder,"notices-shown.json"),true);
        return path;
    }
    static Dictionary<string,object> Current(string path,Preset p) {
        if (p.Of > GraphicsSettings.Version) throw new Problem("presetNewer");
        var current = GraphicsSettings.LoadFile(path);
        if (current.ReadOnly) throw new Problem("graphicsNewer");
        return current.Exists ? Files.Json.Deserialize<Dictionary<string,object>>(System.IO.File.ReadAllText(path)) : null;
    }
    static void Write(string path,Dictionary<string,object> settings) {
        try { Files.WriteAtomic(path,Files.Json.Serialize(settings)); }
        catch (Exception e) {
            if (e is IOException || e is UnauthorizedAccessException || e is System.Security.SecurityException) throw new Problem("graphicsUnwritable",path,Files.Reason(e));
            throw;
        }
    }
    internal static void Delete(Preset p) { if (p != null && p.File != null && System.IO.File.Exists(p.File)) System.IO.File.Delete(p.File); }
}
}
