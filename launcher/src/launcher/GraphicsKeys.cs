// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Kelvaroq {
internal sealed partial class GraphicsSettings {
    internal const string Auto = "auto";
    internal static readonly string[] TextureDetailWords = {"full","1 level down","2 levels down"};
    internal static readonly string[] AliasShares = {"auto","on","off"};
    internal static readonly string[] TextureBudgets = {"game","reduced","auto"};
    internal static readonly string[] Anisotropies = {"auto","2","4","8","16"};
    internal static readonly string[] DlssSharpeners = {"nis","cas"};
    internal static readonly string[] RtOffLights = {"uniform","off"};
    internal static readonly string[] ProcessPriorities = {"normal","above_normal"};
    internal static readonly string[] CpuPlacements = {"fast","title","free"};
    internal static readonly string[] EfficientCoreUses = {"pipelines","all","off"};
    internal static readonly int[] PipelineWorkerCounts = {0,1,2,4};
    internal static readonly int[] FrameWarpReaches = {10,15,19,25,30,40};
    internal const int FrameWarpReachDefault = 19;
    internal static readonly string[] FrameWarpEdgeFills = {"mirror","stretch"};
    internal static readonly string[] CapFramesWords = {"displayed","rendered"};
    internal readonly List<string> Refused = new List<string>();

    internal static readonly Dictionary<string,string> Effects = new Dictionary<string,string> {
        {"language","live"}, {"upscaler","live"}, {"dlss_mode","live"}, {"render_scale","live"}, {"sharpen","live"},
        {"sharpen_dlss","kept"}, {"sharpen_fsr","kept"}, {"sharpen_xess","kept"}, {"dlss_sharpener","live"}, {"frame_generation","live"},
        {"frame_generation_multiplier","live"}, {"frame_generator","live"}, {"reflex","live"}, {"anti_lag","live"}, {"vendor_latency","next_start"},
        {"frame_rate_cap","live"}, {"frame_rate_cap_frames","live"}, {"texture_detail","live"}, {"anisotropic_filtering","live"}, {"draw_distance","live"}, {"crowd_density","live"}, {"traffic_density","live"}, {"dlss_preset","next_start"}, {"vram_limit_mb","next_start"},
        {"alias_share","next_start"}, {"texture_budget","next_start"}, {"console_request","next_start"}, {"ray_tracing_mode","next_start"}, {"rt_off_light","next_start"},
        {"vignette","live"}, {"depth_of_field","live"}, {"heat_haze","live"},
        {"dark_edges","live"}, {"aim_vignette","live"}, {"speed_vignette","live"},
        {"mfg_unlocker","next_start"}, {"dlss_fg_rtx2030","next_start"}, {"xefg_mfg","next_start"}, {"frame_generation_auto","live"}, {"dlss_rr","live"}, {"fsr_rr","live"},
        {"frame_warp","live"}, {"frame_warp_reach","live"}, {"frame_warp_edges","live"},
        {"process_priority","live"}, {"cpu_placement","next_start"}, {"efficient_cores","next_start"}, {"pipeline_workers","next_start"}, {"keep_awake","next_start"},
        {"display.mode","live"}, {"display.aspect","live"}, {"display.shape","next_start"}, {"display.lines","next_start"}, {"display.wide_ui","next_start"}, {"display.hdr","next_start"}, {"display.hdr_peak","next_start"}, {"display.hdr_paper_white","next_start"}, {"display.hdr_black","next_start"}, {"display.monitor","next_start"},
        {"display.width","next_start"}, {"display.height","next_start"}, {"display.refresh","next_start"}, {"display.tearing","next_start"},
        {"audio.device","live"}, {"audio.device_name","live"}, {"audio.volume","live"}, {"audio.mute_unfocused","live"},
        {"audio.channels","live"}, {"audio.latency","live"} };
    internal static readonly Dictionary<string,string[]> NextStartValues = new Dictionary<string,string[]> { {"frame_generator",new[]{"xess"}} };

