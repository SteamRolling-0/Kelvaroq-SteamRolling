// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Effects;
using System.Windows.Shapes;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal string forceHover;

    FrameworkElement LibraryPage() {
        if (prefs.library.Count == 0) return Scroll(EmptyLibrary());
        var body = Page();
        AddPageFileNotice(body);
        bool searching = query.Trim().Length > 0;
        var games = Library.View(prefs.library,prefs.sort,query,locale.Culture);
        var recent = Library.Recent(prefs.library);
        var featured = recent ?? prefs.library.OrderByDescending(g => g.added).First();
        if (!searching) body.Children.Add(Hero(featured));

        var head = new DockPanel { Margin = new Thickness(0,searching ? 0 : 34,0,16), LastChildFill = false };
        var title = new StackPanel { Orientation = Orientation.Horizontal };
        title.Children.Add(Heading(searching ? T("results") : T("allGames"),20,P("Ink")));
        var count = Badge(Grouped(games.Count),P("Field"),P("Muted")); count.Margin = new Thickness(10,2,0,0); title.Children.Add(count);
        if (searching) { var q = Line("“" + query.Trim() + "”",15,P("Muted")); q.Margin = new Thickness(10,2,0,0); q.MaxWidth = 360; title.Children.Add(q); }
        head.Children.Add(title);
        var sorter = new StackPanel { Orientation = Orientation.Horizontal }; DockPanel.SetDock(sorter,Dock.Right);
        var sortLabel = Text(T("sortBy"),13,P("Muted")); sortLabel.Margin = new Thickness(0,0,10,0); sorter.Children.Add(sortLabel);
        var sort = new ComboBox { MinWidth = 170, ItemsSource = new[]{T("sortRecent"),T("sortTitle"),T("sortTime")},
            SelectedIndex = Array.IndexOf(Library.Sorts,prefs.sort) };
        AutomationProperties.SetName(sort,T("sortBy"));
        sort.SelectionChanged += delegate { Guard(delegate { prefs.sort = Library.Sorts[sort.SelectedIndex]; Persist(); RenderPage(false); }); };
        sorter.Children.Add(sort);
        head.Children.Add(sorter);
        body.Children.Add(head);

        if (searching && games.Count == 0) { body.Children.Add(NoMatches()); return Scroll(body); }
        var grid = new TileGrid { MinTile = view.Width >= 1500 ? 232 : 214, Gap = 20 };
        KeyboardNavigation.SetDirectionalNavigation(grid,KeyboardNavigationMode.Contained);
        int i = 0;
        foreach (var g in games) { var tile = Tile(g); grid.Children.Add(tile); Motion.Enter(tile,10,40 + 35 * i++,300); }
        if (!searching) { var add = AddTile(); grid.Children.Add(add); Motion.Enter(add,10,40 + 35 * i,300); }
        body.Children.Add(grid);
        return Scroll(body);
    }

    FrameworkElement Hero(GameEntry g) {
        bool hover = forceHover == "hero";
        double height = view.Height >= 960 ? 340 : 292;
        var host = new Grid { Height = height };
        var clip = new Grid();
        var artScale = new ScaleTransform(hover ? 1.035 : 1,hover ? 1.035 : 1);
        var art = CoverHost(g,"hero"); art.RenderTransform = artScale; art.RenderTransformOrigin = new Point(0.7,0.5);
        clip.Children.Add(art);
        var scrim = new LinearGradientBrush { StartPoint = new Point(0,0.5), EndPoint = new Point(1,0.5) };
        var s = pal["Scrim"];
        scrim.GradientStops.Add(new GradientStop(Color.FromArgb(246,s.R,s.G,s.B),0));
        scrim.GradientStops.Add(new GradientStop(Color.FromArgb(222,s.R,s.G,s.B),0.34));
        scrim.GradientStops.Add(new GradientStop(Color.FromArgb(120,s.R,s.G,s.B),0.56));
        scrim.GradientStops.Add(new GradientStop(Color.FromArgb(20,s.R,s.G,s.B),0.8));
        scrim.GradientStops.Add(new GradientStop(Color.FromArgb(0,s.R,s.G,s.B),1));
        clip.Children.Add(new Border { Background = scrim });
        var floor = new LinearGradientBrush { StartPoint = new Point(0.5,0), EndPoint = new Point(0.5,1) };
        floor.GradientStops.Add(new GradientStop(Color.FromArgb(0,s.R,s.G,s.B),0.55));
        floor.GradientStops.Add(new GradientStop(Color.FromArgb(150,s.R,s.G,s.B),1));
        clip.Children.Add(new Border { Background = floor });

        var content = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(44,0,40,0), MaxWidth = 600, HorizontalAlignment = HorizontalAlignment.Left };
        content.Children.Add(Theme.Kicker(T(g.lastPlayed > 0 ? "jumpBackIn" : "readyToPlay"),Palette.Solid(pal["Accent"]),Palette.Solid(pal["Accent"]),locale.Culture));
        var title = Heading(g.Title,height > 300 ? 42 : 36,P("OnArt")); title.Margin = new Thickness(0,10,0,12);
        title.TextWrapping = TextWrapping.Wrap; title.MaxHeight = 110; title.TextTrimming = TextTrimming.WordEllipsis;
        content.Children.Add(title);
        var meta = new WrapPanel();
        meta.Children.Add(Fact("\uE916",g.playSeconds > 0 ? T("playedFor",Played(g.playSeconds)) : T("notPlayed")));
        if (g.lastPlayed > 0) meta.Children.Add(Fact("\uE787",T("lastPlayed",Ago(g.LastPlayed))));
        meta.Children.Add(ShaderPill(g,true));
        content.Children.Add(meta);
        var actions = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0,22,0,0) };
        var play = PlayButton(g,false);
        actions.Children.Add(play);
        var details = Btn(T("details"),delegate { Go("details",g); },"GlassStyle","\uE946");
        details.MinHeight = play.MinHeight; details.Padding = new Thickness(20,0,22,0); details.Margin = new Thickness(12,0,0,0);
        actions.Children.Add(details);
        tourTargets["details"] = details;
        content.Children.Add(actions);
        clip.Children.Add(content);
        Chamfer shadow, glow;
        host.Children.Add(CutBox("banner",clip,P("Surface"),pal.Shadow(40,14,0.55),P("GlassEdge"),out shadow,out glow));
        var ring = Theme.Cut("banner"); ring.Stroke = Palette.Solid(pal["Accent"],0.65); ring.StrokeThickness = 1.5; ring.IsHitTestVisible = false; ring.Opacity = hover ? 1 : 0;
        host.Children.Add(ring);
        Tinted(g,t => ring.Stroke = Palette.Solid(t.Fill,Tokens.Number("tint.ringAlpha")));
        if (hover) { shadow.Effect = new DropShadowEffect { Color = pal["Accent"], BlurRadius = 46, ShadowDepth = 0, Opacity = dark ? 0.22 : 0.35 }; }
        host.Cursor = Cursors.Hand;
        host.MouseLeftButtonUp += (sender,args) => { if (!args.Handled) { args.Handled = true; Guard(delegate { Go("details",g); }); } };
        host.MouseEnter += delegate {
            Motion.To(artScale,ScaleTransform.ScaleXProperty,1.035,700); Motion.To(artScale,ScaleTransform.ScaleYProperty,1.035,700);
            Motion.To(ring,OpacityProperty,1,220);
        };
        host.MouseLeave += delegate {
            if (forceHover == "hero") return;
            Motion.To(artScale,ScaleTransform.ScaleXProperty,1,600); Motion.To(artScale,ScaleTransform.ScaleYProperty,1,600);
            Motion.To(ring,OpacityProperty,0,260);
        };
        return host;
    }
    FrameworkElement Fact(string glyph,string text) {
        var row = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0,4,22,4) };
        row.Children.Add(Glyph(glyph,13,P("OnArtMuted")));
        var t = Text(text,13.5,P("OnArtMuted"),500); t.Margin = new Thickness(8,0,0,0); row.Children.Add(t);
        return row;
    }
    bool ShaderPillSays(GameEntry g) { return g.shaders != "ready" || g == warmGame || warmQueue.Contains(g) || CopyIssue(g) != null; }
    FrameworkElement ShaderPill(GameEntry g,bool onArt) {
        var colour = g.shaders == "ready" ? pal["Accent"] : g.shaders == "needed" ? pal["Amber"] : pal["Never"];
        if (!onArt) colour = ((SolidColorBrush)ShaderBrush(g.shaders)).Color;
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        row.Children.Add(Dot(Palette.Solid(colour)));
        var t = Text(ShaderLabel(g),12.5,onArt ? P("OnArt") : P("Ink"),600); t.Margin = new Thickness(7,0,0,0); row.Children.Add(t);
        Brush rest = onArt ? Palette.Solid(Colors.White,0.12) : Palette.Solid(colour,0.14), lit = onArt ? Palette.Solid(Colors.White,0.22) : Palette.Solid(colour,0.24);
        var label = new Border { Child = row, Padding = new Thickness(10,4,12,5), Background = rest,
            BorderBrush = onArt ? Palette.Solid(Colors.White,0.14) : null, BorderThickness = new Thickness(onArt ? 1 : 0) };
        var open = new Button { Style = S("Tile"), FocusVisualStyle = S("RingSquare"), Content = label, Margin = new Thickness(0,2,0,2),
            VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Left, ToolTip = T("warmup") };
        AutomationProperties.SetName(open,ShaderLabel(g) + ", " + T("warmup"));
        open.MouseEnter += delegate { label.Background = lit; };
        open.MouseLeave += delegate { label.Background = rest; };
        open.Click += delegate { Guard(delegate { Go("warmup"); }); };
        return open;
    }

    Button Tile(GameEntry g) {
        var button = new Button { Style = S("Tile"), Tag = g };
        AutomationProperties.SetName(button,g.Title + ", " + ShaderLabel(g));
        var card = new Grid();
        var lift = new TranslateTransform(); card.RenderTransform = lift;
        var effect = (DropShadowEffect)pal.Shadow(22,6,0.32);
        var stack = new StackPanel();
        var cover = new Grid();
        var art = new Aspect { Child = CoverHost(g,"tile") };
        cover.Children.Add(art);
        var veil = new Border { Background = Palette.Solid(pal["Scrim"],0.38), Opacity = 0, IsHitTestVisible = false };
        cover.Children.Add(veil);
        var play = new Button { Style = S("Disc"), Width = 50, Height = 50, MinHeight = 50, Padding = new Thickness(0), Opacity = 0,
            HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, Content = Glyph("\uE768",16,P("AccentInk")),
            IsEnabled = (warmGame == null || WarmGivesWay) && !working, Focusable = false };
        ((TextBlock)play.Content).Margin = new Thickness(3,0,0,0);
        WhilePlaying(play);
        AutomationProperties.SetName(play,T("play") + " " + g.Title);
        play.Click += delegate { Guard(delegate { Launch(g); }); };
        Tinted(g,t => { play.Resources["AccentFill"] = t.Gradient(); play.Resources["AccentGlow"] = t.Fill; });
        cover.Children.Add(play);
        stack.Children.Add(cover);
        var info = new StackPanel { Margin = new Thickness(16,13,16,15) };
        info.Children.Add(Line(g.Title,15,P("Ink"),600));
        var meta = Line(g.lastPlayed > 0 ? Played(g.playSeconds) + "  ·  " + Ago(g.LastPlayed) : T("notPlayed"),12.5,P("Muted"));
        meta.Margin = new Thickness(0,4,0,0); info.Children.Add(meta);
        var state = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0,10,0,0) };
        state.Children.Add(Dot(ShaderBrush(g.shaders)));
        var stateText = Line(g == warmGame ? T("warming") : warmQueue.Contains(g) ? T("queued") : ShaderLabel(g),12.5,g == warmGame ? P("AccentLine") : P("Muted"),500);
        stateText.Margin = new Thickness(7,0,0,0); state.Children.Add(stateText);
        if (ShaderPillSays(g)) info.Children.Add(state);
        stack.Children.Add(info);
        Chamfer shadow, face;
        card.Children.Add(CutBox("card",stack,P("Glass"),effect,P("Edge"),out shadow,out face));
        button.Content = card;
        Brush hoverEdge = P("EdgeStrong"); double edgeWidth = Tokens.Number("shape.edgeWidth"), hoverWidth = edgeWidth;
        bool raised = false;
        Action edge = delegate { face.Stroke = raised ? hoverEdge : P("Edge"); face.StrokeThickness = raised ? hoverWidth : edgeWidth; };
        Tinted(g,t => { hoverEdge = Palette.Solid(t.Line(dark)); hoverWidth = Tokens.Number("tint.ringWidth"); edge(); });
        Action raise = delegate {
            Motion.To(lift,TranslateTransform.YProperty,-5,180);
            Motion.To(effect,DropShadowEffect.OpacityProperty,dark ? 0.6 : 0.3,180);
            Motion.To(effect,DropShadowEffect.BlurRadiusProperty,34,180);
            Motion.To(veil,OpacityProperty,1,180); Motion.To(play,OpacityProperty,play.IsEnabled ? 1 : 0,180);
            raised = true; edge();
        };
        Action settle = delegate {
            if (button.IsMouseOver || button.IsKeyboardFocused) return;
            Motion.To(lift,TranslateTransform.YProperty,0,240);
            Motion.To(effect,DropShadowEffect.OpacityProperty,dark ? 0.32 : 0.144,240);
            Motion.To(effect,DropShadowEffect.BlurRadiusProperty,22,240);
            Motion.To(veil,OpacityProperty,0,200); Motion.To(play,OpacityProperty,0,200);
            raised = false; edge();
        };
        button.MouseEnter += delegate { raise(); };
        button.MouseLeave += delegate { settle(); };
        button.GotKeyboardFocus += delegate { raise(); };
        button.LostKeyboardFocus += delegate { settle(); };
        button.Click += delegate { Guard(delegate { Go("details",g); }); };
        button.KeyDown += (s,e) => { if (ShortcutOf(e.Key,Keyboard.Modifiers,false) == "play") { Guard(delegate { Launch(g); }); e.Handled = true; } };
        if (forceHover == "tile:" + g.Title) raise();
        return button;
    }

    FrameworkElement AddTile() {
        var button = new Button { Style = S("Tile"), Tag = "filler" };
        AutomationProperties.SetName(button,T("addGames"));
        var grid = new Grid { MinHeight = 120 };
        var frame = new Rectangle { Stroke = P("EdgeStrong"), StrokeThickness = 1.5, StrokeDashArray = new DoubleCollection { 5, 4 } };
        var fill = new Border { Background = P("Field"), Opacity = 0.55 };
        grid.Children.Add(fill); grid.Children.Add(frame);
        var center = new StackPanel { HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(16) };
        var plus = new Border { Width = 52, Height = 52, Background = P("AccentSoft"), Child = Glyph("\uE710",18,P("AccentLine")) };
        ((TextBlock)plus.Child).HorizontalAlignment = HorizontalAlignment.Center;
        center.Children.Add(plus);
        var t = Text(T("addGames"),15,P("Ink"),600); t.HorizontalAlignment = HorizontalAlignment.Center; t.Margin = new Thickness(0,14,0,4); center.Children.Add(t);
        var d = Text(T("addTileHint"),12.5,P("Muted")); d.HorizontalAlignment = HorizontalAlignment.Center; d.TextAlignment = TextAlignment.Center; center.Children.Add(d);
        grid.Children.Add(center);
        button.Content = grid;
        button.MouseEnter += delegate { frame.Stroke = P("AccentLine"); Motion.To(fill,OpacityProperty,1,160); };
        button.MouseLeave += delegate { frame.Stroke = P("EdgeStrong"); Motion.To(fill,OpacityProperty,0.55,200); };
        button.Click += delegate { Guard(AddGamesDialog); };
        return button;
    }
    FrameworkElement NoMatches() {
        var clear = Btn(T("clearSearch"),delegate { search.Text = ""; },"Button","\uE711");
        var add = Btn(T("addGames"),AddGamesDialog,"Ghost","\uE710");
        return EmptyState("\uE721",T("noMatches"),T("noMatchesHint"),clear,add);
    }
    FrameworkElement EmptyLibrary() {
        var body = Page();
        AddPageFileNotice(body);
        var hero = new Grid { MinHeight = Math.Max(420,view.Height - 200) };
        var center = new StackPanel { HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, MaxWidth = 640 };
        var halo = new Grid { Width = 140, Height = 140, HorizontalAlignment = HorizontalAlignment.Center };
        var glow = new RadialGradientBrush();
        glow.GradientStops.Add(new GradientStop(Color.FromArgb((byte)(dark ? 70 : 90),pal["Accent"].R,pal["Accent"].G,pal["Accent"].B),0));
        glow.GradientStops.Add(new GradientStop(Color.FromArgb(0,pal["Accent"].R,pal["Accent"].G,pal["Accent"].B),1));
        halo.Children.Add(new Ellipse { Fill = glow });
        halo.Children.Add(new Border { Width = 76, Height = 76, Background = P("Surface"), BorderBrush = P("EdgeStrong"),
            BorderThickness = new Thickness(1), Effect = pal.Shadow(30,10,0.5),
            Child = new Image { Source = mark, Width = 38, Height = 38 } });
        center.Children.Add(halo);
        var title = Heading(T("emptyTitle"),30,P("Ink")); title.HorizontalAlignment = HorizontalAlignment.Center; title.Margin = new Thickness(0,14,0,10);
        center.Children.Add(title);
        var hint = Text(T("emptyHint"),15,P("Muted")); hint.TextAlignment = TextAlignment.Center; hint.HorizontalAlignment = HorizontalAlignment.Center; hint.MaxWidth = 520;
        center.Children.Add(hint);
        var actions = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0,26,0,0) };
        var add = Btn(T("chooseFolder"),AddGamesDialog,"Primary","\uE8B7"); add.MinHeight = 44; add.Padding = new Thickness(22,0,24,0);
        actions.Children.Add(add);
        var exe = Btn(T("chooseExe"),delegate { AddExeDialog(null); },"Button","\uE7C3"); exe.MinHeight = 44; exe.Margin = new Thickness(12,0,0,0);
        actions.Children.Add(exe);
        center.Children.Add(actions);
        var zone = new Grid { Height = 132, Margin = new Thickness(0,30,0,0), MinWidth = 560 };
        zone.Children.Add(new Border { Background = P("Field"), Opacity = 0.6 });
        zone.Children.Add(new Rectangle { Stroke = P("EdgeStrong"), StrokeThickness = 1.5, StrokeDashArray = new DoubleCollection { 5, 4 } });
        var zoneText = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        zoneText.Children.Add(Glyph("\uE896",20,P("AccentLine")));
        var zt = Text(T("dropFolder"),14,P("Muted"),500); zt.Margin = new Thickness(12,0,0,0); zoneText.Children.Add(zt);
        zone.Children.Add(zoneText);
        center.Children.Add(zone);
        var steps = new UniformGrid3(); steps.Margin = new Thickness(0,26,0,0);
        steps.Add(Step("\uE8B7",T("stepFind"))); steps.Add(Step("\uE945",T("stepWarm"))); steps.Add(Step("\uE81C",T("stepSaves")));
        center.Children.Add(steps.Panel);
        hero.Children.Add(center);
        body.Children.Add(hero);
        Motion.Enter(center,16);
        return body;
    }
    FrameworkElement Step(string glyph,string text) {
        var row = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Center };
        row.Children.Add(Glyph(glyph,14,P("AccentLine")));
        var t = Text(text,13,P("Muted")); t.Margin = new Thickness(8,0,0,0); row.Children.Add(t);
        return row;
    }
    sealed class UniformGrid3 {
        internal readonly System.Windows.Controls.Primitives.UniformGrid Panel = new System.Windows.Controls.Primitives.UniformGrid { Rows = 1 };
        internal Thickness Margin { set { Panel.Margin = value; } }
        internal void Add(UIElement e) { Panel.Children.Add(e); Panel.Columns = Panel.Children.Count; }
    }

    Art ArtFor(GameEntry g) {
        Art a;
        if (art.TryGetValue(g.path,out a)) return a;
        if (demo) { a = Demo.ArtFor(g.Title); art[g.path] = a; return a; }
        a = new Art(); art[g.path] = a;
        string path = g.path;
        Task.Run(() => {
            try { var package = GamePackage.Read(Installation.Select(path).Root); return Tuple.Create(package,Covers.For(package),(Problem)null); }
            catch (Problem problem) { return Tuple.Create((GamePackage)null,Art.None,problem); }
            catch (Exception ex) { if (ex is OutOfMemoryException) throw; return null; }
        }).ContinueWith(t => Dispatcher.BeginInvoke(new Action(delegate {
            var result = t.IsFaulted ? null : t.Result;
            art[path] = result == null ? Art.None : result.Item2;
            var entry = Library.Find(prefs,path);
            if (result != null && result.Item1 != null && entry != null && !String.IsNullOrEmpty(result.Item1.Title) && entry.title != result.Item1.Title && !working) {
                entry.title = result.Item1.Title;
                try { Persist(); } catch (Exception) {}
            }
            RefreshCovers(path);
            RefreshTint(path);
            if (result != null) CopyChecked(path,result.Item3);
        })));
        return a;
    }
    readonly List<Tuple<string,Action<PlayTint>>> tintSlots = new List<Tuple<string,Action<PlayTint>>>();
    void Tinted(GameEntry g,Action<PlayTint> paint) {
        Art a;
        if (art.TryGetValue(g.path,out a) && a.Ready) { if (a.Tint != null) paint(a.Tint); return; }
        tintSlots.Add(Tuple.Create(g.path,paint));
    }
    void RefreshTint(string path) {
        Art a;
        if (!art.TryGetValue(path,out a)) return;
        foreach (var slot in tintSlots.Where(s => Files.Names.Equals(s.Item1,path)).ToList()) {
            tintSlots.Remove(slot);
            if (a.Tint != null) slot.Item2(a.Tint);
        }
    }
    readonly Dictionary<string,Art> art = new Dictionary<string,Art>(Files.Names);
    Border CoverHost(GameEntry g,string kind) {
        var host = new Border { ClipToBounds = true };
        var a = ArtFor(g);
        host.Child = a.Ready ? CoverContent(g,kind,a) : new Border { Background = Motion.Shimmer(pal) };
        coverHosts.Add(Tuple.Create(g.path,host,kind));
        return host;
    }
    void RefreshCovers(string path) {
        var entry = Library.Find(prefs,path);
        if (entry == null) return;
        foreach (var slot in coverHosts.Where(c => Files.Names.Equals(c.Item1,path)).ToList()) {
            var content = CoverContent(entry,slot.Item3,art[path]);
            slot.Item2.Child = content;
            Motion.Enter(content,0,0,320);
        }
    }
    FrameworkElement CoverContent(GameEntry g,string kind,Art a) {
        var grid = new Grid();
        if (a.Wide != null) {
            grid.Children.Add(new Image { Source = a.Wide, Stretch = Stretch.UniformToFill, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center });
        } else if (a.Logo != null) {
            var back = a.Backdrop ?? Color.FromRgb(0x16,0x1D,0x29);
            var fill = new LinearGradientBrush { StartPoint = new Point(0,0), EndPoint = new Point(1,1) };
            fill.GradientStops.Add(new GradientStop(Mix(back,Colors.White,0.10),0)); fill.GradientStops.Add(new GradientStop(Mix(back,Colors.Black,0.35),1));
            grid.Background = fill;
            bool wide = kind == "hero" || kind == "banner";
            grid.Children.Add(new Image { Source = a.Logo, Stretch = Stretch.Uniform, HorizontalAlignment = wide ? HorizontalAlignment.Right : HorizontalAlignment.Center,
                VerticalAlignment = VerticalAlignment.Center, Margin = wide ? new Thickness(0,40,90,40) : new Thickness(28,18,28,18) });
        } else grid.Children.Add(Fallback(g.Title,kind));
        return grid;
    }
    static Color Mix(Color a,Color b,double t) {
        return Color.FromRgb((byte)(a.R + (b.R - a.R) * t),(byte)(a.G + (b.G - a.G) * t),(byte)(a.B + (b.B - a.B) * t));
    }
    FrameworkElement Fallback(string title,string kind) {
        var grid = new Grid();
        var fill = new LinearGradientBrush { StartPoint = new Point(0,0), EndPoint = new Point(1,1) };
        fill.GradientStops.Add(new GradientStop(Color.FromRgb(0x10,0x2B,0x25),0));
        fill.GradientStops.Add(new GradientStop(Color.FromRgb(0x10,0x18,0x28),0.55));
        fill.GradientStops.Add(new GradientStop(Color.FromRgb(0x1C,0x16,0x34),1));
        grid.Background = fill;
        foreach (var glow in new[]{ Tuple.Create(Color.FromRgb(0x8F,0xF5,0x9D),new Point(0.05,0.0),0.30), Tuple.Create(Color.FromRgb(0x8D,0x7C,0xF8),new Point(1.0,1.0),0.28) }) {
            var brush = new RadialGradientBrush { Center = glow.Item2, GradientOrigin = glow.Item2, RadiusX = 0.75, RadiusY = 0.9 };
            brush.GradientStops.Add(new GradientStop(Color.FromArgb((byte)(255 * glow.Item3),glow.Item1.R,glow.Item1.G,glow.Item1.B),0));
            brush.GradientStops.Add(new GradientStop(Color.FromArgb(0,glow.Item1.R,glow.Item1.G,glow.Item1.B),1));
            grid.Children.Add(new Border { Background = brush });
        }
        var lines = new Grid { Opacity = 0.10 };
        for (int i = 0; i < 7; i++)
            lines.Children.Add(new Path { Stroke = Brushes.White, StrokeThickness = 1, Stretch = Stretch.Fill,
                Data = Geometry.Parse("M0," + (60 + i * 9) + " C30," + (20 + i * 12) + " 60," + (95 - i * 4) + " 100," + (30 + i * 8)) });
        grid.Children.Add(lines);
        if (kind == "hero" || kind == "banner") {
            grid.Children.Add(new Image { Source = mark, Width = kind == "hero" ? 150 : 110, Opacity = 0.16, HorizontalAlignment = HorizontalAlignment.Right,
                VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0,0,90,0) });
            return grid;
        }
        double size = kind == "thumb" ? 11 : 21;
        var name = new TextBlock { Text = title, FontFamily = Display, FontWeight = FontWeights.SemiBold, FontSize = size, Foreground = Brushes.White,
            TextWrapping = TextWrapping.Wrap, TextTrimming = TextTrimming.WordEllipsis, MaxHeight = size * 2.7, LineHeight = size * 1.18,
            VerticalAlignment = VerticalAlignment.Bottom, Margin = kind == "thumb" ? new Thickness(8,0,8,6) : new Thickness(18,0,18,16) };
        grid.Children.Add(name);
        if (kind != "thumb") grid.Children.Add(new Image { Source = mark, Width = 18, Opacity = 0.5, HorizontalAlignment = HorizontalAlignment.Right,
            VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(0,14,16,0) });
        return grid;
    }
}
}
