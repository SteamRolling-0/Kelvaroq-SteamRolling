// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Kelvaroq {
internal sealed class PlayTint {
    internal readonly Color Lit, Fill, Lean;
    internal readonly Color LineOnLight;
    PlayTint(Color lit,Color fill,Color lean,Color lineOnLight) { Lit = lit; Fill = fill; Lean = lean; LineOnLight = lineOnLight; }
    internal Color Line(bool dark) { return dark ? Fill : LineOnLight; }
    internal Color[] Stops { get { return new[]{ Lit, Fill, Lean }; } }
    internal Brush Gradient() { return Tokens.Gradient("accentFill",null,Stops); }

    internal static PlayTint From(BitmapSource cover) {
        var vivid = Dominant(cover);
        return vivid.HasValue ? Fit(vivid.Value) : null;
    }
    internal static PlayTint FromColor(Color c) {
        var vivid = Dominant(new byte[]{ c.B, c.G, c.R, 255 },1);
        return vivid.HasValue ? Fit(vivid.Value) : null;
    }

    internal static Color? Dominant(BitmapSource cover) {
        if (cover == null || cover.PixelWidth < 1 || cover.PixelHeight < 1) return null;
        double scale = Math.Min(1,Tokens.Number("tint.sample") / Math.Max(cover.PixelWidth,cover.PixelHeight));
        BitmapSource small = scale < 1 ? new TransformedBitmap(cover,new ScaleTransform(scale,scale)) : cover;
        var bgra = new FormatConvertedBitmap(small,PixelFormats.Bgra32,null,0);
        int w = bgra.PixelWidth, h = bgra.PixelHeight;
        var pixels = new byte[w * h * 4];
        bgra.CopyPixels(pixels,w * 4,0);
        return Dominant(pixels,w * h);
    }
    internal static Color? Dominant(byte[] bgra,int count) {
        int hues = (int)Tokens.Number("tint.hues");
        double dark = Tokens.Number("tint.ignore.dark"), light = Tokens.Number("tint.ignore.light"),
            grey = Tokens.Number("tint.ignore.grey"), opaque = Tokens.Number("tint.ignore.alpha") * 255;
        var weight = new double[hues]; var r = new double[hues]; var g = new double[hues]; var b = new double[hues]; var votes = new int[hues];
        int seen = 0;
        for (int i = 0; i < count; i++) {
            if (bgra[i * 4 + 3] < opaque) continue;
            seen++;
            double B = bgra[i * 4] / 255.0, G = bgra[i * 4 + 1] / 255.0, R = bgra[i * 4 + 2] / 255.0;
            double max = Math.Max(R,Math.Max(G,B)), min = Math.Min(R,Math.Min(G,B)), chroma = max - min;
            if (max < dark || (max + min) / 2 > light || chroma / max < grey) continue;
            int bin = Math.Min(hues - 1,(int)(Hue(R,G,B,max,chroma) / 360 * hues));
            double vote = chroma;
            weight[bin] += vote; r[bin] += R * vote; g[bin] += G * vote; b[bin] += B * vote; votes[bin]++;
        }
        if (seen == 0) return null;
        int best = -1; double strongest = 0;
        for (int k = 0; k < hues; k++) {
            double around = weight[(k + hues - 1) % hues] + weight[k] + weight[(k + 1) % hues];
            if (around > strongest) { strongest = around; best = k; }
        }
        if (best < 0) return null;
        double wr = 0, wg = 0, wb = 0, ww = 0; int n = 0;
        foreach (int k in new[]{ (best + hues - 1) % hues, best, (best + 1) % hues }) { wr += r[k]; wg += g[k]; wb += b[k]; ww += weight[k]; n += votes[k]; }
        if (ww <= 0 || (double)n / seen < Tokens.Number("tint.minShare")) return null;
        return Color.FromRgb(Channel(wr / ww),Channel(wg / ww),Channel(wb / ww));
    }

