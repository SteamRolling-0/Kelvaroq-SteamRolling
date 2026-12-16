// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Reflection;
using System.Security.Cryptography;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Media;
using System.Windows.Media.Animation;
using Path = System.Windows.Shapes.Path;

namespace Kelvaroq {
internal static class Theme {
    internal static readonly FontFamily Display, Text, Mono, Pixel;
    internal static readonly FontFamily DisplayPlain, TextPlain, MonoPlain;
    static readonly string[] fontFiles = {"PlusJakartaSans-Regular.ttf","PlusJakartaSans-Medium.ttf","PlusJakartaSans-SemiBold.ttf",
        "PlusJakartaSans-Bold.ttf","JetBrainsMono-Medium.ttf","Silkscreen-Regular.ttf"};
    internal const string ChineseFaces = "Microsoft YaHei UI, Microsoft YaHei, DengXian, SimHei, SimSun, Noto Sans CJK SC";
    static Theme() {
        string folder = FontFolder();
        Func<string,string,FontFamily> family = (name,fallback) => folder == null ? new FontFamily(fallback) :
            new FontFamily(new Uri(folder + System.IO.Path.DirectorySeparatorChar),"./#" + name + ", " + fallback);
        Func<string,string> fallbackNames = role => Tokens.Text("font." + role + ".fallback") +
            (InterfaceLanguages.Extended && role != "pixel" ? ", " + ChineseFaces : "");
        Func<string,FontFamily> face = role => family(Tokens.Text("font." + role + ".family"),fallbackNames(role));
        Display = face("display"); Text = face("text"); Mono = face("mono"); Pixel = face("pixel");
        Func<string,FontFamily> plain = role => new FontFamily(fallbackNames(role));
        DisplayPlain = plain("display"); TextPlain = plain("text"); MonoPlain = plain("mono");
    }
    static string FontFolder() {
        try {
            var assembly = Assembly.GetExecutingAssembly();
            byte[][] data = new byte[fontFiles.Length][];
            using (var sha = SHA256.Create()) {
                for (int i = 0; i < fontFiles.Length; i++) {
                    using (var stream = assembly.GetManifestResourceStream(fontFiles[i])) {
                        if (stream == null) return null;
                        var copy = new MemoryStream(); stream.CopyTo(copy); data[i] = copy.ToArray();
                    }
                    sha.TransformBlock(data[i],0,data[i].Length,null,0);
                }
                sha.TransformFinalBlock(new byte[0],0,0);
                string id = BitConverter.ToString(sha.Hash,0,6).Replace("-","").ToLowerInvariant();
                foreach (string root in new[]{LocalFolder(),System.IO.Path.GetTempPath()}) {
                    if (String.IsNullOrEmpty(root)) continue;
                    try {
                        string dir = System.IO.Path.Combine(root,"Kelvaroq","fonts",id);
                        Directory.CreateDirectory(dir);
                        for (int i = 0; i < fontFiles.Length; i++) {
                            string file = System.IO.Path.Combine(dir,fontFiles[i]);
                            if (File.Exists(file) && new FileInfo(file).Length == data[i].Length) continue;
                            string part = file + ".part";
                            File.WriteAllBytes(part,data[i]);
                            if (File.Exists(file)) File.Delete(file);
                            File.Move(part,file);
                        }
                        return dir;
                    } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is NotSupportedException)) throw; }
                }
            }
        } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is NotSupportedException || e is ArgumentException)) throw; }
        return null;
    }
    static string LocalFolder() {
        string profile = Environment.GetEnvironmentVariable("KELVAROQ_PROFILE_DIR");
        if (!String.IsNullOrWhiteSpace(profile) && System.IO.Path.IsPathRooted(profile.Trim())) return System.IO.Path.Combine(profile.Trim(),"Local");
        return Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
    }
    internal static string Xaml(string text,string assembly) {
        text = text.Replace("@ASSEMBLY@",assembly);
        return System.Text.RegularExpressions.Regex.Replace(text,@"\{\{(ms:)?([A-Za-z0-9.]+)\}\}",m => {
            if (m.Groups[1].Success) return TimeSpan.FromMilliseconds(Tokens.Number(m.Groups[2].Value)).ToString("c",CultureInfo.InvariantCulture);
            object value = Tokens.Get(m.Groups[2].Value);
            var map = value as Dictionary<string,object>;
            if (map != null && map.ContainsKey("value")) value = map["value"];
            return Convert.ToString(value,CultureInfo.InvariantCulture);
        });
    }

    internal static Cuts Corner(string kind) {
        switch (Tokens.Text("shape.cutCorner." + kind)) {
            case "topLeft": return Cuts.TopLeft;
            case "topRight": return Cuts.TopRight;
            case "bottomLeft": return Cuts.BottomLeft;
            case "bottomRight": return Cuts.BottomRight;
            default: throw new InvalidOperationException("design/tokens.json: shape.cutCorner." + kind + " names no corner");
        }
    }
    internal static double RingRoom { get { return Tokens.Number("shape.focusRing.offset") + Tokens.Number("shape.focusRing.width"); } }
    internal static void RoomForRings(FrameworkElement scroll,FrameworkElement content) {
        double room = RingRoom; var outer = scroll.Margin; var inner = content.Margin;
        scroll.Margin = new Thickness(outer.Left - room,outer.Top - room,outer.Right - room,outer.Bottom - room);
        content.Margin = new Thickness(inner.Left + room,inner.Top + room,inner.Right + room,inner.Bottom + room);
    }
    internal static Chamfer Cut(string kind) { return new Chamfer { Cut = Tokens.Number("shape.cut." + kind), Corner = Corner(kind) }; }
    internal static FrameworkElement Dot(Brush color,bool large = false) {
        double size = Tokens.Number(large ? "shape.dot.large" : "shape.dot.size");
        return new Border { Width = size, Height = size, Background = color, VerticalAlignment = VerticalAlignment.Center, SnapsToDevicePixels = true };
    }
    const int CornerPreference = 33, DoNotRound = 1;
    [System.Runtime.InteropServices.DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(IntPtr hwnd,int attr,ref int value,int size);
    internal static void SquareWindow(IntPtr hwnd) {
        if (hwnd == IntPtr.Zero || Tokens.Number("shape.radius") != 0) return;
        int value = DoNotRound;
        DwmSetWindowAttribute(hwnd,CornerPreference,ref value,4);
    }

    static readonly Dictionary<string,double> lifts = new Dictionary<string,double>();
    internal static double TextLift(FontFamily family,FontWeight weight,double size) {
        string key = family.Source + "|" + weight + "|" + size.ToString(CultureInfo.InvariantCulture);
        double lift;
        if (lifts.TryGetValue(key,out lift)) return lift;
        var face = new Typeface(family,FontStyles.Normal,weight,FontStretches.Normal);
        Func<string,FormattedText> measure = s => new FormattedText(s,CultureInfo.InvariantCulture,FlowDirection.LeftToRight,face,size,Brushes.Black,1.0);
        var x = measure("x"); var caps = measure("H");
        double xTop = x.BuildGeometry(new Point()).Bounds.Top, capTop = caps.BuildGeometry(new Point()).Bounds.Top;
        double middle = ((xTop + capTop) / 2 + x.Baseline) / 2;
        lift = Math.Max(0,middle - x.Height / 2 + Tokens.Number("font.text.lift") * size);
        if (Double.IsNaN(lift) || Double.IsInfinity(lift)) lift = 0;
        lifts[key] = lift;
        return lift;
    }
    internal static void Lift(FrameworkElement fe) {
        var presenter = fe as ContentPresenter;
        if (presenter != null && !(presenter.Content is string)) { fe.RenderTransform = Transform.Identity; return; }
        double size = TextElement.GetFontSize(fe);
        double lift = TextLift(TextElement.GetFontFamily(fe),TextElement.GetFontWeight(fe),size);
        double scale = VisualTreeHelper.GetDpi(fe).DpiScaleY;
        double device = Math.Round(lift * scale);
        fe.RenderTransform = device <= 0 ? Transform.Identity : new TranslateTransform(0,-device / scale);
    }

    internal static readonly Geometry Mark = Frozen("M941,179 H684 L425,405 L496,179 H292 L82,842 H274 L336,671 L271,610 L529,539 L384,703 L527,845 H825 L547,537 Z");
    static Geometry Frozen(string data) { var g = Geometry.Parse(data); g.Freeze(); return g; }
    internal static FrameworkElement Logo(double height,Brush fill) {
        return new Path { Data = Mark, Fill = fill, Height = height, Width = Math.Round(height * 884 / 692), Stretch = Stretch.Uniform,
            VerticalAlignment = VerticalAlignment.Center, SnapsToDevicePixels = true };
    }
    internal static FrameworkElement Slant(Brush fill,double width = 0,double height = 0) {
        if (width <= 0) width = Tokens.Number("shape.slant.width");
        if (height <= 0) height = Tokens.Number("shape.slant.height");
        var g = new PathGeometry();
        var f = new PathFigure { StartPoint = new Point(height,0), IsClosed = true, IsFilled = true };
        f.Segments.Add(new PolyLineSegment(new[]{ new Point(width,0), new Point(width - height,height), new Point(0,height) },false));
        g.Figures.Add(f); g.Freeze();
        return new Path { Data = g, Fill = fill, Width = width, Height = height, VerticalAlignment = VerticalAlignment.Center };
    }
    internal static FrameworkElement Tab(Brush fill,double width = 0,double height = 0) {
        if (width <= 0) width = Tokens.Number("shape.tab.width");
        if (height <= 0) height = Tokens.Number("shape.tab.height");
        var g = new PathGeometry();
        var f = new PathFigure { StartPoint = new Point(0,0), IsClosed = true, IsFilled = true };
        f.Segments.Add(new PolyLineSegment(new[]{ new Point(width,0), new Point(width - height,height), new Point(0,height) },false));
        g.Figures.Add(f); g.Freeze();
        return new Path { Data = g, Fill = fill, Width = width, Height = height, HorizontalAlignment = HorizontalAlignment.Left,
            VerticalAlignment = VerticalAlignment.Top, IsHitTestVisible = false };
    }
    internal static FrameworkElement Kicker(string text,Brush bar,Brush ink,System.Globalization.CultureInfo culture) {
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        row.Children.Add(Slant(bar));
        row.Children.Add(new TextBlock { Text = text.ToUpper(culture), FontFamily = Mono, FontSize = 12, Foreground = ink,
            Margin = new Thickness(10,0,0,0), VerticalAlignment = VerticalAlignment.Center });
        return row;
    }
    internal static Grid ActionContent(FrameworkElement lead,string label,string sub,Brush ink,Brush subInk,bool large,bool wide,CultureInfo culture) {
        var row = new Grid { Margin = new Thickness(large ? 16 : 14,0,large ? 26 : 22,0), VerticalAlignment = VerticalAlignment.Center };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        lead.VerticalAlignment = VerticalAlignment.Center; lead.Margin = new Thickness(0,0,12,0);
        row.Children.Add(lead);
        var words = new StackPanel { VerticalAlignment = VerticalAlignment.Center }; Grid.SetColumn(words,1);
        words.Children.Add(new TextBlock { Text = label.ToUpper(culture), FontFamily = Display, FontWeight = FontWeights.Bold,
            FontSize = Tokens.Number(large ? (wide ? "size.playLabelWide" : "size.playLabel") : "size.playLabel") - (large ? 0 : 1.5), Foreground = ink, TextTrimming = TextTrimming.CharacterEllipsis });
        if (!String.IsNullOrEmpty(sub))
            words.Children.Add(new TextBlock { Text = sub, FontFamily = Mono, FontSize = Tokens.Number("size.playSub") - (large ? 0 : 0.5), Foreground = subInk,
                Margin = new Thickness(0,1,0,0), TextTrimming = TextTrimming.CharacterEllipsis, MaxWidth = large ? 300 : 260 });
        row.Children.Add(words);
        var content = new Grid();
        content.Children.Add(row);
        return content;
    }
    internal static FrameworkElement ActionIcon(string icon,Brush ink,bool filled,bool large) {
        double mark = large ? 34 : 30;
        return new Border { Width = mark, Height = mark, Background = Palette.Solid(Colors.White,filled ? 0.22 : 0.16),
            Child = Icons.Draw(icon,large ? 20 : 18,ink,filled ? ink : null) };
    }
    internal static FrameworkElement Spinner(double size,Brush stroke) {
        var icon = Icons.Draw("loader-circle",size,stroke);
        var turn = new RotateTransform(0,size / 2,size / 2);
        icon.RenderTransform = turn;
        Motion.Endless(turn,RotateTransform.AngleProperty,new DoubleAnimation(0,360,TimeSpan.FromMilliseconds(Tokens.Number("motion.spinner"))) { RepeatBehavior = RepeatBehavior.Forever },icon);
        return icon;
    }
}

