// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Markup;
using System.Windows.Media;
using System.Windows.Threading;

namespace Kelvaroq {
internal static class SessionEnd {
    internal const string RelaunchEnv = "KELVAROQ_LAUNCHER_RELAUNCHES";
    internal const int RestartCode = 3011;
    internal static readonly TimeSpan Quick = TimeSpan.FromSeconds(30);
    internal const int QuickMost = 3;
    internal static readonly TimeSpan RelaunchWithin = TimeSpan.FromMinutes(30);
    internal enum Kind { Ended, Crashed, Restart, BenchStopped, GaveUp }
    internal static Kind Of(int code,bool stopped,bool bench,int quick) {
        if (stopped) return Kind.Ended;
        if (code == RestartCode) return bench ? Kind.BenchStopped : quick >= QuickMost ? Kind.GaveUp : Kind.Restart;
        return code == 0 ? Kind.Ended : Kind.Crashed;
    }
}

internal sealed partial class Shell {
    JournalSession journalSession;
    string sessionStage;
    Window journalWindow;
    bool journalDark;
    ObservableCollection<JournalLine> journalShown;
    ListBox journalList;
    StackPanel journalHeader, journalActions;
    TextBlock journalCount;
    bool jInfo = true, jWarn = true, jError = true, jDetails, jPaused;
    string jQuery = "";
    DispatcherTimer journalTimer;

    bool JournalWanted { get { return prefs.journal || Environment.GetEnvironmentVariable("KELVAROQ_SHOW_JOURNAL") == "1"; } }
    UIElement JournalSwitch() {
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        var open = Btn(T("journalOpen"),delegate { if (!demo) ShowJournal(true); },"Ghost",GlyphOf(0xE7C3));
        open.Margin = new Thickness(0,0,14,0); row.Children.Add(open);
        row.Children.Add(Switch(T("journalWindow"),JournalWanted,Environment.GetEnvironmentVariable("KELVAROQ_SHOW_JOURNAL") != "1",on => { prefs.journal = on; Persist(); }));
        return row;
    }

    JournalSession StartJournal(GameEntry g) {
        var s = new JournalSession { Title = g.Title, Say = (key,args) => T(key,args), Culture = locale.Culture };
        journalSession = s;
        if (journalTimer == null) {
            journalTimer = new DispatcherTimer { Interval = JournalEvery };
            journalTimer.Tick += delegate { JournalTick(); };
        }
        journalTimer.Start();
        if (journalWindow != null) { JournalFill(); JournalHeader(); }
        else if (JournalWanted) ShowJournal(false);
        return s;
    }
    void JournalTick() {
        var s = journalSession;
        if (s == null) { journalTimer.Stop(); return; }
        var added = s.Take();
        QuietTick(s);
        if (journalWindow != null && added.Count > 0) JournalAppend(added);
        if (s.ErrorSeen && !s.ErrorShown) {
            s.ErrorShown = true;
            if (journalWindow == null && !quietJournal) ShowJournal(false,s.Phase == "running");
        }
        if (journalWindow != null) JournalHeader();
        if (playing && !RestingInGame && sessionSkip != null) sessionSkip.Visibility = SkipOffered(s,startSkipped) ? Visibility.Visible : Visibility.Collapsed;
        if (playing && !RestingInGame && sessionWhat != null && playGame != null) {
            string words = SessionLine(locale,s,playGame.Title,ConsoleName(sessionConsole ?? playGame.console ?? prefs.console),startSkipped);
            if (sessionWhat.Text != words) {
                string stage = s.InGame ? "world" : s.Startup ?? s.Phase;
                sessionWhat.Text = words;
                if (stage != sessionStage) { sessionStage = stage; RenderPage(false); }
            }
        }
        if (s.Ended && !s.Waiting) journalTimer.Stop();
    }
    void JournalStopped(JournalSession s,int code,string error,string endedBy = null) {
        if (s == null) return;
        JournalTick();
        s.ExitCode = code;
        s.EndedBy = endedBy;
        s.Phase = "stopped";
        if (!String.IsNullOrWhiteSpace(error)) {
            s.Detail = error.Trim();
            var lines = new List<JournalLine>();
            foreach (string text in s.Detail.Split('\n')) {
                var line = Journal.Parse(text,DateTime.Now);
                if (line == null) continue;
                line.Level = "error"; line.Important = true; line.Noisy = false; line.Source = line.FullSource = "kelvaroq";
                s.Lines.Add(line); lines.Add(line);
            }
            if (journalWindow != null) JournalAppend(lines);
        }
        bool failed = endedBy == null && (code != 0 || s.Code != 0);
        if (failed && !quietJournal) ShowJournal(true);
        else if (journalWindow != null) JournalHeader();
    }