    internal static PlayTint Fit(Color vivid) {
        double h, s, l; ToHsl(vivid,out h,out s,out l);
        s = Clamp(s,Range("tint.saturation",0),Range("tint.saturation",1));
        l = Clamp(l,Range("tint.lightness",0),Range("tint.lightness",1));
        var fill = Readable(h,s,l);
        var lit = Mix(fill,Colors.White,Tokens.Number("tint.lit"));
        if (!TextReads(lit)) { double lh, ls, ll; ToHsl(lit,out lh,out ls,out ll); lit = Readable(lh,ls,ll); }
        double turned = ((h + Tokens.Number("tint.lean")) % 360 + 360) % 360;
        var lean = Readable(turned,s,l);
        return new PlayTint(lit,fill,lean,OnLight(fill));
    }
    static Color Readable(double h,double s,double l) {
        double step = Tokens.Number("tint.step");
        for (; l < 1; l += step) { var c = FromHsl(h,s,l); if (TextReads(c)) return c; }
        return Colors.White;
    }
    internal static bool TextReads(Color fill) {
        double need = Tokens.Number("tint.textContrast");
        foreach (var ink in Inks()) {
            if (Contrast(ink,fill) < need || Contrast(Over(ink,Tokens.Number("tint.subAlpha"),fill),fill) < need) return false;
        }
        return true;
    }
    internal static IEnumerable<Color> Inks() {
        foreach (string theme in new[]{"dark","light"}) yield return Tokens.Color(Tokens.Text("color." + theme + ".accentInk.value"));
    }
    internal static Color[] LightSurfaces() {
        return new[]{ Tokens.Color(Tokens.Text("color.light.base.value")), Tokens.Color(Tokens.Text("color.light.surface.value")) };
    }
    internal static Color[] DarkSurfaces() {
        return new[]{ Tokens.Color(Tokens.Text("color.dark.base.value")), Tokens.Color(Tokens.Text("color.dark.surface.value")) };
    }
    static Color OnLight(Color fill) {
        double h, s, l; ToHsl(fill,out h,out s,out l);
        double need = Tokens.Number("tint.lineContrast"), step = Tokens.Number("tint.step");
        var under = LightSurfaces();
        for (; l > 0; l -= step) { var c = FromHsl(h,s,l); if (under.All(u => Contrast(c,u) >= need)) return c; }
        return Colors.Black;
    }

    internal static double Luminance(Color c) {
        Func<byte,double> linear = v => { double x = v / 255.0; return x <= 0.04045 ? x / 12.92 : Math.Pow((x + 0.055) / 1.055,2.4); };
        return 0.2126 * linear(c.R) + 0.7152 * linear(c.G) + 0.0722 * linear(c.B);
    }
    internal static double Contrast(Color a,Color b) {
        double x = Luminance(a), y = Luminance(b);
        return (Math.Max(x,y) + 0.05) / (Math.Min(x,y) + 0.05);
    }
    internal static Color Over(Color top,double alpha,Color under) { return Mix(under,top,alpha); }
    internal static Color Mix(Color a,Color b,double t) {
        return Color.FromRgb((byte)Math.Round(a.R + (b.R - a.R) * t),(byte)Math.Round(a.G + (b.G - a.G) * t),(byte)Math.Round(a.B + (b.B - a.B) * t));
    }
    static double Hue(double r,double g,double b,double max,double chroma) {
        double h = max == r ? (g - b) / chroma % 6 : max == g ? (b - r) / chroma + 2 : (r - g) / chroma + 4;
        h *= 60;
        return h < 0 ? h + 360 : h >= 360 ? h - 360 : h;
    }
    internal static void ToHsl(Color c,out double h,out double s,out double l) {
        double r = c.R / 255.0, g = c.G / 255.0, b = c.B / 255.0;
        double max = Math.Max(r,Math.Max(g,b)), min = Math.Min(r,Math.Min(g,b)), d = max - min;
        l = (max + min) / 2;
        s = d == 0 ? 0 : Clamp(d / (1 - Math.Abs(2 * l - 1)),0,1);
        h = d == 0 ? 0 : Hue(r,g,b,max,d);
    }
    internal static Color FromHsl(double h,double s,double l) {
        double c = (1 - Math.Abs(2 * l - 1)) * s, x = c * (1 - Math.Abs(h / 60 % 2 - 1)), m = l - c / 2;
        double r, g, b;
        if (h < 60) { r = c; g = x; b = 0; } else if (h < 120) { r = x; g = c; b = 0; } else if (h < 180) { r = 0; g = c; b = x; }
        else if (h < 240) { r = 0; g = x; b = c; } else if (h < 300) { r = x; g = 0; b = c; } else { r = c; g = 0; b = x; }
        return Color.FromRgb(Channel(r + m),Channel(g + m),Channel(b + m));
    }
    static byte Channel(double v) { return (byte)Math.Round(Clamp(v,0,1) * 255); }
    static double Clamp(double v,double low,double high) { return v < low ? low : v > high ? high : v; }
    static double Range(string path,int i) {
        return Convert.ToDouble(((System.Collections.ArrayList)Tokens.Get(path))[i],System.Globalization.CultureInfo.InvariantCulture);
    }
}