internal static class Tokens {
    static Dictionary<string,object> root;
    static Dictionary<string,object> Root {
        get {
            if (root != null) return root;
            using (var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("tokens.json")) {
                if (stream == null) throw new InvalidOperationException("design/tokens.json is not in this program");
                using (var reader = new StreamReader(stream))
                    root = new System.Web.Script.Serialization.JavaScriptSerializer().Deserialize<Dictionary<string,object>>(reader.ReadToEnd());
            }
            return root;
        }
    }
    internal static object Get(string path) {
        object node = Root;
        foreach (string part in path.Split('.')) {
            var map = node as Dictionary<string,object>;
            if (map == null || !map.TryGetValue(part,out node)) throw new InvalidOperationException("design/tokens.json has no " + path);
        }
        return node;
    }
    internal static double Number(string path) { return Convert.ToDouble(Get(path),CultureInfo.InvariantCulture); }
    internal static string Text(string path) { return Convert.ToString(Get(path),CultureInfo.InvariantCulture); }
    internal static Dictionary<string,object> Map(string path) { return (Dictionary<string,object>)Get(path); }
    internal static Color Color(string hex) { return (Color)ColorConverter.ConvertFromString(hex); }
    internal static LinearGradientBrush Gradient(string name,Func<string,Color> named = null,Color[] colours = null) {
        var g = Map("gradient." + name);
        double angle = Convert.ToDouble(g["angle"],CultureInfo.InvariantCulture) * Math.PI / 180;
        double dx = Math.Sin(angle), dy = -Math.Cos(angle);
        var brush = new LinearGradientBrush { StartPoint = new Point(0.5 - dx / 2,0.5 - dy / 2), EndPoint = new Point(0.5 + dx / 2,0.5 + dy / 2) };
        int i = 0;
        foreach (object stop in (System.Collections.ArrayList)g["stops"]) {
            var pair = (System.Collections.ArrayList)stop;
            string c = (string)pair[0];
            var colour = colours != null && i < colours.Length ? colours[i] : c.StartsWith("#") || named == null ? Color(c) : named(c);
            brush.GradientStops.Add(new GradientStop(colour,Convert.ToDouble(pair[1],CultureInfo.InvariantCulture)));
            i++;
        }
        brush.Freeze();
        return brush;
    }
}

