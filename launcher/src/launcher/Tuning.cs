// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Kelvaroq {
internal sealed class Tuning {
    internal string Tier;
    internal string Console;
    internal int StreamBudget, CardBudget;
    internal string Upscaler, DlssMode, Reflex, FrameRate;
    internal string Resolution;
    internal int TextureDetail;
    internal bool FrameGenerationOffered;
    internal string FrameGeneration = "off";
    internal ScalingAdvice.Family Family;
    internal MeasuredBase Measured;
    internal bool TwoX;
    internal string FrameGenerator;
    internal double AdvisedBase;
    internal bool BaseMeasured;
    internal string ConsoleBy, StreamBy, FrameRateBy;
    internal string ConsoleFamily;
    internal long VideoGiB;
    internal string ResolutionBy;
    internal int ScreenWidth, ScreenHeight;
    internal double Target { get { return ScalingAdvice.TargetOf(Console,FrameRate); } }
    internal double Cap { get { return FrameRate == "30" ? 30 : FrameRate == "40" ? 40 : 60; } }
    internal bool RayTracing;
    internal bool ArcRtOff;
    internal static readonly bool RayTracingToConfirm = true;
    internal static readonly bool RayTracingOnEveryDxr11Card = true;
    static readonly bool RadeonRayTracingMeasured = false;
    internal bool NoRebar;
    internal string Goal;
    internal long RamGiB;
    internal Tuning Copy() { return (Tuning)MemberwiseClone(); }
    internal int StreamOn(string console) { return Stream(console,NoRebar ? Lower(VideoGiB) : VideoGiB,RamGiB); }

    internal const long SmallCard = 8;
    internal const int SmallCardLines = 1080;
    internal const long SeriesXRam = 32;
    internal const double Rx9000HeavyZoneX = 18.8;

    internal static long SeriesXVideo(Gpu g) { return g.Amd && (g.RadeonSeries == 6000 || g.RadeonSeries == 7000) ? 16 : 12; }
    internal static string SeriesSFamily(Gpu g) {
        if (ScalingAdvice.IsLaptop(g)) return "laptop";
        if (g.RtxSeries == 20) return "RTX 20";
        if (g.vendor == 0x8086) return "Arc";
        if (g.Amd && g.RadeonSeries == 9000 && Rx9000HeavyZoneX < ScalingAdvice.ConsoleTarget) return "RX 9000";
        return null;
    }