    static readonly string[] ReadInPlace = {"sharpen","sharpen_dlss","sharpen_fsr","sharpen_xess","dlss_sharpener","frame_generator","anti_lag","vendor_latency","texture_detail","anisotropic_filtering",
        "draw_distance","crowd_density","traffic_density","dlss_preset","vram_limit_mb","alias_share","texture_budget","mfg_unlocker","dlss_fg_rtx2030","xefg_mfg","frame_generation_auto","dlss_rr","fsr_rr",
        "process_priority","cpu_placement","efficient_cores","pipeline_workers","keep_awake","frame_warp","frame_warp_reach","frame_warp_edges",
        "frame_rate_cap_frames","vignette","depth_of_field","heat_haze","dark_edges","aim_vignette","speed_vignette","rt_off_light"};
    static readonly string[] DisplayKeys = {"mode","monitor","width","height","refresh","aspect","shape","lines","wide_ui","tearing","hdr","hdr_peak","hdr_paper_white","hdr_black"};
    static readonly string[] AudioKeys = {"device","device_name","volume","mute_unfocused","channels","latency"};
    static readonly object Bad = new object();

    object Setting(string key) {
        object v;
        if (!HasPanelField(key,out v)) return Absent(key);
        object taken = Value(key,v);
        return taken == Bad ? Absent(key) : taken;
    }
    internal object InForce(string key) {
        int dot = key.IndexOf('.');
        if (dot < 0) return Setting(key);
        return Read(PanelField(key.Substring(0,dot)) as Dictionary<string,object>,key.Substring(dot + 1),key,null);
    }
    static object Read(Dictionary<string,object> fields,string key,List<string> refused) { return Read(fields,key,key,refused); }
    static object Read(Dictionary<string,object> fields,string key,string name,List<string> refused) {
        object v;
        if (fields == null || !fields.TryGetValue(key,out v)) return Absent(name);
        object taken = Value(name,v);
        if (taken != Bad) return taken;
        if (refused != null && !refused.Contains(name)) refused.Add(name);
        return Absent(name);
    }
    static void ReadObject(Dictionary<string,object> fields,string name,string[] keys,List<string> refused) {
        var inner = fields.Get(name) as Dictionary<string,object>;
        if (inner == null) return;
        foreach (var pair in inner) {
            if (keys.Contains(pair.Key)) Read(inner,pair.Key,name + "." + pair.Key,refused);
            else if (!refused.Contains(name + "." + pair.Key)) refused.Add(name + "." + pair.Key);
        }
    }
    static string FrameGenerationOf(Dictionary<string,object> fields,List<string> refused) {
        object v;
        if (fields == null || !fields.TryGetValue("frame_generation",out v) || v == null) return "off";
        var word = v as string;
        if (word != null && word.Trim().Equals("on",StringComparison.OrdinalIgnoreCase)) {
            object m;
            if (!fields.TryGetValue("frame_generation_multiplier",out m)) return "2x";
            long? n = Whole(m);
            if (n.HasValue && Multipliers.Any(x => x == n.Value)) return n.Value.ToString(CultureInfo.InvariantCulture) + "x";
            if (refused != null) refused.Add("frame_generation_multiplier");
            return "2x";
        }
        object taken = WordOf(v,FrameGenerations);
        if (taken != Bad) return (string)taken;
        if (refused != null) refused.Add("frame_generation");
        return "off";
    }

