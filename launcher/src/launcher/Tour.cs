// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Shapes;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal const int TourVersion = 2;
    internal const int TourGameVersion = 1;
    internal const double TourMargin = 8;
    readonly Dictionary<string,FrameworkElement> tourTargets = new Dictionary<string,FrameworkElement>();
    internal sealed class TourStep {
        internal string Key, Glyph;
        internal Func<string> Title, Body;
        internal Action Show;
        internal Func<FrameworkElement> Target, Also;
        internal bool OnGame;
    }
    internal List<TourStep> tourSteps;
    internal int tourAt;
    Grid tour;
    internal RectangleGeometry tourHole;
    internal Chamfer tourRing;
    internal FrameworkElement tourBubble;
    GameEntry tourGame;
    bool tourMini;
    string tourWasTab, tourWasSection;
    int tourWasPage;
    Rect tourArea = Rect.Empty;
    Grid tourRoot;
    bool tourPending, tourFollowing;
    FrameworkElement tourTarget, tourAlso;
    Size tourWindow;

    internal List<TourStep> TourSteps(bool mini) {
        tourGame = mini ? current : Library.Recent(prefs.library) ?? prefs.library.OrderByDescending(g => g.added).FirstOrDefault();
        var game = tourGame;
        var steps = new List<TourStep>();
        Action library = delegate { query = ""; if (search != null) search.Text = ""; Go("library"); };
        Action overview = delegate { detailsTab = "overview"; if (page != "details" || current != game) Go("details",game); else RenderPage(false); };
        Action controls = delegate { detailsTab = "settings"; gamePage = 5; if (page != "details" || current != game) Go("details",game); else RenderPage(false); };
        Action stay = delegate {};
        if (!mini) {
            steps.Add(Step("add","",() => T("addGames"),library,() => Registered("add")));
            if (game != null) steps.Add(Step("play","",() => T("play"),library,() => Registered("play")));
            steps.Add(Step("shaders","",() => T("warmup"),library,() => Nav("warmup")));
            if (game != null) steps.Add(Step("details","",() => T("details"),library,() => Registered("details")));
        }
        if (game != null) {
            if (demo || (Benchmark.Supports(game) && Benchmark.Available))
                steps.Add(Step("bench",GlyphOf(0xEC4A),() => T("benchButton"),overview,() => Registered("bench"),true));
            steps.Add(Step("graphics",Icons.Of("sliders-horizontal"),() => T("gameSettings"),overview,() => NamedIn(detailsSwitch,T("gameSettings")),true));
            var keys = Step("controls",Icons.Of(TabIcons[5]),() => M(GameMenu.Tabs[5]),controls,() => Named(M(GameMenu.Tabs[5])),true);
            keys.Body = () => T("tour_controls_body",TourPanelKey());
            steps.Add(keys);
        }
        if (!mini) {
            var report = Step("report",Icons.Of("flag"),() => T("reportIssue"),stay,() => Registered("report"));
            report.Also = () => Registered("help");
            steps.Add(report);
            if (Diagnostics.Enabled)
                steps.Add(Step("diagnostics","",() => T("section_diagnostics"),delegate { section = "diagnostics"; if (page != "settings") Go("settings"); else RenderPage(false); },
                    () => NamedIn(settingsTabs,T("section_diagnostics"))));
            steps.Add(Step("news",Icons.Of("sparkles"),() => T("news"),stay,() => Registered("news")));
        }
        return steps;
    }
    TourStep Step(string key,string glyph,Func<string> title,Action show,Func<FrameworkElement> target,bool onGame = false) {
        return new TourStep { Key = key, Glyph = glyph, Title = title, Body = () => T("tour_" + key + "_body"), Show = show, Target = target, OnGame = onGame };
    }
    internal string TourPanelKey() {
        int vk = demo ? demoCycle : OverlayKey.LoadCycle(tourGame != null ? TitleHome(tourGame) : home);
        return CycleKeyName(vk);
    }
    FrameworkElement Nav(string key) { RadioButton r; return navigation.TryGetValue(key,out r) ? r : null; }
    FrameworkElement Registered(string key) {
        FrameworkElement e;
        return tourTargets.TryGetValue(key,out e) && e.IsVisible | Motion.Still && IsDescendant(e) ? e : null;
    }
    bool IsDescendant(DependencyObject e) { return root != null && e != null && root.IsAncestorOf(e); }
    FrameworkElement Named(string text) { return NamedIn(root,text); }
    FrameworkElement NamedIn(DependencyObject scope,string text) {
        if (scope == null || (scope != root && !IsDescendant(scope))) return null;
        FrameworkElement found = null;
        Action<DependencyObject> walk = null;
        walk = node => {
            if (found != null || node == null) return;
            var fe = node as FrameworkElement;
            if (fe != null && (fe is ButtonBase)) {
                string name = AutomationProperties.GetName(fe);
                var content = ((ContentControl)fe).Content as string;
                if ((!String.IsNullOrEmpty(name) && name.StartsWith(text,StringComparison.CurrentCulture)) || content == text) { found = fe; return; }
            }
            for (int i = 0; i < VisualTreeHelper.GetChildrenCount(node); i++) walk(VisualTreeHelper.GetChild(node,i));
        };
        walk(scope);
        return found;
    }

    internal void StartTour(int at,bool mini = false) {
        if (overlay == null || Locked || (mini && (page != "details" || current == null))) return;
        CloseTour(false);
        if (gameTourWait != null) { gameTourWait.Stop(); gameTourWait = null; }
        var steps = TourSteps(mini);
        if (steps.Count == 0) return;
        tourMini = mini; tourSteps = steps;
        tourWasTab = detailsTab; tourWasPage = gamePage; tourWasSection = section;
        tourAt = Math.Max(0,Math.Min(at,tourSteps.Count - 1));
        tour = new Grid { Background = Brushes.Transparent };
        var full = new RectangleGeometry(new Rect(0,0,10000,10000));
        tourHole = new RectangleGeometry(new Rect(0,0,0,0));
        var shade = new Path { Fill = Palette.Solid(pal["Base"],dark ? 0.80 : 0.72), Data = new CombinedGeometry(GeometryCombineMode.Exclude,full,tourHole), IsHitTestVisible = false };
        tour.Children.Add(shade);
        tourRing = new Chamfer { Stroke = P("Accent"), StrokeThickness = Tokens.Number("shape.focusRing.width"), Cut = Tokens.Number("shape.cut.tourRing"), HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Top,
            IsHitTestVisible = false, Effect = pal.Glow(18,0.55) };
        tour.Children.Add(tourRing);
        overlay.Children.Add(tour);
        tourRoot = root; root.LayoutUpdated += TourFollow;
        ShowTourStep(true);
    }
    void ShowTourStep(bool first) {
        var step = tourSteps[tourAt];
        tourPending = true; tourTarget = null; tourAlso = null;
        Guard(step.Show);
        if (tourBubble != null) tour.Children.Remove(tourBubble);
        tourBubble = TourBubble(step);
        tour.Children.Add(tourBubble);
        if (Motion.Still) PlaceTour(first);
        else Dispatcher.BeginInvoke(new Action(delegate { PlaceTour(first); }),DispatcherPriority.Loaded);
    }
    void LayRoot() {
        if (Motion.Still) { root.Measure(view); root.Arrange(new Rect(view)); }
        root.UpdateLayout();
    }
    void PlaceTour(bool first) {
        if (tour == null || tourBubble == null) return;
        LayRoot();
        var step = tourSteps[tourAt];
        tourTarget = null; tourAlso = null;
        var target = step.Target();
        if (target != null && IsDescendant(target)) { target.BringIntoView(); LayRoot(); }
        tourPending = false;
        TourPut(TourBounds(step),!Motion.Still && !first);
        Motion.Enter(tourBubble,10,first ? 60 : 0,240);
    }
    internal Rect? TourBounds(TourStep step) {
        if (tourTarget == null || !IsDescendant(tourTarget)) tourTarget = step.Target();
        if (step.Also != null && (tourAlso == null || !IsDescendant(tourAlso))) tourAlso = step.Also();
        var area = BoundsOf(tourTarget);
        if (area.HasValue && step.Also != null) {
            var also = BoundsOf(tourAlso);
            if (also.HasValue) { var both = area.Value; both.Union(also.Value); area = both; }
        }
        return area;
    }
    Rect? BoundsOf(FrameworkElement e) {
        if (e == null || !IsDescendant(e) || (!e.IsVisible && !Motion.Still)) return null;
        var size = e.RenderSize;
        if (size.Width <= 0 || size.Height <= 0) return null;
        return e.TransformToVisual(root).TransformBounds(new Rect(size));
    }
    void TourPut(Rect? bounds,bool animate) {
        double width = root.ActualWidth > 0 ? root.ActualWidth : view.Width, height = root.ActualHeight > 0 ? root.ActualHeight : view.Height;
        tourArea = bounds ?? Rect.Empty; tourWindow = new Size(width,height);
        Rect area = Rect.Empty;
        if (bounds.HasValue) { area = bounds.Value; area.Inflate(TourMargin,TourMargin); area.Intersect(new Rect(0,0,width,height)); }
        bool aimed = !area.IsEmpty && area.Width > 0 && area.Height > 0;
        if (!aimed) area = new Rect(width / 2,height / 2,0,0);
        double widest = Math.Max(400,Double.IsNaN(tourBubble.Width) ? 0 : tourBubble.Width);
        tourBubble.Measure(new Size(Math.Max(0,Math.Min(widest,width - 32)),height));
        Size bubble = tourBubble.DesiredSize;
        double gap = 18, x = (width - bubble.Width) / 2, y = (height - bubble.Height) / 2;
        if (aimed) {
            var places = new[]{ new Point(area.Right + gap,area.Top + area.Height / 2 - bubble.Height / 2),
                new Point(area.Left + area.Width / 2 - bubble.Width / 2,area.Bottom + gap),
                new Point(area.Left + area.Width / 2 - bubble.Width / 2,area.Top - gap - bubble.Height),
                new Point(area.Left - gap - bubble.Width,area.Top + area.Height / 2 - bubble.Height / 2) };
            double best = Double.MaxValue;
            foreach (var at in places) {
                double px = Math.Max(16,Math.Min(at.X,width - bubble.Width - 16)), py = Math.Max(16,Math.Min(at.Y,height - bubble.Height - 16));
                var covered = new Rect(px,py,bubble.Width,bubble.Height); covered.Intersect(bounds.Value);
                double cost = (covered.IsEmpty ? 0 : covered.Width * covered.Height * 1000) + (px == at.X && py == at.Y ? 0 : 1);
                if (cost < best) { best = cost; x = px; y = py; }
            }
        }
        x = Math.Max(16,Math.Min(x,width - bubble.Width - 16)); y = Math.Max(16,Math.Min(y,height - bubble.Height - 16));
        tourBubble.HorizontalAlignment = HorizontalAlignment.Left; tourBubble.VerticalAlignment = VerticalAlignment.Top;
        tourBubble.Margin = new Thickness(x,y,0,0);
        tourRing.Visibility = aimed ? Visibility.Visible : Visibility.Collapsed;
        var margin = new Thickness(area.X,area.Y,0,0);
        double w = Math.Max(0,area.Width), h = Math.Max(0,area.Height);
        if (!animate) {
            tourHole.BeginAnimation(RectangleGeometry.RectProperty,null);
            tourRing.BeginAnimation(MarginProperty,null); tourRing.BeginAnimation(WidthProperty,null); tourRing.BeginAnimation(HeightProperty,null);
            tourHole.Rect = area;
            tourRing.Margin = margin; tourRing.Width = w; tourRing.Height = h;
            return;
        }
        var ease = new CubicEase { EasingMode = EasingMode.EaseOut };
        var time = TimeSpan.FromMilliseconds(Tokens.Number("motion.tour"));
        tourHole.BeginAnimation(RectangleGeometry.RectProperty,new RectAnimation(area,time) { EasingFunction = ease });
        tourRing.BeginAnimation(MarginProperty,new ThicknessAnimation(margin,time) { EasingFunction = ease });
        tourRing.BeginAnimation(WidthProperty,new DoubleAnimation(w,time) { EasingFunction = ease });
        tourRing.BeginAnimation(HeightProperty,new DoubleAnimation(h,time) { EasingFunction = ease });
    }
    void TourFollow(object sender,EventArgs e) {
        if (tour == null || tourBubble == null || tourPending || tourFollowing || tourSteps == null || root != tourRoot) return;
        var now = TourBounds(tourSteps[tourAt]);
        double width = root.ActualWidth > 0 ? root.ActualWidth : view.Width, height = root.ActualHeight > 0 ? root.ActualHeight : view.Height;
        bool sameWindow = Math.Abs(width - tourWindow.Width) < 0.5 && Math.Abs(height - tourWindow.Height) < 0.5;
        if (sameWindow && now.HasValue == !tourArea.IsEmpty && (!now.HasValue || NearRect(now.Value,tourArea))) return;
        tourFollowing = true;
        try { TourPut(now,false); } finally { tourFollowing = false; }
    }
    void TourRescaled() {
        if (tour != null) Dispatcher.BeginInvoke(new Action(delegate { TourFollow(this,EventArgs.Empty); }),DispatcherPriority.Loaded);
    }
    internal static bool NearRect(Rect a,Rect b) {
        return Math.Abs(a.X - b.X) < 0.5 && Math.Abs(a.Y - b.Y) < 0.5 && Math.Abs(a.Width - b.Width) < 0.5 && Math.Abs(a.Height - b.Height) < 0.5;
    }
    FrameworkElement TourBubble(TourStep step) {
        int count = tourSteps.Count;
        bool last = tourAt == count - 1;
        string title = step.Title();
        StackPanel body;
        var card = FloatingCard(Tokens.Number("control.tourBubble"),"Accent",out body);
        KeyboardNavigation.SetTabNavigation(card,KeyboardNavigationMode.Cycle);
        KeyboardNavigation.SetDirectionalNavigation(card,KeyboardNavigationMode.Cycle);
        AutomationProperties.SetName(card,title);
        var head = new DockPanel { Margin = new Thickness(0,-4,0,14) };
        var skip = Btn(T("tourSkip"),delegate { CloseTour(true); },"Ghost");
        skip.MinHeight = 28; skip.Padding = new Thickness(8,0,8,0); skip.FontSize = 12.5; skip.Margin = new Thickness(0,-2,-10,0);
        if (!last) { DockPanel.SetDock(skip,Dock.Right); head.Children.Add(skip); }
        var count2 = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
        count2.Children.Add(new TextBlock { Text = (tourAt + 1).ToString("00"), FontFamily = Theme.Pixel, FontSize = 20, Foreground = P("AccentLine"), VerticalAlignment = VerticalAlignment.Center });
        count2.Children.Add(new TextBlock { Text = " / " + count.ToString("00"), FontFamily = Mono, FontSize = 12, Foreground = P("Faint"), VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(2,3,0,0) });
        var kick = new TextBlock { Text = T(tourMini ? "tourGameKicker" : "tourKicker").ToUpper(locale.Culture), FontFamily = Mono, FontSize = 11.5, Foreground = P("Faint"),
            VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(14,3,0,0) };
        count2.Children.Add(kick);
        head.Children.Add(count2);
        body.Children.Add(head);
        var titleRow = new DockPanel();
        var tile = IconTile(step.Glyph,"Accent",40); tile.Margin = new Thickness(0,0,14,0); tile.VerticalAlignment = VerticalAlignment.Top;
        DockPanel.SetDock(tile,Dock.Left); titleRow.Children.Add(tile);
        var words = new StackPanel();
        words.Children.Add(Heading(title,18.5,P("Ink")));
        var text = Text(step.Body(),13.5,P("Muted")); text.Margin = new Thickness(0,6,0,0); text.LineHeight = 20;
        words.Children.Add(text);
        titleRow.Children.Add(words);
        body.Children.Add(titleRow);
        var foot = new DockPanel { Margin = new Thickness(0,22,0,0) };
        var buttons = new StackPanel { Orientation = Orientation.Horizontal };
        if (tourAt > 0) {
            var back = Btn("",delegate { TourMove(-1); },"Button",""); back.MinWidth = 40; back.Padding = new Thickness(0);
            back.ToolTip = T("tourBack") + "  ·  ←"; AutomationProperties.SetName(back,T("tourBack")); back.Margin = new Thickness(0,0,8,0);
            buttons.Children.Add(back);
        }
        var next = BtnAfter(last ? T("tourDone") : T("tourNext"),delegate { TourMove(1); },"Primary",last ? "" : "");
        next.ToolTip = (last ? T("tourDone") : T("tourNext")) + "  ·  →";
        buttons.Children.Add(next);
        DockPanel.SetDock(buttons,Dock.Right); foot.Children.Add(buttons);
        var marks = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
        for (int i = 0; i < count; i++)
            marks.Children.Add(new Border { Width = i == tourAt ? 18 : 6, Height = 6, Margin = new Thickness(0,0,5,0),
                Background = i == tourAt ? P("Accent") : i < tourAt ? P("AccentEdge") : P("EdgeStrong") });
        foot.Children.Add(marks);
        body.Children.Add(foot);
        var hint = new WrapPanel { Margin = new Thickness(0,14,0,0) };
        var keys = new List<Tuple<string,string>>();
        keys.Add(Tuple.Create("← →",T("tourKeysMove")));
        keys.Add(Tuple.Create(T("keyEnter"),last ? T("tourDone") : T("tourNext")));
        if (!last) keys.Add(Tuple.Create(T("keyEscape"),T("tourSkip")));
        foreach (var part in keys) {
            hint.Children.Add(KeyCap(part.Item1));
            var w = Text(part.Item2,11.5,P("Faint")); w.Margin = new Thickness(6,0,14,0); hint.Children.Add(w);
        }
        body.Children.Add(hint);
        if (!Motion.Still) Dispatcher.BeginInvoke(new Action(delegate { next.Focus(); }),DispatcherPriority.Input);
        return card;
    }
    internal void TourMove(int by) {
        if (tour == null) return;
        int at = tourAt + by;
        if (at >= tourSteps.Count) { CloseTour(true,true); return; }
        if (at < 0) return;
        tourAt = at;
        ShowTourStep(false);
    }
    internal void CloseTour(bool seen,bool finished = false) {
        bool open = tour != null;
        if (tour != null && overlay != null) overlay.Children.Remove(tour);
        if (tourRoot != null) { tourRoot.LayoutUpdated -= TourFollow; tourRoot = null; }
        tour = null; tourBubble = null; tourArea = Rect.Empty; tourPending = false; tourTarget = null; tourAlso = null;
        if (!seen || !open) return;
        TourSeen(prefs,tourMini,finished || tourAt >= tourSteps.Count - 1,tourSteps.Any(s => s.OnGame));
        Guard(Persist);
        detailsTab = tourWasTab ?? "overview"; gamePage = tourWasPage; section = tourWasSection ?? "general";
        if (tourMini) { if (page == "details") RenderPage(false); }
        else if (page != "library") Go("library");
        Keyboard.Focus(stage);
    }
    internal static void TourSeen(Preferences p,bool mini,bool finished,bool showedGame) {
        if (mini) { p.tourGame = Math.Max(p.tourGame,TourGameVersion); return; }
        p.tour = Math.Max(p.tour,TourVersion);
        if (showedGame || !finished) p.tourGame = Math.Max(p.tourGame,TourGameVersion);
    }
    internal static bool GameTourDue(Preferences p) { return p.tour >= TourVersion && p.tourGame < TourGameVersion; }
    bool TourKeys(KeyEventArgs e) {
        if (tour == null) {
            if (e.Key == Key.F1 && !keyCapture && bindAction < 0 && !Locked) { StartTour(0); return true; }
            return false;
        }
        var focused = Keyboard.FocusedElement as DependencyObject;
        return TourKey(e.Key,focused != null && tourBubble != null && focused != tourBubble && tourBubble.IsAncestorOf(focused));
    }
    internal bool TourKey(Key key,bool inside) {
        if (tour == null || tourSteps == null) return false;
        if (key == Key.Escape) { CloseTour(true); return true; }
        if (key == Key.Right || key == Key.PageDown) { TourMove(1); return true; }
        if (key == Key.Left || key == Key.PageUp) { TourMove(-1); return true; }
        if ((key == Key.Enter || key == Key.Space || key == Key.Tab || key == Key.Up || key == Key.Down) && inside) return false;
        if (key == Key.Enter) { TourMove(1); return true; }
        return true;
    }
    internal static string StartScreen(Preferences p) { return p.tour < TourVersion ? "tour" : null; }
    DispatcherTimer tourWait;
    void TourWhenReady() {
        if (demo || tourWait != null || StartScreen(prefs) == null) return;
        int tries = 0;
        tourWait = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(900) };
        tourWait.Tick += delegate {
            string due = StartScreen(prefs);
            if (++tries > 40 || due == null) { tourWait.Stop(); tourWait = null; return; }
            if (working || playing || warmGame != null || page == "setup" || overlay == null || overlay.Children.Count > 0 || !IsActive) return;
            tourWait.Stop(); tourWait = null;
            Guard(delegate { StartTour(0); });
        };
        tourWait.Start();
    }
    DispatcherTimer gameTourWait;
    internal bool GameTourWaiting { get { return gameTourWait != null; } }
    void GameTourWhenReady() {
        if (demo || tour != null || gameTourWait != null || !GameTourDue(prefs)) return;
        int tries = 0;
        gameTourWait = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(600) };
        gameTourWait.Tick += delegate {
            if (++tries > 20 || page != "details" || current == null || tour != null || !GameTourDue(prefs)) { gameTourWait.Stop(); gameTourWait = null; return; }
            if (working || playing || overlay == null || overlay.Children.Count > 0 || !IsActive) return;
            gameTourWait.Stop(); gameTourWait = null;
            Guard(delegate { StartTour(0,true); });
        };
        gameTourWait.Start();
    }

    void HelpCard(Panel column) {
        var card = Card(column,T("helpCard"),null);
        var again = Btn(T("tourReplay"),delegate { StartTour(0); },"Primary",Icons.Of("compass"));
        again.HorizontalAlignment = HorizontalAlignment.Left; again.Margin = new Thickness(0,6,0,10);
        card.Children.Add(again);
        foreach (var s in new[]{ Tuple.Create("Ctrl K",T("keySearch")), Tuple.Create("Ctrl O",T("addGames")), Tuple.Create("Ctrl 1 · 2 · 3 · 4",T("keyPages")),
                                 Tuple.Create("Ctrl Tab",T("keySections")), Tuple.Create("Ctrl " + T("keyEnter"),T("keyPlay")), Tuple.Create("F1",T("tourReplay")),
                                 Tuple.Create(T("keyEscape"),T("keyBack")) }) {
            var row = new DockPanel { Margin = new Thickness(0,5,0,5) };
            var k = KeyCap(s.Item1); DockPanel.SetDock(k,Dock.Right); row.Children.Add(k);
            row.Children.Add(Text(s.Item2,13.5,P("Ink")));
            card.Children.Add(row);
        }
        var pad = Text(T("keyPad"),12.5,P("Muted")); pad.Margin = new Thickness(0,8,0,4); card.Children.Add(pad);
    }

    static readonly string[] UxShots = {"play-states","tour-1","tour-2","tour-3","tour-4","tour-5","tour-6","tour-7","tour-8","tour-9","tour-10","tour-11",
        "tour-empty-1","tour-empty-2","tour-empty-3","tour-empty-4","tour-empty-5","tour-empty-6","tour-game-1","tour-game-2","tour-game-3","mods","mods-game","mods-empty","mods-drop","mods-asi",
        "optimize","optimize-done","reco-image","reco-upscaling","reco-rt"};
    void UxShot(string shot) {
        if (shot == "play-states") { overlay.Children.Add(PlayStatesSheet()); return; }
        if (shot.StartsWith("game-settings-")) { GameSettingsShot(shot); return; }
        if (shot.StartsWith("mods")) {
            modsGame = null; demoModsEmpty = shot == "mods-empty";
            if (shot == "mods-empty") { prefs.mods.Clear(); prefs.scriptHooks.Clear(); }
            if (shot == "mods-game") {
                modsGame = prefs.library[1]; modsGame.ownMods = true;
                modsGame.mods = new List<string> { "photo-filters.dll", "free-camera.dll" }; modsGame.scriptHooks = new List<string>(prefs.scriptHooks);
            }
            Draw(); Go("mods"); RenderPage(false);
            if (shot == "mods-drop") DropOverlay(true);
            if (shot == "mods-asi") Toast(T("failedTitle"),locale.Error(new Problem("modsAsi")),"error");
            return;
        }
        if (shot.StartsWith("reco-")) {
            current = prefs.library[0]; page = "details"; detailsTab = "settings";
            gamePage = shot == "reco-image" ? 0 : shot == "reco-upscaling" ? 1 : 2;
            demoGraphics = GraphicsSettings.Defaults(); demoGraphics.FrameGeneration = "4x"; demoGraphics.DlssMode = "quality";
            demoGraphics.RayTracingMode = "console"; prefs.streamBudget = 6000;
            Draw();
            return;
        }
        if (shot == "optimize" || shot == "optimize-done") {
            current = prefs.library[0]; page = "details"; detailsTab = "settings"; gamePage = 0;
            demoGraphics = GraphicsSettings.Defaults(); demoGraphics.FrameGeneration = "4x"; prefs.streamBudget = 6000;
            Draw();
            var t = Tuned;
            if (t == null) return;
            if (shot == "optimize") ShowOptimize(t);
            else ApplyOptimize(current,t,Optimizer.Diff(t,demoGraphics,current,prefs,WideDisplay).Where(c => c.Key != "console").ToList(),WideDisplay);
            return;
        }
        if (shot.StartsWith("tour-")) {
            bool mini = shot.StartsWith("tour-game-");
            int n = Int32.Parse(shot.Substring(shot.LastIndexOf('-') + 1),System.Globalization.CultureInfo.InvariantCulture);
            if (mini) { current = prefs.library[0]; page = "details"; detailsTab = "overview"; RenderPage(false); }
            StartTour(n - 1,mini);
        }
    }
}
}
