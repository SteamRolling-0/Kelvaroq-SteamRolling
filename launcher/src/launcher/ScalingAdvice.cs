// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal sealed class MeasuredBase {
    internal const double Least = 120;
    internal double Seconds, Median;
    internal string Console, Running, Mode, RayTracing;
    internal int RenderWidth, RenderHeight, OutputWidth, OutputHeight;
    internal bool Generating;
    internal double? TitleRate, Cap;

    internal static MeasuredBase Of(Dictionary<string,object> root) {
        var m = root == null ? null : root.Get("measured_with") as Dictionary<string,object>;
        if (m == null) return null;
        var fps = m.Get("base_fps") as Dictionary<string,object>;
        var up = m.Get("upscaler") as Dictionary<string,object>;
        var b = new MeasuredBase {
            Seconds = Num(m.Get("seconds")) ?? 0, Median = (fps == null ? null : Num(fps.Get("median"))) ?? 0,
            Console = m.Get("console") as string, RayTracing = m.Get("ray_tracing") as string,
            Running = up == null ? null : up.Get("running") as string, Mode = up == null ? null : up.Get("mode") as string,
            RenderWidth = Side(m,"render","width"), RenderHeight = Side(m,"render","height"),
            OutputWidth = Side(m,"output","width"), OutputHeight = Side(m,"output","height"),
            Generating = m.Get("frame_generation") is Dictionary<string,object>,
            TitleRate = Num(m.Get("title_rate")), Cap = Num(m.Get("frame_rate_cap")),
        };
        return b.Seconds >= Least && b.Median > 0 ? b : null;
    }
    static double? Num(object v) {
        if (v == null || v is string || v is bool || !(v is IConvertible)) return null;
        double d;
        try { d = Convert.ToDouble(v,CultureInfo.InvariantCulture); } catch (InvalidCastException) { return null; } catch (OverflowException) { return null; }
        return Double.IsNaN(d) || Double.IsInfinity(d) ? (double?)null : d;
    }
    static int Side(Dictionary<string,object> m,string block,string key) {
        var n = Num((m.Get(block) as Dictionary<string,object>).Get(key));
        return n.HasValue && n.Value >= 1 && n.Value <= 100000 ? (int)n.Value : 0;
    }
    internal double RenderPixels {
        get {
            if (RenderWidth > 0 && RenderHeight > 0) return (double)RenderWidth * RenderHeight;
            if (OutputWidth <= 0 || OutputHeight <= 0) return 0;
            double part = Running == "dlss" || Running == "fsr" || Running == "xess" ? OutputShapes.ModePart(Mode ?? "dlaa",null) : 2.0 / 3;
            return OutputWidth * part * OutputHeight * part;
        }
    }
    internal double Ceiling {
        get {
            double most = Double.MaxValue;
            if (TitleRate.HasValue && TitleRate.Value > 0) most = TitleRate.Value;
            if (!Generating && Cap.HasValue && Cap.Value > 0) most = Math.Min(most,Cap.Value);
            return most;
        }
    }
}

internal static class ScalingAdvice {
    internal const double SeriesXTarget = 45, ConsoleTarget = 30;
    internal const double FgLeast = 40;
    internal const double Step = 1.10, StepFloor = 30;
    internal const int LeastLines = 720;
    internal static readonly string[] Order = {"dlaa","quality","balanced","performance"};
    internal const double ReferencePixels = 1706.0 * 960;
    internal const double Fast = 0.05, Middle = 0.15, Other = 0.30;
    internal const double Laptop = 0.9;

