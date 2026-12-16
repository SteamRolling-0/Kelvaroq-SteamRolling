// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal sealed class BenchConfig {
    internal bool Current;
    internal string Upscaler = "dlss", Mode = "quality";
    internal int? Scale;
    internal string FrameGeneration = "off", Generator;
    internal string RayTracing;
    internal string Resolution;

    internal static BenchConfig Of(GraphicsSettings g,bool current = false) {
        object scale = g.Field("render_scale");
        double s;
        return new BenchConfig { Current = current, Upscaler = g.Upscaler == "dlss" || g.Upscaler == "fsr" ? g.Upscaler : "off", Mode = g.DlssMode,
            Scale = scale != null && Double.TryParse(Convert.ToString(scale,CultureInfo.InvariantCulture),NumberStyles.Float,CultureInfo.InvariantCulture,out s) && s >= GraphicsSettings.RenderScaleLeast && s <= 100 ? (int?)(int)s : null,
            FrameGeneration = g.FrameGeneration, Generator = g.FrameGenerator, RayTracing = g.RayTracingMode, Resolution = g.Resolution };
    }
    internal BenchConfig Copy(bool current = false) {
        return new BenchConfig { Current = current, Upscaler = Upscaler, Mode = Mode, Scale = Scale, FrameGeneration = FrameGeneration, Generator = Generator,
            RayTracing = RayTracing, Resolution = Resolution };
    }
    internal void ApplyTo(GraphicsSettings g) {
        if (Current) return;
        g.Upscaler = Upscaler;
        g.DlssMode = Mode;
        if (Mode == "custom" && Scale.HasValue) g.SetField("render_scale",Scale.Value);
        g.FrameGeneration = FrameGeneration;
        g.FrameGenerator = FrameGeneration == "off" ? null : Generator;
        g.RayTracingMode = RayTracing;
        g.Resolution = Resolution;
    }
    internal string Key {
        get {
            return String.Join("|",new[]{ Upscaler, Upscaler == "off" ? "" : Mode, Mode == "custom" && Scale.HasValue ? Scale.Value.ToString(CultureInfo.InvariantCulture) : "",
                FrameGeneration, FrameGeneration == "off" ? "" : Generator ?? "", RayTracing == "off" ? "off" : "on", Resolution ?? "" });
        }
    }
    internal Dictionary<string,object> ToJson() {
        return new Dictionary<string,object> { {"current",Current}, {"upscaler",Upscaler}, {"dlss_mode",Mode}, {"render_scale",Scale},
            {"frame_generation",FrameGeneration}, {"frame_generator",Generator}, {"ray_tracing_mode",RayTracing}, {"resolution",Resolution} };
    }
    internal static BenchConfig FromJson(Dictionary<string,object> d) {
        if (d == null) return null;
        Func<string,string[],string> pick = (key,allowed) => { var v = d.Get(key) as string; return v != null && allowed.Contains(v) ? v : null; };
        var c = new BenchConfig { Current = d.Get("current") is bool && (bool)d["current"] };
        c.Upscaler = pick("upscaler",new[]{"off","dlss","fsr"}) ?? "off";
        c.Mode = pick("dlss_mode",BenchConfigs.Modes) ?? "quality";
        c.Scale = d.Get("render_scale") is int && (int)d["render_scale"] >= GraphicsSettings.RenderScaleLeast && (int)d["render_scale"] <= 100 ? (int?)(int)d["render_scale"] : null;
        c.FrameGeneration = pick("frame_generation",GraphicsSettings.FrameGenerations) ?? "off";
        c.Generator = pick("frame_generator",FrameGen.Generators);
        c.RayTracing = pick("ray_tracing_mode",new[]{"console","dxr","off"});
        c.Resolution = pick("resolution",GraphicsSettings.Resolutions.Where(r => r != null).ToArray());
        return c;
    }
}

