// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;

namespace Kelvaroq {
internal sealed partial class Shell {
    string GoalOf(GameEntry g) { return GraphicsGoal.Offered ? GraphicsGoal.Of(g != null ? g.goal : prefs.goal) : GraphicsGoal.Quality; }
    Tuning TunedFor(GameEntry g) { return GraphicsGoal.For(Tuned,GoalOf(g)); }
    GameEntry GameOfHome(string dir) {
        if (dir == null || Files.Names.Equals(dir,home)) return null;
        string key = System.IO.Path.GetFileName(dir.TrimEnd('\\','/'));
        return prefs.library.FirstOrDefault(x => x.path != null && TitleKey(x) == key);
    }
    string GoalName(string goal) {
        if (goal == BuiltInPresets.Ps5Pro) return BuiltInPresets.Ps5ProName;
        return T(goal == GraphicsGoal.Performance ? "qPerformance" : "qQuality");
    }

    FrameworkElement GoalCard(string goal,bool picked,bool advised,bool large,string facts,bool enabled,Action act) {
        bool performance = goal == GraphicsGoal.Performance, ps5 = goal == BuiltInPresets.Ps5Pro;
        double cut = Tokens.Number("shape.cut.card");
        var face = new Chamfer { Fill = picked ? P("AccentSoft") : P("Glass"), Stroke = picked ? P("AccentLine") : P("Edge"), StrokeThickness = picked ? 1.5 : 1,
            Cut = cut, Corner = Cuts.TopRight, Padding = large ? new Thickness(22,18,22,18) : new Thickness(16,12,16,12) };
        var dock = new DockPanel();
        var tile = IconTile(Icons.Of(ps5 ? "gamepad-2" : performance ? "gauge" : "sparkles"),"Accent",large ? 40 : 32);
        tile.VerticalAlignment = VerticalAlignment.Top; tile.Margin = new Thickness(0,0,large ? 16 : 12,0);
        DockPanel.SetDock(tile,Dock.Left); dock.Children.Add(tile);
        if (picked) {
            var tick = Glyph(Icons.Of("circle-check"),large ? 18 : 16,P("AccentLine"));
            tick.VerticalAlignment = VerticalAlignment.Top; tick.Margin = new Thickness(10,2,0,0);
            DockPanel.SetDock(tick,Dock.Right); dock.Children.Add(tick);
        }
        var words = new StackPanel();
        var head = new WrapPanel { Orientation = Orientation.Horizontal };
        var name = Heading(GoalName(goal),large ? 18 : 15,P("Ink")); name.Margin = new Thickness(0,0,10,2);
        head.Children.Add(name);
        if (advised) {
            var mark = Badge(T("goalAdvised"),picked ? P("Surface") : P("AccentSoft"),P("AccentLine")); mark.Margin = new Thickness(0,1,0,3);
            head.Children.Add(mark);
        }
        words.Children.Add(head);
        var line = Text(T(ps5 ? "goalPs5ProShort" : performance ? (large ? "goalPerformanceLine" : "goalPerformanceShort") : (large ? "goalQualityLine" : "goalQualityShort")),
            large ? 13.5 : 12.5,P("Muted"));
        line.Margin = new Thickness(0,large ? 4 : 2,0,0);
        words.Children.Add(line);
        if (large && !String.IsNullOrEmpty(facts)) {
            var said = Text(facts,12.5,P("Faint"));
            said.Margin = new Thickness(0,10,0,0);
            words.Children.Add(said);
        }
        dock.Children.Add(words);
        face.Child = dock;
        var card = new Button { Style = S("Tile"), Content = face, IsEnabled = enabled, HorizontalAlignment = HorizontalAlignment.Stretch,
            VerticalAlignment = VerticalAlignment.Stretch };
        if (!picked) {
            card.MouseEnter += delegate { face.Stroke = P("EdgeStrong"); };
            card.MouseLeave += delegate { face.Stroke = P("Edge"); };
        }
        card.Click += delegate { Guard(act); };
        AutomationProperties.SetName(card,GoalName(goal) + (advised ? ", " + T("goalAdvised") : "") + (picked ? ", " + T("selected") : ""));
        card.Tag = goal;
        return card;
    }
    UniformGrid GoalPair(Func<string,FrameworkElement> card,double gap) { return GoalRow(GraphicsGoal.Goals,card,gap); }
    internal const double GoalCardLeast = 200;
    UniformGrid GoalRow(string[] goals,Func<string,FrameworkElement> card,double gap) {
        var row = new UniformGrid { Columns = goals.Length, Rows = goals.Length == 2 ? 1 : 0 };
        var cards = goals.Select(card).ToList();
        foreach (var c in cards) row.Children.Add(c);
        Action<int> lay = columns => {
            row.Columns = columns;
            for (int i = 0; i < cards.Count; i++) {
                int column = i % columns;
                cards[i].Margin = new Thickness(column == 0 ? 0 : gap / 2,i < columns ? 0 : gap,column == columns - 1 ? 0 : gap / 2,0);
            }
        };
        lay(goals.Length);
        if (goals.Length > 2)
            row.SizeChanged += delegate {
                if (row.ActualWidth <= 0) return;
                int fit = Math.Max(1,Math.Min(goals.Length,(int)Math.Floor((row.ActualWidth + gap) / (GoalCardLeast + gap))));
                if (fit != row.Columns) lay(fit);
            };
        return row;
    }
    string GoalFacts(string goal) {
        var t = GraphicsGoal.For(Tuned,goal);
        if (t == null) return null;
        var parts = new List<string> { ConsoleName(t.Console) };
        parts.Add(t.Upscaler == "off" ? T("gameDefault") : t.Upscaler.ToUpperInvariant() + " " + ModeName(t.Upscaler,t.DlssMode));
        string level = T(t.TextureDetail == 0 ? "textureFull" : t.TextureDetail == 1 ? "textureDown1" : "textureDown2");
        parts.Add(T("summaryTextures",locale.Code == "de" ? level : level.ToLower(locale.Culture)));
        if (goal == GraphicsGoal.Performance) {
            parts.Add(T("goalFactShadows"));
            parts.Add(T("goalFactWorld",GraphicsGoal.Traffic,GraphicsGoal.Distance));
        }
        if (t.FrameGeneration != null && t.FrameGeneration != "off") parts.Add(T("summaryFg","×" + FrameGen.Multiplier(t.FrameGeneration)));
        return String.Join(" · ",parts);
    }

