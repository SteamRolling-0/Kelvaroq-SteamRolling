// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal enum PlayState { Ready, Preparing, Playing, Repair, Unavailable }
    PlayState? demoPlay;
    string demoPlayReason;
    DateTime engineChecked; string engineProblem;
    string EngineProblemNow() {
        if (demo) return null;
        if (DateTime.UtcNow - engineChecked > TimeSpan.FromSeconds(10)) { engineProblem = EngineProblem(); engineChecked = DateTime.UtcNow; }
        return engineProblem;
    }
    PlayState PlayStateOf(GameEntry g,out string reason) {
        reason = null;
        if (demoPlay.HasValue) { reason = demoPlayReason; return demoPlay.Value; }
        if (playing && playGame == g) return PlayState.Playing;
        if (playing) { reason = T("whilePlaying"); return PlayState.Unavailable; }
        if (warmGame != null && (!WarmGivesWay || warmThenPlay == warmGame)) {
            if (warmGame == g) return PlayState.Preparing;
            reason = T("playWaitsWarm",warmGame.Title); return PlayState.Unavailable;
        }
        string problem = EngineProblemNow();
        if (problem != null) { reason = problem; return PlayState.Repair; }
        if (!demo && Requirements.WindowsTooOld(Requirements.WindowsBuildNow())) { reason = T("windowsRequired"); return PlayState.Unavailable; }
        if (!demo && !File.Exists(g.path)) { reason = T("playGameMissing"); return PlayState.Unavailable; }
        if (working) { reason = T("playBusy"); return PlayState.Unavailable; }
        return PlayState.Ready;
    }
    Button PlayButton(GameEntry g,bool large) {
        string reason;
        var state = PlayStateOf(g,out reason);
        var b = new Button { Style = S("PlayStyle"), MinHeight = Tokens.Number(large ? (WideView ? "control.playWide" : "control.play") : "control.playCompact"),
            MinWidth = Tokens.Number("control.playMinWidth") - (large ? 0 : 16), Padding = new Thickness(0) };
        string label, sub, icon = "play";
        Brush ink = P("AccentInk"), subInk = Palette.Solid(pal["AccentInk"],Tokens.Number("tint.subInk"));
        bool filled = true;
        Action click = delegate { Launch(g); };
        switch (state) {
            case PlayState.Preparing:
                label = T("playPreparing",WarmPercent());
                sub = warmReading ? T("readingShaders") : warmValue.Total > 0 ? T("preparedOf",Grouped(warmValue.Done),Grouped(warmValue.Total)) : T("checkingShaders");
                b.Background = DeepFill(); ink = P("OnArt"); subInk = P("OnArtMuted"); icon = null;
                b.BorderBrush = P("AccentEdge");
                click = delegate { Go("warmup"); };
                break;
            case PlayState.Playing:
                string session = SessionConsoleOf(g), next = NextConsoleOf(g);
                label = T("playLive"); sub = ConsoleWords(locale,session,next) + (ConsolesDiffer(session,next) ? "" : "  ·  " + T("playLiveHint"));
                var js = journalSession;
                if (js != null && !js.Ended && !js.InGame) {
                    label = T(js.Startup == "loading" ? "phaseLoading" : "phaseStarting");
                    if (js.Startup == "shaders" && js.StartTotal > 0) sub = T("startupShadersCount",Grouped(js.StartDone),Grouped(js.StartTotal));
                }
                b.Background = TealFill(); ink = P("OnArt"); subInk = P("OnArtMuted"); icon = null;
                b.BorderBrush = Palette.Solid(Color.FromRgb(0x78,0xD8,0xD7),0.7);
                click = delegate { if (!demo) ShowJournal(true); };
                break;
            case PlayState.Repair:
                label = T("repair"); sub = FirstLine(reason);
                b.Background = AmberFill(); icon = "wrench"; filled = false;
                click = RepairEngine;
                break;
            case PlayState.Unavailable:
                label = T("playUnavailable"); sub = FirstLine(reason);
                b.Background = P("GlassButton"); b.BorderBrush = P("GlassEdge"); ink = P("OnArt"); subInk = P("OnArtMuted"); icon = "lock"; filled = false;
                click = null;
                break;
            default:
                label = T("play");
                sub = ConsoleName(NextConsoleOf(g));
                Tinted(g,t => b.Background = t.Gradient());
                break;
        }
        FrameworkElement lead;
        double mark = large ? 34 : 30;
        if (icon != null) lead = Theme.ActionIcon(icon,ink,filled,large);
        else if (state == PlayState.Playing) {
            var dot = new Grid { Width = mark, Height = mark };
            var live = Dot(Palette.Solid(Color.FromRgb(0x78,0xD8,0xD7)),true); live.HorizontalAlignment = HorizontalAlignment.Center; Motion.Pulse(live);
            dot.Children.Add(live); lead = dot;
        } else {
            var ring = Theme.Spinner(large ? 20 : 18,P("Accent"));
            lead = new Border { Width = mark, Height = mark, Child = ring };
        }
        var content = Theme.ActionContent(lead,label,sub,ink,subInk,large,WideView,locale.Culture);
        if (state == PlayState.Preparing && (warmValue.Total > 0 || warmReading || warmHadRead)) {
            double done = Math.Max(0,Math.Min(1,WarmFraction()));
            var bar = new Grid { Height = 3, VerticalAlignment = VerticalAlignment.Bottom };
            bar.Children.Add(new Border { Background = Palette.Solid(Colors.White,0.12) });
            var fill = new Border { Background = pal.AccentFill, HorizontalAlignment = HorizontalAlignment.Stretch, RenderTransform = new ScaleTransform(done,1),
                RenderTransformOrigin = new Point(0,0.5) };
            bar.Children.Add(fill);
            content.Children.Add(bar);
        }
        b.Content = content;
        b.HorizontalContentAlignment = HorizontalAlignment.Stretch;
        if (state == PlayState.Unavailable) { Unavailable(b,reason ?? sub); b.Opacity = 1; }
        else b.ToolTip = state == PlayState.Ready ? T("playTip") : reason ?? sub;
        if (state == PlayState.Repair) b.ToolTip = reason;
        AutomationProperties.SetName(b,label + " " + g.Title);
        if (!String.IsNullOrEmpty(sub)) AutomationProperties.SetHelpText(b,reason ?? sub);
        if (click != null) b.Click += delegate { Guard(click); };
        tourTargets["play"] = b;
        return b;
    }
    static string FirstLine(string s) {
        if (String.IsNullOrEmpty(s)) return s;
        int at = s.IndexOfAny(new[]{'\n','\r'});
        return at < 0 ? s : s.Substring(0,at);
    }
    Brush DeepFill() { return pal.Gradient("preparing"); }
    Brush TealFill() { return pal.Gradient("playing"); }
    Brush AmberFill() { return pal.Gradient("repair"); }
    Button BenchButton(GameEntry g,double height,string last) {
        var b = new Button { Style = S("BenchStyle"), MinHeight = height, Padding = new Thickness(16,0,18,0) };
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        var icon = Glyph(GlyphOf(0xEC4A),17,null); icon.SetBinding(TextBlock.ForegroundProperty,new System.Windows.Data.Binding { Path = new PropertyPath(Kit.IconBrushProperty), Source = b });
        icon.Margin = new Thickness(0,0,10,0); row.Children.Add(icon);
        var words = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        words.Children.Add(new TextBlock { Text = T("benchButton"), FontWeight = FontWeights.SemiBold, FontSize = WideView ? 15 : 14 });
        if (last != null) words.Children.Add(new TextBlock { Text = last, FontFamily = Mono, FontSize = 11, Foreground = P("OnArtMuted"), Margin = new Thickness(0,1,0,0) });
        row.Children.Add(words);
        b.Content = row;
        AutomationProperties.SetName(b,T("benchButton"));
        b.Click += delegate { Guard(delegate { StartBenchmark(g); }); };
        tourTargets["bench"] = b;
        return b;
    }
    FrameworkElement PlayStatesSheet() {
        var g = prefs.library[0];
        var shade = new Grid { Background = P("Shade") };
        StackPanel body;
        var card = FloatingCard(Math.Min(940,view.Width - 80),"Accent",out body);
        body.Children.Add(Theme.Kicker(T("playStatesTitle"),P("Accent"),P("Muted"),locale.Culture));
        var grid = new System.Windows.Controls.Primitives.UniformGrid { Columns = 2, Margin = new Thickness(-6,14,-6,0) };
        var saved = warmValue;
        warmValue = new WarmupProgress { Done = 1794, Total = 3900 };
        var states = new[]{ Tuple.Create(PlayState.Ready,(string)null), Tuple.Create(PlayState.Preparing,(string)null), Tuple.Create(PlayState.Playing,(string)null),
            Tuple.Create(PlayState.Repair,locale.Error(new Problem("engineAgilityMissing",@"native\D3D12"))),
            Tuple.Create(PlayState.Unavailable,T("playWaitsWarm","Aster Drift")) };
        foreach (var s in states) {
            demoPlay = s.Item1; demoPlayReason = s.Item2;
            var cell = new Grid { Height = 112, Margin = new Thickness(6) };
            cell.Children.Add(CoverHost(g,"hero"));
            var scrim = new LinearGradientBrush { StartPoint = new Point(0,0.5), EndPoint = new Point(1,0.5) };
            scrim.GradientStops.Add(new GradientStop(Color.FromArgb(235,6,11,23),0)); scrim.GradientStops.Add(new GradientStop(Color.FromArgb(120,6,11,23),1));
            cell.Children.Add(new Border { Background = scrim });
            var stack = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(18,0,18,0) };
            var name = new TextBlock { Text = s.Item1.ToString().ToUpperInvariant(), FontFamily = Mono, FontSize = 10.5, Foreground = P("OnArtMuted"), Margin = new Thickness(0,0,0,8) };
            stack.Children.Add(name);
            var b = PlayButton(g,true); b.HorizontalAlignment = HorizontalAlignment.Left;
            stack.Children.Add(b);
            cell.Children.Add(stack);
            cell.ClipToBounds = true;
            grid.Children.Add(cell);
        }
        demoPlay = null; demoPlayReason = null; warmValue = saved;
        body.Children.Add(grid);
        shade.Children.Add(card);
        return shade;
    }
}
}