internal static class BenchStandard {
    internal static readonly string[] Modes = {"gpu","cpu"};
    internal const string Console = "series-x";
    internal static bool Valid(string mode) { return mode == "gpu" || mode == "cpu"; }
    internal static bool Dxr(Gpu gpu) { return gpu != null && gpu.dxr.HasValue && gpu.dxr.Value >= 10 && !gpu.DxrEmulated; }
    internal static string CpuUpscaler(Gpu gpu,bool fsr) { return gpu != null && gpu.Rtx ? "dlss" : fsr ? "fsr" : "off"; }
    internal static bool Shape169() { return (Environment.GetEnvironmentVariable("KELVAROQ_BENCH_16_9") ?? "").Trim() != "0"; }
    internal static void ApplyTo(GraphicsSettings g,string mode,Gpu gpu,bool fsr) {
        if (!Valid(mode)) throw new ArgumentException(mode);
        g.ConsoleImage();
        g.ConsoleRequest = null;
        g.Reflex = "off";
        g.FrameGeneration = "off"; g.FrameGenerator = null;
        g.SetField("vram_limit_mb",null);
        g.SetField("render_scale",null);
        if (OutputShapes.ChosenSize) OutputShapes.SetSize(g,null);
        if (mode == "gpu") {
            g.Resolution = "3840x2160"; g.Upscaler = "off"; g.DlssMode = "quality";
            g.RayTracingMode = Dxr(gpu) ? "dxr" : "off";
        } else {
            g.Resolution = "1280x720"; g.Upscaler = CpuUpscaler(gpu,fsr); g.DlssMode = "performance";
            g.RayTracingMode = "off";
        }
        if (Shape169()) {
            g.SetDisplay("shape","16:9");
            g.SetDisplay("aspect","wide");
            g.SetDisplay("lines",null);
            g.SetDisplay("wide_ui",null);
            if (g.Upscaler == "off") g.SetTitleChoice("scaling_mode","1/1");
        } else {
            g.SetDisplay("shape",null);
            g.SetDisplay("aspect",null);
        }
        g.MenuFrameRate = "0";
    }
    internal static string WriteGraphics(string playerFile,string folder,string mode,Gpu gpu,bool fsr) {
        Directory.CreateDirectory(folder);
        var g = GraphicsSettings.LoadFile(playerFile);
        if (!g.Exists) g = GraphicsSettings.Defaults();
        if (g.ReadOnly) throw new Problem("graphicsNewer");
        ApplyTo(g,mode,gpu,fsr);
        g.Save(folder,"launcher");
        string notices = Path.Combine(Path.GetDirectoryName(playerFile),"notices-shown.json");
        if (File.Exists(notices)) File.Copy(notices,Path.Combine(folder,"notices-shown.json"),true);
        return GraphicsSettings.PathIn(folder);
    }
}

internal static class BenchConfigs {
    internal const string FileName = "compare.json", Format = "kelvaroq-virage-compare";
    internal const int Least = 2, Most = 4;
    internal static readonly string[] Modes = {"dlaa","quality","balanced","performance","ultra_performance","custom"};
    internal static readonly int[] ShortZones = {1,2};
    internal static int[] AllZones { get { return Enumerable.Range(1,Benchmark.ZoneCount(Benchmark.Current)).ToArray(); } }
    internal const double Same = 2.0;

    internal static string ConfigFolder(string session,int k) { return Path.Combine(session,"config-" + k.ToString(CultureInfo.InvariantCulture)); }
    internal static bool IsSession(string folder) { return File.Exists(Path.Combine(folder,FileName)); }
    internal static string SessionOf(string folder,out int k) {
        k = 0;
        if (String.IsNullOrEmpty(folder)) return null;
        string name = Path.GetFileName(folder.TrimEnd('\\','/'));
        if (name == null || name.Length != 8 || !name.StartsWith("config-",StringComparison.Ordinal) || name[7] < '1' || name[7] > (char)('0' + Most)) return null;
        string session = Path.GetDirectoryName(folder.TrimEnd('\\','/'));
        if (session == null || !IsSession(session)) return null;
        k = name[7] - '0';
        return session;
    }
    internal static List<BenchPass> Plan(IEnumerable<int> zones) {
        int count = Benchmark.ZoneCount(Benchmark.Current);
        return zones.Where(z => z >= 1 && z <= count).Distinct().OrderBy(z => z).Select(z => new BenchPass { Zone = z, Round = 1 }).ToList();
    }
    internal static List<KeyValuePair<int,BenchConfig>> Revalidate(IList<BenchConfig> configs,Func<string,string,string> locked) {
        var changed = new List<KeyValuePair<int,BenchConfig>>();
        if (configs == null || locked == null) return changed;
        for (int i = 0; i < configs.Count; i++) {
            var c = configs[i];
            if (c.Current || c.FrameGeneration == "off") continue;
            string generator = c.Generator ?? "dlss";
            if (locked(c.FrameGeneration,generator) == null) continue;
            changed.Add(new KeyValuePair<int,BenchConfig>(i,c.Copy()));
            if (c.FrameGeneration != "2x" && locked("2x",generator) == null) c.FrameGeneration = "2x";
            else { c.FrameGeneration = "off"; c.Generator = null; }
        }
        return changed;
    }
    internal static double Estimate(int configs,IEnumerable<int> zones,Benchmark.Timing t) { return Math.Max(1,configs) * Benchmark.Estimate(Plan(zones),t); }