    void SetupGoal(Panel body) {
        string advised = GraphicsGoal.Advised(hardware), chosen = GraphicsGoal.Of(prefs.goal);
        var card = Card(body,T("goalTitle"),null);
        var pair = GoalPair(goal => GoalCard(goal,chosen == goal,advised == goal,true,GoalFacts(goal),true,delegate { ChooseSetupGoal(goal); }),16);
        pair.Margin = new Thickness(0,6,0,10);
        card.Children.Add(pair);
        var hint = Text(T("goalSetupHint"),13,P("Faint")); hint.VerticalAlignment = VerticalAlignment.Center; hint.Margin = new Thickness(16,0,0,0);
        StepButtons(body,delegate { Step(SetupIndex("pc")); },hint,Btn(T("continueStep"),delegate { Step(SetupIndex("shaders")); },"Primary","\uE72A"));
    }
    void ChooseSetupGoal(string goal) {
        goal = GraphicsGoal.Of(goal);
        prefs.goal = goal;
        var t = Tuned;
        var picked = GraphicsGoal.For(t,goal);
        string console = picked != null ? picked.Console : goal == GraphicsGoal.Performance ? "series-s" : AdvisedConsole();
        foreach (var game in prefs.library) if (game.lastPlayed == 0) game.goal = goal;
        if (picked != null) prefs.TakeStream(picked.StreamBudget);
        SetSetupConsole(console);
        if (demo) GraphicsGoal.Apply(t,goal,demoGraphics ?? (demoGraphics = GraphicsSettings.Defaults()),null,prefs);
        else foreach (string where in AllSettingsHomes().ToList()) {
            var g = GraphicsSettings.Ensure(where,prefs.language);
            if (g.ReadOnly) continue;
            GraphicsGoal.Apply(t,goal,g,null,prefs);
            try { g.Save(where,"launcher"); } finally { SharedWritten(); }
        }
        Persist();
        if (!demo && Diagnostics.Enabled) Diagnostics.LauncherLog(home,"First start: the " + goal + " profile");
        RenderPage(false);
    }

