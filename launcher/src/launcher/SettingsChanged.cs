// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Kelvaroq {
internal static class SettingsChanged {
    internal const string Other = "other";
    internal const string GroupId = "settings_changed";
    const string Title = "title_settings.";

    internal sealed class Setting {
        internal string Name, Kind;
        internal string[] Words;
        internal int[] Ints;
        internal double Least, Most;
        internal object Absent;
        internal bool? Folds;
        internal bool Loose;
    }
    static Setting W(string name,object absent,params string[] words) { return new Setting { Name = name, Kind = "word", Words = words, Absent = absent }; }
    static Setting Loose(Setting s) { s.Loose = true; return s; }
    static Setting I(string name,object absent,params int[] ints) { return new Setting { Name = name, Kind = "int", Ints = ints, Absent = absent }; }
    static Setting R(string name,object absent,int least,int most) { return new Setting { Name = name, Kind = "int", Least = least, Most = most, Absent = absent }; }
    static Setting N(string name,object absent,double least,double most) { return new Setting { Name = name, Kind = "number", Least = least, Most = most, Absent = absent }; }
    static Setting B(string name,object absent,bool? folds) { return new Setting { Name = name, Kind = "bool", Absent = absent, Folds = folds }; }

    internal static readonly string[] LodWords = {"off","auto","auto-soft"};
    internal const double LodLeast = -4, LodMost = 4;
    internal static readonly string[] EngineKeys = {"upscaler","upscaler_mode","render_scale","upscaler_sharpening","frame_generation","frame_generator","reflex","texture_detail","draw_distance","crowd_density","traffic_density"};
    internal static readonly string[] Left = Presets.Left.Concat(new[]{"frame_generation_multiplier","frame_generation_unlock","quality","adapter",
        "display.monitor","audio.device","audio.device_name"}).ToArray();

    internal static readonly Setting[] List = new[]{
        I("frame_rate_cap",0,GraphicsSettings.Caps),
        W("upscaler","off",GraphicsSettings.Upscalers.Concat(new[]{GraphicsSettings.Auto}).ToArray()),
        W("dlss_mode","quality",GraphicsSettings.DlssModes),
        R("render_scale",null,GraphicsSettings.RenderScaleLeast,100),
        W("frame_generation","off",GraphicsSettings.FrameGenerations),
        W("frame_generator",null,GraphicsSettings.FrameGenerators.Where(g => g != null).ToArray()),
        W("reflex","off",GraphicsSettings.Reflexes),
        B("anti_lag",null,true),
        Loose(W("ray_tracing_mode",null,"console","dxr","off")),
        N("sharpen",0.0,0,1),
        N("sharpen_dlss",null,0,1), N("sharpen_fsr",null,0,1), N("sharpen_xess",null,0,1),
        new Setting { Name = "lod_bias", Kind = "lod", Words = LodWords, Least = LodLeast, Most = LodMost, Absent = "off" },
        W("dlss_preset","default",GameMenu.Presets),
        Loose(W("alias_share","auto",GraphicsSettings.AliasShares)),
        Loose(W("texture_budget","game",GraphicsSettings.TextureBudgets)),
        I("vram_limit_mb",0,GameMenu.Limits),
        R("texture_detail",0,0,2),
        I("draw_distance",100,GraphicsSettings.DrawDistances), I("crowd_density",100,GraphicsSettings.Densities), I("traffic_density",100,GraphicsSettings.Densities),
        B(MfgUnlocker.Field,null,true),
        B(DlssFgRtx2030.Field,null,true),
        B(XefgMfg.Field,null,true),
        W("skip_intro","off",GraphicsSettings.SkipIntros),
    }.Concat(GraphicsSettings.PassFields.Select(f => W(f,"console",f == "shadows" ? new[]{"console","reduced","off"} : new[]{"console","off"})))
     .Concat(new[]{
        W("display.mode","borderless",GraphicsSettings.DisplayModes),
        R("display.width",null,320,16384), R("display.height",null,320,16384), N("display.refresh",null,1,1000),
        B("display.tearing",true,true), W("display.aspect","wide",GraphicsSettings.Aspects), W("display.shape","16:9",OutputShapes.Shapes), R("display.lines",null,720,2160), W("display.wide_ui","edges",OutputShapes.WideUis),
        W("display.hdr","off",GraphicsSettings.HdrModes), I("display.hdr_peak",0,GraphicsSettings.HdrPeaks),
        I("display.hdr_paper_white",200,GraphicsSettings.HdrPaperWhites), I("display.hdr_black",0,GraphicsSettings.HdrBlacks),
        R("audio.volume",100,0,100), B("audio.mute_unfocused",false,false),
        W("audio.channels","auto",GraphicsSettings.AudioChannels), W("audio.latency","auto",GraphicsSettings.AudioLatencies),
     })
     .Concat(GameMenu.Settings.Where(s => !EngineKeys.Contains(s.Key)).Select(s => W(Title + s.Key,null,s.Choices)))
     .ToArray();
    internal static readonly string[] Names = List.Select(s => s.Name).ToArray();
    internal static Setting Find(string name) { return List.FirstOrDefault(s => s.Name == name); }