    static object Absent(string key) {
        switch (key) {
            case "upscaler": case "reflex": return "off";
            case "dlss_mode": return "quality";
            case "sharpen": return 0.0;
            case "dlss_sharpener": return DlssSharpeners[0];
            case "frame_rate_cap": return 0;
            case "texture_detail": case "vram_limit_mb": return 0;
            case "texture_budget": return "game";
            case "anisotropic_filtering": return Anisotropies[0];
            case "rt_off_light": return "uniform";
            case "process_priority": return "normal";
            case "cpu_placement": return "fast";
            case "efficient_cores": return "pipelines";
            case "pipeline_workers": return 0;
            case "frame_warp_reach": return FrameWarpReachDefault;
            case "frame_warp_edges": return "mirror";
            case "frame_rate_cap_frames": return "displayed";
            case "draw_distance": case "crowd_density": case "traffic_density": return 100;
            case "display.tearing": case "anti_lag": case "mfg_unlocker": case "dlss_fg_rtx2030": case "xefg_mfg": case "keep_awake": case "vignette": case "depth_of_field": case "heat_haze":
            case "dark_edges": case "aim_vignette": case "speed_vignette": return true;
            case "frame_generation_auto": case "dlss_rr": case "fsr_rr": case "audio.mute_unfocused": case "frame_warp": case "vendor_latency": return false;
            case "dlss_preset": return "default";
            case "alias_share": case "audio.channels": case "audio.latency": return "auto";
            case "display.mode": return "borderless";
            case "display.aspect": return "screen";
            case "display.shape": return "16:9";
            case "display.hdr": return "off";
            case "display.hdr_peak": return 0;
            case "display.hdr_paper_white": return 200;
            case "display.hdr_black": return 0;
            case "audio.device": return "default";
            default: return null;
        }
    }
    static object Value(string key,object v) {
        if (v == null) {
            switch (key) {
                case "upscaler": return Auto;
                case "dlss_mode": return "performance";
                case "reflex": return "on";
                case "display.tearing": case "anti_lag": case "dlss_preset": case "vram_limit_mb": case "alias_share": case "display.mode": case "display.aspect": case "display.shape": case "display.hdr": case "display.hdr_peak": case "display.hdr_paper_white": case "display.hdr_black":
                case "texture_budget": case "anisotropic_filtering": case "rt_off_light": case "dlss_sharpener":
                case "process_priority": case "cpu_placement": case "efficient_cores": case "pipeline_workers": case "keep_awake":
                case "frame_warp": case "frame_warp_reach": case "frame_warp_edges":
                    return Bad;
                default: return Absent(key);
            }
        }
        long? n; double? x;
        switch (key) {
            case "upscaler": {
                object word = WordOf(v,Upscalers.Concat(new[]{Auto,"native"}).ToArray());
                return "native".Equals(word) ? "off" : word;
            }
            case "dlss_mode": return WordOf(v,DlssModes);
            case "render_scale": n = Whole(v); return n >= RenderScaleLeast && n <= 100 ? (object)(int)n.Value : Bad;
            case "sharpen":
                x = Real(v) ?? Parsed(v as string);
                return x >= 0 && x <= 1 ? (object)(Math.Round(x.Value * 10,MidpointRounding.AwayFromZero) / 10) : Bad;
            case "sharpen_dlss": case "sharpen_fsr": case "sharpen_xess": x = Real(v); return x >= 0 && x <= 1 ? (object)x.Value : Bad;
            case "dlss_sharpener": return WordOf(v,DlssSharpeners);
            case "frame_generation": return WordOf(v,FrameGenerations);
            case "frame_generator":
                if (v is string && ((string)v).Trim().Equals("default",StringComparison.OrdinalIgnoreCase)) return null;
                return WordOf(v,FrameGenerators);
            case "reflex": return WordOf(v,Reflexes);
            case "display.tearing": case "anti_lag": case "mfg_unlocker": case "dlss_fg_rtx2030": case "xefg_mfg": case "frame_generation_auto": case "dlss_rr": case "fsr_rr": case "audio.mute_unfocused":
            case "keep_awake": case "frame_warp": case "vendor_latency":
            case "vignette": case "depth_of_field": case "heat_haze":
            case "dark_edges": case "aim_vignette": case "speed_vignette":
                return v is bool ? v : Bad;
            case "frame_rate_cap": n = Whole(v); return n.HasValue && Caps.Any(cap => cap == n.Value) ? (object)(int)n.Value : Bad;
            case "texture_detail": return TextureLevel(v);
            case "draw_distance": n = Whole(v); return n.HasValue && n.Value <= 100 && DrawDistances.Contains((int)n.Value) ? (object)(int)n.Value : Bad;
            case "crowd_density": case "traffic_density": n = Whole(v); return n.HasValue && n.Value <= 100 && Densities.Contains((int)n.Value) ? (object)(int)n.Value : Bad;
            case "dlss_preset": return WordOf(v,GameMenu.Presets);
            case "vram_limit_mb": n = Whole(v); return n.HasValue && VideoBudget.Accepts(n.Value) ? (object)(int)n.Value : Bad;
            case "alias_share": return WordOf(v,AliasShares);
            case "texture_budget": return WordOf(v,TextureBudgets);
            case "anisotropic_filtering": return WordOf(v,Anisotropies);
            case "rt_off_light": return WordOf(v,RtOffLights);
            case "process_priority": return WordOf(v,ProcessPriorities);
            case "cpu_placement": return WordOf(v,CpuPlacements);
            case "efficient_cores": return WordOf(v,EfficientCoreUses);
            case "frame_warp_reach": n = Whole(v); return n.HasValue && FrameWarpReaches.Any(r => r == n.Value) ? (object)(int)n.Value : Bad;
            case "frame_warp_edges": return WordOf(v,FrameWarpEdgeFills);
            case "frame_rate_cap_frames": return v is string && CapFramesWords.Contains((string)v) ? v : Bad;
            case "pipeline_workers": n = Whole(v); return n.HasValue && PipelineWorkerCounts.Any(w => w == n.Value) ? (object)(int)n.Value : Bad;
            case "console_request": { var c = v as string; return c != null && GameEntry.Consoles.Contains(c) ? c : null; }
            case "ray_tracing_mode": {
                var mode = v as string;
                return WordOf(mode != null && mode.Trim().Equals("exact",StringComparison.OrdinalIgnoreCase) ? "console" : v,RayTracingModes);
            }
            case "display.mode": return WordOf(v,DisplayModes);
            case "display.aspect": return WordOf(v,Aspects);
            case "display.shape": return WordOf(v,OutputShapes.Shapes);
            case "display.lines": n = Whole(v); return n >= 720 && n <= 2160 ? (object)(int)n.Value : Bad;
            case "display.wide_ui": return WordOf(v,OutputShapes.WideUis);
            case "display.hdr": return WordOf(v,HdrModes);
            case "display.hdr_peak": n = Whole(v); return n.HasValue && HdrPeaks.Any(p => p == n.Value) ? (object)(int)n.Value : Bad;
            case "display.hdr_paper_white": n = Whole(v); return n.HasValue && HdrPaperWhites.Any(p => p == n.Value) ? (object)(int)n.Value : Bad;
            case "display.hdr_black": n = Whole(v); return n.HasValue && HdrBlacks.Any(p => p == n.Value) ? (object)(int)n.Value : Bad;
            case "display.monitor": return v is string && ((string)v).Trim().Length > 0 ? v : Bad;
            case "display.width": case "display.height": n = Whole(v); return n >= 320 && n <= 16384 ? (object)(int)n.Value : Bad;
            case "display.refresh": x = Real(v); return x >= 1 && x <= 1000 ? (object)x.Value : Bad;
            case "audio.device": return v is string ? v : Bad;
            case "audio.device_name": return v as string;
            case "audio.volume": n = Whole(v); return n <= 100 ? (object)(int)n.Value : Bad;
            case "audio.channels": return WordOf(v,AudioChannels);
            case "audio.latency": return WordOf(v,AudioLatencies);
            default: return v;
        }
    }
    static object TextureLevel(object v) {
        long? n = Whole(v);
        if (n.HasValue) return n.Value <= 2 ? (object)(int)n.Value : Bad;
        var s = v as string;
        if (s == null) return Bad;
        string w = s.Trim();
        if (w.Equals("default",StringComparison.OrdinalIgnoreCase)) return 0;
        int at = Array.FindIndex(TextureDetailWords,x => x.Equals(w,StringComparison.OrdinalIgnoreCase));
        if (at >= 0) return at;
        double? d = Parsed(w);
        return d == 0 || d == 1 || d == 2 ? (object)(int)d.Value : Bad;
    }
    static object WordOf(object v,string[] words) {
        var s = v as string;
        if (s == null) return Bad;
        string w = s.Trim();
        foreach (string x in words) if (x != null && x.Equals(w,StringComparison.OrdinalIgnoreCase)) return x;
        return Bad;
    }
    static long? Whole(object v) {
        if (v is int) return (int)v >= 0 ? (long?)(int)v : null;
        if (v is long) return (long)v >= 0 ? (long?)(long)v : null;
        return null;
    }
    static double? Real(object v) {
        if (v is int) return (int)v;
        if (v is long) return (long)v;
        if (v is decimal) return (double)(decimal)v;
        if (v is double) return (double)v;
        return null;
    }
    static double? Parsed(string s) {
        double d;
        return s != null && Double.TryParse(s.Trim(),NumberStyles.Float,CultureInfo.InvariantCulture,out d) && !Double.IsNaN(d) && !Double.IsInfinity(d) ? (double?)d : null;
    }
}
}