internal static class PlayTintChecks {
    static void Check(bool ok,string what) { if (!ok) throw new InvalidOperationException("playTint: " + what); }
    static byte[] Pixels(params Tuple<Color,int>[] parts) {
        var list = new List<byte>();
        foreach (var p in parts) for (int i = 0; i < p.Item2; i++) list.AddRange(new[]{ p.Item1.B, p.Item1.G, p.Item1.R, p.Item1.A });
        return list.ToArray();
    }
    static Tuple<Color,int> Part(string hex,int n) { return Tuple.Create(Tokens.Color(hex),n); }
    static double HueOf(Color c) { double h, s, l; PlayTint.ToHsl(c,out h,out s,out l); return h; }
    static double Apart(double a,double b) { double d = Math.Abs(a - b) % 360; return d > 180 ? 360 - d : d; }
    internal static void Run() {
        double text = Tokens.Number("tint.textContrast"), line = Tokens.Number("tint.lineContrast"), sub = Tokens.Number("tint.subAlpha");
        Check(Tokens.Number("tint.subInk") >= sub && Tokens.Number("tint.subInk") <= 1,"tint.subInk between tint.subAlpha and 1");
        double worstText = 99, worstLine = 99; int made = 0;
        for (int h = 0; h < 360; h += 5)
            foreach (double s in new[]{ 0.3, 0.45, 0.7, 1.0 })
                foreach (double l in new[]{ 0.18, 0.3, 0.45, 0.6, 0.75, 0.88 }) {
                    var source = PlayTint.FromHsl(h,s,l);
                    var vivid = PlayTint.Dominant(Pixels(Tuple.Create(source,16)),16);
                    if (!vivid.HasValue) continue;
                    var t = PlayTint.Fit(vivid.Value); made++;
                    foreach (var stop in t.Stops)
                        foreach (var ink in PlayTint.Inks()) {
                            worstText = Math.Min(worstText,Math.Min(PlayTint.Contrast(ink,stop),PlayTint.Contrast(PlayTint.Over(ink,sub,stop),stop)));
                        }
                    foreach (var u in PlayTint.LightSurfaces()) worstLine = Math.Min(worstLine,PlayTint.Contrast(t.Line(false),u));
                    foreach (var u in PlayTint.DarkSurfaces()) worstLine = Math.Min(worstLine,PlayTint.Contrast(t.Line(true),u));
                    if (s >= 0.45 && l >= 0.3 && l <= 0.75) Check(Apart(HueOf(t.Fill),h) <= 360.0 / Tokens.Number("tint.hues") + 2,"hue kept at " + h + "/" + s + "/" + l);
                }
        Check(made > 1200,"too few colours made: " + made);
        Check(worstText >= text,"text contrast " + worstText.ToString("0.00"));
        Check(worstLine >= line,"line contrast " + worstLine.ToString("0.00"));
        foreach (string hex in new[]{ "#000000", "#FFFFFF", "#808080", "#7A8088", "#060B17", "#F4F2EE", "#3A3D42" })
            Check(!PlayTint.Dominant(Pixels(Part(hex,64)),64).HasValue,"dull " + hex + " should keep the brand");
        Check(PlayTint.FromColor(Tokens.Color("#24456B")) == null || PlayTint.FromColor(Tokens.Color("#24456B")).Fill.A == 255,"backdrop colour");
        Check(!PlayTint.Dominant(Pixels(Part("#808080",97),Part("#D02030",3)),100).HasValue,"3 % of red in grey");
        var some = PlayTint.Dominant(Pixels(Part("#808080",70),Part("#D02030",30)),100);
        Check(some.HasValue && Apart(HueOf(some.Value),HueOf(Tokens.Color("#D02030"))) < 10,"30 % of red in grey");
        var won = PlayTint.Dominant(Pixels(Part("#1E46D2",40),Part("#D02030",25),Part("#000000",25),Part("#FFFFFF",10)),100);
        Check(won.HasValue && Apart(HueOf(won.Value),HueOf(Tokens.Color("#1E46D2"))) < 10,"blue over red");
        var red = PlayTint.Dominant(Pixels(Part("#E0102A",50),Part("#E0301A",50)),100);
        Check(red.HasValue && (HueOf(red.Value) < 15 || HueOf(red.Value) > 345),"reds across 0 degrees");
        Check(!PlayTint.Dominant(Pixels(Tuple.Create(Color.FromArgb(0,255,0,0),90),Part("#808080",10)),100).HasValue,"transparent pixels");
        int w = 640, hgt = 360; var big = new byte[w * hgt * 4];
        for (int i = 0; i < w * hgt; i++) { bool left = i % w < w * 0.6; big[i * 4] = (byte)(left ? 40 : 20); big[i * 4 + 1] = (byte)(left ? 180 : 20); big[i * 4 + 2] = (byte)(left ? 235 : 22); big[i * 4 + 3] = 255; }
        var bitmap = BitmapSource.Create(w,hgt,96,96,PixelFormats.Bgra32,null,big,w * 4); bitmap.Freeze();
        var gold = PlayTint.From(bitmap);
        Check(gold != null && Apart(HueOf(gold.Fill),HueOf(Color.FromRgb(235,180,40))) < 12,"bitmap: gold");
        Console.WriteLine("playTint: " + made + " colours, text contrast >= " + worstText.ToString("0.00") + " (need " + text + "), line >= " + worstLine.ToString("0.00") + " (need " + line + ")");
    }
}
}
