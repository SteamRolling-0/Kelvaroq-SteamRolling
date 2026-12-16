// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Peers;
using System.Windows.Controls;
using System.Windows.Media;

namespace Kelvaroq {
internal static class BrandMarks {
    const string Start = @"(?<![a-z0-9_])", End = @"(?![a-z0-9_])";
    const string Space = @"[\t\n\v\f\r \u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000\ufeff]";
    const string Spaces = "\t\n\v\f\r \u00a0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u2028\u2029\u202f\u205f\u3000\ufeff";
    static readonly Dictionary<string,string> Pci = new Dictionary<string,string> { {"10de","nvidia"}, {"1002","amd"}, {"1022","amd"}, {"8086","intel"} };
    static readonly Regex PciId = new Regex(@"^(?:0x)?([0-9a-f]{4})\z",RegexOptions.CultureInvariant);
    static readonly Regex PciVen = new Regex(@"ven_([0-9a-f]{4})",RegexOptions.CultureInvariant);
    static readonly Regex Signs = new Regex(@"\((tm|r)\)|[\u2122\u00ae]",RegexOptions.CultureInvariant);
    static readonly Regex NvidiaWord = Word("nvidia"), AmdWord = Word("amd|ati|advanced micro devices"), IntelWord = Word("intel");
    static readonly Regex AmdName = Word("amd|advanced micro devices");
    static readonly Regex NvidiaFamily = Word("geforce|quadro|tesla|titan|rtx|gtx");
    static readonly Regex AmdFamily = Word("radeon|ryzen|threadripper|epyc|athlon|phenom");
    static readonly Regex IntelFamily = Word("core{S}+(i[3579]|ultra)|xeon|pentium|celeron|iris|(u?hd){S}+graphics");
    static readonly Regex IntelArc = new Regex(Start + "arc{S}+[ab][0-9]".Replace("{S}",Space),RegexOptions.CultureInvariant);
    static readonly Regex LinuxName = Word("linux|steamos|ubuntu|debian|fedora|arch|manjaro|mint|pop!?_?os|opensuse|nixos|bazzite|cachyos|endeavouros|gentoo");
    static readonly Regex WindowsName = Word("windows|microsoft");
    static Regex Word(string words) { return new Regex(Start + "(" + words.Replace("{S}",Space) + ")" + End,RegexOptions.CultureInvariant); }

    static string FromVendor(object vendor) {
        if (vendor == null) return null;
        string brand;
        if (!(vendor is string)) {
            if (!(vendor is int || vendor is long || vendor is uint || vendor is short || vendor is ushort || vendor is byte)) return null;
            return Pci.TryGetValue(Convert.ToInt64(vendor,CultureInfo.InvariantCulture).ToString("x",CultureInfo.InvariantCulture).PadLeft(4,'0'),out brand) ? brand : null;
        }
        if ((string)vendor == "") return null;
        string v = ((string)vendor).Trim(Spaces.ToCharArray()).ToLowerInvariant();
        var id = PciId.Match(v);
        if (!id.Success) id = PciVen.Match(v);
        if (id.Success) return Pci.TryGetValue(id.Groups[1].Value,out brand) ? brand : null;
        if (NvidiaWord.IsMatch(v)) return "nvidia";
        if (AmdWord.IsMatch(v)) return "amd";
        if (IntelWord.IsMatch(v)) return "intel";
        return null;
    }
    static string FromName(string name) {
        if (String.IsNullOrEmpty(name)) return null;
        string n = Signs.Replace(name.ToLowerInvariant()," ");
        if (NvidiaWord.IsMatch(n)) return "nvidia";
        if (AmdName.IsMatch(n)) return "amd";
        if (IntelWord.IsMatch(n)) return "intel";
        if (NvidiaFamily.IsMatch(n)) return "nvidia";
        if (AmdFamily.IsMatch(n)) return "amd";
        if (IntelFamily.IsMatch(n) || IntelArc.IsMatch(n)) return "intel";
        return null;
    }
    internal static string HardwareBrand(string name,object vendor = null) { return FromVendor(vendor) ?? FromName(name); }
    internal static string OsBrand(string name,bool onLinux) {
        if (onLinux) return "linux";
        if (String.IsNullOrEmpty(name)) return null;
        string n = name.ToLowerInvariant();
        if (LinuxName.IsMatch(n)) return "linux";
        if (WindowsName.IsMatch(n)) return "windows";
        return null;
    }