    static double? Number(object v) {
        double d;
        if (v == null || v is bool) return null;
        if (v is string) return Double.TryParse((string)v,NumberStyles.Float,CultureInfo.InvariantCulture,out d) && !Double.IsNaN(d) && !Double.IsInfinity(d) ? (double?)d : null;
        try { d = Convert.ToDouble(v,CultureInfo.InvariantCulture); } catch (Exception e) { if (e is InvalidCastException || e is FormatException || e is OverflowException) return null; throw; }
        return Double.IsNaN(d) || Double.IsInfinity(d) ? null : (double?)d;
    }
    static string Word(object v) {
        if (v is string) return (string)v;
        double? n = v is bool ? null : Number(v);
        return n.HasValue && n.Value == Math.Floor(n.Value) && n.Value >= 0 && n.Value < 1e9 ? ((long)n.Value).ToString(CultureInfo.InvariantCulture) : null;
    }
    internal static object Read(Setting s,object raw) {
        if (raw == null) return s.Absent;
        switch (s.Kind) {
            case "word": {
                string w = Word(raw);
                if (w != null && s.Loose) w = w.Trim().ToLowerInvariant();
                return w != null && s.Words.Contains(w) ? w : Other;
            }
            case "bool":
                if (!(raw is bool)) return Other;
                return s.Folds.HasValue && (bool)raw == s.Folds.Value ? s.Absent : raw;
            case "lod": {
                var w = raw as string;
                if (w != null && s.Words.Contains(w.Trim())) return w.Trim();
                double? n = Number(raw);
                return n.HasValue && n.Value >= s.Least && n.Value <= s.Most ? (object)Math.Round(n.Value,2) : Other;
            }
            case "number": {
                double? n = Number(raw);
                return n.HasValue && n.Value >= s.Least && n.Value <= s.Most ? (object)Math.Round(n.Value,2) : Other;
            }
            default: {
                double? n = Number(raw);
                if (!n.HasValue || n.Value != Math.Floor(n.Value) || Math.Abs(n.Value) > 1e9) return Other;
                int i = (int)n.Value;
                return (s.Ints != null ? s.Ints.Contains(i) : i >= s.Least && i <= s.Most) ? (object)i : Other;
            }
        }
    }
    static object RawOf(GraphicsSettings g,string name) {
        switch (name) {
            case "frame_rate_cap": return g.Cap;
            case "upscaler": return g.Upscaler;
            case "dlss_mode": return g.DlssMode;
            case "render_scale": return g.RenderScale.HasValue ? (object)g.RenderScale.Value : null;
            case "frame_generation": return g.FrameGeneration;
            case "reflex": return g.Reflex;
            case "ray_tracing_mode": return g.RayTracingMode;
            case "skip_intro": return g.SkipIntro;
            case "texture_detail": return g.TextureDetail;
            case "draw_distance": return g.DrawDistance;
            case "crowd_density": return g.CrowdDensity;
            case "traffic_density": return g.TrafficDensity;
        }
        string pass;
        if (g.Passes.TryGetValue(name,out pass)) return pass;
        if (name.StartsWith("display.",StringComparison.Ordinal)) return g.DisplayValue(name.Substring(8));
        if (name.StartsWith("audio.",StringComparison.Ordinal)) return g.AudioValue(name.Substring(6));
        if (name.StartsWith(Title,StringComparison.Ordinal)) { object v; return g.TitleSettings.TryGetValue(name.Substring(Title.Length),out v) ? v : null; }
        return g.Field(name);
    }
    internal static object ValueOf(GraphicsSettings g,string name) { var s = Find(name); return s == null ? null : Read(s,RawOf(g,name)); }
    static bool Same(object a,object b) { return a == null ? b == null : a.Equals(b); }

