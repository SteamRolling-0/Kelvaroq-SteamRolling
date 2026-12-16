// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Kelvaroq {
internal static class BuiltInPresets {
    internal const string Ps5Pro = "ps5pro", Ps5ProName = "PS5 Pro";
    internal const string Switch = "KELVAROQ_PRESET_PS5PRO";
    internal static bool Offered { get { return Product.Enabled(Switch); } }
    internal const string Ps5ProConsole = "series-x";
    internal const string Ps5ProFile = "{\"format\":\"kelvaroq-preset\",\"version\":1,\"name\":\"PS5 Pro\",\"graphics_version\":1,\"settings\":{"
        + "\"crowd_density\":100,\"display\":{\"mode\":\"borderless\"},\"dlss_mode\":\"dlaa\",\"dlss_preset\":\"default\",\"draw_distance\":100,"
        + "\"frame_generation\":\"2x\",\"frame_generation_auto\":false,\"frame_generation_multiplier\":2,\"frame_generator\":\"dlss\",\"frame_rate_cap\":30,"
        + "\"ray_tracing_mode\":\"dxr\",\"reflex\":\"on\",\"render_scale\":99,\"sharpen\":0.0,\"sharpen_dlss\":0.0,\"texture_detail\":0,"
        + "\"title_settings\":{\"frame_rate\":\"60\",\"resolution\":\"2560x1440\",\"global_illumination_quality\":\"high\",\"bvh_quality\":\"ultra\","
        + "\"rt_lod_light_shadows\":\"on\",\"shadow_alpha_shadow_quality\":\"high\",\"directional_shadow_quality\":\"low\",\"local_shadow_quality\":\"low\","
        + "\"motion_blur_scale\":\"1.5\"},\"traffic_density\":100,\"upscaler\":\"dlss\"}}";

    internal static Presets.Preset Ps5ProPreset() {
        var p = Presets.Import(Ps5ProFile);
        p.Merge = true;
        return p;
    }
    internal static Dictionary<string,object> Ps5ProFor(Tuning t,GraphicsSettings g) {
        var s = Ps5ProPreset().Settings;
        if (t == null) return s;
        if (t.Upscaler != "dlss") { s["upscaler"] = t.Upscaler; s["frame_generator"] = null; }
        else if (t.FrameGenerator != null) s["frame_generator"] = g != null && DlssFgRtx2030.On(g) ? null : t.FrameGenerator;
        if (t.Reflex == "off") s["reflex"] = "off";
        if (t.ArcRtOff) s["ray_tracing_mode"] = "off";
        return s;
    }
    internal static bool ApplyPs5Pro(GraphicsSettings g,Tuning t,GameEntry game,Preferences p) {
        bool moved = false;
        if (game != null) {
            if (game.console != Ps5ProConsole) { game.shaders = "never"; game.prepared = 0; game.console = Ps5ProConsole; moved = true; }
        } else if (p != null && p.console != Ps5ProConsole) { p.console = Ps5ProConsole; moved = true; }
        if (g.ConsoleRequest != null && g.ConsoleRequest != Ps5ProConsole) g.ConsoleRequest = null;
        var settings = Ps5ProFor(t,g);
        g.TitleSettings.Clear();
        Put(g,settings);
        return moved;
    }
    internal static List<string> Ps5ProDiffers(GraphicsSettings g,Tuning t,string next) {
        var settings = Ps5ProFor(t,g);
        var differ = Differences(g,settings);
        var named = settings.Get("title_settings") as Dictionary<string,object> ?? new Dictionary<string,object>();
        foreach (string key in g.TitleSettings.Keys) if (!named.ContainsKey(key)) differ.Add("title_settings." + key);
        if (next != null && next != Ps5ProConsole) differ.Add("console");
        return differ;
    }
    internal static bool Ps5ProShown(GraphicsSettings g,Tuning t,string next) { return Ps5ProDiffers(g,t,next).Count == 0; }

    static void Put(GraphicsSettings g,Dictionary<string,object> settings) {
        foreach (var pair in settings) {
            object v = pair.Value;
            switch (pair.Key) {
                case "frame_rate_cap": g.Cap = Whole(v); break;
                case "upscaler": g.Upscaler = (string)v; break;
                case "dlss_mode": g.DlssMode = (string)v; break;
                case "render_scale": g.RenderScale = v == null ? (int?)null : Whole(v); break;
                case "frame_generation": g.FrameGeneration = (string)v; break;
                case "reflex": g.Reflex = (string)v; break;
                case "ray_tracing_mode": g.RayTracingMode = v as string; break;
                case "frame_generator": g.FrameGenerator = v as string; break;
                case "dlss_preset": g.DlssPreset = (string)v; break;
                case "display": foreach (var field in (Dictionary<string,object>)v) g.SetDisplay(field.Key,field.Value); break;
                case "title_settings": foreach (var pick in (Dictionary<string,object>)v) g.SetTitleChoice(pick.Key,Choice(pick.Value)); break;
                default: g.SetField(pair.Key,v); break;
            }
        }
    }
    static List<string> Differences(GraphicsSettings g,Dictionary<string,object> settings) {
        var differ = new List<string>();
        foreach (var pair in settings) {
            var inner = pair.Value as Dictionary<string,object>;
            if (pair.Key == "title_settings") {
                foreach (var pick in inner) if (!Same(g.TitleSettings.Get(pick.Key),Choice(pick.Value))) differ.Add("title_settings." + pick.Key);
            } else if (pair.Key == "display") {
                foreach (var field in inner) if (!Same(g.InForce("display." + field.Key),field.Value)) differ.Add("display." + field.Key);
            } else if (!Same(Held(g,pair.Key),pair.Value)) differ.Add(pair.Key);
        }
        return differ;
    }
    static object Held(GraphicsSettings g,string key) {
        switch (key) {
            case "frame_rate_cap": return g.Cap;
            case "upscaler": return g.Upscaler;
            case "dlss_mode": return g.DlssMode;
            case "render_scale": return g.RenderScale;
            case "frame_generation": return g.FrameGeneration;
            case "frame_generation_multiplier": return g.FrameMultiplier;
            case "reflex": return g.Reflex;
            case "ray_tracing_mode": return g.RayTracingMode;
            default: return g.InForce(key);
        }
    }
    static bool Same(object a,object b) {
        if (a == null || b == null) return a == null && b == null;
        if (IsNumber(a) && IsNumber(b)) return Math.Abs(Convert.ToDouble(a,CultureInfo.InvariantCulture) - Convert.ToDouble(b,CultureInfo.InvariantCulture)) < 1e-9;
        return a.Equals(b);
    }
    static bool IsNumber(object v) { return v is int || v is long || v is decimal || v is double || v is float; }
    static int Whole(object v) { return Convert.ToInt32(v,CultureInfo.InvariantCulture); }
    static string Choice(object v) { return v as string ?? Convert.ToString(v,CultureInfo.InvariantCulture); }
}
}