    internal sealed class Family {
        internal string Name;
        internal double Base, Exponent;
        internal Family(string name,double baseFps,double exponent) { Name = name; Base = baseFps; Exponent = exponent; }
    }
    static readonly KeyValuePair<Regex,Family>[] Families = new[]{
        F(@"RTX\s*5090","RTX 5090",57,Fast), F(@"RTX\s*5080","RTX 5080",48,Fast), F(@"RTX\s*4090","RTX 4090",45,Fast), F(@"RTX\s*4080","RTX 4080",44,Fast),
        F(@"RTX\s*5070\s*Ti","RTX 5070 Ti",31,Middle), F(@"RTX\s*5070","RTX 5070",28,Middle), F(@"RTX\s*4070\s*Ti","RTX 4070 Ti",31,Middle),
        F(@"RTX\s*4070","RTX 4070",29,Middle), F(@"RTX\s*3090","RTX 3090",32,Middle), F(@"RTX\s*3080","RTX 3080",29,Middle),
        F(@"RX\s*7900","RX 7900",35,Middle), F(@"RX\s*9070","RX 9070",26,Middle), F(@"RX\s*7800","RX 7800",26,Middle),
        F(@"RTX\s*5060\s*Ti","RTX 5060 Ti",26,Other), F(@"RTX\s*4060\s*Ti","RTX 4060 Ti",24,Other), F(@"RTX\s*5060","RTX 5060",23,Other),
        F(@"RTX\s*4060","RTX 4060",20,Other), F(@"RTX\s*3070","RTX 3070",29,Other), F(@"RTX\s*3060\s*Ti","RTX 3060 Ti",24,Other),
        F(@"RTX\s*3060","RTX 3060",17,Other), F(@"RTX\s*3050","RTX 3050",13,Other), F(@"RTX\s*2080\s*Ti","RTX 2080 Ti",28,Other),
        F(@"RTX\s*20[78]0","RTX 2070",23,Other), F(@"RTX\s*2060","RTX 2060",20,Other),
        F(@"RX\s*7700","RX 7700",22,Other), F(@"RX\s*7600","RX 7600",25,Other), F(@"RX\s*6[89][05]0","RX 6800",22,Other),
        F(@"RX\s*67[05]0","RX 6700",17,Other), F(@"RX\s*66[05]0","RX 6600",16,Other),
        F(@"Arc.*A770","Arc A770",17,Other), F(@"Arc.*A750","Arc A750",16,Other), F(@"Arc.*B580","Arc B580",19,Other), F(@"Arc.*B570","Arc B570",17,Other),
    };
    static KeyValuePair<Regex,Family> F(string pattern,string name,double baseFps,double exponent) {
        return new KeyValuePair<Regex,Family>(new Regex(pattern + @"\b",RegexOptions.IgnoreCase | RegexOptions.CultureInvariant),new Family(name,baseFps,exponent));
    }
    internal static bool IsLaptop(Gpu g) {
        string name = g == null ? "" : g.name ?? "";
        return Regex.IsMatch(name,@"\b(Laptop|Mobile|Max-Q)\b|\bRX\s*[5-9][0-9]{3}[MS]\b",RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
    }
    internal static Family FamilyOf(Gpu g,string tier) {
        string name = g == null ? "" : g.name ?? "";
        bool laptop = IsLaptop(g);
        foreach (var pair in Families)
            if (pair.Key.IsMatch(name)) {
                var f = pair.Value;
                return laptop ? new Family(f.Name + " laptop",f.Base * Laptop,f.Exponent) : f;
            }
        return new Family("unknown",tier == "high" ? 30 : tier == "medium" ? 25 : tier == "low" ? 20 : 16,Other);
    }
    internal static double TargetOf(string console,string frameRate) { return console == "series-x" && frameRate == "60" ? SeriesXTarget : ConsoleTarget; }

    internal sealed class Advice {
        internal string Mode, FrameGeneration;
        internal double Base;
        internal bool Measured;
        internal Dictionary<string,double> Bases;
    }
    internal static string[] ModesAt(int width,int height) {
        var modes = Order.Where(m => GraphicsSettings.RenderSizeAt(width,height,OutputShapes.ModePart(m,null))[1] >= LeastLines).ToArray();
        return modes.Length > 0 ? modes : new[]{"dlaa"};
    }
    static double Pixels(int width,int height,string mode) {
        var r = GraphicsSettings.RenderSizeAt(width,height,OutputShapes.ModePart(mode,null));
        return (double)r[0] * r[1];
    }
    internal static Dictionary<string,double> Bases(Family family,MeasuredBase measured,int width,int height,double cap) {
        var bases = new Dictionary<string,double>();
        foreach (string m in ModesAt(width,height)) bases[m] = BaseAt(family,measured,width,height,cap,m);
        return bases;
    }
    internal static double BaseAt(Family family,MeasuredBase measured,int width,int height,double cap,string mode) {
        double px = Pixels(width,height,mode);
        double b = measured != null && measured.RenderPixels > 0 ? Math.Min(measured.Ceiling,measured.Median * Math.Pow(measured.RenderPixels / px,family.Exponent))
            : family.Base * Math.Pow(ReferencePixels / px,family.Exponent);
        return Math.Min(cap,b);
    }
    internal static double Held(double target,double cap) { return cap <= target ? target - 1.5 : target; }
    internal static Advice Choose(Family family,MeasuredBase measured,int width,int height,double target,double cap,bool twoX,bool dlaa = true) {
        var a = new Advice { Measured = measured != null && measured.RenderPixels > 0 };
        a.Bases = Bases(family,measured,width,height,cap);
        var modes = ModesAt(width,height);
        if (!dlaa && modes.Length > 1) modes = modes.Where(m => m != "dlaa").ToArray();
        double held = Held(target,cap), floor = Math.Min(StepFloor,held);
        double lightest = a.Bases[modes[modes.Length - 1]];
        a.Mode = modes[modes.Length - 1];
        foreach (string m in modes) {
            double b = a.Bases[m];
            if (b >= held || (b >= floor && lightest < Step * b)) { a.Mode = m; break; }
        }
        a.Base = a.Bases[a.Mode];
        a.FrameGeneration = FrameGenerationFor(a.Base,target,twoX);
        return a;
    }
    internal static string FrameGenerationFor(double baseFps,double target,bool twoX) {
        return twoX && baseFps >= FgLeast && baseFps < target ? "2x" : "off";
    }
    internal static bool LowBase(MeasuredBase measured,long videoMemoryGiB) {
        if (measured != null) return measured.Median < 30;
        return videoMemoryGiB > 0 && videoMemoryGiB <= 8;
    }
}
}