    internal sealed class Session {
        internal string Folder;
        internal readonly List<BenchConfig> Configs = new List<BenchConfig>();
        internal int[] Zones = ShortZones;
        internal DateTime Started;
        internal string Ended;
        internal int Begun;
    }
    internal static void Save(Session s) {
        var doc = new Dictionary<string,object> { {"format",Format}, {"version",1}, {"launcher",Product.Version},
            {"started_utc",s.Started.ToUniversalTime().ToString("o",CultureInfo.InvariantCulture)}, {"zones",s.Zones.ToList()}, {"begun",s.Begun}, {"ended",s.Ended},
            {"configs",s.Configs.Select(c => (object)c.ToJson()).ToList()} };
        Files.WriteAtomic(Path.Combine(s.Folder,FileName),Files.Json.Serialize(doc));
    }
    internal static Session Read(string folder) {
        var doc = Benchmark.ReadJson(Path.Combine(folder,FileName));
        if (doc == null || doc.Get("format") as string != Format) return null;
        var s = new Session { Folder = folder, Ended = doc.Get("ended") as string, Begun = doc.Get("begun") is int ? (int)doc["begun"] : 0 };
        var configs = doc.Get("configs") as ArrayList;
        if (configs != null) foreach (var c in configs.Cast<object>().Take(Most)) { var one = BenchConfig.FromJson(c as Dictionary<string,object>); if (one != null) s.Configs.Add(one); }
        var zones = doc.Get("zones") as ArrayList;
        if (zones != null) { var z = zones.Cast<object>().OfType<int>().Where(n => n >= 1 && n <= Benchmark.MostZones).Distinct().OrderBy(n => n).ToArray(); if (z.Length > 0) s.Zones = z; }
        DateTime at;
        if (doc.Get("started_utc") is string && DateTime.TryParse((string)doc["started_utc"],CultureInfo.InvariantCulture,DateTimeStyles.AdjustToUniversal | DateTimeStyles.AssumeUniversal,out at)) s.Started = at;
        return s.Configs.Count >= Least ? s : null;
    }
    internal static Dictionary<string,object> Block(Session s,int k) {
        return new Dictionary<string,object> { {"id",Path.GetFileName(s.Folder.TrimEnd('\\','/'))}, {"config",k}, {"configs",s.Configs.Count} };
    }

    internal sealed class Row {
        internal int Config;
        internal BenchConfig Settings;
        internal Benchmark.Result Result;
        internal double? Change;
        internal bool Best, Even;
        internal bool Complete { get { return Result != null && Result.Status == "complete" && Result.Overall != null; } }
    }
    internal static List<Row> Table(Session s,IList<Benchmark.Result> results) {
        var rows = new List<Row>();
        for (int k = 1; k <= s.Configs.Count; k++)
            rows.Add(new Row { Config = k, Settings = s.Configs[k - 1], Result = k - 1 < results.Count ? results[k - 1] : null });
        var done = rows.Where(r => r.Complete).ToList();
        if (done.Count == 0) return rows;
        double best = done.Max(r => r.Result.Overall.Fps);
        var first = rows[0].Complete ? rows[0].Result.Overall.Fps : (double?)null;
        foreach (var r in done) {
            r.Best = done.Count > 1 && r.Result.Overall.Fps >= best - 1e-9;
            if (first.HasValue && first.Value > 0 && r.Config > 1) {
                r.Change = (r.Result.Overall.Fps - first.Value) / first.Value * 100;
                r.Even = Math.Abs(r.Change.Value) < Same;
            }
        }
        return rows;
    }
    internal static string ScreenSize(IList<Display> displays) {
        var d = displays == null ? null : displays.FirstOrDefault(x => x.Primary) ?? displays.FirstOrDefault();
        if (d == null || d.Width <= 0 || d.Height <= 0) return null;
        foreach (var size in GraphicsSettings.Resolutions.Where(r => r != null)) {
            var p = size.Split('x');
            if (Int32.Parse(p[0],CultureInfo.InvariantCulture) <= d.Width && Int32.Parse(p[1],CultureInfo.InvariantCulture) <= d.Height) return size;
        }
        return null;
    }
    internal static List<string> Sizes(string screen) {
        var list = new List<string>();
        if (screen != null) list.Add(screen);
        list.AddRange(GraphicsSettings.Resolutions.Where(r => r != null && r != screen));
        list.Add(null);
        return list;
    }
    internal static string WriteGraphics(string playerFile,string folder,BenchConfig c) { return WriteGraphics(playerFile,folder,c.ApplyTo); }
    internal static string WriteGraphics(string playerFile,string folder,Action<GraphicsSettings> change) {
        Directory.CreateDirectory(folder);
        var g = GraphicsSettings.LoadFile(playerFile);
        if (!g.Exists) g = GraphicsSettings.Defaults();
        if (g.ReadOnly) throw new Problem("graphicsNewer");
        if (change != null) change(g);
        if ((g.FrameGeneration ?? "off") != "off" && (g.Reflex ?? "off") == "off") g.Reflex = "on";
        g.Save(folder,"launcher");
        string notices = Path.Combine(Path.GetDirectoryName(playerFile),"notices-shown.json");
        if (File.Exists(notices)) File.Copy(notices,Path.Combine(folder,"notices-shown.json"),true);
        return GraphicsSettings.PathIn(folder);
    }
    internal static void KeepEngineFiles(string folder,string playerHome) {
        foreach (var name in new[]{ "capabilities.json", "notices-shown.json" }) {
            string from = Path.Combine(folder,name), to = Path.Combine(playerHome,name);
            try {
                if (File.Exists(from) && (!File.Exists(to) || File.GetLastWriteTimeUtc(from) > File.GetLastWriteTimeUtc(to))) File.Copy(from,to,true);
            } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        }
    }
}
}
