// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Data;
using System.Windows.Documents;
using System.Windows.Media;
using System.Windows.Shapes;

namespace Kelvaroq {
internal static partial class Icons {
    static readonly Dictionary<char,string> glyphs = new Dictionary<char,string> {
        {'\uE945',"zap"},
        {'\uE838',"folder-open"}, {'\uE8B7',"folder"}, {'\uE8DE',"folder-input"},
        {'\uE73E',"check"}, {'\uE711',"x"}, {'\uE710',"plus"},
        {'\uE7FC',"gamepad-2"}, {'\uE7E7',"gamepad-2"},
        {'\uE896',"download"}, {'\uE8B5',"import"}, {'\uE74E',"save"}, {'\uE724',"send"},
        {'\uE7F4',"monitor"}, {'\uE770',"app-window"}, {'\uE950',"gpu"}, {'\uE964',"memory-stick"},
        {'\uE9F5',"cpu"}, {'\uEDA2',"hard-drive"}, {'\uE706',"sun"},
        {'\uE768',"play"}, {'\uE769',"pause"}, {'\uE71A',"circle-stop"},
        {'\uE8A7',"external-link"}, {'\uE774',"globe"}, {'\uE943',"code"},
        {'\uE8C8',"copy"}, {'\uE7C3',"file-text"}, {'\uE8A5',"file-text"},
        {'\uE916',"timer"}, {'\uE787',"calendar"}, {'\uE81C',"rotate-ccw-clock"},
        {'\uE7BA',"triangle-exclamation-point"}, {'\uE783',"circle-exclamation-point"}, {'\uE9CE',"circle-question-mark"},
        {'\uE946',"info"}, {'\uE9D9',"activity"},
        {'\uE8F1',"library-big"}, {'\uE713',"settings"}, {'\uE721',"search"},
        {'\uE74D',"trash"}, {'\uE90F',"wrench"}, {'\uE8B9',"image"}, {'\uE72E',"lock"},
        {'\uE777',"rotate-ccw"}, {'\uE72C',"refresh-cw"}, {'\uE895',"refresh-ccw"},
        {'\uE72B',"arrow-left"}, {'\uE72A',"arrow-right"},
        {'\uE70E',"chevron-up"}, {'\uE70D',"chevron-down"}, {'\uE76C',"chevron-right"},
        {'\uE73F',"minimize-2"}, {'\uEC4A',"gauge"}, {'\uE765',"keyboard"}, {'\uE8DA',"folder-open"},
    };
    const char Named = '\u2063';
    internal static string Of(string name) { return Named + name; }
    internal static string NameOf(string glyph) {
        if (String.IsNullOrEmpty(glyph)) return null;
        if (glyph[0] == Named) { string name = glyph.Substring(1); return paths.ContainsKey(name) ? name : null; }
        string mapped;
        return glyph.Length == 1 && glyphs.TryGetValue(glyph[0],out mapped) ? mapped : null;
    }
    static readonly Dictionary<string,Geometry> parsed = new Dictionary<string,Geometry>();
    internal static Geometry Geometry(string name) {
        Geometry g;
        if (parsed.TryGetValue(name,out g)) return g;
        g = System.Windows.Media.Geometry.Parse(paths[name]); g.Freeze();
        parsed[name] = g;
        return g;
    }
    internal static FrameworkElement Draw(string name,double size,Brush stroke,Brush fill = null) {
        double weight = Math.Max(1.75,1.3 * 24 / Math.Max(8,size));
        var path = new Path { Data = Geometry(name), Stroke = stroke, Fill = fill, StrokeThickness = weight, Width = 24, Height = 24,
            StrokeStartLineCap = PenLineCap.Round, StrokeEndLineCap = PenLineCap.Round, StrokeLineJoin = PenLineJoin.Round, Stretch = Stretch.None };
        return new Viewbox { Width = size, Height = size, Child = path, Stretch = Stretch.Uniform, SnapsToDevicePixels = true };
    }
    static Path PathIn(FrameworkElement icon) { var box = icon as Viewbox; return box == null ? null : box.Child as Path; }
    internal static void Follow(FrameworkElement icon,object source,DependencyProperty property) {
        var path = PathIn(icon);
        if (path != null) path.SetBinding(Shape.StrokeProperty,new Binding { Path = new PropertyPath(property), Source = source });
    }
    internal static void Fill(FrameworkElement icon,Brush fill) { var path = PathIn(icon); if (path != null) path.Fill = fill; }
    static readonly FontFamily SystemGlyphs = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets");
    internal static TextBlock Text(string glyph,double size,Brush color) {
        var t = new TextBlock { FontSize = size, Foreground = color, VerticalAlignment = VerticalAlignment.Center };
        string name = NameOf(glyph);
        if (name == null) {
            t.Text = glyph ?? ""; t.FontFamily = SystemGlyphs;
            if (Motion.Still && !String.IsNullOrEmpty(glyph) && glyph[0] >= '\uE000' && glyph[0] <= '\uF8FF')
                Console.Error.WriteLine("icon without a Lucide match: U+" + ((int)glyph[0]).ToString("X4"));
            return t;
        }
        var icon = Draw(name,size,null);
        Follow(icon,t,TextBlock.ForegroundProperty);
        t.LineStackingStrategy = LineStackingStrategy.BlockLineHeight; t.LineHeight = size;
        t.Inlines.Add(new InlineUIContainer(icon) { BaselineAlignment = BaselineAlignment.Center });
        return t;
    }
}
}
