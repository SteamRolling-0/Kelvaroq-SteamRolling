// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;

namespace Kelvaroq {
internal sealed class TuneChange {
    internal string Key;
    internal object Now, Picked;
    internal string Reason;
    internal double BaseFps, Target;
    internal string Family;
    internal bool Proposal;
    internal Dictionary<string,double> Bases;
}
internal static class Optimizer {
    internal static readonly string[] Keys = {"upscaler","upscalerMode","resolution","rayTracing","frameGeneration","textureDetail","frameRate",
        "console","reflex","streamBudget","cardBudget","display"};
    internal static List<TuneChange> Diff(Tuning t,GraphicsSettings g,GameEntry game,Preferences p,bool wide) {
        return Keys.Select(k => Change(k,t,g,game,p,wide)).Where(c => c != null && !Equals(c.Now,c.Picked)).ToList();
    }
    internal static List<string> Same(Tuning t,GraphicsSettings g,GameEntry game,Preferences p,bool wide) {
        return Keys.Where(k => { var c = Change(k,t,g,game,p,wide); return c != null && Equals(c.Now,c.Picked); }).ToList();
    }
    internal const string ProposalsSwitch = "KELVAROQ_SMALL_CARD_PROPOSALS";
    internal const int ProposalLeastLines = 540;
    static readonly string[] LighterModes = {"balanced","performance"};
    internal static List<TuneChange> Proposals(Tuning t,GraphicsSettings g) {
        var list = new List<TuneChange>();
        if (!Product.Enabled(ProposalsSwitch) || t == null || g == null || t.Family == null) return list;
        if (t.VideoGiB <= 0 || t.VideoGiB > Tuning.SmallCard) return list;
        if (t.Upscaler != "dlss" && t.Upscaler != "fsr" && t.Upscaler != "xess") return list;
        var output = OutputShapes.Parse(t.Resolution) ?? OutputShapes.ConsoleOutput(t.Console);
        var measured = t.Measured != null && t.Measured.RenderPixels > 0 ? t.Measured : null;
        var bases = new Dictionary<string,double>();
        foreach (string m in ModeWeight) bases[m] = ScalingAdvice.BaseAt(t.Family,measured,output[0],output[1],t.Cap,m);
        double floor = ScalingAdvice.Held(t.Target,t.Cap), now;
        if (!bases.TryGetValue(t.DlssMode ?? "",out now) || now >= floor) return list;
        int picked = Array.IndexOf(ModeWeight,t.DlssMode);
        var lighter = LighterModes.Where(m => Array.IndexOf(ModeWeight,m) < picked
            && GraphicsSettings.RenderSizeAt(output[0],output[1],OutputShapes.ModePart(m,null))[1] >= ProposalLeastLines).ToList();
        string mode = lighter.FirstOrDefault(m => bases[m] >= floor) ?? (lighter.Contains("performance") ? "performance" : null);
        if (mode != null && g.DlssMode != mode)
            list.Add(new TuneChange { Key = "upscalerMode", Now = g.DlssMode, Picked = mode, Proposal = true, Reason = measured != null ? "measured" : "estimated",
                BaseFps = bases[mode], Target = t.Target });
        if (t.FrameGenerationOffered && t.TwoX && (g.FrameGeneration ?? "off") != "2x")
            list.Add(new TuneChange { Key = "frameGeneration", Now = g.FrameGeneration, Picked = "2x", Proposal = true, Reason = "display", BaseFps = now,
                Target = t.Target, Bases = bases });
        return list;
    }
    static readonly string[] GoalKeys = {"console","resolution","upscalerMode","textureDetail","frameGeneration","streamBudget"};
    internal static TuneChange Change(string key,Tuning t,GraphicsSettings g,GameEntry game,Preferences p,bool wide) {
        var c = PickedFor(key,t,g,game,p,wide);
        if (c != null && t.Goal == GraphicsGoal.Performance && GoalKeys.Contains(key)) { c.Reason = "goal"; c.Family = null; c.BaseFps = 0; }
        return c;
    }
    static TuneChange PickedFor(string key,Tuning t,GraphicsSettings g,GameEntry game,Preferences p,bool wide) {
        switch (key) {
            case "console": return game == null ? null : new TuneChange { Key = key, Now = game.console ?? p.console, Picked = t.Console, Reason = t.ConsoleBy ?? "vram",
                Family = t.ConsoleFamily };
            case "resolution": return t.Resolution == null ? null : new TuneChange { Key = key, Now = OutputNow(t,g,game,p), Picked = t.Resolution, Reason = t.ResolutionBy };
            case "upscaler": return new TuneChange { Key = key, Now = g.Upscaler, Picked = t.Upscaler, Reason = t.Upscaler == "dlss" ? "nvidia" : null };
            case "upscalerMode": return Paced(new TuneChange { Key = key, Now = g.DlssMode, Picked = t.DlssMode },t,t.Upscaler == "dlss" || t.Upscaler == "fsr" || t.Upscaler == "xess");
            case "frameGeneration": return t.AdvisedBase > 0 && !t.BaseMeasured ? new TuneChange { Key = key, Now = g.FrameGeneration, Picked = t.FrameGeneration ?? "off",
                Reason = "unmeasured" } : Paced(new TuneChange { Key = key, Now = g.FrameGeneration, Picked = t.FrameGeneration ?? "off" },t,true);
            case "frameRate": return new TuneChange { Key = key, Now = g.TitleFrameRate, Picked = t.FrameRate, Reason = t.FrameRate == "30" ? t.FrameRateBy : null };
            case "rayTracing": return new TuneChange { Key = key, Now = GraphicsSettings.RayTracingInEffect(g.RayTracingMode), Picked = GraphicsSettings.RayTracingFor(t) };
            case "textureDetail": return new TuneChange { Key = key, Now = g.TextureDetail, Picked = t.TextureDetail, Reason = "vram" };
            case "reflex": return t.Reflex != "on" ? null : new TuneChange { Key = key, Now = g.Reflex, Picked = t.Reflex, Reason = "nvidia" };
            case "streamBudget": return new TuneChange { Key = key, Now = p.streamBudget, Picked = t.StreamBudget, Reason = t.StreamBy ?? "vram" };
            case "cardBudget": return new TuneChange { Key = key, Now = p.cardBudget, Picked = t.CardBudget };
            case "display": return new TuneChange { Key = key, Now = DisplayOf(g), Picked = wide ? "borderless,wide" : "borderless" };
        }
        return null;
    }
    static string OutputNow(Tuning t,GraphicsSettings g,GameEntry game,Preferences p) {
        if (g.Resolution != null || t.ScreenWidth <= 0 || t.ScreenHeight <= 0) return g.Resolution;
        string console = g.ConsoleRequest ?? (game != null ? game.console : null) ?? p.console ?? t.Console;
        var fit = OutputShapes.ScreenFit(console,t.ScreenWidth,t.ScreenHeight);
        var picked = OutputShapes.Parse(t.Resolution);
        return fit != null && picked != null && fit[0] == picked[0] && fit[1] == picked[1] ? t.Resolution : null;
    }
    static TuneChange Paced(TuneChange c,Tuning t,bool advised) {
        if (!advised || t.AdvisedBase <= 0) return c;
        c.Reason = t.BaseMeasured ? "measured" : "estimated";
        c.BaseFps = t.AdvisedBase; c.Target = t.Target;
        return c;
    }
    internal static string ReasonOf(TuneChange c,Hardware h) {
        return (c.Key == "streamBudget" || c.Key == "textureDetail") && Tuning.LoweredByRebar(h,c.Key) ? "rebar" : c.Reason;
    }
    internal static string DisplayOf(GraphicsSettings g) {
        string mode = GraphicsSettings.DisplayModeShown(g.DisplayValue("mode") as string);
        bool own = g.DisplayValue("monitor") != null || g.DisplayValue("width") != null || g.DisplayValue("height") != null || g.DisplayValue("refresh") != null;
        string aspect = g.DisplayValue("aspect") as string;
        return mode + (aspect == "wide" ? ",wide" : "") + (own ? ",own" : "");
    }
    internal sealed class Before {
        internal string Console, Shaders; internal int Prepared, StreamBudget, CardBudget;
        internal int? StreamTuned; internal bool StreamPicked;
        internal string Upscaler, DlssMode, FrameGeneration, FrameRate, RayTracingMode, Reflex, Resolution; internal int TextureDetail;
        internal Dictionary<string,object> Display = new Dictionary<string,object>();
    }
    static readonly string[] DisplayFields = {"mode","monitor","width","height","refresh","aspect"};
    internal static Before Remember(GraphicsSettings g,GameEntry game,Preferences p) {
        var b = new Before { StreamBudget = p.streamBudget, StreamTuned = p.streamTuned, StreamPicked = p.streamPicked, CardBudget = p.cardBudget, Upscaler = g.Upscaler, DlssMode = g.DlssMode,
            FrameGeneration = g.FrameGeneration, FrameRate = g.TitleFrameRate, RayTracingMode = g.RayTracingMode, Reflex = g.Reflex, TextureDetail = g.TextureDetail,
            Resolution = g.Resolution };
        if (game != null) { b.Console = game.console; b.Shaders = game.shaders; b.Prepared = game.prepared; }
        foreach (string f in DisplayFields) b.Display[f] = g.DisplayValue(f);
        return b;
    }
    internal static void Apply(IEnumerable<TuneChange> chosen,Tuning t,GraphicsSettings g,GameEntry game,Preferences p,bool wide) {
        foreach (var c in chosen.OrderBy(x => x.Proposal ? 1 : 0)) {
            switch (c.Key) {
                case "console":
                    if (game != null && game.console != t.Console) { game.shaders = "never"; game.prepared = 0; game.console = t.Console; }
                    break;
                case "upscaler": g.Upscaler = t.Upscaler; break;
                case "upscalerMode": g.DlssMode = c.Proposal ? (string)c.Picked : t.DlssMode; break;
                case "resolution": g.Resolution = t.Resolution; break;
                case "frameGeneration": g.FrameGeneration = c.Proposal ? (string)c.Picked : t.FrameGeneration ?? "off"; break;
                case "frameRate": g.TitleFrameRate = t.FrameRate; break;
                case "rayTracing": g.RayTracingMode = GraphicsSettings.RayTracingFor(t); break;
                case "textureDetail": g.TextureDetail = t.TextureDetail; break;
                case "reflex": g.Reflex = t.Reflex; break;
                case "streamBudget": p.TakeStream(t.StreamBudget); break;
                case "cardBudget": p.cardBudget = t.CardBudget; break;
                case "display": g.DisplayDefaults(wide); break;
            }
        }
        if (t.FrameGenerator != null && (g.FrameGenerator == null || chosen.Any(c => c.Key == "frameGeneration")))
            g.FrameGenerator = DlssFgRtx2030.On(g) ? null : t.FrameGenerator;
        g.SetRecommended(t);
    }
    static readonly string[] ModeWeight = {"ultra_performance","performance","balanced","quality","dlaa"};
    internal static int Lines(string resolution) {
        int at = resolution == null ? -1 : resolution.IndexOf('x'), h;
        return at > 0 && Int32.TryParse(resolution.Substring(at + 1),out h) && h > 0 ? h : 0;
    }
    internal static List<string> HeavierSettings(Tuning t,GraphicsSettings g,int display) {
        var list = new List<string>();
        if (t == null || g == null) return list;
        if (t.Upscaler != "off" && g.Upscaler == "off") list.Add("upscaler");
        else if (t.Upscaler != "off" && Array.IndexOf(ModeWeight,g.DlssMode) > Array.IndexOf(ModeWeight,t.DlssMode)) list.Add("upscalerMode");
        if (!t.RayTracing && GraphicsSettings.RayTracingInEffect(g.RayTracingMode) == "dxr") list.Add("rayTracing");
        if (g.TextureDetail < t.TextureDetail) list.Add("textureDetail");
        if (display > 0 && Lines(g.Resolution) > display) list.Add("resolution");
        return list;
    }
    internal static string Heavier(Tuning t,GraphicsSettings g,int display,double? lastFps,string console = null) {
        if (t == null || g == null) return null;
        int output = Lines(g.Resolution) > 0 ? Lines(g.Resolution) : Math.Min(display,OutputShapes.ConsoleOutput(console)[1]);
        bool holds = lastFps.HasValue && lastFps.Value >= t.Target;
        if (t.Upscaler != "off" && g.Upscaler == "off" && output >= 1440 && !holds) return "native";
        if (lastFps.HasValue && lastFps.Value > 0 && lastFps.Value < 30 && HeavierSettings(t,g,display).Count > 0) return "slow";
        return null;
    }
    internal static void Undo(Before b,GraphicsSettings g,GameEntry game,Preferences p) {
        p.streamBudget = b.StreamBudget; p.streamTuned = b.StreamTuned; p.streamPicked = b.StreamPicked; p.cardBudget = b.CardBudget;
        g.Upscaler = b.Upscaler; g.DlssMode = b.DlssMode; g.FrameGeneration = b.FrameGeneration; g.TitleFrameRate = b.FrameRate;
        g.RayTracingMode = b.RayTracingMode; g.Reflex = b.Reflex; g.TextureDetail = b.TextureDetail; g.Resolution = b.Resolution;
        foreach (var pair in b.Display) g.SetDisplay(pair.Key,pair.Value);
        if (game != null) { game.console = b.Console; game.shaders = b.Shaders; game.prepared = b.Prepared; }
    }
}
}
