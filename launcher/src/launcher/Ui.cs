// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Media.Effects;

namespace Kelvaroq {
internal sealed class Palette {
    internal readonly bool Dark;
    readonly Dictionary<string,Color> colors = new Dictionary<string,Color>();
    readonly Dictionary<string,SolidColorBrush> brushes = new Dictionary<string,SolidColorBrush>();
    internal Palette(bool dark) {
        Dark = dark;
        foreach (var pair in Tokens.Map("color." + (dark ? "dark" : "light")))
            colors[Char.ToUpperInvariant(pair.Key[0]) + pair.Key.Substring(1)] = Tokens.Color((string)((Dictionary<string,object>)pair.Value)["value"]);
        colors["Panel"] = colors["Raised"];
    }
    internal Color this[string key] { get { return colors[key]; } }
    internal SolidColorBrush Brush(string key) {
        SolidColorBrush b;
        if (!brushes.TryGetValue(key,out b)) { b = new SolidColorBrush(colors[key]); b.Freeze(); brushes[key] = b; }
        return b;
    }
    internal static SolidColorBrush Solid(Color c,double alpha = 1) {
        var b = new SolidColorBrush(Color.FromArgb((byte)Math.Round(c.A * alpha),c.R,c.G,c.B)); b.Freeze(); return b;
    }
    internal Brush AccentFill { get { return Gradient("accentFill"); } }
    internal Brush Gradient(string name) { return Tokens.Gradient(name,c => colors[Char.ToUpperInvariant(c[0]) + c.Substring(1)]); }
    internal void Publish(ResourceDictionary target) {
        foreach (var key in colors.Keys) target[key] = Brush(key);
        target["AccentFill"] = AccentFill;
        target["AccentGlow"] = colors["Accent"];
        target["Shine"] = Gradient("shine");
    }
    internal Effect Shadow(double blur,double depth,double opacity) {
        return new DropShadowEffect { Color = colors["Shadow"], BlurRadius = blur, ShadowDepth = depth, Direction = 270,
            Opacity = opacity * Tokens.Number(Dark ? "shadow.darkFactor" : "shadow.lightFactor"), RenderingBias = RenderingBias.Quality };
    }
    internal Effect Glow(double blur,double opacity,string key = "Accent") {
        return new DropShadowEffect { Color = colors[key], BlurRadius = blur, ShadowDepth = 0, Opacity = Dark ? opacity : opacity * 0.8, RenderingBias = RenderingBias.Quality };
    }
}

internal static class Motion {
    internal static bool Still;
    internal static bool Held { get; private set; }
    sealed class Loop { internal WeakReference Target, Owner; internal DependencyProperty Property; internal AnimationTimeline Timeline; }
    static readonly List<Loop> loops = new List<Loop>();
    internal static void Endless(IAnimatable target,DependencyProperty property,AnimationTimeline timeline,Visual owner = null) {
        if (Still) return;
        loops.RemoveAll(l => !l.Target.IsAlive);
        loops.Add(new Loop { Target = new WeakReference(target), Owner = owner == null ? null : new WeakReference(owner), Property = property, Timeline = timeline });
        if (!Held) target.BeginAnimation(property,timeline);
    }
    internal static int Loops { get { loops.RemoveAll(l => !l.Target.IsAlive); return loops.Count; } }
    internal static void Hold() {
        if (Held) return;
        Held = true;
        loops.RemoveAll(l => !l.Target.IsAlive);
        foreach (var l in loops) { var t = l.Target.Target as IAnimatable; if (t != null) t.BeginAnimation(l.Property,null); }
    }
    internal static void Release() {
        if (!Held) return;
        Held = false;
        loops.RemoveAll(l => !l.Target.IsAlive);
        foreach (var l in loops.ToArray()) {
            var t = l.Target.Target as IAnimatable;
            if (t == null) continue;
            var shown = (l.Owner != null ? l.Owner.Target : t) as Visual;
            if (shown != null && PresentationSource.FromVisual(shown) == null) { loops.Remove(l); continue; }
            t.BeginAnimation(l.Property,l.Timeline);
        }
    }
    static IEasingFunction Ease { get { return new CubicEase { EasingMode = EasingMode.EaseOut }; } }
    internal static void To(IAnimatable target,DependencyProperty property,double to,int ms,int delay = 0) {
        if (Still) { target.BeginAnimation(property,null); ((DependencyObject)target).SetValue(property,to); return; }
        var a = new DoubleAnimation(to,TimeSpan.FromMilliseconds(ms)) { EasingFunction = Ease, BeginTime = TimeSpan.FromMilliseconds(delay) };
        target.BeginAnimation(property,a);
    }
    internal static void Enter(FrameworkElement e,double rise,int delay = 0,int ms = 260) {
        if (Still) return;
        var shift = new TranslateTransform(0,rise);
        e.RenderTransform = shift; e.Opacity = 0;
        var fade = new DoubleAnimation(0,1,TimeSpan.FromMilliseconds(ms)) { EasingFunction = Ease, BeginTime = TimeSpan.FromMilliseconds(delay) };
        var move = new DoubleAnimation(rise,0,TimeSpan.FromMilliseconds(ms + 60)) { EasingFunction = Ease, BeginTime = TimeSpan.FromMilliseconds(delay) };
        e.BeginAnimation(UIElement.OpacityProperty,fade);
        shift.BeginAnimation(TranslateTransform.YProperty,move);
    }
    internal static void Slide(FrameworkElement e,double dx) {
        if (Still) return;
        var shift = new TranslateTransform(dx,0);
        e.RenderTransform = shift; e.Opacity = 0;
        e.BeginAnimation(UIElement.OpacityProperty,new DoubleAnimation(0,1,TimeSpan.FromMilliseconds(220)) { EasingFunction = Ease });
        shift.BeginAnimation(TranslateTransform.XProperty,new DoubleAnimation(dx,0,TimeSpan.FromMilliseconds(320)) { EasingFunction = Ease });
    }
    internal static Brush Shimmer(Palette p) {
        var brush = new LinearGradientBrush { StartPoint = new Point(0,0.5), EndPoint = new Point(1,0.5) };
        brush.GradientStops.Add(new GradientStop(p["Field"],0.2));
        brush.GradientStops.Add(new GradientStop(p["Raised"],0.5));
        brush.GradientStops.Add(new GradientStop(p["Field"],0.8));
        var shift = new TranslateTransform();
        brush.RelativeTransform = shift;
        Endless(shift,TranslateTransform.XProperty,new DoubleAnimation(-1,1,TimeSpan.FromMilliseconds(1500)) { RepeatBehavior = RepeatBehavior.Forever });
        return brush;
    }
    internal static void Pulse(UIElement e) {
        Endless(e,UIElement.OpacityProperty,new DoubleAnimation(1,0.35,TimeSpan.FromMilliseconds(900)) {
            AutoReverse = true, RepeatBehavior = RepeatBehavior.Forever, EasingFunction = new SineEase { EasingMode = EasingMode.EaseInOut } });
    }
    internal static void Lift(FrameworkElement e,double by = -3) {
        var shift = new TranslateTransform(); e.RenderTransform = shift;
        e.MouseEnter += delegate { To(shift,TranslateTransform.YProperty,by,160); };
        e.MouseLeave += delegate { To(shift,TranslateTransform.YProperty,0,220); };
    }
}

internal sealed class Aspect : Decorator {
    internal double Ratio = 9.0 / 16;
    protected override Size MeasureOverride(Size available) {
        double w = Double.IsInfinity(available.Width) ? 320 : available.Width;
        var size = new Size(w,Math.Round(w * Ratio));
        if (Child != null) Child.Measure(size);
        return size;
    }
    protected override Size ArrangeOverride(Size final) {
        var size = new Size(final.Width,Math.Round(final.Width * Ratio));
        if (Child != null) Child.Arrange(new Rect(size));
        return size;
    }
}

internal sealed class TileGrid : Panel {
    internal double MinTile = 220, Gap = 20;
    int columns = 1; double tile, row;
    protected override Size MeasureOverride(Size available) {
        double width = Double.IsInfinity(available.Width) ? 960 : available.Width;
        columns = Math.Max(1,(int)((width + Gap) / (MinTile + Gap)));
        tile = Math.Floor((width - Gap * (columns - 1)) / columns);
        row = 0;
        foreach (UIElement child in InternalChildren) {
            child.Measure(new Size(tile,Double.PositiveInfinity));
            if (!(child is FrameworkElement && ((FrameworkElement)child).Tag as string == "filler")) row = Math.Max(row,child.DesiredSize.Height);
        }
        int rows = (InternalChildren.Count + columns - 1) / columns;
        return new Size(width,rows == 0 ? 0 : rows * row + (rows - 1) * Gap);
    }
    protected override Size ArrangeOverride(Size final) {
        for (int i = 0; i < InternalChildren.Count; i++) {
            int c = i % columns, r = i / columns;
            InternalChildren[i].Arrange(new Rect(c * (tile + Gap),r * (row + Gap),tile,row));
        }
        return final;
    }
}
}
