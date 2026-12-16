// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using Microsoft.Win32;
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;
using Forms = System.Windows.Forms;

namespace Kelvaroq {
internal sealed partial class Shell {
    FrameworkElement DetailsPage(GameEntry g) {
        var body = Page();
        var back = Btn(T("backToLibrary"),delegate { Go("library"); },"Ghost","\uE72B");
        back.HorizontalAlignment = HorizontalAlignment.Left; back.Margin = new Thickness(-10,-6,0,12); back.MinHeight = 34;
        body.Children.Add(back);
        AddPageFileNotice(body);
        body.Children.Add(Banner(g));
        var view = (FrameworkElement)Segmented(T("gameView"),new[]{T("gameOverview"),T("gameSettings")},detailsTab == "settings" ? 1 : 0,
            i => { detailsTab = i == 1 ? "settings" : "overview"; RenderPage(false); },wrap: false);
        view.Margin = new Thickness(0,18,0,0); view.HorizontalAlignment = HorizontalAlignment.Left;
        body.Children.Add(view);
        detailsSwitch = view;
        if (detailsTab == "settings") {
            section = "game";
            settingsTabs = null; presetsOpen = false; presetsNaming = false;
            var area = new Grid { Margin = new Thickness(0,18,0,0) };
            area.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            area.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            var head = new DockPanel { LastChildFill = false, Margin = new Thickness(0,0,0,22) };
            gameHeadHost = new Border { VerticalAlignment = VerticalAlignment.Center };
            DockPanel.SetDock(gameHeadHost,Dock.Right); head.Children.Add(gameHeadHost);
            head.Children.Add(GameSearchField());
            Panel.SetZIndex(head,1);
            area.Children.Add(head);
            sectionHost = new Border { Child = Section() };
            Grid.SetRow(sectionHost,1); area.Children.Add(sectionHost);
            body.Children.Add(area);
            if (!presetsHooked) { presetsHooked = true; PreviewMouseDown += PresetsOutside; }
            return Scroll(body);
        }
        if (lastCrash != null && lastCrash.Game == g) body.Children.Add(CrashStrip(lastCrash));
        var past = OutputStrip(g);
        if (past != null) body.Children.Add(past);
        var fgLow = FgBaseStrip(g);
        if (fgLow != null) body.Children.Add(fgLow);
        var heavy = HeavyStrip(g);
        if (heavy != null) body.Children.Add(heavy);
        body.Children.Add(Stats(g));

        var columns = new Columns { MinColumn = 440, Margin = new Thickness(0,24,0,0) };
        GameOptions(columns,g);
        if (demo || Product.Enabled("KELVAROQ_SAVE_HISTORY")) { SaveFilesCard(columns); Saves(columns); }
        if (demo || (Product.Enabled("KELVAROQ_SAVE_HISTORY") && Product.Enabled("KELVAROQ_LAUNCHER_STORAGE"))) { ProfilesCard(columns); StartPointsCard(columns); }
        Tools(columns,g);
        body.Children.Add(columns);
        return Scroll(body);
    }
    bool presetsHooked;
    FrameworkElement detailsSwitch;
    FrameworkElement Banner(GameEntry g) {
        double height = WideView ? 380 : view.Height >= 960 ? 336 : 296;
        var host = new Grid { Height = height };
        var clip = new Grid();
        clip.Children.Add(CoverHost(g,"banner"));
        var s = pal["Scrim"];
        var floor = new LinearGradientBrush { StartPoint = new Point(0.5,0), EndPoint = new Point(0.5,1) };
        floor.GradientStops.Add(new GradientStop(Color.FromArgb(10,s.R,s.G,s.B),0));
        floor.GradientStops.Add(new GradientStop(Color.FromArgb(90,s.R,s.G,s.B),0.35));
        floor.GradientStops.Add(new GradientStop(Color.FromArgb(215,s.R,s.G,s.B),0.72));
        floor.GradientStops.Add(new GradientStop(Color.FromArgb(245,s.R,s.G,s.B),1));
        clip.Children.Add(new Border { Background = floor });
        var side = new LinearGradientBrush { StartPoint = new Point(0,0.5), EndPoint = new Point(1,0.5) };
        side.GradientStops.Add(new GradientStop(Color.FromArgb(150,s.R,s.G,s.B),0));
        side.GradientStops.Add(new GradientStop(Color.FromArgb(0,s.R,s.G,s.B),0.6));
        clip.Children.Add(new Border { Background = side });
        var bottom = new DockPanel { VerticalAlignment = VerticalAlignment.Bottom, Margin = new Thickness(36,0,32,30) };
        var actions = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Bottom };
        var play = PlayButton(g,true);
        double tall = play.MinHeight;
        actions.Children.Add(play);
        var warm = Btn(T(g.shaders == "ready" ? "warmAgain" : g.shaders == "needed" && g.prepared > 0 ? "resume" : "warmUp"),delegate { StartWarmup(g); Go("warmup"); },"GlassStyle","\uE945");
        warm.MinHeight = tall; if (WideView) warm.FontSize = 15; warm.Margin = new Thickness(12,0,0,0); warm.IsEnabled = (demo || Precompile.Available) && g != warmGame && !working;
        WhilePlaying(warm);
        bool thenPlay = g == warmThenPlay;
        if (thenPlay) { Button skip; var ways = ThenPlayButtons(g,tall,"GlassStyle","GlassStyle",out skip); ways.Margin = new Thickness(12,0,0,0); actions.Children.Add(ways); }
        else actions.Children.Add(warm);
        var right = new StackPanel { VerticalAlignment = VerticalAlignment.Bottom };
        right.Children.Add(actions);
        if (thenPlay) right.Children.Add(SkipCost(true));
        if ((Benchmark.Supports(g) && Benchmark.Available) || demo) {
            double fps = demo && g.benchAt == 0 ? 59.2 : g.benchFps;
            long at = demo && g.benchAt == 0 ? DateTimeOffset.UtcNow.AddDays(-1).ToUnixTimeSeconds() : g.benchAt;
            string last = at > 0 ? T(g.benchPartial ? "benchLastPartial" : "benchLast",fps.ToString("0.0",locale.Culture),
                DateTimeOffset.FromUnixTimeSeconds(at).ToLocalTime().ToString("d",locale.Culture)) : null;
            var bench = BenchButton(g,tall,last);
            bench.Margin = new Thickness(12,0,0,0); bench.IsEnabled = demo || (!working && (warmGame == null || warmGame == bgWarm));
            WhilePlaying(bench);
            actions.Children.Insert(1,bench);
            var past = Btn("",delegate { ShowBenchHistory(g); },"GlassStyle",GlyphOf(0xE81C));
            past.MinHeight = tall; past.Margin = new Thickness(8,0,0,0); past.ToolTip = T("benchHistory");
            System.Windows.Automation.AutomationProperties.SetName(past,T("benchHistory"));
            actions.Children.Insert(2,past);
        }
        right.Margin = new Thickness(0,20,0,0); right.HorizontalAlignment = HorizontalAlignment.Left;
        DockPanel.SetDock(right,Dock.Bottom); bottom.Children.Add(right);
        var text = new StackPanel { VerticalAlignment = VerticalAlignment.Bottom, Margin = new Thickness(0,0,24,0) };
        text.Children.Add(ShaderPill(g,true));
        var title = Heading(g.Title,height > 260 ? 40 : 34,P("OnArt")); title.Margin = new Thickness(0,12,0,4); title.TextTrimming = TextTrimming.CharacterEllipsis; title.TextWrapping = TextWrapping.NoWrap;
        text.Children.Add(title);
        text.Children.Add(Line(demo ? Demo.Folder(g.Title) : Path.GetDirectoryName(g.path),13,P("OnArtMuted")));
        bottom.Children.Add(text);
        clip.Children.Add(bottom);
        Chamfer under, edge;
        host.Children.Add(CutBox("banner",clip,P("Surface"),pal.Shadow(40,14,0.5),P("GlassEdge"),out under,out edge));
        var tab = (System.Windows.Shapes.Path)Theme.Tab(P("Accent"),Tokens.Number("shape.tab.bannerWidth"));
        host.Children.Add(tab);
        Tinted(g,t => { edge.Stroke = Palette.Solid(t.Fill,Tokens.Number("tint.edgeAlpha")); tab.Fill = Palette.Solid(t.Fill); });
        return host;
    }
    FrameworkElement Stats(GameEntry g) {
        var grid = new System.Windows.Controls.Primitives.UniformGrid { Rows = 1, Columns = 4, Margin = new Thickness(-8,20,-8,0) };
        grid.Children.Add(Stat("\uE916",T("playTime"),Played(g.playSeconds),null));
        grid.Children.Add(Stat("\uE787",T("lastPlayedLabel"),Cap(g.lastPlayed > 0 ? Ago(g.LastPlayed) : T("never")),null));
        string session = SessionConsoleOf(g), next = NextConsoleOf(g);
        grid.Children.Add(Stat("\uE7FC",T("consoleProfile"),ConsoleName(session ?? next),null,ConsolesDiffer(session,next) ? T("consoleNextLaunch",ConsoleName(next)) : null));
        grid.Children.Add(Stat("\uE945",T("shaders"),ShaderLabel(g),ShaderBrush(g)));
        return grid;
    }
    FrameworkElement Stat(string glyph,string label,string value,Brush dot,string note = null) {
        var tile = new Grid { Margin = new Thickness(8,0,8,0) };
        var under = Theme.Cut("card"); under.Fill = P("Glass"); under.Effect = pal.Shadow(22,6,0.25);
        tile.Children.Add(under);
        var face = Theme.Cut("card"); face.Stroke = P("Edge"); face.Padding = new Thickness(18,15,16,16);
        var stack = new StackPanel();
        var head = new StackPanel { Orientation = Orientation.Horizontal };
        head.Children.Add(Glyph(glyph,13,P("Faint")));
        var l = Line(label,12.5,P("Muted"),500); l.Margin = new Thickness(8,0,0,0); head.Children.Add(l);
        stack.Children.Add(head);
        var row = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0,9,0,0) };
        if (dot != null) { var d = Dot(dot,true); d.Margin = new Thickness(0,2,9,0); row.Children.Add(d); }
        var v = Line(value,18,P("Ink"),600); v.FontFamily = Display; row.Children.Add(v);
        stack.Children.Add(row);
        if (note != null) { var n = Text(note,12,P("Muted")); n.Margin = new Thickness(0,4,0,0); n.TextWrapping = TextWrapping.Wrap; stack.Children.Add(n); }
        face.Child = stack; tile.Children.Add(face);
        return tile;
    }
    void GameOptions(Panel column,GameEntry g) {
        var card = Card(column,T("launchOptions"),null);
        string session = SessionConsoleOf(g), next = NextConsoleOf(g);
        Row(card,T("consoleProfile"),ConsolesDiffer(session,next) ? T("consoleThisSession",ConsoleName(session)) : null,Segmented(T("consoleProfile"),
            new[]{T("seriesX"),T("seriesS")},next == "series-s" ? 1 : 0,i => { ChooseConsole(g,GameEntry.Consoles[i]); RenderPage(false); }));
        Row(card,T("preload"),T("preloadHint"),Switch(T("preload"),g.preload && Product.PreloadAllowed,Product.PreloadAllowed,
            on => { g.preload = on; Persist(); }));
        ChangedRow(card,g);
    }
    void RuleRows(Panel card,GameEntry g) {
        var effective = prefs.For(g);
        var list = new StackPanel { Margin = new Thickness(0,0,0,8) };
        foreach (var rule in ProfileRule.Rules) {
            var value = rule.Value(hardware,effective);
            string inherited = Environment.GetEnvironmentVariable(rule.Key);
            if (!value.HasValue && inherited == null) continue;
            UIElement control;
            if (inherited != null) control = Text(T("environmentValue",inherited),13.5,P("Ink"));
            else {
                var combo = new ComboBox { Width = 96, ItemsSource = rule.Choices, SelectedItem = value.Value };
                AutomationProperties.SetName(combo,T(rule.Label));
                combo.SelectionChanged += delegate { Guard(delegate { g.profileValues[rule.Key] = (int)combo.SelectedItem; Persist(); }); };
                control = combo;
            }
            list.Children.Add(RuleLine(T(rule.Label),rule.Key,control));
        }
        card.Children.Add(new Border { Background = P("Field"), Padding = new Thickness(16,4,12,4), Child = list, Margin = new Thickness(0,0,0,10) });
    }
    FrameworkElement RuleLine(string label,string key,UIElement control) {
        var dock = new DockPanel { Margin = new Thickness(0,7,0,7) };
        var host = new Border { Child = control, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(16,0,0,0) };
        DockPanel.SetDock(host,Dock.Right); dock.Children.Add(host);
        var text = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        text.Children.Add(Text(label,13.5,P("Ink"),500));
        var k = Text(key,11.5,P("Faint")); k.FontFamily = Mono; k.Margin = new Thickness(0,2,0,0); text.Children.Add(k);
        dock.Children.Add(text);
        return dock;
    }
    void Tools(Panel column,GameEntry g) {
        var card = Card(column,T("tools"),null);
        var actions = Actions(card,4);
        Add(actions,Btn(T("journalButton"),delegate { if (!demo) ShowJournal(true); },"Button",GlyphOf(0xE7C3)));
        if (Diagnostics.Enabled) Add(actions,ExportButton());
        Add(actions,Btn(T("reportIssue"),delegate { ShowReport(null,true); },"Button",Icons.Of("flag")));
        Add(actions,Btn(T("openGameFolder"),delegate { Reveal(Path.GetDirectoryName(g.path)); },"Button","\uE838"));
        Add(actions,Btn(T("openSaves"),delegate { Reveal(prefs.ActiveData); },"Button","\uE8B7"));
        Add(actions,Btn(T("openCache"),delegate { Reveal(prefs.ActiveCache); },"Button","\uE8B7"));
        SteamButton(actions,g);
        var remove = Add(actions,Btn(T("removeGame"),delegate { Remove(g); },"DangerStyle","\uE74D"));
        WhilePlaying(remove);
        remove.IsEnabled = g != warmGame;
    }
    Crash lastCrash;
    StackPanel CrashStrip(Crash crash) {
        var strip = new Border { Background = P("DangerSoft"), Padding = new Thickness(16,10,10,10), Margin = new Thickness(0,16,0,0) };
        var dock = new DockPanel();
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
        var report = Btn(T("lastCrash"),delegate { ShowReport(crash); },"Primary",GlyphOf(0xE783)); report.Margin = new Thickness(10,0,0,0);
        var found = new StackPanel();
        var check = DiagnoseButton(found,delegate { ShowReport(crash); }); check.Margin = new Thickness(10,0,0,0);
        var journal = Btn(T("journalButton"),delegate { if (!demo) ShowJournal(true); },"Button",GlyphOf(0xE7C3)); journal.Margin = new Thickness(10,0,0,0);
        buttons.Children.Add(report); buttons.Children.Add(check); buttons.Children.Add(journal);
        DockPanel.SetDock(buttons,Dock.Right); dock.Children.Add(buttons);
        var line = new DockPanel { VerticalAlignment = VerticalAlignment.Center };
        var mark = Glyph(GlyphOf(0xE783),15,P("Danger")); DockPanel.SetDock(mark,Dock.Left); line.Children.Add(mark);
        var words = Text(T("lastCrashStrip",Lowered(T(crash.AloneKey,crash.Status))),13.5,P("Ink"),500); words.Margin = new Thickness(10,0,0,0); words.TextWrapping = TextWrapping.Wrap;
        line.Children.Add(words);
        dock.Children.Add(line);
        strip.Child = dock;
        var whole = new StackPanel();
        whole.Children.Add(strip); whole.Children.Add(found);
        return whole;
    }
    internal static int[] PanelSize(Display d) {
        if (d == null) return null;
        return d.NativeWidth > 0 && d.NativeHeight > 0 ? new[]{ d.NativeWidth, d.NativeHeight } : new[]{ d.Width, d.Height };
    }
    readonly HashSet<string> outputClosed = new HashSet<string>();
    FrameworkElement OutputStrip(GameEntry g) {
        if (demo) return null;
        var settings = GraphicsFor(g);
        var screen = PanelSize(GameMonitor(settings));
        if (screen == null) return null;
        string console = NextConsole(settings);
        var fit = FitOffer(settings,console,screen[0],screen[1]);
        if (fit == null) return null;
        var output = OutputShapes.OutputOf(settings,console,screen[0],screen[1]);
        string closedKey = TitleKey(g) + "|" + SizeText(output) + "|" + SizeText(screen);
        if (outputClosed.Contains(closedKey)) return null;
        string sentence = T("outputPast",SizeText(output),SizeText(screen));
        var strip = new Border { Background = P("AmberSoft"), Padding = new Thickness(16,10,8,10), Margin = new Thickness(0,16,0,0) };
        var dock = new DockPanel();
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
        var fitButton = Btn(T("outputFit"),delegate {
            Guard(delegate {
                var now = GraphicsFor(g);
                if (now.ReadOnly) return;
                now.Resolution = fit[0].ToString(System.Globalization.CultureInfo.InvariantCulture) + "x" + fit[1].ToString(System.Globalization.CultureInfo.InvariantCulture);
                now.Save(TitleHome(g),"launcher"); SharedWritten();
                LogImage("the output fitted to the screen (" + SizeText(output) + " past " + SizeText(screen) + ")",now);
            });
            RenderPage(false);
        },"Primary",GlyphOf(0xE740));
        fitButton.IsEnabled = !working && !(playing && playGame == g); fitButton.Margin = new Thickness(10,0,0,0);
        AutomationProperties.SetName(fitButton,T("outputFit") + ", " + SizeText(fit));
        buttons.Children.Add(fitButton);
        var hide = Btn("",delegate { outputClosed.Add(closedKey); RenderPage(false); },"IconStyle",GlyphOf(0xE711));
        hide.ToolTip = T("close"); AutomationProperties.SetName(hide,T("close")); hide.Margin = new Thickness(4,0,0,0);
        buttons.Children.Add(hide);
        DockPanel.SetDock(buttons,Dock.Right); dock.Children.Add(buttons);
        var line = new DockPanel { VerticalAlignment = VerticalAlignment.Center };
        var mark = Glyph(GlyphOf(0xE7BA),15,P("Amber")); mark.VerticalAlignment = VerticalAlignment.Top; mark.Margin = new Thickness(0,2,0,0);
        DockPanel.SetDock(mark,Dock.Left); line.Children.Add(mark);
        var words = Text(sentence,13.5,P("Ink"),600); words.TextWrapping = TextWrapping.Wrap; words.Margin = new Thickness(10,0,0,0);
        line.Children.Add(words);
        dock.Children.Add(line);
        strip.Child = dock;
        AutomationProperties.SetName(strip,sentence);
        return strip;
    }
    internal static void OutputStripChecks() {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("outputStrip: " + what); };
        var dsr = new Display { Width = 3840, Height = 2160, NativeWidth = 2560, NativeHeight = 1440 };
        var plain = new Display { Width = 1920, Height = 1080 };
        need(PanelSize(dsr)[0] == 2560 && PanelSize(dsr)[1] == 1440 && PanelSize(plain)[0] == 1920 && PanelSize(null) == null,"the panel's own size, DSR left out");
        var mine = GraphicsSettings.Defaults(); mine.Resolution = "3840x2160";
        var fit = FitOffer(mine,"series-x",2560,1440);
        need(fit != null && fit[0] == 2560 && fit[1] == 1440,"the player's 4K on a 1440p screen: 2560x1440");
        var at1080 = FitOffer(mine,"series-x",1920,1080);
        need(at1080 != null && at1080[0] == 1920 && at1080[1] == 1080,"the player's 4K on a 1080p screen: 1920x1080");
        need(ScreenOffer(mine,"series-x",2560,1440) == null,"a size chosen: no question at Play");
        need(FitOffer(mine,"series-x",3840,2160) == null,"an output within the screen: nothing");
        var own = GraphicsSettings.Defaults();
        need(own.Resolution == null && FitOffer(own,"series-x",2560,1440) == null && ScreenOffer(own,"series-x",2560,1440) == null,
            "none chosen on a 1440p screen: no strip, no question at Play (the engine fits the output to the screen)");
        need(FitOffer(own,"series-x",1920,1080) == null && FitOffer(own,"series-s",2560,1440) == null && FitOffer(own,"series-x",3840,2160) == null,
            "none chosen: nothing on any screen");
        var small = GraphicsSettings.Defaults(); small.Resolution = "1920x1080";
        need(FitOffer(small,"series-x",2560,1440) == null,"1080p on a 1440p screen: nothing");
        foreach (string code in Locale.Codes) {
            var l = new Locale(code);
            need(l.T("outputPast","3840 × 2160","2560 × 1440").Contains("2560 × 1440") && l.T("outputFit").Length > 0,"the words in " + code);
        }
        Console.WriteLine("outputStrip: an output the player chose past the panel's own size offered the screen's; none chosen, nothing (the engine fits it); nothing changed without the click");
    }
    internal static string NotchLower(string mode) {
        switch (mode) {
            case "dlaa": return "quality";
            case "quality": return "balanced";
            case "balanced": return "performance";
            default: return null;
        }
    }
    internal static bool FgBaseLow(bool benchFg,double benchFps,string frameGenerationNow) {
        return benchFg && benchFps > 0 && benchFps < 30 && frameGenerationNow != null && frameGenerationNow != "off";
    }
    readonly HashSet<string> fgLowClosed = new HashSet<string>();
    FrameworkElement FgBaseStrip(GameEntry g) {
        if (demo) return null;
        var settings = GraphicsFor(g);
        if (!FgBaseLow(g.benchFg,g.benchFps,settings.FrameGeneration)) return null;
        string key = TitleKey(g) + "|" + g.benchAt;
        if (fgLowClosed.Contains(key)) return null;
        string lower = settings.Upscaler == "dlss" || settings.Upscaler == "fsr" ? NotchLower(settings.DlssMode) : null;
        string sentence = T("fgBaseLow");
        var strip = new Border { Background = P("AmberSoft"), Padding = new Thickness(16,10,8,10), Margin = new Thickness(0,16,0,0) };
        var dock = new DockPanel();
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
        if (lower != null && !settings.ReadOnly) {
            var notch = Btn(T("fgBaseLower"),delegate {
                Guard(delegate {
                    var now = GraphicsFor(g);
                    if (now.ReadOnly) return;
                    now.DlssMode = lower; now.Save(TitleHome(g),"launcher"); SharedWritten();
                    LogImage("the upscaler one notch lower after a benchmark's base under 30 frames a second with frame generation",now);
                });
                fgLowClosed.Add(key); RenderPage(false);
            },"Primary",GlyphOf(0xE74A));
            notch.IsEnabled = !working && !(playing && playGame == g); notch.Margin = new Thickness(10,0,0,0);
            buttons.Children.Add(notch);
        }
        var hide = Btn("",delegate { fgLowClosed.Add(key); RenderPage(false); },"IconStyle",GlyphOf(0xE711));
        hide.ToolTip = T("close"); AutomationProperties.SetName(hide,T("close")); hide.Margin = new Thickness(4,0,0,0);
        buttons.Children.Add(hide);
        DockPanel.SetDock(buttons,Dock.Right); dock.Children.Add(buttons);
        var line = new DockPanel { VerticalAlignment = VerticalAlignment.Center };
        var mark = Glyph(GlyphOf(0xE7BA),15,P("Amber")); mark.VerticalAlignment = VerticalAlignment.Top; mark.Margin = new Thickness(0,2,0,0);
        DockPanel.SetDock(mark,Dock.Left); line.Children.Add(mark);
        var words = Text(sentence,13.5,P("Ink"),600); words.TextWrapping = TextWrapping.Wrap; words.Margin = new Thickness(10,0,0,0);
        line.Children.Add(words);
        dock.Children.Add(line);
        strip.Child = dock;
        AutomationProperties.SetName(strip,sentence);
        return strip;
    }
    readonly HashSet<string> heavyClosed = new HashSet<string>();
    static readonly string[] HeavyShots = { "details-heavy", "details-heavy-optimize" };
    static readonly string[] PcDefaultsShots = { "details-optimize-8g", "details-optimize-rx9000" };
    static readonly string[] SmallCardShots = { "details-optimize-small", "details-settings-small" };
    FrameworkElement HeavyStrip(GameEntry g) {
        var t = TunedFor(g);
        if (t == null) return null;
        var settings = GraphicsFor(g);
        var primary = Monitors().FirstOrDefault(m => m.Primary);
        int display = settings.DisplayNumber("height") ?? (primary != null ? primary.Height : 0);
        double? lastFps = null;
        if (!demo) {
            var engine = FrameGen.FromFile(Path.Combine(TitleHome(g),"capabilities.json"));
            if (engine != null && engine.FromEngine) lastFps = engine.Measured != null ? engine.Measured.Median : engine.BaseFps;
        }
        string why = Optimizer.Heavier(t,settings,display,lastFps,NextConsole(settings));
        if (why == null) return null;
        string closedKey = TitleKey(g) + "|" + why;
        if (heavyClosed.Contains(closedKey)) return null;
        var output = OutputOf(settings);
        string detail = why == "slow" ? T("heavySlow",lastFps.Value.ToString("0",locale.Culture)) : T("heavyNative",output[0] + " × " + output[1]);
        var strip = new Border { Background = P("AmberSoft"), Padding = new Thickness(16,10,8,10), Margin = new Thickness(0,16,0,0) };
        var dock = new DockPanel();
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
        var optimize = Btn(T("optOpen"),delegate { if (current == g) ShowOptimize(t); },"Primary",GlyphOf(0xE9F5));
        optimize.IsEnabled = !working; optimize.Margin = new Thickness(10,0,0,0);
        buttons.Children.Add(optimize);
        var hide = Btn("",delegate { heavyClosed.Add(closedKey); RenderPage(false); },"IconStyle",GlyphOf(0xE711));
        hide.ToolTip = T("close"); AutomationProperties.SetName(hide,T("close")); hide.Margin = new Thickness(4,0,0,0);
        buttons.Children.Add(hide);
        DockPanel.SetDock(buttons,Dock.Right); dock.Children.Add(buttons);
        var line = new DockPanel { VerticalAlignment = VerticalAlignment.Center };
        var mark = Glyph(GlyphOf(0xE7BA),15,P("Amber")); mark.VerticalAlignment = VerticalAlignment.Top; mark.Margin = new Thickness(0,2,0,0);
        DockPanel.SetDock(mark,Dock.Left); line.Children.Add(mark);
        var words = new StackPanel { Margin = new Thickness(10,0,0,0) };
        var title = Text(T("heavyTitle"),13.5,P("Ink"),600); title.TextWrapping = TextWrapping.Wrap; words.Children.Add(title);
        var why2 = Text(detail,12.5,P("Muted")); why2.Margin = new Thickness(0,2,0,0); words.Children.Add(why2);
        line.Children.Add(words);
        dock.Children.Add(line);
        strip.Child = dock;
        AutomationProperties.SetName(strip,T("heavyTitle") + ". " + detail);
        return strip;
    }
    Button ExportButton() {
        return Btn(T("exportDiagnostics"),delegate { ShowReport(null); },"Button","\uE9D9");
    }
}
}