    internal static GraphicsSettings Baseline(GraphicsSettings g) {
        var d = GraphicsSettings.Defaults();
        var rec = g == null ? null : g.Field("recommended") as Dictionary<string,object>;
        if (rec == null) return d;
        object v; double? n;
        if (rec.TryGetValue("upscaler",out v) && v is string && (GraphicsSettings.Upscalers.Contains((string)v) || (string)v == GraphicsSettings.Auto)) d.Upscaler = (string)v;
        if (rec.TryGetValue("dlss_mode",out v) && v is string && GraphicsSettings.DlssModes.Contains((string)v)) d.DlssMode = (string)v;
        if (rec.TryGetValue("reflex",out v) && v is string && GraphicsSettings.Reflexes.Contains((string)v)) d.Reflex = (string)v;
        if (rec.TryGetValue("frame_generation",out v) && v is string && GraphicsSettings.FrameGenerations.Contains((string)v)) d.FrameGeneration = (string)v;
        if (rec.TryGetValue("texture_detail",out v) && (n = Number(v)).HasValue && GraphicsSettings.TextureDetails.Contains((int)n.Value) && n.Value == Math.Floor(n.Value)) d.TextureDetail = (int)n.Value;
        if (rec.TryGetValue("frame_rate_cap",out v) && (n = Number(v)).HasValue && GraphicsSettings.Caps.Contains((int)n.Value) && n.Value == Math.Floor(n.Value)) d.Cap = (int)n.Value;
        if (rec.TryGetValue("ray_tracing_mode",out v) && (v == null || v is string && GraphicsSettings.RayTracingModes.Contains((string)v))) d.RayTracingMode = (string)v;
        var title = rec.Get("title_settings") as Dictionary<string,object>;
        if (title != null) {
            if (title.TryGetValue("frame_rate",out v) && v is string && GraphicsSettings.FrameRates.Contains((string)v)) d.TitleFrameRate = (string)v;
            if (title.TryGetValue("resolution",out v) && v is string && GraphicsSettings.Resolutions.Contains((string)v)) d.Resolution = (string)v;
        }
        return d;
    }

    internal sealed class Change { internal string Name; internal object Value, Default; }
    internal static List<Change> Of(GraphicsSettings g,ICollection<string> held = null) {
        var found = new List<Change>();
        if (g == null) return found;
        var d = Baseline(g);
        bool titleClock = Same(ValueOf(g,"frame_rate_cap"),30);
        object generation = ValueOf(g,"frame_generation");
        bool generating = generation is string && (string)generation != "off";
        foreach (var s in List) {
            if (held != null && held.Contains(s.Name)) continue;
            object now = Read(s,RawOf(g,s.Name)), was = Read(s,RawOf(d,s.Name));
            if (s.Name == "reflex" && generating) { now = ReflexUnderGeneration(now); was = ReflexUnderGeneration(was); }
            if (Same(now,was)) continue;
            if (s.Name == Title + "frame_rate" && !titleClock) continue;
            found.Add(new Change { Name = s.Name, Value = now, Default = was });
        }
        return found;
    }
    internal static int Count(GraphicsSettings g,ICollection<string> held = null) { return Of(g,held).Count; }
    static object ReflexUnderGeneration(object reflex) { return reflex as string == "off" ? "on" : reflex; }
    internal static string[] HeldFor(GameEntry game,GraphicsSettings g) {
        if (game == null || g == null) return new string[0];
        var held = new List<string>();
        if (MfgUnlocker.Shown(game,g) != null) held.Add(MfgUnlocker.Field);
        if (DlssFgRtx2030.Shown(game,g) != null) held.Add(DlssFgRtx2030.Field);
        return held.ToArray();
    }