[Flags] public enum Cuts { None = 0, TopLeft = 1, TopRight = 2, BottomRight = 4, BottomLeft = 8 }

public sealed class Chamfer : Decorator {
    public static readonly DependencyProperty FillProperty = DependencyProperty.Register("Fill",typeof(Brush),typeof(Chamfer),
        new FrameworkPropertyMetadata(null,FrameworkPropertyMetadataOptions.AffectsRender));
    public static readonly DependencyProperty StrokeProperty = DependencyProperty.Register("Stroke",typeof(Brush),typeof(Chamfer),
        new FrameworkPropertyMetadata(null,FrameworkPropertyMetadataOptions.AffectsRender));
    public static readonly DependencyProperty StrokeThicknessProperty = DependencyProperty.Register("StrokeThickness",typeof(double),typeof(Chamfer),
        new FrameworkPropertyMetadata(1.0,FrameworkPropertyMetadataOptions.AffectsRender));
    public static readonly DependencyProperty CutProperty = DependencyProperty.Register("Cut",typeof(double),typeof(Chamfer),
        new FrameworkPropertyMetadata(0.0,FrameworkPropertyMetadataOptions.AffectsRender | FrameworkPropertyMetadataOptions.AffectsArrange));
    public static readonly DependencyProperty CornerProperty = DependencyProperty.Register("Corner",typeof(Cuts),typeof(Chamfer),
        new FrameworkPropertyMetadata(Cuts.BottomRight,FrameworkPropertyMetadataOptions.AffectsRender | FrameworkPropertyMetadataOptions.AffectsArrange));
    public static readonly DependencyProperty PaddingProperty = DependencyProperty.Register("Padding",typeof(Thickness),typeof(Chamfer),
        new FrameworkPropertyMetadata(new Thickness(0),FrameworkPropertyMetadataOptions.AffectsMeasure));
    public static readonly DependencyProperty ClipContentProperty = DependencyProperty.Register("ClipContent",typeof(bool),typeof(Chamfer),
        new FrameworkPropertyMetadata(false,FrameworkPropertyMetadataOptions.AffectsArrange));
    public Brush Fill { get { return (Brush)GetValue(FillProperty); } set { SetValue(FillProperty,value); } }
    public Brush Stroke { get { return (Brush)GetValue(StrokeProperty); } set { SetValue(StrokeProperty,value); } }
    public double StrokeThickness { get { return (double)GetValue(StrokeThicknessProperty); } set { SetValue(StrokeThicknessProperty,value); } }
    public double Cut { get { return (double)GetValue(CutProperty); } set { SetValue(CutProperty,value); } }
    public Cuts Corner { get { return (Cuts)GetValue(CornerProperty); } set { SetValue(CornerProperty,value); } }
    public Thickness Padding { get { return (Thickness)GetValue(PaddingProperty); } set { SetValue(PaddingProperty,value); } }
    public bool ClipContent { get { return (bool)GetValue(ClipContentProperty); } set { SetValue(ClipContentProperty,value); } }