    void ShowJournal(bool activate,bool minimized = false) {
        if (journalSession == null) journalSession = LastJournal();
        if (journalWindow == null) {
            var window = new Window { Title = "Kelvaroq: " + T("journalShort"), Width = 1080, Height = 680, MinWidth = 760, MinHeight = 420,
                ShowActivated = activate, WindowStartupLocation = WindowStartupLocation.CenterScreen, Background = P("Base"), Icon = Icon };
            window.Resources.MergedDictionaries.Add(Resources);
            window.SourceInitialized += delegate { ChromeOf(window); };
            window.Activated += delegate { if (journalDark != dark) JournalBuild(); };
            EventHandler closeWithShell = delegate { window.Close(); };
            Closed += closeWithShell;
            window.Closed += delegate { Closed -= closeWithShell; if (journalWindow == window) { journalWindow = null; journalList = null; } };
            window.PreviewKeyDown += (o,e) => {
                if (e.Key == Key.Escape) { window.Close(); e.Handled = true; }
                else if (e.Key == Key.F && Keyboard.Modifiers == ModifierKeys.Control) { var box = JournalSearchBox(window.Content as DependencyObject); if (box != null) box.Focus(); e.Handled = true; }
            };
            journalWindow = window;
            JournalBuild();
            if (minimized) window.WindowState = WindowState.Minimized;
            window.Show();
        } else {
            if (!minimized && journalWindow.WindowState == WindowState.Minimized) journalWindow.WindowState = WindowState.Normal;
            if (activate) journalWindow.Activate();
        }
    }
    void JournalBuild() {
        if (journalWindow == null) return;
        journalWindow.Background = P("Base");
        journalWindow.Content = JournalContent();
        journalDark = dark;
        ChromeOf(journalWindow);
    }
    void ChromeOf(Window window) {
        var hwnd = new WindowInteropHelper(window).Handle;
        if (hwnd == IntPtr.Zero) return;
        int value = dark ? 1 : 0;
        if (DwmSetWindowAttribute(hwnd,20,ref value,4) != 0) DwmSetWindowAttribute(hwnd,19,ref value,4);
        var c = new Palette(dark)["Base"];
        int colour = c.R | (c.G << 8) | (c.B << 16);
        DwmSetWindowAttribute(hwnd,35,ref colour,4);
        Theme.SquareWindow(hwnd);
    }
    JournalSession LastJournal() {
        var s = new JournalSession { Phase = "last", Afterwards = true };
        string path = Path.Combine(home,"session.log");
        try {
            if (!demo && File.Exists(path))
                using (var stream = new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete))
                using (var reader = new StreamReader(stream,Encoding.UTF8)) {
                    string line;
                    while ((line = reader.ReadLine()) != null) s.Push(line);
                }
        } catch (IOException) {} catch (UnauthorizedAccessException) {}
        s.Take();
        return s;
    }