    internal static Tuning For(Hardware h,bool fsr,bool xess = false) {
        var g = h == null ? null : h.Preferred;
        if (g == null || g.vram <= 0) return null;
        long vram = Hardware.GiB(g.vram), ram = h.ram.HasValue ? Hardware.GiB(h.ram.Value) : 0;
        if (ram == 0) return null;
        var t = new Tuning();
        t.VideoGiB = vram; t.RamGiB = ram;
        t.Tier = vram >= 16 && ram >= 32 ? "high" : vram >= 12 && ram >= 16 ? "medium" : vram >= 8 && ram >= 16 ? "low" : "below";
        string family = SeriesSFamily(g);
        bool videoX = vram >= SeriesXVideo(g), ramX = ram >= SeriesXRam;
        t.Console = videoX && ramX && family == null ? "series-x" : "series-s";
        t.NoRebar = g.Rebar == false;
        long memory = t.NoRebar ? Lower(vram) : vram;
        t.StreamBudget = Stream(t.Console,memory,ram);
        t.CardBudget = 0;
        t.Upscaler = g.Rtx ? "dlss" : g.vendor == 0x8086 && xess ? "xess" : fsr ? "fsr" : "off";
        t.DlssMode = "performance";
        t.FrameGenerationOffered = g.RtxSeries >= 40 || fsr;
        t.TwoX = FrameGen.For(g,fsr,t.Tier).Takes2x;
        if (fsr && g.Rtx && (g.RtxSeries == 20 || g.RtxSeries == 30)) t.FrameGenerator = "fsr";
        t.Family = ScalingAdvice.FamilyOf(g,t.Tier);
        t.TextureDetail = memory >= 12 ? 0 : memory >= 8 ? 1 : 2;
        if (vram <= SmallCard) t.TextureDetail = Math.Max(1,t.TextureDetail);
        bool keeps = g.Rtx && g.RtxSeries >= 30 && (t.Tier == "high" || t.Tier == "medium")
            || RadeonRayTracingMeasured && g.Amd && g.RadeonSeries >= 7000 && t.Tier == "high";
        t.ArcRtOff = ArcRt.OffByDefault(g);
        t.RayTracing = g.Dxr11 && !g.DxrEmulated && !t.ArcRtOff && (RayTracingOnEveryDxr11Card || keeps);
        t.Reflex = g.Nvidia || LowLatency.ArmedByDefault(g) ? "on" : "off";
        t.FrameRate = t.Tier == "low" || t.Tier == "below" ? "30" : "60";
        t.ConsoleBy = t.Console == "series-x" || !videoX ? "vram" : !ramX ? "ram" : family == "laptop" ? "laptop" : "family";
        t.ConsoleFamily = t.ConsoleBy == "family" ? family : null;
        t.StreamBy = t.Console == "series-s" && memory >= 8 && ram < 16 ? "ram" : "vram";
        t.FrameRateBy = t.FrameRate == "30" && vram >= 12 ? "ram" : "vram";
        t.Advise();
        return t;
    }
    internal void AfterGame(FrameGen engine) {
        if (engine == null) return;
        if (FrameGen.Generators.Any(n => engine.Available[n] || engine.EngineReason.ContainsKey(n))) TwoX = engine.Takes2x;
        var m = engine.Measured;
        Measured = m != null && m.Console == Console && !(RayTracing && m.RayTracing == "off") ? m : null;
        Advise();
    }
    internal void Advise() {
        if (Family == null) return;
        var output = OutputShapes.Parse(Resolution) ?? OutputShapes.ConsoleOutput(Console);
        bool measured = Measured != null && Measured.RenderPixels > 0;
        var a = ScalingAdvice.Choose(Family,Measured,output[0],output[1],Target,Cap,TwoX,measured && VideoGiB > SmallCard);
        if (Upscaler == "dlss" || Upscaler == "fsr" || Upscaler == "xess") DlssMode = a.Mode;
        FrameGeneration = a.Measured && !(VideoGiB > 0 && VideoGiB <= SmallCard) ? a.FrameGeneration : "off";
        AdvisedBase = a.Base;
        BaseMeasured = a.Measured;
    }
    internal void FitOutput(int width,int height) {
        if (width <= 0 || height <= 0) return;
        ScreenWidth = width; ScreenHeight = height;
        int most = Console == "series-s" ? 1440 : 2160;
        bool small = VideoGiB > 0 && VideoGiB <= SmallCard;
        string pick = Fit(width,height,small ? Math.Min(most,SmallCardLines) : most);
        ResolutionBy = small && pick != Fit(width,height,most) ? "vram" : null;
        Resolution = pick ?? "1280x720";
        if (Family != null) Advise();
        else if (Upscaler == "dlss" || Upscaler == "fsr") DlssMode = OutputShapes.Parse(Resolution)[1] <= 1440 ? "quality" : "performance";
    }
    string Fit(int width,int height,int most) {
        foreach (string size in GraphicsSettings.Resolutions) {
            var p = OutputShapes.Parse(size);
            if (p == null || p[1] > most || p[0] > width || p[1] > height || !OutputShapes.IsVerified(Console,size)) continue;
            return size;
        }
        return null;
    }
    internal static bool LoweredByRebar(Hardware h,string key) {
        var g = h == null ? null : h.Preferred;
        if (g == null || g.Rebar != false || g.vram <= 0) return false;
        var copy = Files.Json.Deserialize<Hardware>(Files.Json.Serialize(h));
        if (copy == null || copy.Preferred == null) return false;
        copy.Preferred.cpu_visible = copy.Preferred.vram;
        Tuning off = For(h,false), on = For(copy,false);
        if (off == null || on == null) return false;
        return key == "streamBudget" ? off.StreamBudget != on.StreamBudget : key == "textureDetail" && off.TextureDetail != on.TextureDetail;
    }
    static long Lower(long vram) { return vram >= 16 ? 12 : vram >= 12 ? 10 : vram >= 10 ? 8 : vram >= 8 ? 6 : vram; }