    protected override Size MeasureOverride(Size available) {
        var p = Padding;
        double w = p.Left + p.Right, h = p.Top + p.Bottom;
        if (Child == null) return new Size(w,h);
        Child.Measure(new Size(Math.Max(0,available.Width - w),Math.Max(0,available.Height - h)));
        return new Size(Child.DesiredSize.Width + w,Child.DesiredSize.Height + h);
    }
    protected override Size ArrangeOverride(Size final) {
        if (Child == null) return final;
        var p = Padding;
        var inner = new Rect(p.Left,p.Top,Math.Max(0,final.Width - p.Left - p.Right),Math.Max(0,final.Height - p.Top - p.Bottom));
        Child.Arrange(inner);
        if (ClipContent) {
            var g = Outline(final,Cut,Corner,0).Clone();
            g.Transform = new TranslateTransform(-inner.X,-inner.Y);
            g.Freeze();
            Child.Clip = g;
        }
        return final;
    }
    protected override void OnRender(DrawingContext dc) {
        var stroke = Stroke; double t = stroke == null ? 0 : StrokeThickness;
        if (Fill == null && t <= 0) return;
        var pen = t > 0 ? new Pen(stroke,t) { LineJoin = PenLineJoin.Miter } : null;
        dc.DrawGeometry(Fill,pen,Outline(RenderSize,Cut,Corner,t / 2));
    }
    internal static Geometry Outline(Size size,double cut,Cuts corners,double inset) {
        double w = size.Width, h = size.Height;
        if (w <= 0 || h <= 0) return Geometry.Empty;
        double c = Math.Max(0,Math.Min(cut,Math.Min(w,h) / 2));
        double l = inset, t = inset, r = w - inset, b = h - inset;
        double k = inset * 0.4142;
        Func<Cuts,double> at = corner => (corners & corner) != 0 && c > 0 ? Math.Max(0,c - k) : 0;
        double tl = at(Cuts.TopLeft), tr = at(Cuts.TopRight), br = at(Cuts.BottomRight), bl = at(Cuts.BottomLeft);
        var g = new StreamGeometry();
        using (var ctx = g.Open()) {
            ctx.BeginFigure(new Point(l + tl,t),true,true);
            ctx.LineTo(new Point(r - tr,t),true,false);
            if (tr > 0) ctx.LineTo(new Point(r,t + tr),true,false);
            ctx.LineTo(new Point(r,b - br),true,false);
            if (br > 0) ctx.LineTo(new Point(r - br,b),true,false);
            ctx.LineTo(new Point(l + bl,b),true,false);
            if (bl > 0) ctx.LineTo(new Point(l,b - bl),true,false);
            ctx.LineTo(new Point(l,t + tl),true,false);
        }
        g.Freeze();
        return g;
    }
}

