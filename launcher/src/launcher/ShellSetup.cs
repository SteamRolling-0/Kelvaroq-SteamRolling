// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using Microsoft.Win32;
using System;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    int setupStep;
    string setupError, setupPicked;
    GameEntry setupGame;

    bool FirstRun { get { return !prefs.onboarded && prefs.library.Count == 0; } }

    FrameworkElement SetupPage() {
        var body = Page();
        var eyebrow = Text(T("setupEyebrow").ToUpper(locale.Culture),12,P("AccentLine"),700); eyebrow.Margin = new Thickness(0,0,0,8);
        body.Children.Add(eyebrow);
        PageTitle(body,T("setupTitle"),null);
        body.Children.RemoveAt(body.Children.Count - 1);
        var top = new DockPanel { Margin = new Thickness(0,22,0,24), LastChildFill = false };
        var skip = Btn(T("setupSkip"),delegate { Go("library"); },"Ghost");
        DockPanel.SetDock(skip,Dock.Right); top.Children.Add(skip);
        top.Children.Add(Stepper());
        body.Children.Add(top);
        string step = SetupSteps()[Math.Max(0,Math.Min(setupStep,SetupSteps().Length - 1))];
        if (step == "game") SetupGame(body);
        else if (step == "pc") SetupPc(body);
        else if (step == "goal") SetupGoal(body);
        else SetupShaders(body);
        return Scroll(body);
    }
    internal static string[] SetupSteps() { return GraphicsGoal.Offered ? new[]{"game","pc","goal","shaders"} : new[]{"game","pc","shaders"}; }
    internal static int SetupIndex(string step) { return Array.IndexOf(SetupSteps(),step); }
    FrameworkElement Stepper() {
        var row = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
        var names = SetupSteps().Select(s => T(s == "game" ? "stepGame" : s == "pc" ? "stepPc" : s == "goal" ? "stepGoal" : "stepShaders")).ToArray();
        for (int i = 0; i < names.Length; i++) {
            bool done = i < setupStep, active = i == setupStep;
            var step = new Border { Width = 28, Height = 28,
                Background = done ? P("AccentLine") : active ? P("AccentSoft") : P("Field"),
                BorderBrush = active ? P("AccentLine") : P("Edge"), BorderThickness = new Thickness(active ? 1.5 : 1) };
            var mark = done ? Glyph("\uE73E",12,P("AccentInk")) : Text((i + 1).ToString(locale.Culture),13,active ? P("AccentLine") : P("Faint"),700);
            mark.HorizontalAlignment = HorizontalAlignment.Center; step.Child = mark;
            row.Children.Add(step);
            var label = Text(names[i],14,active ? P("Ink") : P("Muted"),active ? 600 : 500); label.Margin = new Thickness(10,0,0,0);
            row.Children.Add(label);
            if (i < names.Length - 1)
                row.Children.Add(new Border { Width = 44, Height = 2, Margin = new Thickness(14,0,14,0),
                    Background = done ? P("AccentLine") : P("Edge"), VerticalAlignment = VerticalAlignment.Center });
        }
        AutomationProperties.SetName(row,names[setupStep]);
        return row;
    }
    void Need(Panel card,string glyph,string text) {
        var row = new DockPanel { Margin = new Thickness(0,7,0,7) };
        var icon = new Border { Width = 30, Height = 30, Background = P("AccentSoft"), VerticalAlignment = VerticalAlignment.Top,
            Margin = new Thickness(0,0,14,0), Child = Glyph(glyph,13,P("AccentLine")) };
        ((TextBlock)icon.Child).HorizontalAlignment = HorizontalAlignment.Center;
        DockPanel.SetDock(icon,Dock.Left); row.Children.Add(icon);
        var t = Text(text,14,P("Ink")); t.VerticalAlignment = VerticalAlignment.Center; row.Children.Add(t);
        card.Children.Add(row);
    }
    void StepButtons(Panel body,Action back,UIElement hint,params Button[] forward) {
        var bar = new DockPanel { Margin = new Thickness(0,4,0,8), LastChildFill = true };
        var right = new StackPanel { Orientation = Orientation.Horizontal };
        foreach (var b in forward) { b.Margin = new Thickness(10,0,0,0); b.MinHeight = 42; right.Children.Add(b); }
        DockPanel.SetDock(right,Dock.Right); bar.Children.Add(right);
        if (back != null) {
            var b = Btn(T("backStep"),back,"Ghost","\uE72B"); b.MinHeight = 42;
            DockPanel.SetDock(b,Dock.Left); bar.Children.Add(b);
        }
        if (hint != null) bar.Children.Add(hint); else bar.Children.Add(new Border());
        body.Children.Add(bar);
    }
    void Step(int next) { setupStep = next; if (next == SetupIndex("pc")) Guard(AdviseConsole); RenderPage(true); }

    void SetupGame(Panel body) {
        if (StorageChoice.Enabled && Product.Enabled("KELVAROQ_LAUNCHER_STORAGE")) {
            bool data = PlayerProfiles.InUse(prefs) == null, cache = CacheChoiceOffered(prefs);
            if (data || cache) {
                var folders = Card(body,T("storage"),T("setupStorageHint"));
                if (data) SetupFolder(folders,false);
                if (cache) SetupFolder(folders,true);
            }
        }
        var needs = Card(body,T("setupNeedsTitle"),null);
        Need(needs,"\uE7FC",T("needSeries"));
        Need(needs,"\uE8B7",T("needConfig"));
        Need(needs,"\uE72E",T("needNoFiles"));
        var pick = Card(body,T("setupPickTitle"),T("setupPickHint"));
        var actions = Actions(pick,6);
        Add(actions,Btn(T("chooseFolder"),SetupPickFolder,"Primary","\uE8B7"));
        Add(actions,Btn(T("chooseExe"),SetupPickExe,"Button","\uE7C3"));
        if (setupError != null) pick.Children.Add(SetupProblem());
        else if (setupGame != null && prefs.library.Contains(setupGame)) pick.Children.Add(SetupFound(setupGame));
        var next = Btn(T("continueStep"),delegate { Step(SetupIndex("pc")); },"Primary","\uE72A");
        next.IsEnabled = prefs.library.Count > 0;
        var hint = Text(T("setupMore"),13,P("Faint")); hint.VerticalAlignment = VerticalAlignment.Center;
        StepButtons(body,null,hint,next);
    }
    void SetupFolder(Panel card,bool cache) {
        string label = T(cache ? "cache" : "data");
        string path = demo ? (cache ? @"D:\Kelvaroq\cache" : @"D:\Kelvaroq\data") : Product.Shown(cache ? prefs.cache : prefs.data);
        var move = Btn(T("move"),delegate { MoveStorage(cache); },"Button","\uE8DE");
        AutomationProperties.SetName(move,label + " · " + T("move"));
        Row(card,label,path,move);
    }
    FrameworkElement SetupProblem() {
        var box = new Border { Background = P("DangerSoft"), Padding = new Thickness(16,13,16,14), Margin = new Thickness(0,6,0,10) };
        var dock = new DockPanel();
        var icon = Glyph("\uE783",15,P("Danger")); icon.VerticalAlignment = VerticalAlignment.Top; icon.Margin = new Thickness(0,2,12,0);
        DockPanel.SetDock(icon,Dock.Left); dock.Children.Add(icon);
        var text = new StackPanel();
        text.Children.Add(Text(T("setupNotFound"),14,P("Ink"),600));
        var message = Text(setupError,13.5,P("Ink")); message.Margin = new Thickness(0,4,0,0); text.Children.Add(message);
        if (!String.IsNullOrEmpty(setupPicked)) { var where = Text(setupPicked,12,P("Muted")); where.FontFamily = Mono; where.Margin = new Thickness(0,8,0,0); text.Children.Add(where); }
        dock.Children.Add(text);
        box.Child = dock;
        return box;
    }
    FrameworkElement SetupFound(GameEntry g) {
        var box = new Border { Background = P("Field"), BorderBrush = P("Edge"), BorderThickness = new Thickness(1),
            Padding = new Thickness(12), Margin = new Thickness(0,6,0,10) };
        var grid = new Grid();
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(140) });
        grid.ColumnDefinitions.Add(new ColumnDefinition());
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var thumb = new Grid { Width = 128, Height = 72, HorizontalAlignment = HorizontalAlignment.Left };
        thumb.Children.Add(CoverHost(g,"thumb")); thumb.ClipToBounds = true;
        grid.Children.Add(thumb);
        var info = new StackPanel { VerticalAlignment = VerticalAlignment.Center }; Grid.SetColumn(info,1);
        info.Children.Add(Line(g.Title,16,P("Ink"),600));
        var folder = Line(demo ? Demo.Folder(g.Title) : Path.GetDirectoryName(g.path),12.5,P("Muted")); folder.FontFamily = Mono; folder.Margin = new Thickness(0,4,0,0);
        info.Children.Add(folder);
        var found = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0,7,0,0) };
        found.Children.Add(Glyph("\uE73E",12,P("AccentLine")));
        var f = Line(T("setupFound",Path.GetFileName(g.path)),12.5,P("AccentLine"),600); f.Margin = new Thickness(7,0,0,0); found.Children.Add(f);
        info.Children.Add(found);
        grid.Children.Add(info);
        if (prefs.library.Count > 1) {
            var more = Badge(T("added",prefs.library.Count),P("AccentSoft"),P("AccentLine")); Grid.SetColumn(more,2); grid.Children.Add(more);
        }
        box.Child = grid;
        return box;
    }
    string PickerStart() {
        try {
            if (!String.IsNullOrEmpty(setupPicked)) return Directory.Exists(setupPicked) ? setupPicked : Path.GetDirectoryName(setupPicked);
            if (!String.IsNullOrEmpty(prefs.executable)) return Path.GetDirectoryName(prefs.executable);
        } catch (ArgumentException) {}
        return null;
    }
    void SetupPickFolder() {
        if (demo) return;
        string folder = FolderPicker.Show(this,T("chooseFolder"),PickerStart());
        if (folder != null) SetupAdd(folder);
    }
    void SetupPickExe() {
        if (demo) return;
        var d = new OpenFileDialog { Filter = T("execFilter") + " (*.exe)|*.exe", CheckFileExists = true, Title = T("chooseExe") };
        string start = PickerStart(); if (start != null && Directory.Exists(start)) d.InitialDirectory = start;
        if (d.ShowDialog(this) == true) SetupAdd(d.FileName);
    }
    void SetupAdd(string path) {
        setupPicked = path;
        try {
            var g = AddGame(path);
            setupGame = g; setupError = null; prefs.executable = g.path; Persist();
        } catch (Exception ex) {
            if (ex is OutOfMemoryException) throw;
            setupGame = null; setupError = locale.Error(ex);
        }
        RenderPage(false);
    }

    void SetupPc(Panel body) {
        if (hardware == null) Card(body,T("detected"),null).Children.Add(Detecting());
        else HardwareSummary(body,true);
        string advised = AdvisedConsole();
        var console = Card(body,T("setupConsoleTitle"),T("setupConsoleHint"));
        Row(console,T("consoleProfile"),T(advised == "series-s" ? "consoleAdvisedS" : "consoleAdvisedX"),
            Segmented(T("consoleProfile"),new[]{T("seriesX"),T("seriesS")},prefs.console == "series-s" ? 1 : 0,i => {
                setupConsoleChosen = true; SetSetupConsole(GameEntry.Consoles[i]);
            }));
        var tuned = TunedFor(null);
        var image = Card(body,T("setupImageTitle"),T(tuned != null ? "setupImageTunedHint" : "setupImageHint"));
        if (tuned != null) {
            Need(image,GlyphOf(0xE9F5),T("setupImageTuned",TuningSummary(tuned,false)));
            Need(image,GlyphOf(0xE950),T("setupMemoryTuned",tuned.StreamBudget == 0 ? T("budgetGame") : T("megabytes",tuned.StreamBudget.ToString("N0",locale.Culture))));
        } else {
            Need(image,GlyphOf(0xE7F4),T("setupImageRate"));
            Need(image,GlyphOf(0xE8B9),T(NvidiaCard() ? "setupImageDlss" : "setupImageNoDlss"));
        }
        Need(image,GlyphOf(0xE7E7),T("setupImageConsole"));
        var hint = Text(T("setupPcHint"),13,P("Faint")); hint.VerticalAlignment = VerticalAlignment.Center; hint.Margin = new Thickness(16,0,0,0);
        StepButtons(body,delegate { Step(SetupIndex("game")); },hint,Btn(T("continueStep"),delegate { Step(SetupIndex("pc") + 1); },"Primary","\uE72A"));
    }
    bool setupConsoleChosen;
    string AdvisedConsole() {
        var t = TunedFor(null);
        if (t != null) return t.Console;
        return GoalOf(null) == GraphicsGoal.Performance || Requirements.Tier(hardware) == "low" ? "series-s" : "series-x";
    }
    bool setupTuned;
    void SetSetupConsole(string console) {
        prefs.console = console;
        foreach (var g in prefs.library) if (g.lastPlayed == 0) g.console = console;
        Persist(); UpdateStatus();
    }
    void AdviseConsole() {
        var t = TunedFor(null);
        if (t != null && !setupTuned) {
            setupTuned = true;
            string chosen = setupConsoleChosen ? prefs.console : null;
            ApplyTuning(t,false);
            if (chosen != null) SetSetupConsole(chosen);
        }
        if (!setupConsoleChosen && hardware != null && prefs.console != AdvisedConsole()) SetSetupConsole(AdvisedConsole());
    }

    void SetupShaders(Panel body) {
        var card = Card(body,T("setupShadersTitle"),T("setupShadersIntro"));
        string essentialTime = EssentialTime();
        Need(card,"\uE916",essentialTime != null ? T("shaderFactTime",essentialTime) : T("shaderFactEssential"));
        Need(card,"\uE769",T("shaderFactPause"));
        Need(card,"\uE895",T("shaderFactAgain"));
        Need(card,"\uE81C",T("shaderFactRecord"));
        if (CacheChoiceOffered(prefs)) CacheChoiceCard(body);
        if (!demo && !Precompile.HasRecipes(prefs.ActiveCache)) {
            bool before = prefs.library.Any(x => FirstStateOf(x) == "beforeGame")
                || (prefs.library.Count == 0 && Precompile.ManifestIn(Engine.Folder,prefs.console) != null);
            card.Children.Add(Callout(T(before ? "prepBeforeFirst" : "prepLaunchOnce")));
            if (!before) {
                StepButtons(body,delegate { Step(SetupIndex("shaders") - 1); },null,Btn(T("finishSetup"),delegate { Go("library"); },"Primary","\uE73E"));
                return;
            }
        }
        var later = Btn(T("later"),delegate { Go("library"); });
        var now = Btn(T("prepareNow"),delegate {
            Go("warmup");
            foreach (var g in prefs.library.Where(x => x.shaders != "ready").ToList()) StartWarmup(g);
        },"Primary","\uE945");
        now.IsEnabled = prefs.library.Count > 0 && (demo || Precompile.Available);
        StepButtons(body,delegate { Step(SetupIndex("shaders") - 1); },null,later,now);
    }
    internal const string CacheChoiceVariable = "KELVAROQ_SETUP_CACHE_CHOICE";
    internal static bool CacheChoiceOffered(Preferences p) {
        return Product.Enabled(CacheChoiceVariable) && Product.Enabled("KELVAROQ_LAUNCHER_STORAGE")
            && !p.library.Any(g => g.shaders == "ready" || g.prepared > 0);
    }
    internal static string ShowFolderConflict(FolderConflict issue,Locale words) {
        var dialog = new Window { Title = "Kelvaroq", WindowStartupLocation = WindowStartupLocation.CenterScreen,
            ResizeMode = ResizeMode.NoResize, SizeToContent = SizeToContent.WidthAndHeight };
        string chosen = null;
        dialog.Content = ConflictPanel(issue,words,SystemDark(),delegate {
            try { chosen = FolderPicker.Show(dialog,words.T("folderConflictPick"),null); }
            catch (System.Runtime.InteropServices.COMException) { MessageBox.Show(dialog,words.T("folderConflictInvalid"),"Kelvaroq"); }
            dialog.Close();
        });
        dialog.ShowDialog();
        return chosen;
    }
    internal static bool ConfirmLocalFolder(FolderIssue issue,string language) {
        var dialog = new Window { Title = "Kelvaroq", WindowStartupLocation = WindowStartupLocation.CenterScreen,
            ResizeMode = ResizeMode.NoResize, SizeToContent = SizeToContent.WidthAndHeight };
        dialog.Content = RefusalPanel(issue,new Locale(language),SystemDark(),delegate { dialog.DialogResult = true; });
        return dialog.ShowDialog() == true;
    }
    static Border RefusalPanel(FolderIssue issue,Locale words,bool night,Action accept) {
        var colors = new Palette(night);
        var body = new StackPanel();
        body.Children.Add(new TextBlock { Text = words.T("storage"), Foreground = colors.Brush("Ink"),
            FontSize = 23, FontWeight = FontWeights.SemiBold });
        body.Children.Add(new TextBlock { Text = issue.Text(words), Foreground = colors.Brush("Ink"), FontSize = 15,
            TextWrapping = TextWrapping.Wrap, LineHeight = 23, Margin = new Thickness(0,16,0,12) });
        body.Children.Add(new TextBlock { Text = words.T("folderConfirm"), Foreground = colors.Brush("Muted"),
            FontSize = 14, TextWrapping = TextWrapping.Wrap });
        var actions = new WrapPanel { HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0,20,0,0) };
        actions.Children.Add(new Button { Content = words.T("cancel"), IsCancel = true, Padding = new Thickness(16,8,16,8) });
        var apply = new Button { Content = words.T("folderApply"), Background = colors.Brush("Accent"),
            Foreground = colors.Brush("AccentInk"), BorderThickness = new Thickness(0), FontSize = 14,
            Padding = new Thickness(16,8,16,8), Margin = new Thickness(10,0,0,0) };
        apply.Click += delegate { accept(); };
        actions.Children.Add(apply);
        body.Children.Add(actions);
        return new Border { Background = colors.Brush("Surface"), Width = 540, Padding = new Thickness(28), Child = body,
            HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
    }
    internal static bool ConfirmCacheFolder(string path,Locale words) {
        return MessageBox.Show(words.T("folderConflictConfirm",Product.Shown(path)),"Kelvaroq",MessageBoxButton.YesNo,
            MessageBoxImage.Question,MessageBoxResult.No) == MessageBoxResult.Yes;
    }
    static Border ConflictPanel(FolderConflict issue,Locale words,bool night,Action pick) {
        var colors = new Palette(night);
        var body = new StackPanel();
        body.Children.Add(new TextBlock { Text = words.T("folderConflictTitle"), Foreground = colors.Brush("Ink"),
            FontSize = 23, FontWeight = FontWeights.SemiBold, TextWrapping = TextWrapping.Wrap });
        var roles = new StackPanel();
        foreach (string role in new[]{issue.First,issue.Second})
            roles.Children.Add(new TextBlock { Text = words.T(role), Foreground = colors.Brush("Ink"), FontSize = 15,
                FontWeight = FontWeights.SemiBold, Margin = new Thickness(0,3,0,3), TextWrapping = TextWrapping.Wrap });
        body.Children.Add(new Border { Background = colors.Brush("Raised"), BorderBrush = colors.Brush("Amber"),
            BorderThickness = new Thickness(3,0,0,0), Padding = new Thickness(16,10,16,10), Margin = new Thickness(0,18,0,16), Child = roles });
        body.Children.Add(new TextBlock { Text = words.T(issue.Advice,issue.Options), TextWrapping = TextWrapping.Wrap,
            FontSize = 15, LineHeight = 22, Foreground = colors.Brush("Muted") });
        var actions = new WrapPanel { HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0,16,0,0) };
        var close = new Button { Content = words.T(issue.CanChoose ? "cancel" : "close"), IsCancel = true,
            MinWidth = 96, Padding = new Thickness(15,8,15,8), Margin = new Thickness(0,6,0,0), FontSize = 14 };
        actions.Children.Add(close);
        if (issue.CanChoose) {
            var choose = new Button { Content = words.T("folderConflictPick"), Background = colors.Brush("Accent"),
                Foreground = colors.Brush("AccentInk"), BorderThickness = new Thickness(0), FontSize = 14,
                FontWeight = FontWeights.SemiBold, Padding = close.Padding, Margin = new Thickness(10,6,0,0) };
            choose.Click += delegate { pick(); };
            actions.Children.Add(choose);
        }
        body.Children.Add(actions);
        return new Border { Background = colors.Brush("Surface"), Width = 530, Padding = new Thickness(28), Child = body,
            HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
    }
    void CacheChoiceCard(Panel body) {
        var card = Card(body,T("setupCacheTitle"),T("setupCacheHint"));
        var below = new StackPanel();
        var where = Text(demo ? @"D:\Kelvaroq\cache" : Product.Shown(prefs.cache),12.5,P("Muted")); where.FontFamily = Mono; where.Margin = new Thickness(0,4,0,0); below.Children.Add(where);
        var actions = new WrapPanel { Margin = new Thickness(0,12,0,0) };
        Add(actions,Btn(T("move"),delegate { MoveStorage(true,delegate { RenderPage(false); }); },"Button","\uE8DE"));
        below.Children.Add(actions);
        Row(card,T("cache"),null,null,below);
    }
    void LeaveSetup() {
        prefs.onboarded = true; setupStep = 0; setupError = null; setupPicked = null; setupGame = null;
        Guard(Persist);
        if (!demo)
            try { GraphicsSettings.Ensure(home,prefs.language); SharedWritten(); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        TourWhenReady();
    }
}
}