    void GoalBar(Panel panel,GraphicsSettings g,bool edit) {
        if (!GraphicsGoal.Offered || current == null) return;
        var game = current;
        string stored = GoalOf(game);
        var tuned = Tuned;
        bool offered = BuiltInPresets.Offered, ps5 = offered && BuiltInPresets.Ps5ProShown(g,tuned,NextConsoleOf(g.ConsoleRequest,game.console,prefs.console));
        bool custom = !ps5 && GraphicsGoal.Shown(tuned,stored,g,game,prefs) == GraphicsGoal.Custom;
        int differ = custom ? GraphicsGoal.Diff(tuned,stored,g,game,prefs).Count : 0;
        var grid = new Grid();
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(236) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(28) });
        grid.ColumnDefinitions.Add(new ColumnDefinition());
        var left = new StackPanel { VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(0,2,0,0) };
        left.Children.Add(Heading(T("goalName"),17,P("Ink")));
        var hint = Text(T("goalBarHint"),12.5,P("Muted")); hint.Margin = new Thickness(0,4,0,0);
        left.Children.Add(hint);
        grid.Children.Add(left);
        var right = new StackPanel(); Grid.SetColumn(right,2);
        var goals = offered ? GraphicsGoal.Goals.Concat(new[]{BuiltInPresets.Ps5Pro}).ToArray() : GraphicsGoal.Goals;
        right.Children.Add(GoalRow(goals,goal => goal == BuiltInPresets.Ps5Pro
            ? GoalCard(goal,ps5,false,false,null,edit && !working,delegate { ChoosePs5Pro(game); })
            : GoalCard(goal,!custom && !ps5 && stored == goal,false,false,null,edit && !working,delegate { ChooseGoal(game,goal); }),12));
        if (custom) {
            var state = new DockPanel { Margin = new Thickness(0,10,0,0), LastChildFill = true };
            var back = Btn(T("goalBack",GoalName(stored)),delegate { ChooseGoal(game,stored); },"Ghost",Icons.Of("rotate-ccw"));
            back.Foreground = P("Ink"); back.FontSize = 12.5; back.MinHeight = 30; back.Padding = new Thickness(12,0,12,0);
            back.IsEnabled = edit && !working;
            DockPanel.SetDock(back,Dock.Right); state.Children.Add(back);
            var dot = Dot(P("Amber")); dot.Margin = new Thickness(0,0,8,0); dot.VerticalAlignment = VerticalAlignment.Center;
            DockPanel.SetDock(dot,Dock.Left); state.Children.Add(dot);
            var said = new TextBlock { TextWrapping = TextWrapping.Wrap, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0,0,12,0) };
            said.Inlines.Add(new System.Windows.Documents.Run(T("custom")) { FontSize = 13, FontWeight = FontWeights.SemiBold, Foreground = P("Ink") });
            said.Inlines.Add(new System.Windows.Documents.Run("  ·  " + (differ == 1 ? T("goalDiffersOne",GoalName(stored)) : T("goalDiffers",differ,GoalName(stored))))
                { FontSize = 12.5, Foreground = P("Muted") });
            state.Children.Add(said);
            AutomationProperties.SetName(state,T("custom"));
            state.Tag = GraphicsGoal.Custom;
            right.Children.Add(state);
        }
        grid.Children.Add(right);
        var bar = new Border { Child = grid, Margin = new Thickness(0,0,0,26) };
        AutomationProperties.SetName(bar,T("goalName") + ", " + (custom ? T("custom") : GoalName(ps5 ? BuiltInPresets.Ps5Pro : stored)));
        goalBar = bar;
        panel.Children.Add(bar);
    }
    FrameworkElement goalBar;
    void ChooseGoal(GameEntry game,string goal) {
        goal = GraphicsGoal.Of(goal);
        var g = GraphicsFor(game);
        if (g.ReadOnly) return;
        var t = Tuned;
        var console = GraphicsGoal.Diff(t,goal,g,game,prefs).FirstOrDefault(c => c.Key == "console");
        Action apply = delegate {
            var now = GraphicsFor(game);
            game.goal = goal;
            GraphicsGoal.Apply(t,goal,now,game,prefs);
            Persist(); SaveFor(game,now); UpdateStatus(); RefreshSection();
            LogImage("the " + goal + " profile",now);
        };
        if (console != null && game.console != (string)console.Picked && game.shaders != "never" && !demo)
            Ask(T("goalConsoleAsk",GoalName(goal)),T("goalConsoleBody",ConsoleName((string)console.Picked)),T("goalApply"),apply);
        else apply();
    }
    void ChoosePs5Pro(GameEntry game) {
        var g = GraphicsFor(game);
        if (g.ReadOnly) return;
        Action apply = delegate {
            var now = GraphicsFor(game);
            BuiltInPresets.ApplyPs5Pro(now,Tuned,game,prefs);
            Persist(); SaveFor(game,now); UpdateStatus(); RefreshSection();
            LogImage("the " + BuiltInPresets.Ps5ProName + " preset",now);
        };
        string console = BuiltInPresets.Ps5ProConsole;
        if (game.console != console && game.shaders != "never" && !demo)
            Ask(T("goalConsoleAsk",BuiltInPresets.Ps5ProName),T("goalConsoleBody",ConsoleName(console)),T("goalApply"),apply);
        else apply();
    }
}
}