    internal const int SeriesSFloor = 3500;
    static int Stream(string console,long memory,long ram) {
        if (console == "series-x") return memory >= 16 ? 0 : memory >= 12 ? 5000 : 4000;
        return memory >= 8 && ram >= 16 ? 0 : SeriesSFloor;
    }
    internal static int StreamFor(Hardware h,string console) {
        var t = For(h,false);
        if (t == null) return 0;
        long memory = t.NoRebar ? Lower(t.VideoGiB) : t.VideoGiB;
        return Stream(console == "series-x" || console == "series-s" ? console : t.Console,memory,Hardware.GiB(h.ram.Value));
    }
    internal static int Floored(int budget,string console) {
        return console == "series-s" && budget > 0 && budget < SeriesSFloor ? SeriesSFloor : budget;
    }
    internal static int[] StreamBudgetsFor(string console) {
        return Preferences.StreamBudgets.Where(v => Floored(v,console) == v).ToArray();
    }
    internal static string Megabytes(int budget) {
        return budget == 0 ? "the game's own" : budget.ToString(CultureInfo.InvariantCulture) + " MB";
    }
    internal static int[] EarlierStream(Hardware h) {
        var g = h == null ? null : h.Preferred;
        if (g == null || g.vram <= 0 || !h.ram.HasValue) return new int[0];
        long vram = Hardware.GiB(g.vram), ram = Hardware.GiB(h.ram.Value);
        if (ram == 0) return new int[0];
        bool seriesX = vram >= 12 && ram >= 16;
        int build;
        bool heaps = g.upload_heap == false || (Int32.TryParse(h.Build,out build) && build < Requirements.UploadHeapBuild);
        return new[]{ heaps, g.Rebar == false }.Distinct().Select(off => {
            long memory = off ? Lower(vram) : vram;
            if (ram < 16) return 2000;
            if (seriesX) return memory >= 16 ? 0 : memory >= 12 ? 5000 : 4000;
            return memory >= 8 ? 0 : 2000;
        }).Distinct().ToArray();
    }
    internal static string RaiseToFloor(Preferences p) {
        int raised = Floored(p.streamBudget,p.console);
        if (raised == p.streamBudget) return null;
        string line = "Streaming budget " + Megabytes(p.streamBudget) + " raised to " + Megabytes(raised) + ": the Series S floor";
        if (!p.streamPicked && p.streamTuned == p.streamBudget) p.streamTuned = raised;
        p.streamBudget = raised;
        return line;
    }
    internal static List<string> Settle(Preferences p,Hardware h) {
        var said = new List<string>();
        var today = For(h,false);
        if (today != null && p.onboarded && !p.streamPicked && !p.streamTuned.HasValue) {
            if (EarlierStream(h).Contains(p.streamBudget)) {
                p.streamTuned = p.streamBudget;
                said.Add("Streaming budget " + Megabytes(p.streamBudget) + ": set by an earlier launcher's table for this PC");
            } else {
                p.streamPicked = true;
                said.Add("Streaming budget " + Megabytes(p.streamBudget) + ": no table gave it to this PC, the player's, kept");
            }
        }
        if (today != null && !p.streamPicked && p.streamTuned.HasValue) {
            if (p.streamTuned.Value != p.streamBudget) {
                p.streamPicked = true;
                said.Add("Streaming budget " + Megabytes(p.streamBudget) + ": changed since the table set " + Megabytes(p.streamTuned.Value) + ", the player's, kept");
            } else if (StreamFor(h,p.console) != p.streamBudget) {
                int table = StreamFor(h,p.console);
                said.Add("Streaming budget " + Megabytes(p.streamBudget) + " -> " + Megabytes(table) + ": this PC's table today (the player never changed it)");
                p.TakeStream(table);
            }
        }
        if (p.streamPicked || p.streamTuned.HasValue) {
            string raised = RaiseToFloor(p);
            if (raised != null) said.Add(raised);
        }
        return said;
    }
}
}