public static class Kit {
    public static readonly DependencyProperty CutProperty = DependencyProperty.RegisterAttached("Cut",typeof(double),typeof(Kit),new FrameworkPropertyMetadata(0.0));
    public static double GetCut(DependencyObject o) { return (double)o.GetValue(CutProperty); }
    public static void SetCut(DependencyObject o,double v) { o.SetValue(CutProperty,v); }
    public static readonly DependencyProperty IconBrushProperty = DependencyProperty.RegisterAttached("IconBrush",typeof(Brush),typeof(Kit),new FrameworkPropertyMetadata(null));
    public static Brush GetIconBrush(DependencyObject o) { return (Brush)o.GetValue(IconBrushProperty); }
    public static void SetIconBrush(DependencyObject o,Brush v) { o.SetValue(IconBrushProperty,v); }
    public static readonly DependencyProperty WashProperty = DependencyProperty.RegisterAttached("Wash",typeof(Brush),typeof(Kit),new FrameworkPropertyMetadata(null));
    public static Brush GetWash(DependencyObject o) { return (Brush)o.GetValue(WashProperty); }
    public static void SetWash(DependencyObject o,Brush v) { o.SetValue(WashProperty,v); }
    public static readonly DependencyProperty CenterTextProperty = DependencyProperty.RegisterAttached("CenterText",typeof(bool),typeof(Kit),
        new FrameworkPropertyMetadata(false,(d,e) => {
            var fe = d as FrameworkElement;
            if (fe == null || !(bool)e.NewValue) return;
            fe.Loaded += delegate { Theme.Lift(fe); };
            if (fe.IsLoaded) Theme.Lift(fe);
        }));
    public static bool GetCenterText(DependencyObject o) { return (bool)o.GetValue(CenterTextProperty); }
    public static void SetCenterText(DependencyObject o,bool v) { o.SetValue(CenterTextProperty,v); }
}
}
