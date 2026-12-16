// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    Grid FloatingCard(double width,string tone,out StackPanel body) {
        var card = new Grid { Width = width, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        double cut = Tokens.Number("shape.cut.dialog");
        card.Children.Add(new Chamfer { Fill = P("Surface"), Cut = cut, Corner = Cuts.TopRight, Effect = pal.Shadow(48,14,0.6) });
        var face = new Chamfer { Stroke = P("EdgeStrong"), Cut = cut, Corner = Cuts.TopRight, Padding = new Thickness(28,26,26,22) };
        body = new StackPanel();
        face.Child = body;
        card.Children.Add(face);
        FitDialog(card,face,body);
        card.Children.Add(Theme.Tab(P(tone == "Accent" ? "AccentLine" : tone)));
        return card;
    }
    const double DialogRoom = 32;
    void FitDialog(Grid card,Decorator face,Panel content,FrameworkElement actions = null) {
        if (face.Child == content) face.Child = null;
        var holder = actions != null ? actions.Parent as Panel : null;
        if (holder != null) holder.Children.Remove(actions);
        var scroll = new ScrollViewer { Style = S("DialogScroll"), VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled, Content = content, Focusable = false };
        Theme.RoomForRings(scroll,content);
        var dock = new DockPanel();
        if (actions != null) { DockPanel.SetDock(actions,Dock.Bottom); dock.Children.Add(actions); }
        dock.Children.Add(scroll);
        face.Child = dock;
        var host = overlay;
        Action fit = delegate {
            double room = host != null && host.ActualHeight > 0 ? host.ActualHeight : view.Height;
            card.MaxHeight = Math.Max(160,room - card.Margin.Top - card.Margin.Bottom - DialogRoom);
        };
        fit();
        if (host != null) {
            SizeChangedEventHandler follow = (s,e) => fit();
            host.SizeChanged += follow;
            card.Unloaded += delegate { host.SizeChanged -= follow; };
        }
    }
    Chamfer DialogFace(Grid card,Thickness padding,bool clip = false) {
        var under = Theme.Cut("dialog"); under.Fill = P("Surface"); under.Effect = pal.Shadow(48,14,0.6);
        card.Children.Add(under);
        var face = Theme.Cut("dialog"); face.Stroke = P("EdgeStrong"); face.Padding = padding; face.ClipContent = clip;
        return face;
    }
    Grid CutBox(string kind,UIElement content,Brush fill,System.Windows.Media.Effects.Effect lift,Brush edge,out Chamfer under,out Chamfer line,double edgeWidth = 1) {
        var host = new Grid();
        under = Theme.Cut(kind); under.Fill = fill; under.Effect = lift;
        host.Children.Add(under);
        var clip = Theme.Cut(kind); clip.ClipContent = true; clip.Child = content;
        host.Children.Add(clip);
        line = Theme.Cut(kind); line.Stroke = edge; line.StrokeThickness = edgeWidth; line.IsHitTestVisible = false;
        host.Children.Add(line);
        return host;
    }
    Border IconTile(string glyph,string tone,double size = 40) {
        Brush ink = P(tone == "Accent" ? "AccentLine" : tone);
        Brush soft = tone == "Accent" ? P("AccentSoft") : tone == "Danger" ? P("DangerSoft") : tone == "Amber" ? P("AmberSoft") : tone == "Teal" ? P("TealSoft") : P("Deep");
        var icon = Glyph(glyph,Math.Round(size * 0.46),ink); icon.HorizontalAlignment = HorizontalAlignment.Center;
        return new Border { Width = size, Height = size, Background = soft, Child = icon };
    }
    Border KeyCap(string keys,bool onArt = false) {
        return new Border { Background = onArt ? Palette.Solid(Colors.Black,0.25) : P("Raised"), BorderBrush = onArt ? P("GlassEdge") : P("EdgeStrong"),
            BorderThickness = new Thickness(1,1,1,2), Padding = new Thickness(6,1,6,2), VerticalAlignment = VerticalAlignment.Center,
            Child = new TextBlock { Text = keys, FontFamily = Mono, FontSize = 11, Foreground = onArt ? P("OnArtMuted") : P("Muted") } };
    }
    Button BtnAfter(string caption,Action act,string style,string glyph) {
        var b = Btn(caption,act,style,glyph);
        var row = b.Content as StackPanel;
        if (row != null && row.Children.Count == 2) {
            var icon = (FrameworkElement)row.Children[0]; row.Children.RemoveAt(0); row.Children.Add(icon);
            icon.Margin = new Thickness(9,0,0,0);
        }
        return b;
    }
    void Unavailable(FrameworkElement e,string reason) {
        if (e == null) return;
        e.IsEnabled = false;
        if (!String.IsNullOrEmpty(reason)) { e.ToolTip = reason; ToolTipService.SetShowOnDisabled(e,true); AutomationProperties.SetHelpText(e,reason); }
    }
    void Busy(Button b,string doing) {
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        var ring = Theme.Spinner(15,(Brush)b.Foreground); ring.Margin = new Thickness(0,0,9,0); row.Children.Add(ring);
        row.Children.Add(new TextBlock { Text = doing, VerticalAlignment = VerticalAlignment.Center });
        b.Content = row; b.IsEnabled = false; b.Opacity = 1;
        AutomationProperties.SetName(b,doing);
    }
    FrameworkElement EmptyState(string glyph,string title,string hint,params Button[] actions) {
        var box = new StackPanel { HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0,40,0,40), MaxWidth = 640 };
        var tile = IconTile(glyph,"Accent",56); tile.HorizontalAlignment = HorizontalAlignment.Center; box.Children.Add(tile);
        var t = Heading(title,20,P("Ink")); t.HorizontalAlignment = HorizontalAlignment.Center; t.TextAlignment = TextAlignment.Center; t.Margin = new Thickness(0,18,0,6); box.Children.Add(t);
        var d = Hints.Mark(Text(hint,14,P("Muted"))); d.HorizontalAlignment = HorizontalAlignment.Center; d.TextAlignment = TextAlignment.Center; box.Children.Add(d);
        if (actions.Length > 0) {
            var row = new WrapPanel { HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0,20,0,0) };
            foreach (var a in actions) { a.Margin = new Thickness(5,0,5,8); row.Children.Add(a); }
            box.Children.Add(row);
        }
        return box;
    }
}
}