    internal static void Reset(GraphicsSettings g,ICollection<string> held = null) {
        var d = Baseline(g);
        for (int pass = 0; pass < 2; pass++)
            foreach (var c in Of(g,held)) Put(g,d,c.Name);
        foreach (string field in new[]{"display","audio"}) {
            var left = g.Field(field) as Dictionary<string,object>;
            if (left != null && left.Count == 0) g.SetField(field,null);
        }
    }
    static void Put(GraphicsSettings g,GraphicsSettings d,string name) {
        switch (name) {
            case "frame_rate_cap": g.Cap = d.Cap; return;
            case "upscaler": g.Upscaler = d.Upscaler; return;
            case "dlss_mode": g.DlssMode = d.DlssMode; return;
            case "render_scale": g.RenderScale = d.RenderScale; return;
            case "frame_generation": g.FrameGeneration = d.FrameGeneration; return;
            case "reflex": g.Reflex = d.Reflex; return;
            case "ray_tracing_mode": g.RayTracingMode = d.RayTracingMode; return;
            case "skip_intro": g.SkipIntro = d.SkipIntro; return;
            case "texture_detail": g.TextureDetail = d.TextureDetail; return;
            case "draw_distance": g.DrawDistance = d.DrawDistance; return;
            case "crowd_density": g.CrowdDensity = d.CrowdDensity; return;
            case "traffic_density": g.TrafficDensity = d.TrafficDensity; return;
        }
        if (g.Passes.ContainsKey(name)) { g.Passes[name] = d.Passes[name]; return; }
        if (name.StartsWith("display.",StringComparison.Ordinal)) { g.SetDisplay(name.Substring(8),d.DisplayValue(name.Substring(8))); return; }
        if (name.StartsWith("audio.",StringComparison.Ordinal)) { g.SetAudio(name.Substring(6),d.AudioValue(name.Substring(6))); return; }
        if (name.StartsWith(Title,StringComparison.Ordinal)) {
            string key = name.Substring(Title.Length); object v;
            if (d.TitleSettings.TryGetValue(key,out v)) g.TitleSettings[key] = v; else g.TitleSettings.Remove(key);
            return;
        }
        g.SetField(name,d.Field(name));
    }

    internal static Dictionary<string,object> Group(GraphicsSettings g) {
        var values = new Dictionary<string,object>(); var defaults = new Dictionary<string,object>();
        foreach (var c in Of(g)) { values[c.Name] = c.Value; defaults[c.Name] = c.Default; }
        return PlayerSettings.Group(GroupId,values,defaults,null);
    }

    internal static long CardBudgetMb(Gpu gpu) {
        if (gpu == null) return 0;
        if (gpu.budget.HasValue && gpu.budget.Value > 0) return gpu.budget.Value >> 20;
        return gpu.vram > 0 ? gpu.vram >> 20 : 0;
    }
    internal static long VramLimitOver(GraphicsSettings g,Gpu gpu) {
        object limit = VideoBudget.Wide ? g.VramLimit : ValueOf(g,"vram_limit_mb");
        if (!(limit is int) || (int)limit <= 0) return 0;
        long budget = CardBudgetMb(gpu);
        return budget > 0 && (int)limit > budget ? budget : 0;
    }
    internal static bool AliasOffWarned(GraphicsSettings g,long? ram) {
        return ram.HasValue && Requirements.CommitNow(ram.Value) && Same(ValueOf(g,"alias_share"),"off");
    }
}
}