    [DllImport("kernel32.dll",CharSet = CharSet.Unicode,ExactSpelling = true)]
    static extern IntPtr GetModuleHandleW(string name);
    [DllImport("kernel32.dll",CharSet = CharSet.Ansi,ExactSpelling = true,BestFitMapping = false,ThrowOnUnmappableChar = true)]
    static extern IntPtr GetProcAddress(IntPtr module,string name);
    static bool? onLinux;
    internal static bool OnLinux {
        get {
            if (!onLinux.HasValue) {
                try {
                    IntPtr ntdll = GetModuleHandleW("ntdll.dll");
                    onLinux = ntdll != IntPtr.Zero && GetProcAddress(ntdll,"wine_get_version") != IntPtr.Zero;
                } catch (EntryPointNotFoundException) { onLinux = false; }
                  catch (DllNotFoundException) { onLinux = false; }
            }
            return onLinux.Value;
        }
        set { onLinux = value; }
    }

    internal const string File = "brand-marks.json";
    internal sealed class Mark {
        internal string Key, Name, Path;
        internal bool Logo;
        internal double[] Box;
        internal double Height;
        Geometry geometry;
        internal Geometry Geometry {
            get {
                if (geometry == null) {
                    var g = System.Windows.Media.Geometry.Parse("F1 " + Path).Clone();
                    g.Transform = new TranslateTransform(-Box[0],-Box[1]);
                    g.Freeze();
                    geometry = g;
                }
                return geometry;
            }
        }
        internal double HeightAt(double icon) { return Height * icon / 16; }
        internal double WidthAt(double icon) { return HeightAt(icon) * Box[2] / Box[3]; }
    }
    static Dictionary<string,Mark> marks;
    internal static Dictionary<string,Mark> Marks { get { if (marks == null) marks = Read(Resource()); return marks; } }
    internal static string Resource() {
        using (var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream(File)) {
            if (stream == null) return null;
            using (var reader = new System.IO.StreamReader(stream,System.Text.Encoding.UTF8)) return reader.ReadToEnd();
        }
    }
    internal static Dictionary<string,Mark> Read(string json) {
        var found = new Dictionary<string,Mark>();
        if (String.IsNullOrEmpty(json)) return found;
        Dictionary<string,object> all;
        try { all = Files.Json.Deserialize<Dictionary<string,object>>(json).Get("marks") as Dictionary<string,object>; }
        catch (ArgumentException) { return found; }
        catch (InvalidOperationException) { return found; }
        if (all == null) return found;
        foreach (var pair in all) {
            var m = pair.Value as Dictionary<string,object>;
            if (m == null) continue;
            var box = m.Get("box") as IEnumerable;
            double[] numbers;
            try { numbers = box == null || box is string ? null : box.Cast<object>().Select(x => Convert.ToDouble(x,CultureInfo.InvariantCulture)).ToArray(); }
            catch (FormatException) { continue; }
            catch (InvalidCastException) { continue; }
            object height = m.Get("height");
            var mark = new Mark { Key = pair.Key, Name = m.Get("name") as string, Path = m.Get("d") as string, Logo = m.Get("logo") is bool && (bool)m.Get("logo"), Box = numbers,
                Height = height is int || height is decimal || height is double ? Convert.ToDouble(height,CultureInfo.InvariantCulture) : 0 };
            if (String.IsNullOrEmpty(mark.Name) || String.IsNullOrEmpty(mark.Path) || numbers == null || numbers.Length != 4 || numbers[2] <= 0 || numbers[3] <= 0 || mark.Height <= 0) continue;
            found[pair.Key] = mark;
        }
        return found;
    }
    internal static string Shown(string text,string brand) {
        if (String.IsNullOrEmpty(text) || !(brand == "nvidia" || brand == "amd" || brand == "intel")) return text;
        Mark m;
        if (!Marks.TryGetValue(brand,out m)) return text;
        return Regex.Replace(text,"^" + Regex.Escape(m.Name) + Space + "+","",RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
    }

    internal const double IconSize = 15;
    internal const double Slot = 40, Gap = 8;
    internal const double TextSize = 10, TextSpacing = 0.06;
    internal static FrameworkElement Draw(string brand,Brush ink,Brush secondary,FontFamily mono) {
        Mark m;
        return brand != null && Marks.TryGetValue(brand,out m) ? Draw(m,ink,secondary,mono) : null;
    }
    internal static FrameworkElement Draw(Mark m,Brush ink,Brush secondary,FontFamily mono) {
        FrameworkElement shown;
        if (m.Logo) {
            var path = new System.Windows.Shapes.Path { Data = m.Geometry, Fill = ink, Width = m.Box[2], Height = m.Box[3], Stretch = Stretch.None };
            shown = new Logo { Width = m.WidthAt(IconSize), Height = m.HeightAt(IconSize), Child = path, Stretch = Stretch.Fill, SnapsToDevicePixels = true };
        } else shown = new Caps(m.Name.ToUpperInvariant(),mono,TextSize,FontWeight.FromOpenTypeWeight(600),TextSpacing,secondary);
        shown.HorizontalAlignment = HorizontalAlignment.Left; shown.VerticalAlignment = VerticalAlignment.Center;
        AutomationProperties.SetName(shown,m.Name);
        return shown;
    }
    internal sealed class Logo : Viewbox {
        protected override AutomationPeer OnCreateAutomationPeer() { return new Peer(this,AutomationControlType.Image); }
    }
    internal sealed class Caps : FrameworkElement {
        internal readonly string Text;
        internal readonly double Em;
        internal readonly Typeface Face;
        internal readonly Brush Ink;
        readonly double spacing;
        FormattedText[] letters;
        double pixels;
        internal Caps(string text,FontFamily family,double size,FontWeight weight,double spacing,Brush ink) {
            Text = text; Em = size; this.spacing = spacing * size; Ink = ink;
            Face = new Typeface(family,FontStyles.Normal,weight,FontStretches.Normal);
        }
        FormattedText[] Letters() {
            double dip = VisualTreeHelper.GetDpi(this).PixelsPerDip;
            if (letters == null || dip != pixels) {
                pixels = dip;
                letters = Text.Select(c => new FormattedText(c.ToString(),CultureInfo.InvariantCulture,FlowDirection.LeftToRight,Face,Em,Ink,dip)).ToArray();
            }
            return letters;
        }
        protected override Size MeasureOverride(Size available) {
            double width = 0, height = 0;
            foreach (var l in Letters()) { width += l.WidthIncludingTrailingWhitespace + spacing; height = Math.Max(height,l.Height); }
            return new Size(width,height);
        }
        protected override void OnRender(DrawingContext dc) {
            double x = 0;
            foreach (var l in Letters()) { dc.DrawText(l,new Point(x,0)); x += l.WidthIncludingTrailingWhitespace + spacing; }
        }
        protected override void OnDpiChanged(DpiScale oldDpi,DpiScale newDpi) { letters = null; InvalidateMeasure(); InvalidateVisual(); }
        protected override AutomationPeer OnCreateAutomationPeer() { return new Peer(this,AutomationControlType.Text); }
    }
    sealed class Peer : FrameworkElementAutomationPeer {
        readonly AutomationControlType type;
        internal Peer(FrameworkElement owner,AutomationControlType type) : base(owner) { this.type = type; }
        protected override AutomationControlType GetAutomationControlTypeCore() { return type; }
        protected override string GetClassNameCore() { return "BrandMark"; }
    }
}

internal sealed partial class Shell {
    FrameworkElement BrandMark(string brand,Brush ink) { return BrandMarks.Draw(brand,ink,P("Muted"),Mono); }
    DockPanel Branded(TextBlock name,string brand,bool column = false) {
        if (String.IsNullOrEmpty(name.Text)) name.Text = "—";
        var row = new DockPanel { VerticalAlignment = VerticalAlignment.Center };
        var mark = BrandMark(brand,name.Foreground);
        if (column || mark != null) {
            var slot = new Border { MinWidth = column ? BrandMarks.Slot : 0, MinHeight = BrandMarks.IconSize, Margin = new Thickness(0,0,BrandMarks.Gap,0),
                VerticalAlignment = VerticalAlignment.Center, Child = mark };
            DockPanel.SetDock(slot,Dock.Left); row.Children.Add(slot);
        }
        name.VerticalAlignment = VerticalAlignment.Center;
        row.Children.Add(name);
        return row;
    }
}
}