    FrameworkElement JournalContent() {
        var root = new Grid { Background = P("Base") };
        foreach (var h in new[]{GridLength.Auto,GridLength.Auto,new GridLength(1,GridUnitType.Star),GridLength.Auto})
            root.RowDefinitions.Add(new RowDefinition { Height = h });
        var head = new DockPanel { Margin = new Thickness(24,20,24,14) };
        var logo = new Image { Source = mark, Width = 36, Height = 36, Margin = new Thickness(0,0,14,0), VerticalAlignment = VerticalAlignment.Center };
        DockPanel.SetDock(logo,Dock.Left); head.Children.Add(logo);
        journalActions = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
        JournalTools();
        DockPanel.SetDock(journalActions,Dock.Right); head.Children.Add(journalActions);
        journalHeader = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        head.Children.Add(journalHeader);
        root.Children.Add(head);
        var tools = new DockPanel { Margin = new Thickness(24,0,24,12) };
        var filters = new WrapPanel { VerticalAlignment = VerticalAlignment.Center };
        filters.Children.Add(Chip(T("journalInfo"),P("Teal"),() => jInfo,() => jInfo = !jInfo));
        filters.Children.Add(Chip(T("journalWarnings"),P("Amber"),() => jWarn,() => jWarn = !jWarn));
        filters.Children.Add(Chip(T("journalErrors"),P("Danger"),() => jError,() => jError = !jError));
        filters.Children.Add(Chip(T("journalDetails"),P("Faint"),() => jDetails,() => jDetails = !jDetails));
        var search = new TextBox { Style = S("FieldStyle"), Tag = T("journalSearch"), Text = jQuery, Width = 300, Margin = new Thickness(12,0,0,0), VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetName(search,T("journalSearch"));
        search.TextChanged += delegate { jQuery = search.Text.Trim(); JournalFill(); };
        DockPanel.SetDock(search,Dock.Right); tools.Children.Add(search);
        tools.Children.Add(filters);
        Grid.SetRow(tools,1); root.Children.Add(tools);
        var frame = new Border { Margin = new Thickness(24,0,24,0), Background = P("Field"),
            BorderBrush = P("Edge"), BorderThickness = new Thickness(1), Padding = new Thickness(4,6,4,6) };
        journalList = new ListBox { BorderThickness = new Thickness(0), Background = Brushes.Transparent, SelectionMode = SelectionMode.Extended,
            ItemTemplate = LineTemplate(), ItemContainerStyle = LineStyle() };
        ScrollViewer.SetHorizontalScrollBarVisibility(journalList,ScrollBarVisibility.Disabled);
        ScrollViewer.SetCanContentScroll(journalList,true);
        VirtualizingStackPanel.SetIsVirtualizing(journalList,true);
        VirtualizingStackPanel.SetVirtualizationMode(journalList,VirtualizationMode.Recycling);
        AutomationProperties.SetName(journalList,T("journalShort"));
        journalList.PreviewKeyDown += (o,e) => { if (e.Key == Key.C && Keyboard.Modifiers == ModifierKeys.Control) { JournalCopy(); e.Handled = true; } };
        journalList.AddHandler(ScrollViewer.ScrollChangedEvent,new ScrollChangedEventHandler((o,e) => {
            if (e.ExtentHeightChange != 0 || e.ViewportHeightChange != 0) return;
            bool bottom = e.VerticalOffset + e.ViewportHeight >= e.ExtentHeight - 0.5;
            if (jPaused == bottom) { jPaused = !bottom; JournalTools(); }
        }));
        frame.Child = journalList;
        Grid.SetRow(frame,2); root.Children.Add(frame);
        var foot = new DockPanel { Margin = new Thickness(26,10,26,16) };
        var raw = Text(T("journalRaw"),12,P("Faint")); DockPanel.SetDock(raw,Dock.Right); foot.Children.Add(raw);
        journalCount = Text("",12,P("Faint")); foot.Children.Add(journalCount);
        Grid.SetRow(foot,3); root.Children.Add(foot);
        JournalFill();
        JournalHeader();
        return root;
    }
    static TextBox JournalSearchBox(DependencyObject node) {
        if (node == null) return null;
        var box = node as TextBox;
        if (box != null) return box;
        foreach (object child in LogicalTreeHelper.GetChildren(node)) {
            var found = JournalSearchBox(child as DependencyObject);
            if (found != null) return found;
        }
        return null;
    }
    void JournalTools() {
        if (journalActions == null) return;
        journalActions.Children.Clear();
        journalActions.Children.Add(Tool(Btn(T("journalCopy"),JournalCopy,"Ghost",GlyphOf(0xE8C8))));
        journalActions.Children.Add(Tool(Btn(T("journalSave"),JournalSave,"Ghost",GlyphOf(0xE74E))));
        journalActions.Children.Add(Tool(Btn(T("logsFolder"),delegate { Reveal(home); },"Ghost",GlyphOf(0xE838))));
        journalActions.Children.Add(Tool(Btn(jPaused ? T("journalResume") : T("journalPause"),delegate {
            jPaused = !jPaused; JournalTools(); if (!jPaused) JournalEnd();
        },jPaused ? "Button" : "Ghost",GlyphOf(jPaused ? 0xE768 : 0xE769))));
    }
    static Button Tool(Button b) { b.Margin = new Thickness(6,0,0,0); return b; }
    Button Chip(string label,Brush tone,Func<bool> on,Action toggle) {
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        var check = Glyph(on() ? GlyphOf(0xE73E) : "",11,P("Ink")); check.Width = on() ? 14 : 0;
        row.Children.Add(Dot(tone)); ((FrameworkElement)row.Children[0]).Margin = new Thickness(0,1,8,0);
        row.Children.Add(new TextBlock { Text = label, VerticalAlignment = VerticalAlignment.Center });
        check.Margin = new Thickness(on() ? 7 : 0,1,0,0); row.Children.Add(check);
        var button = new Button { Style = S(on() ? "Button" : "Ghost"), Content = row, Margin = new Thickness(0,0,6,0), Opacity = on() ? 1 : 0.62 };
        AutomationProperties.SetName(button,label);
        AutomationProperties.SetHelpText(button,on() ? T("on") : T("off"));
        button.Click += delegate {
            toggle();
            bool now = on();
            button.Style = S(now ? "Button" : "Ghost"); button.Opacity = now ? 1 : 0.62;
            check.Text = now ? GlyphOf(0xE73E) : ""; check.Width = now ? 14 : 0; check.Margin = new Thickness(now ? 7 : 0,1,0,0);
            AutomationProperties.SetHelpText(button,now ? T("on") : T("off"));
            JournalFill();
        };
        return button;
    }
    static DataTemplate lineTemplate;
    static DataTemplate LineTemplate() {
        return lineTemplate ?? (lineTemplate = (DataTemplate)XamlReader.Parse(
            "<DataTemplate xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation'>" +
            "<Grid><Grid.ColumnDefinitions><ColumnDefinition Width='70'/><ColumnDefinition Width='78'/><ColumnDefinition Width='170'/><ColumnDefinition Width='*'/></Grid.ColumnDefinitions>" +
            "<TextBlock Text='{Binding Time}' Foreground='{Binding FaintBrush}' FontFamily='Cascadia Mono, Consolas' FontSize='12' Margin='0,1,0,0'/>" +
            "<Border Grid.Column='1' Background='{Binding LevelSoft}' Padding='6,0,6,1' HorizontalAlignment='Left' VerticalAlignment='Top'>" +
            "<TextBlock Text='{Binding LevelLabel}' Foreground='{Binding LevelBrush}' FontSize='11' FontWeight='SemiBold'/></Border>" +
            "<TextBlock Grid.Column='2' Text='{Binding Source}' ToolTip='{Binding FullSource}' Foreground='{Binding FaintBrush}' FontSize='12' Margin='0,1,10,0' TextTrimming='CharacterEllipsis'/>" +
            "<TextBlock Grid.Column='3' Text='{Binding Text}' Foreground='{Binding TextBrush}' FontFamily='Cascadia Mono, Consolas' FontSize='12.5' TextWrapping='Wrap'/>" +
            "</Grid></DataTemplate>"));
    }
    static Style lineStyle;
    static Style LineStyle() {
        return lineStyle ?? (lineStyle = (Style)XamlReader.Parse(
            "<Style xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation' xmlns:x='http://schemas.microsoft.com/winfx/2006/xaml' TargetType='ListBoxItem'>" +
            "<Setter Property='FocusVisualStyle' Value='{x:Null}'/><Setter Property='Template'><Setter.Value>" +
            "<ControlTemplate TargetType='ListBoxItem'><Border x:Name='Row' Background='Transparent' Padding='10,3,10,3'><ContentPresenter/></Border>" +
            "<ControlTemplate.Triggers><Trigger Property='IsMouseOver' Value='True'><Setter TargetName='Row' Property='Background' Value='{DynamicResource Hover}'/></Trigger>" +
            "<Trigger Property='IsSelected' Value='True'><Setter TargetName='Row' Property='Background' Value='{DynamicResource Selection}'/></Trigger></ControlTemplate.Triggers>" +
            "</ControlTemplate></Setter.Value></Setter></Style>"));
    }
    void JournalPaint(JournalLine l) {
        string tone = l.Level == "error" ? "Danger" : l.Level == "warn" ? "Amber" : l.Level == "debug" ? "Faint" : "Teal";
        l.LevelBrush = P(tone);
        l.LevelSoft = P(l.Level == "error" ? "DangerSoft" : l.Level == "warn" ? "AmberSoft" : "Hover");
        l.LevelLabel = T(l.Level == "error" ? "levelError" : l.Level == "warn" ? "levelWarn" : l.Level == "debug" ? "levelDebug" : "levelInfo");
        l.TextBrush = l.Level == "error" ? P("Danger") : l.Noisy || !l.Important && l.Level == "info" ? P("Muted") : P("Ink");
        l.FaintBrush = P("Faint");
    }
    bool JournalPasses(JournalLine l) {
        if (l.Level == "error" ? !jError : l.Level == "warn" ? !jWarn : !jInfo) return false;
        if (!jDetails && !l.Shown) return false;
        return jQuery.Length == 0 || (l.Text + " " + l.FullSource).IndexOf(jQuery,StringComparison.OrdinalIgnoreCase) >= 0;
    }
    void JournalFill() {
        if (journalList == null || journalSession == null) return;
        foreach (var l in journalSession.Lines) JournalPaint(l);
        journalShown = new ObservableCollection<JournalLine>(journalSession.Lines.Where(JournalPasses));
        journalList.ItemsSource = journalShown;
        JournalCount();
        if (!jPaused) JournalEnd();
    }
    void JournalAppend(List<JournalLine> added) {
        if (journalList == null || journalShown == null) return;
        foreach (var l in added) { JournalPaint(l); if (JournalPasses(l)) journalShown.Add(l); }
        while (journalShown.Count > JournalSession.Limit) journalShown.RemoveAt(0);
        JournalCount();
        if (!jPaused) JournalEnd();
    }
    void JournalEnd() {
        if (journalList != null && journalShown != null && journalShown.Count > 0) journalList.ScrollIntoView(journalShown[journalShown.Count - 1]);
    }
    void JournalCount(string note = null) {
        if (journalCount == null || journalSession == null) return;
        string count = journalShown == null || journalShown.Count == 0 ? T("journalEmpty") : T("journalCount",journalShown.Count.ToString("N0",locale.Culture),journalSession.Lines.Count.ToString("N0",locale.Culture));
        journalCount.Text = note == null ? count : note + "  ·  " + count;
    }
    void JournalHeader() {
        if (journalHeader == null || journalSession == null) return;
        var s = journalSession;
        journalHeader.Children.Clear();
        var title = new TextBlock { FontSize = 17, Foreground = P("Ink"), FontFamily = Display, FontWeight = FontWeights.SemiBold, TextTrimming = TextTrimming.CharacterEllipsis };
        title.Inlines.Add(new System.Windows.Documents.Run("Kelvaroq: " + T("journalShort")));
        if (!String.IsNullOrEmpty(s.Title)) title.Inlines.Add(new System.Windows.Documents.Run("  ·  " + s.Title) { Foreground = P("Muted"), FontWeight = FontWeights.Normal });
        journalHeader.Children.Add(title);
        Brush tone; string state, reason = null;
        switch (s.Phase) {
            case "preparing":
                tone = P("Amber");
                state = T("journalPreparing",s.Done.ToString("N0",locale.Culture),s.Total.ToString("N0",locale.Culture),
                    s.Total > 0 ? (100L * s.Done / s.Total).ToString(locale.Culture) : "0");
                break;
            case "running": tone = P("AccentLine"); state = s.InGame ? T("journalRunning") : T("phaseStarting"); break;
            case "stopped":
                if (s.EndedBy != null) { tone = P("Never"); state = T(s.EndedBy); break; }
                int code = s.Code;
                tone = code == 0 ? P("Never") : P("Danger");
                state = T("journalStopped",Journal.Hex(code));
                reason = T(Journal.ReasonFor(s.EngineCode,s.ExitCode ?? 0),Journal.Hex(code));
                if (reason.Length > 0) reason = reason.Substring(0,1).ToUpper(locale.Culture) + reason.Substring(1);
                break;
            case "last": tone = P("Never"); state = T("journalLast"); break;
            default: tone = P("Teal"); state = T("journalStarting"); break;
        }
        bool failed = s.Phase == "stopped" && s.Code != 0 && s.EndedBy == null;
        var line = new DockPanel { Margin = new Thickness(0,5,0,0) };
        var dot = Dot(tone); dot.Margin = new Thickness(0,1,9,0); DockPanel.SetDock(dot,Dock.Left); line.Children.Add(dot);
        var words = Text(state,13,failed ? P("Danger") : P("Muted"),failed ? 600 : 400);
        if (reason != null) words.Inlines.Add(new System.Windows.Documents.Run("  ·  " + reason) { FontWeight = FontWeights.Normal });
        line.Children.Add(words);
        journalHeader.Children.Add(line);
        if (s.Phase == "preparing" && s.Total > 0) {
            var track = new Grid { Height = 4, Margin = new Thickness(0,8,0,0), MaxWidth = 420, HorizontalAlignment = HorizontalAlignment.Left, Width = 420 };
            track.Children.Add(new Border { Background = P("Field") });
            track.Children.Add(new Border { Background = P("Amber"), HorizontalAlignment = HorizontalAlignment.Left,
                Width = 420.0 * Math.Min(s.Done,s.Total) / s.Total });
            journalHeader.Children.Add(track);
        }
    }
    IEnumerable<JournalLine> JournalChosen() {
        var picked = journalList == null ? new List<JournalLine>() : journalList.SelectedItems.Cast<JournalLine>().ToList();
        if (picked.Count > 0 && journalShown != null) return journalShown.Where(picked.Contains);
        return journalShown ?? new ObservableCollection<JournalLine>();
    }
    void JournalCopy() {
        var lines = JournalChosen().Select(l => l.Plain()).ToList();
        if (lines.Count == 0) return;
        Clipboard.SetText(String.Join("\r\n",lines));
        JournalCount(T("journalCopied",lines.Count.ToString("N0",locale.Culture)));
    }
    void JournalSave() {
        if (journalSession == null) return;
        var dialog = new Microsoft.Win32.SaveFileDialog { FileName = "kelvaroq-journal-" + DateTime.Now.ToString("yyyyMMdd-HHmmss",CultureInfo.InvariantCulture) + ".txt",
            Filter = T("journalFileType") + " (*.txt)|*.txt", DefaultExt = ".txt", AddExtension = true,
            InitialDirectory = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory) };
        if (dialog.ShowDialog(journalWindow) != true) return;
        File.WriteAllLines(dialog.FileName,journalSession.Saved(),new UTF8Encoding(false));
        JournalCount(T("journalSaved",Path.GetFileName(dialog.FileName)));
    }
}
}
