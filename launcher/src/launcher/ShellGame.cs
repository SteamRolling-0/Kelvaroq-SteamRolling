// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    int gamePage;
    readonly HashSet<int> advancedOpen = new HashSet<int>();
    string M(string key) { return GameMenu.Tr(locale.Code,key); }
    static MenuSetting Setting(string key) { return GameMenu.Settings.First(s => s.Key == key); }
    internal static readonly string[] TabIcons = {"image","scaling","sun","sliders-horizontal","gauge","gamepad-2","globe","volume-2","info"};

    void GameSection(Panel panel) {
        var g = CurrentGraphics();
        bool edit = !g.ReadOnly;
        consoleValues = demo ? DemoConsoleValues() : current != null ? ConsoleValues.Take(TitleHome(current)) : null;
        RecoBegin(g);
        GameHead(g,edit);
        goalBar = null;
        GoalBar(panel,g,edit);
        NextChangedRows();
        var page = new StackPanel();
        GamePage(page,g,edit,gamePage);
        var column = CategoryColumn(null);
        if (current != null) ((Panel)column).Children.Add(ChangedBlock(current));
        panel.Children.Add(GameBody(column,page));
        recoDiff = null;
    }
    Grid GameBody(FrameworkElement column,FrameworkElement page) {
        var grid = new Grid();
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(236) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(28) });
        grid.ColumnDefinitions.Add(new ColumnDefinition());
        column.VerticalAlignment = VerticalAlignment.Top;
        grid.Children.Add(column);
        Grid.SetColumn(page,2); grid.Children.Add(page);
        return grid;
    }
    FrameworkElement CategoryColumn(int[] found) {
        var list = new StackPanel();
        bool searching = found != null;
        for (int i = 0; i < GameMenu.Tabs.Length; i++) {
            int n = i;
            int count = searching ? found[i] : RecoCount(i);
            bool on = !searching && i == gamePage;
            var item = new RadioButton { Style = S("Nav"), GroupName = "gamecat", IsChecked = on, MinHeight = 42, Margin = new Thickness(0,0,0,2) };
            var row = new DockPanel { Margin = new Thickness(0,8,0,8) };
            var icon = Glyph(Icons.Of(TabIcons[i]),17,null);
            icon.SetBinding(TextBlock.ForegroundProperty,new System.Windows.Data.Binding { Path = new PropertyPath(Kit.IconBrushProperty), Source = item });
            icon.Margin = new Thickness(0,0,12,0); icon.VerticalAlignment = VerticalAlignment.Center; DockPanel.SetDock(icon,Dock.Left); row.Children.Add(icon);
            string said = null;
            if (count > 0) {
                var badge = Badge(count.ToString(locale.Culture),P(searching ? "AccentSoft" : "AmberSoft"),P(searching ? "AccentLine" : "Amber"));
                badge.Margin = new Thickness(8,0,0,0); DockPanel.SetDock(badge,Dock.Right); row.Children.Add(badge);
                said = searching ? (count == 1 ? M("search.results_one") : GameMenu.Format(M("search.results"),count.ToString(locale.Culture))) : RecoDifferWords(count);
            }
            string name = M(GameMenu.Tabs[i]);
            var text = new TextBlock { Text = name, FontSize = 14, FontWeight = FontWeights.Medium, TextWrapping = TextWrapping.Wrap, VerticalAlignment = VerticalAlignment.Center };
            row.Children.Add(text);
            item.Content = row;
            if (searching && count == 0) item.Opacity = 0.42;
            AutomationProperties.SetName(item,name + (said != null ? ", " + said : "") + (on ? ", " + T("selected") : ""));
            item.Click += delegate { Guard(delegate { OpenCategory(n); }); };
            list.Children.Add(item);
        }
        return list;
    }
    void OpenCategory(int n) {
        gamePage = n;
        if (settingsSearch != null && settingsSearch.Text.Length > 0) settingsSearch.Text = "";
        else RefreshSection();
    }
    void GamePage(Panel page,GraphicsSettings g,bool edit,int n) {
        var title = Heading(M(GameMenu.Tabs[n]),20,P("Ink")); title.Margin = new Thickness(0,4,0,0);
        var guide = DocsButton(Guides.MenuPages[n]);
        if (guide == null) page.Children.Add(title);
        else {
            var head = new DockPanel { Margin = title.Margin };
            title.Margin = new Thickness(0); title.VerticalAlignment = VerticalAlignment.Center;
            guide.VerticalAlignment = VerticalAlignment.Center; DockPanel.SetDock(guide,Dock.Right);
            head.Children.Add(guide); head.Children.Add(title);
            page.Children.Add(head);
        }
        string about = GameMenu.Text(locale.Code,n == 8 ? "menu.page.about.about" : GameMenu.Tabs[n] + ".about");
        if (!String.IsNullOrEmpty(about)) {
            var line = Text(about,13,P("Muted"),500); line.Margin = new Thickness(0,4,0,0); page.Children.Add(line);
        }
        if (n == 1) UpscalingSummary(page,g);
        if (g.ReadOnly && n != 8) { var newer = Callout(T("graphicsNewer")); newer.Margin = new Thickness(0,12,0,0); page.Children.Add(newer); }
        var holder = new StackPanel { Margin = new Thickness(0,14,0,0) };
        page.Children.Add(holder);
        var card = Card(holder,null);
        if (n == 8) { MenuAboutPage(card); return; }
        if (n == 6) { MenuLanguagePage(card); return; }
        var adv = new StackPanel();
        PageRows(n,card,adv,g,edit);
        AdvancedFold(card,n,adv,MissingOf(n));
    }
    void PageRows(int n,Panel card,Panel adv,GraphicsSettings g,bool edit) {
        switch (n) {
            case 0: MenuImagePage(card,adv,g,edit); break;
            case 1: MenuUpscalingPage(card,adv,g,edit); break;
            case 2: MenuRayTracingPage(card,adv,g,edit); break;
            case 3: MenuQualityPage(card,adv,g,edit); break;
            case 4: MenuPanelPage(card,adv); break;
            case 5: MenuControlsPage(card,adv); break;
            case 6: MenuLanguagePage(card); break;
            case 7: MenuSoundPage(card,adv,g,edit); break;
        }
    }
    static string[] MissingOf(int n) {
        if (n < GameMenu.Missing.Length) return GameMenu.Missing[n];
        return n == 5 && !EnginePrompts ? new[]{"menu.prompts"} : new string[0];
    }
    internal static int AdvancedRows(Panel adv) { return adv.Children.OfType<FrameworkElement>().Count(e => (e.Tag as string) == RowTag); }
    void AdvancedFold(Panel card,int n,Panel adv,string[] missing) {
        int count = AdvancedRows(adv);
        if (count == 0 && missing.Length == 0) return;
        bool open = advancedOpen.Contains(n);
        if (card.Children.Count > 0) card.Children.Add(Separator());
        card.Children.Add(FoldButton(M("menu.advanced"),count,open,false,delegate { if (!advancedOpen.Remove(n)) advancedOpen.Add(n); RefreshSection(); }));
        if (!open) return;
        UnavailableGroup(adv,n,missing);
        card.Children.Add(new Border { Height = 1, Background = P("Edge"), Margin = new Thickness(-24,0,-24,0) });
        card.Children.Add(new Border { Background = Faded("Field",0.38), Margin = new Thickness(-24,0,-24,-14), Padding = new Thickness(24,0,24,8), Child = adv });
    }
    Button FoldButton(string label,int count,bool open,bool minor,Action act) {
        var row = new DockPanel { LastChildFill = false };
        var chevron = Glyph(Icons.Of(open ? "chevron-up" : "chevron-down"),minor ? 15 : 16,P("Muted")); chevron.VerticalAlignment = VerticalAlignment.Center;
        DockPanel.SetDock(chevron,Dock.Right); row.Children.Add(chevron);
        var words = new TextBlock { Text = label, FontSize = minor ? 13 : 13.5, FontWeight = minor ? FontWeights.Medium : FontWeights.SemiBold,
            Foreground = P(minor ? "Faint" : open ? "Ink" : "Muted"), VerticalAlignment = VerticalAlignment.Center };
        Kit.SetCenterText(words,true);
        row.Children.Add(words);
        var number = new TextBlock { Text = count.ToString(locale.Culture), FontFamily = Mono, FontSize = 11, Foreground = P("Faint") };
        row.Children.Add(new Border { BorderBrush = P("Edge"), BorderThickness = new Thickness(1), Padding = new Thickness(6,0,6,1), Margin = new Thickness(10,0,0,0),
            VerticalAlignment = VerticalAlignment.Center, Child = number });
        var fold = new Button { Style = S("Ghost"), Content = row, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Padding = new Thickness(0), MinHeight = minor ? 42 : 46 };
        fold.Click += delegate { Guard(act); };
        AutomationProperties.SetName(fold,label + ", " + count.ToString(locale.Culture) + (open ? "" : ", " + T("collapsed")));
        return fold;
    }
    void UpscalingSummary(Panel page,GraphicsSettings g) {
        var plan = OutputPlanNow(g);
        int[] renderNow = OutputShapes.RenderOf(plan.Scene,g,NextConsole(g));
        var summary = Text(T("renderLine",SizeText(plan.Size),T("renderAt",SizeText(renderNow),OutputShapes.Percent(renderNow,plan.Scene))),12.5,P("Muted"),500);
        summary.FontFamily = Mono; summary.Margin = new Thickness(0,6,0,0); summary.ToolTip = T("renderExamples"); summary.HorizontalAlignment = HorizontalAlignment.Left;
        page.Children.Add(summary);
    }

    Border gameHeadHost, presetsHost;
    bool presetsOpen, presetsNaming;
    FrameworkElement presetsMenu, presetsButton;
    Func<FrameworkElement> presetsDraw;
    void GameHead(GraphicsSettings g,bool edit) {
        if (gameHeadHost == null) return;
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        var pill = RecoPill(edit);
        if (pill != null) { pill.Margin = new Thickness(0,0,12,0); row.Children.Add(pill); }
        presetsDraw = () => PresetsBox(g,edit);
        presetsHost = new Border { Child = presetsDraw() };
        row.Children.Add(presetsHost);
        gameHeadHost.Child = row;
    }
    List<Presets.Preset> DemoPresets() {
        return new List<Presets.Preset> { new Presets.Preset { Name = "4K RT", Saved = Demo.Clock.AddDays(-2) }, new Presets.Preset { Name = "1440p FG", Saved = Demo.Clock.AddDays(-1) } };
    }
    internal static readonly string[] GameSettingsShots = {"game-settings-01-image","game-settings-02-avance","game-settings-03-recherche-ombre",
        "game-settings-04-prereglages","game-settings-05-ecarts-retablir","game-settings-06-qualite-avance","game-settings-07-image-en"};
    string shotLanguage;
    void GameSettingsShot(string shot) {
        int n = Int32.Parse(shot.Substring(14,2),CultureInfo.InvariantCulture);
        current = prefs.library[0]; page = "details"; detailsTab = "settings";
        advancedOpen.Clear(); unavailableOpen.Clear(); presetsHover = null;
        gamePage = n == 2 || n == 5 ? 1 : n == 6 ? 3 : 0;
        if (n == 2) advancedOpen.Add(1);
        if (n == 6) advancedOpen.Add(3);
        var g = GraphicsSettings.Defaults();
        var t = Tuned;
        if (t != null) {
            Optimizer.Apply(Optimizer.Diff(t,g,current,prefs,WideDisplay),t,g,current,prefs,WideDisplay);
            if (n == 5) {
                g.DlssMode = t.DlssMode == "dlaa" ? "quality" : "dlaa";
                g.FrameGeneration = (t.FrameGeneration ?? "off") == "off" ? "2x" : "off";
                g.MenuFrameRate = t.FrameRate == "40" ? "60" : "40";
            }
        }
        var savedDisplays = displays;
        if (n == 8 || n == 9) {
            displays = Displays.Sample();
            if (n == 9) {
                var panel = displays[0];
                panel.Name = "32:9";
                panel.Width = panel.NativeWidth = 7680;
                panel.Height = panel.NativeHeight = 2160;
                panel.Sizes.Insert(0,new KeyValuePair<int,int>(5120,1440));
            }
            OutputShapes.ChooseDisplay(g,new[]{n == 8 ? 3440 : 5120,1440},n == 8);
            OutputShapes.SetShape(g,n == 8 ? "21:9" : "32:9");
            g.ConsoleRequest = n == 8 ? "series-s" : "series-x";
            advancedOpen.Add(0);
        }
        demoGraphics = g;
        if (n == 7 && locale.Code != "en") { shotLanguage = locale.Code; locale = new Locale("en"); }
        settingsQuery = n == 3 ? (locale.Code == "fr" ? "ombre" : "shadow") : ""; searchGroups = null; gameRows = null;
        try { Draw(); } finally { if (n == 8 || n == 9) displays = savedDisplays; }
        if (n == 4) { presetsOpen = true; presetsHover = "4K RT"; RedrawPresets(false); }
        ScrollToGameSettings();
    }
    internal void ShotLanguageBack() {
        if (shotLanguage == null) return;
        locale = new Locale(shotLanguage); shotLanguage = null;
    }
    void ScrollToGameSettings() {
        if (detailsSwitch == null) return;
        root.Measure(view); root.Arrange(new Rect(view)); root.UpdateLayout();
        ScrollViewer scroller = null;
        for (DependencyObject up = detailsSwitch; up != null && scroller == null; up = VisualTreeHelper.GetParent(up)) scroller = up as ScrollViewer;
        var content = scroller == null ? null : scroller.Content as Visual;
        if (content == null || !detailsSwitch.IsDescendantOf(content)) return;
        double top = detailsSwitch.TransformToAncestor(content).Transform(new Point(0,0)).Y;
        scroller.ScrollToVerticalOffset(Math.Max(0,top - 22));
        root.UpdateLayout();
    }
    void ScrollToShow(FrameworkElement row) {
        if (row == null) return;
        root.Measure(view); root.Arrange(new Rect(view)); root.UpdateLayout();
        ScrollViewer scroller = null;
        for (DependencyObject up = row; up != null && scroller == null; up = VisualTreeHelper.GetParent(up)) scroller = up as ScrollViewer;
        var content = scroller == null ? null : scroller.Content as Visual;
        if (content == null || !row.IsDescendantOf(content)) return;
        double top = row.TransformToAncestor(content).Transform(new Point(0,0)).Y;
        scroller.ScrollToVerticalOffset(Math.Max(0,top + row.ActualHeight - scroller.ViewportHeight * 0.85));
        root.UpdateLayout();
    }
    FrameworkElement PresetsBox(GraphicsSettings g,bool edit) {
        List<Presets.Preset> list;
        try { list = demo ? DemoPresets() : Presets.List(home); }
        catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; list = new List<Presets.Preset>(); }
        var box = new Grid();
        var button = Btn(M("menu.presets"),delegate { presetsOpen = !presetsOpen; presetsNaming = false; RedrawPresets(presetsOpen); },"Button",Icons.Of("save"));
        var chevron = Glyph(Icons.Of(presetsOpen ? "chevron-up" : "chevron-down"),14,P("Muted")); chevron.Margin = new Thickness(8,0,0,0); chevron.VerticalAlignment = VerticalAlignment.Center;
        ((StackPanel)button.Content).Children.Add(chevron);
        button.MinHeight = 36; button.Padding = new Thickness(14,0,12,0);
        if (presetsOpen) button.BorderBrush = P("AccentEdge");
        AutomationProperties.SetName(button,M("menu.presets") + (presetsOpen ? "" : ", " + T("collapsed")));
        box.Children.Add(button);
        presetsButton = button; presetsMenu = null;
        if (presetsOpen) {
            var menu = PresetsMenu(g,edit,list);
            var anchor = new Canvas { Width = 0, Height = 0, HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Bottom };
            Canvas.SetRight(menu,0); Canvas.SetTop(menu,8);
            anchor.Children.Add(menu);
            box.Children.Add(anchor);
            presetsMenu = menu;
        }
        return box;
    }
    void RedrawPresets(bool focus) {
        if (presetsHost == null || presetsDraw == null) return;
        presetsHost.Child = presetsDraw();
        if (focus && presetsMenu != null)
            Dispatcher.BeginInvoke(new Action(delegate {
                var first = presetsNaming ? (UIElement)Below<TextBox>(presetsMenu).FirstOrDefault() : Below<Button>(presetsMenu).FirstOrDefault(b => b.IsEnabled);
                if (first != null) first.Focus();
            }),System.Windows.Threading.DispatcherPriority.Input);
    }
    internal bool ClosePresets() {
        if (!presetsOpen) return false;
        presetsOpen = false; presetsNaming = false;
        RedrawPresets(false);
        return true;
    }
    void PresetsOutside(object sender,System.Windows.Input.MouseButtonEventArgs e) {
        if (!presetsOpen) return;
        var hit = e.OriginalSource as DependencyObject;
        if (Inside(hit,presetsMenu) || Inside(hit,presetsButton)) return;
        ClosePresets();
    }
    static bool Inside(DependencyObject e,DependencyObject root) {
        if (root == null) return false;
        while (e != null) {
            if (e == root) return true;
            e = e is Visual || e is System.Windows.Media.Media3D.Visual3D ? VisualTreeHelper.GetParent(e) : LogicalTreeHelper.GetParent(e);
        }
        return false;
    }
    FrameworkElement PresetsMenu(GraphicsSettings g,bool edit,List<Presets.Preset> list) {
        var stack = new StackPanel { Margin = new Thickness(0,6,0,6) };
        var tuned = TunedFor(current);
        bool recommended = g.Recommended(tuned);
        stack.Children.Add(MenuLine(Icons.Of("wand-sparkles"),M("panel.recommended"),recommended,edit && !recommended,delegate {
            ClosePresets(); g.Recommend(tuned); SaveGraphics(g); LogImage("Recommended",g);
        }));
        stack.Children.Add(MenuLine(Icons.Of("monitor"),T("consoleImage"),false,edit && g.Departures().Count > 0,delegate {
            ClosePresets(); g.ConsoleImage(); SaveGraphics(g); LogImage("Reset to the console's picture",g);
        }));
        stack.Children.Add(MenuDivider());
        if (list.Count == 0) {
            var none = Text(T("presetNone"),13,P("Faint")); none.Margin = new Thickness(14,10,14,10); stack.Children.Add(none);
        }
        foreach (var p in list) stack.Children.Add(PresetLine(p,edit));
        stack.Children.Add(MenuDivider());
        if (presetsNaming) {
            var naming = new DockPanel { Margin = new Thickness(14,6,10,6) };
            var name = new TextBox { Style = S("FieldStyle"), Tag = T("presetName"), MaxLength = Presets.MostName, MinHeight = 32, VerticalAlignment = VerticalAlignment.Center };
            AutomationProperties.SetName(name,T("presetName"));
            var save = Btn(T("presetSave"),delegate { presetsOpen = false; presetsNaming = false; SavePreset(name.Text,list); },"Button");
            save.MinHeight = 32; save.Padding = new Thickness(12,0,12,0); save.Margin = new Thickness(8,0,0,0);
            DockPanel.SetDock(save,Dock.Right); naming.Children.Add(save);
            naming.Children.Add(name);
            name.KeyDown += (s,e) => {
                if (e.Key == System.Windows.Input.Key.Enter) { e.Handled = true; Guard(delegate { presetsOpen = false; presetsNaming = false; SavePreset(name.Text,list); }); }
            };
            stack.Children.Add(naming);
        } else stack.Children.Add(MenuLine(Icons.Of("save"),M("menu.presets.save"),false,!demo,delegate { presetsNaming = true; RedrawPresets(true); }));
        stack.Children.Add(MenuLine(Icons.Of("import"),T("presetImport"),false,true,delegate { ClosePresets(); ImportPreset(list); }));
        string settingsGuide = demo ? @"docs\settings.md" : Mods.Guide(Product.Base,locale.Code,"settings");
        if (settingsGuide != null) stack.Children.Add(MenuLine(Icons.Of("file-text"),T("settingsGuide"),false,true,delegate { ClosePresets(); OpenGuide(settingsGuide); }));
        var note = Text(T("presetsHint"),11.5,P("Faint")); note.Margin = new Thickness(14,6,14,6); stack.Children.Add(note);
        var menu = new Border { Width = 300, Background = P("Surface"), BorderBrush = P("EdgeStrong"), BorderThickness = new Thickness(1), Child = stack,
            Effect = pal.Shadow(48,14,0.6) };
        AutomationProperties.SetName(menu,M("menu.presets"));
        return menu;
    }
    Border MenuDivider() { return new Border { Height = 1, Background = P("Edge"), Margin = new Thickness(0,6,0,6) }; }
    Button MenuLine(string glyph,string words,bool ticked,bool enabled,Action act) {
        var row = new DockPanel();
        if (ticked) { var tick = Glyph(Icons.Of("check"),16,P("AccentLine")); tick.VerticalAlignment = VerticalAlignment.Center; DockPanel.SetDock(tick,Dock.Right); row.Children.Add(tick); }
        var icon = Glyph(glyph,16,P("Muted")); icon.Margin = new Thickness(0,0,12,0); icon.VerticalAlignment = VerticalAlignment.Center;
        DockPanel.SetDock(icon,Dock.Left); row.Children.Add(icon);
        var text = new TextBlock { Text = words, FontSize = 13.5, FontWeight = FontWeights.Medium, Foreground = P("Ink"), VerticalAlignment = VerticalAlignment.Center };
        Kit.SetCenterText(text,true);
        row.Children.Add(text);
        var line = new Button { Style = S("Ghost"), Content = row, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
            MinHeight = 40, Padding = new Thickness(14,0,14,0), IsEnabled = enabled };
        line.Click += delegate { Guard(act); };
        AutomationProperties.SetName(line,words + (ticked ? ", " + T("selected") : ""));
        return line;
    }
    FrameworkElement PresetLine(Presets.Preset p,bool edit) {
        var grid = new Grid { Background = Brushes.Transparent };
        var row = new DockPanel();
        var square = new Border { Width = 7, Height = 7, BorderBrush = P("Muted"), BorderThickness = new Thickness(1.5), VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(4,0,17,0) };
        DockPanel.SetDock(square,Dock.Left); row.Children.Add(square);
        var name = new TextBlock { Text = p.Name, FontSize = 13.5, FontWeight = FontWeights.Medium, Foreground = P("Ink"), VerticalAlignment = VerticalAlignment.Center,
            TextTrimming = TextTrimming.CharacterEllipsis };
        Kit.SetCenterText(name,true);
        row.Children.Add(name);
        var load = new Button { Style = S("Ghost"), Content = row, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
            MinHeight = 40, Padding = new Thickness(14,0,76,0), IsEnabled = edit };
        load.Click += delegate { Guard(delegate { ClosePresets(); LoadPreset(p); }); };
        AutomationProperties.SetName(load,T("presetLoad") + ": " + p.Name);
        grid.Children.Add(load);
        var actions = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(0,0,8,0), Opacity = 0 };
        var export = Btn("",delegate { ClosePresets(); ExportPreset(p); },"IconStyle",Icons.Of("download"));
        export.MinWidth = 28; export.MinHeight = 28; export.ToolTip = T("presetExport"); AutomationProperties.SetName(export,T("presetExport") + ": " + p.Name);
        var remove = Btn("",delegate {
            ClosePresets();
            Ask(T("presetDelete"),T("presetDeleteAsk",p.Name),T("presetDelete"),delegate {
                if (!demo) try { Presets.Delete(p); }
                catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; Toast(T("failedTitle"),locale.Error(e),"error"); return; }
                RefreshSection();
            },true);
        },"IconStyle",Icons.Of("trash"));
        remove.MinWidth = 28; remove.MinHeight = 28; remove.ToolTip = T("presetDelete"); AutomationProperties.SetName(remove,T("presetDelete") + ": " + p.Name);
        actions.Children.Add(export); actions.Children.Add(remove);
        grid.Children.Add(actions);
        Action shown = delegate { actions.Opacity = grid.IsMouseOver || grid.IsKeyboardFocusWithin || presetsHover == p.Name ? 1 : 0; };
        grid.MouseEnter += delegate { shown(); }; grid.MouseLeave += delegate { shown(); };
        grid.IsKeyboardFocusWithinChanged += delegate { shown(); };
        shown();
        return grid;
    }
    string presetsHover;
    void SavePreset(string typed,List<Presets.Preset> list) {
        string name = Presets.Clean(typed);
        if (name == null || demo) return;
        Action save = delegate {
            try {
                var g = CurrentGraphics();
                if (!g.Exists) SaveGraphics(g);
                var raw = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(GraphicsSettings.PathIn(SettingsHome)));
                Presets.Save(home,name,raw,DateTime.UtcNow);
                if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Game settings: preset \"" + name + "\" saved");
                Toast(T("presetSaved"),name,"success");
            } catch (Exception e) { if (!(e is Problem || e is ArgumentException || e is InvalidOperationException || Diagnostics.Unavailable(e))) throw; Toast(T("failedTitle"),locale.Error(e),"error"); }
            RefreshSection();
        };
        if (Presets.Find(list,name) != null) Ask(T("presetSave"),T("presetReplace",name),T("presetReplaceYes"),save);
        else save();
    }
    void ExportPreset(Presets.Preset p) {
        if (p == null || demo) return;
        var save = new Microsoft.Win32.SaveFileDialog { Filter = T("presetFilter") + " (*.json)|*.json", DefaultExt = ".json", Title = T("presetExport"),
            FileName = new string(p.Name.Select(c => Path.GetInvalidFileNameChars().Contains(c) ? '_' : c).ToArray()) + ".json" };
        if (save.ShowDialog(this) != true) return;
        try {
            Files.WriteAtomic(save.FileName,Presets.Export(p));
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Game settings: preset \"" + p.Name + "\" exported");
            Toast(T("presetExported"),p.Name,"success");
        } catch (Exception e) { if (!(e is Problem || Diagnostics.Unavailable(e))) throw; Toast(T("failedTitle"),locale.Error(e),"error"); }
    }
    void ImportPreset(List<Presets.Preset> list) {
        if (demo) return;
        var open = new Microsoft.Win32.OpenFileDialog { Filter = T("presetFilter") + " (*.json)|*.json", CheckFileExists = true, Title = T("presetImport") };
        if (open.ShowDialog(this) != true) return;
        Presets.Preset p;
        try {
            var info = new FileInfo(open.FileName);
            if (info.Length > Presets.MostBytes) throw new Problem("presetBadFormat");
            p = Presets.Import(File.ReadAllText(open.FileName));
        } catch (Exception e) {
            if (!(e is Problem || Diagnostics.Unavailable(e))) throw;
            string why = locale.Error(e);
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Game settings: a preset file refused: " + e.Message);
            Toast(T("presetImportRefused"),why,"error");
            return;
        }
        Action keep = delegate {
            try {
                Presets.Save(home,p.Name,p.Settings,DateTime.UtcNow);
                if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Game settings: preset \"" + p.Name + "\" imported");
                Toast(T("presetImported"),p.Name,"success");
            } catch (Exception e) { if (!(e is Problem || e is ArgumentException || Diagnostics.Unavailable(e))) throw; Toast(T("failedTitle"),locale.Error(e),"error"); }
            RefreshSection();
        };
        if (Presets.Find(list,p.Name) != null) Ask(T("presetImport"),T("presetReplace",p.Name),T("presetReplaceYes"),keep);
        else keep();
    }
    void LoadPreset(Presets.Preset p) {
        if (p == null || demo) return;
        try {
            Presets.Load(SettingsHome,p,DateTime.UtcNow);
            SharedWritten();
            LogImage("preset \"" + p.Name + "\" loaded",GraphicsSettings.Load(SettingsHome));
            Toast(T("presetLoaded"),p.Name,"success");
        } catch (Exception e) { if (!(e is Problem || e is ArgumentException || e is InvalidOperationException || Diagnostics.Unavailable(e))) throw; Toast(T("failedTitle"),locale.Error(e),"error"); }
        RefreshSection();
    }

    Dictionary<string,Dictionary<string,string>> consoleValues;
    string[] RowMarks(string key,IEnumerable<string> choices) { return ConsoleValues.Marks(consoleValues,key,choices); }

    static bool QualityHeld(string key) {
        if (!Product.Enabled("KELVAROQ_DEFER_QUALITY")) return false;
        switch (key) {
            case "global_illumination_quality":
            case "lighting_quality":
            case "mirror_quality":
            case "particle_quality":
            case "subsurface_scatter_quality":
            case "tessellation":
            case "volumetrics_quality":
            case "volumetrics_lighting_quality":
            case "water_quality":
            case "water_lighting_quality":
            case "water_simulation_quality":
            case "water_surface_wave_sim_quality":
            case "water_tessellation_quality":
                return true;
            default: return false;
        }
    }
    internal static string WhenOf(MenuSetting s) { return s.When == "start" || QualityHeld(s.Key) ? "next" : "live"; }
    string LineOf(MenuSetting s) {
        string line = GameMenu.Label(s,locale.Code,true);
        if (QualityHeld(s.Key)) return (line + " " + M("menu.status.next")).Trim();
        if (GameMenu.RtHeld(s.Key)) line += " " + T("rtHeldNote");
        return (s.When == "reset" ? line + " " + M("ui.reset_frame") : line).Trim();
    }
    string MenuLock(MenuSetting s) {
        string imposed = s.Env == null ? null : Environment.GetEnvironmentVariable(s.Env);
        if (s.Key == "motion_blur" && GameMenu.Imposed(s,imposed) == null) return null;
        if (!String.IsNullOrEmpty(imposed)) return ForcedWords(s,imposed);
        if (s.NoReader) return M("ui.no_reader");
        return null;
    }
    internal string ForcedWords(MenuSetting s,string value) {
        string choice = GameMenu.Imposed(s,value);
        return GameMenu.Format(M("menu.status.forced"),s.Env + (choice != null ? " = " + GameMenu.Choice(choice,locale.Code) : ""));
    }
    void TitleRow(Panel card,MenuSetting s,GraphicsSettings g,bool edit) {
        if (SliderKeys.Contains(s.Key)) { SliderRow(card,s,g,edit); return; }
        string reason = MenuLock(s), chosen = g.TitleChoice(s.Key,s.Choices);
        if (s.Key == "taa" && g.TaaHeld) {
            if (reason == null) reason = TaaReason(g);
            chosen = GraphicsSettings.TaaGiven(chosen,true);
        }
        string[] labels = new[]{M("menu.hint.default")}.Concat(s.Choices.Select(c => GameMenu.Choice(c,locale.Code))).ToArray();
        int index = Array.IndexOf(s.Choices,chosen) + 1;
        Action<int> pick = i => { g.SetTitleChoice(s.Key,i == 0 ? null : s.Choices[i - 1]); SaveGraphics(g); };
        string name = GameMenu.Label(s,locale.Code,false);
        bool shortChoices = s.Choices.Length <= 4 && s.Choices.All(c => c.Length <= 8);
        var marks = RowMarks(s.Key,new string[]{null}.Concat(s.Choices));
        UIElement control = shortChoices ? Segmented(name,labels,index,pick,edit && reason == null,marks) : (UIElement)Choices(name,labels,index,pick,edit && reason == null,marks);
        Opt(card,name,WhenOf(s),LineOf(s),control,LockNote(reason));
    }
    void SliderRow(Panel card,MenuSetting s,GraphicsSettings g,bool edit) {
        string name = GameMenu.Label(s,locale.Code,false), reason = MenuLock(s), own = SliderDefault(s.Key);
        string[] stops = s.Choices;
        string chosen = GameMenu.Chosen(g,s);
        bool unset = chosen == own;
        int at = Array.IndexOf(stops,chosen);
        if (at < 0) {
            at = stops.Length / 2;
            Dictionary<string,string> run; string known; double target, number;
            if (own == null && consoleValues != null && consoleValues.TryGetValue(NextConsole(g),out run) && run.TryGetValue(s.Key,out known)
                && Double.TryParse(known.TrimEnd('%'),NumberStyles.Float,CultureInfo.InvariantCulture,out target))
                at = Enumerable.Range(0,stops.Length).Where(i => Double.TryParse(stops[i].TrimEnd('%'),NumberStyles.Float,CultureInfo.InvariantCulture,out number))
                    .OrderBy(i => Math.Abs(Double.Parse(stops[i].TrimEnd('%'),CultureInfo.InvariantCulture) - target)).DefaultIfEmpty(at).First();
        }
        bool enabled = edit && reason == null;
        Func<int,string> said = i => GameMenu.Choice(stops[i],locale.Code);
        var value = Text(unset && own == null ? M("menu.hint.default") : said(at),13.5,P("Ink"),600); value.MinWidth = 90; value.TextAlignment = TextAlignment.Right;
        value.TextWrapping = TextWrapping.NoWrap; value.Margin = new Thickness(0,0,10,0);
        var slider = new Slider { Minimum = 0, Maximum = stops.Length - 1, SmallChange = 1, LargeChange = 2, IsSnapToTickEnabled = true, TickFrequency = 1,
            Value = at, Width = 220, VerticalAlignment = VerticalAlignment.Center, Style = VolumeStyle(), IsEnabled = enabled };
        AutomationProperties.SetName(slider,name);
        var pending = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(400) };
        pending.Tick += delegate {
            if (slider.IsMouseCaptureWithin) return;
            pending.Stop();
            int i = (int)Math.Round(slider.Value);
            if (i != at || unset) Guard(delegate { GameMenu.Choose(g,s,stops[i]); SaveGraphics(g); });
        };
        slider.ValueChanged += delegate { value.Text = said((int)Math.Round(slider.Value)); pending.Stop(); pending.Start(); };
        var reset = new Button { Style = S("Ghost"), Content = M("menu.hint.default"), FontSize = 12.5, MinHeight = 26, Padding = new Thickness(10,2,10,2),
            IsEnabled = enabled && !unset };
        reset.Click += delegate { Guard(delegate { GameMenu.Choose(g,s,null); SaveGraphics(g); }); };
        AutomationProperties.SetName(reset,M("menu.hint.default") + ", " + name);
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        row.Children.Add(slider); row.Children.Add(value); row.Children.Add(reset);
        searchKeyNext = s.Key;
        Opt(card,name,WhenOf(s),LineOf(s),row,LockNote(reason));
    }
    TextBlock LockNote(string reason) {
        if (String.IsNullOrWhiteSpace(reason)) return null;
        var note = Text(reason,12.5,P("Amber")); note.Margin = new Thickness(0,6,0,0);
        return note;
    }
    void MissingRow(Panel card,string key) {
        string badge = key == "menu.prompts" && !EnginePrompts ? T("nextVersion") : M("menu.badge.missing");
        Opt(card,M(key),null,M(GameMenu.MissingReason(key)),null,null,badge);
    }
    readonly HashSet<int> unavailableOpen = new HashSet<int>();
    void UnavailableGroup(Panel card,int page,string[] keys) {
        if (keys.Length == 0) return;
        bool open = unavailableOpen.Contains(page);
        if (card.Children.Count > 0) card.Children.Add(Separator());
        card.Children.Add(FoldButton(M("menu.unavailable_group"),keys.Length,open,true,delegate {
            if (!unavailableOpen.Remove(page)) unavailableOpen.Add(page);
            RefreshSection();
        }));
        if (!open) return;
        var body = new StackPanel { Opacity = 0.8 };
        foreach (string key in keys) MissingRow(body,key);
        card.Children.Add(Separator());
        card.Children.Add(body);
    }
    Button LinkBtn(string caption,Action act) {
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        var words = new TextBlock { Text = caption, VerticalAlignment = VerticalAlignment.Center }; Kit.SetCenterText(words,true);
        row.Children.Add(words);
        var chevron = Glyph(Icons.Of("chevron-right"),13,P("AccentLine")); chevron.Margin = new Thickness(2,0,0,0); chevron.VerticalAlignment = VerticalAlignment.Center;
        row.Children.Add(chevron);
        var link = new Button { Style = S("Ghost"), Content = row, Foreground = P("AccentLine"), FontSize = 12.5, MinHeight = 22, Padding = new Thickness(0),
            HorizontalAlignment = HorizontalAlignment.Left };
        link.Click += delegate { Guard(act); };
        AutomationProperties.SetName(link,caption);
        return link;
    }

    static readonly string[] ImageEssentials = {"resolution","frame_rate","texture_detail"};
    internal static readonly string[] WorldKeys = {"draw_distance","crowd_density","traffic_density"};
    internal static readonly string[] SliderKeys = {"render_scale","upscaler_sharpening","draw_distance","crowd_density","traffic_density","gamma",
        "motion_blur_limit","motion_blur_scale","lod_scale","grass_lod","tex_lod_scale_global","tex_lod_scale_mat_high","tex_lod_scale_mat_med",
        "tex_lod_scale_mat_low","tex_lod_scale_buildings","tex_lod_scale_objects","tex_lod_scale_hd","tex_lod_scale_orphan_hd","tex_lod_scale_lod",
        "tex_lod_scale_slod1","tex_lod_scale_slod2","tex_lod_scale_slod3","tex_lod_scale_slod4","small_cull_threshold","sharpen_intensity",
        "vehicle_lod_bias","manual_mip_bias"};
    internal static string SliderDefault(string key) { return WorldKeys.Contains(key) ? "100%" : key == "render_scale" ? "75%" : key == "upscaler_sharpening" ? "off" : null; }
    void MenuImagePage(Panel card,Panel adv,GraphicsSettings g,bool edit) {
        var screen = GameMonitor(g);
        string shape = OutputShapes.ShapeOf(g);
        bool mainShape = ShapeOnMain(screen,shape);
        DisplayModeRow(card,g,edit);
        foreach (var s in GameMenu.Settings.Where(x => x.Page == 0 && ImageEssentials.Contains(x.Key))) {
            if (s.Key == "resolution") {
                ResolutionRow(card,s,g,edit,screen,shape,mainShape);
                if (mainShape) OutputShapeRows(card,g,edit,screen,shape);
            } else if (s.Key == "frame_rate") {
                bool displayed = CapFrames.Effective(g);
                string rateName = GameMenu.RateLabel(locale.Code,false,displayed);
                searchKeyNext = s.Key; Opt(card,rateName,When("frame_rate_cap"),GameMenu.RateLabel(locale.Code,true,displayed),Segmented(rateName,
                    GraphicsSettings.MenuFrameRates.Select(r => r == null ? M("menu.hint.default") : r == "0" ? GameMenu.Choice("unlocked",locale.Code) : r).ToArray(),
                    Math.Max(0,Array.IndexOf(GraphicsSettings.MenuFrameRates,g.MenuFrameRate)),
                    i => { g.MenuFrameRate = GraphicsSettings.MenuFrameRates[i]; SaveGraphics(g); },edit && MenuLock(s) == null,
                    RowMarks(s.Key,GraphicsSettings.MenuFrameRates.Select(r => ConsoleValues.FrameRateChoice(r)))),
                    MenuLock(s) == null ? RateSeriesNote(g,displayed) : null,null,"frameRate");
                CapFramesRow(card,g,edit);
            } else {
                searchKeyNext = s.Key; Opt(card,GameMenu.Label(s,locale.Code,false),When("texture_detail"),LineOf(s),Segmented(GameMenu.Label(s,locale.Code,false),s.Choices.Select(c => GameMenu.Choice(c,locale.Code)).ToArray(),
                    g.TextureDetail,i => { g.TextureDetail = GraphicsSettings.TextureDetails[i]; SaveGraphics(g); },edit && MenuLock(s) == null),
                    Below(LockNote(MenuLock(s)),ReasonNote(ConfigReasons.Rebar(hardware,"textureDetail"))),null,"textureDetail");
            }
        }
        TextureBudgetRow(card,g,edit);
        AnisotropyRow(card,g,edit);
        int console = Math.Max(0,Array.IndexOf(GameMenu.Consoles,g.ConsoleRequest));
        string session = current != null ? SessionConsoleOf(current) : null;
        TextBlock running = null;
        if (ConsolesDiffer(session,NextConsole(g))) { running = Text(T("consoleThisSession",ConsoleName(session)),12.5,P("Muted")); running.Margin = new Thickness(0,4,0,0); }
        string defaultConsole = M("menu.hint.default");
        if (AdapterSettings.Enabled && console == 0 && current != null) defaultConsole += " · " + ConsoleName(NextConsole(g));
        Opt(card,M("panel.console"),When("console_request"),M("panel.help.console"),Segmented(M("panel.console"),new[]{defaultConsole,"Series X","Series S"},console,
            i => { g.ConsoleRequest = GameMenu.Consoles[i]; SaveGraphics(g); },edit),running,null,"console");
        Kicker(card,M("menu.world_kicker"));
        foreach (var s in GameMenu.Settings.Where(x => x.Page == 0 && WorldKeys.Contains(x.Key))) SliderRow(card,s,g,edit);
        ScreenEffectRows(card,g,edit);
        Kicker(adv,M("menu.group.display"));
        DisplayRows(adv,g,edit,screen);
        if (!mainShape && screen != null) OutputShapeRows(adv,g,edit,screen,shape);
        if (screen != null) {
            bool wideUi = OutputShapes.WideUiApplies(shape,screen.Width,screen.Height);
            string wideNow = OutputShapes.WideUiOf(g);
            var uiPicker = Segmented(GameMenu.Tr(locale.Code,"menu.wide_ui"),
                OutputShapes.WideUis.Select(x => GameMenu.Tr(locale.Code,"menu.wide_ui." + x)).ToArray(),Math.Max(0,Array.IndexOf(OutputShapes.WideUis,wideNow)),
                i => { OutputShapes.SetWideUi(g,OutputShapes.WideUis[i]); SaveGraphics(g); },edit && wideUi);
            Opt(adv,GameMenu.Tr(locale.Code,"menu.wide_ui"),When("display.wide_ui"),
                GameMenu.Tr(locale.Code,wideUi ? "menu.wide_ui.help" : "menu.wide_ui.locked"),uiPicker);
        }
        Kicker(adv,M("menu.group.quality"));
        foreach (var s in GameMenu.Settings.Where(x => x.Page == 0 && !ImageEssentials.Contains(x.Key) && !WorldKeys.Contains(x.Key))) TitleRow(adv,s,g,edit);
        Kicker(adv,M("menu.group.memory"));
        VideoLimitRow(adv,g,edit);
        string[] shares = GraphicsSettings.AliasShares;
        int share = Math.Max(0,Array.IndexOf(shares,g.AliasShare));
        string shareForced = String.IsNullOrEmpty(Environment.GetEnvironmentVariable("KELVAROQ_ALIAS_SHARE")) ? null : GameMenu.Format(M("menu.status.forced"),"KELVAROQ_ALIAS_SHARE");
        var shareBelow = new StackPanel();
        var shareLock = LockNote(shareForced);
        if (shareLock != null) shareBelow.Children.Add(shareLock);
        if (AliasShareWarned(hardware == null ? null : hardware.Preferred,shares[share])) {
            var warn = Text(T("aliasShareWarn",M("panel.alias_shares.1"),M("panel.alias_shares.0")),12.5,P("Amber")); warn.Margin = new Thickness(0,6,0,0);
            shareBelow.Children.Add(warn);
        }
        Opt(adv,M("panel.alias_share"),When("alias_share"),M("panel.help.alias_share"),Segmented(M("panel.alias_share"),
            Enumerable.Range(0,3).Select(i => M("panel.alias_shares." + i)).ToArray(),share,
            i => { g.AliasShare = shares[i]; SaveGraphics(g); },edit && shareForced == null),shareBelow.Children.Count > 0 ? shareBelow : null);
    }
    internal const long AliasShareEnoughGiB = 10;
    internal static bool AliasShareWarned(Gpu gpu,string chosen) {
        return gpu != null && gpu.vram > 0 && Hardware.GiB(gpu.vram) >= AliasShareEnoughGiB && chosen == "on";
    }
    void ResolutionRow(Panel card,MenuSetting s,GraphicsSettings g,bool edit,Display screen,string shapeNow,bool mainShape) {
        string consoleNow = NextConsole(g);
        int mw = screen != null ? screen.Width : 0, mh = screen != null ? screen.Height : 0;
        var plan = OutputShapes.Plan(g,consoleNow,mw,mh);
        var shapedOutput = plan.Stage;
        bool shaped = shapedOutput != null;
        string label = GameMenu.Label(s,locale.Code,false);
        var offered = GraphicsSettings.Resolutions;
        bool wideLines = shaped && OutputShapes.WideLinesWanted();
        var sizes = new ComboBox { MinWidth = 220, IsEnabled = edit && MenuLock(s) == null && (!shaped || wideLines) };
        var unchosen = shapedOutput ?? OutputShapes.ScreenFit(consoleNow,mw,mh);
        bool showShapeSize = mainShape && shaped && !wideLines;
        string defaultSize = showShapeSize ? SizeText(shapedOutput) : M("menu.hint.default") + " · " + unchosen[0] + " × " + unchosen[1];
        var lineChoices = OutputShapes.LineChoices(mh);
        if (wideLines && OutputShapes.ChosenSize)
            lineChoices = new int?[]{null,2160}.Concat(lineChoices.Skip(1)).ToArray();
        if (wideLines) {
            foreach (int? lines in lineChoices) {
                if (!lines.HasValue && OutputShapes.ChosenSize) {
                    sizes.Items.Add(new ComboBoxItem { Content = M("menu.hint.default") });
                    continue;
                }
                var wide = OutputShapes.WideAt(shapedOutput,lines ?? 0);
                string text = wide[0] + " × " + wide[1];
                if (wide[0] == mw && wide[1] == mh) text = T("nativeSize",text);
                sizes.Items.Add(new ComboBoxItem { Content = lines == null ? M("menu.hint.default") + " · " + text : text });
            }
        }
        foreach (string size in wideLines ? new string[0] : offered) {
            string name = OutputShapes.SizeName(size), untested = OutputShapes.Untested(consoleNow,size);
            string words = size == null ? defaultSize : size.Replace("x"," × ") + (name != null ? " · " + name : "")
                + (untested == null ? "" : " · " + GameMenu.Format(M("resolution.untested"),ConsoleName(untested)));
            sizes.Items.Add(new ComboBoxItem { Content = size == null ? words : WithMark(words,ConsoleValues.Mark(consoleValues,s.Key,size)),
                IsEnabled = untested == null });
        }
        int selected = wideLines ? Array.IndexOf(lineChoices,OutputShapes.LinesOf(g)) : Array.IndexOf(offered,g.Resolution);
        if (plan.Selected) {
            selected = wideLines
                ? Array.FindIndex(lineChoices,n => n.HasValue && OutputShapes.WideAt(shapedOutput,n.Value).SequenceEqual(plan.Size))
                : Array.IndexOf(offered,plan.Size[0] + "x" + plan.Size[1]);
            if (selected < 0) selected = sizes.Items.Add(new ComboBoxItem { Content = SizeText(plan.Size) });
        }
        sizes.SelectedIndex = showShapeSize && !plan.Selected ? 0 : Math.Max(0,selected);
        AutomationProperties.SetName(sizes,label);
        sizes.SelectionChanged += delegate {
            int i = sizes.SelectedIndex;
            if (i < 0 || i >= (wideLines ? lineChoices.Length : offered.Length)) return;
            Guard(delegate {
                OutputShapes.ChooseResolution(g,wideLines ? null : offered[i],shapedOutput,wideLines ? lineChoices[i] : null);
                SaveGraphics(g); RefreshSection();
            });
        };
        var output = plan.Scene;
        var render = OutputShapes.RenderOf(output,g,consoleNow);
        int[] stage = plan.InterfaceStage(g);
        var status = Text(GameMenu.Format(M("menu.shape.status"),T("renderAt",SizeText(render),OutputShapes.Percent(render,output)),
            OutputShapes.UiPoolMiB(output,consoleNow == "series-s",shaped,stage).ToString(CultureInfo.InvariantCulture)),12.5,P("Faint"),500);
        status.Margin = new Thickness(0,0,12,0); status.TextWrapping = TextWrapping.NoWrap;
        var adjust = LinkBtn(T("renderAdjust"),delegate { gamePage = 1; RefreshSection(); });
        var held = LockNote(MenuLock(s) ?? (shaped && !wideLines ? GameMenu.Format(M("resolution.screen"),M("menu.shape." + shapeNow.Replace(":","_"))) : null));
        var below = new StackPanel();
        if (held != null) below.Children.Add(held);
        var renderLine = new WrapPanel { Margin = new Thickness(0,4,0,0) };
        renderLine.Children.Add(status); renderLine.Children.Add(adjust);
        below.Children.Add(renderLine);
        if (OutputShapes.ScreenHelp(consoleNow,shapeNow,mw,mh,plan)) {
            var help = Text(T("screenShapeHelp",mw + " × " + mh),12.5,P("Muted")); help.Margin = new Thickness(0,4,0,0); below.Children.Add(help);
        }
        searchKeyNext = s.Key; Opt(card,label,"next",LineOf(s),sizes,below,null,"resolution");
    }

    static string SizeText(int[] s) { string nb = ((char)0xA0).ToString(); return s[0] + nb + "×" + nb + s[1]; }
    internal static int[] ScreenOffer(GraphicsSettings g,string console,int screenWidth,int screenHeight) {
        return g == null || g.Resolution != null ? null : FitOffer(g,console,screenWidth,screenHeight);
    }
    internal static int[] FitOffer(GraphicsSettings g,string console,int screenWidth,int screenHeight) {
        if (g == null || g.ReadOnly || screenWidth <= 0 || screenHeight <= 0) return null;
        if (OutputShapes.Plan(g,console,screenWidth,screenHeight).Selected) return null;
        if (OutputShapes.ShapeOutput(OutputShapes.ShapeOf(g),screenWidth,screenHeight) != null) return null;
        if (OutputShapes.Parse(g.Resolution) == null) return null;
        var output = OutputShapes.OutputOf(g,console,screenWidth,screenHeight);
        if (output[0] <= screenWidth && output[1] <= screenHeight) return null;
        var fit = new Tuning { Console = console };
        fit.FitOutput(screenWidth,screenHeight);
        var size = OutputShapes.Parse(fit.Resolution);
        return size == null || (size[0] == output[0] && size[1] == output[1]) ? null : size;
    }
    bool OutputGate(GameEntry g,bool playNow,BenchRun run) {
        if (demo || run != null || g.outputOffered || CliRun != null) return false;
        GraphicsSettings graphics;
        string titleHome = TitleHome(g);
        try { graphics = GraphicsSettings.Load(titleHome); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; return false; }
        var screen = GameMonitor(graphics);
        string console = graphics.ConsoleRequest ?? g.console ?? prefs.console;
        var offer = screen == null ? null : ScreenOffer(graphics,console,screen.Width,screen.Height);
        if (offer == null) return false;
        var output = OutputShapes.OutputOf(graphics,console,screen.Width,screen.Height);
        string body = T("outputOfferBody",g.Title,SizeText(output),SizeText(new[]{screen.Width,screen.Height}),SizeText(offer),
            SizeText(OutputShapes.RenderOf(output,graphics)),SizeText(OutputShapes.RenderOf(offer,graphics)));
        Action asked = delegate { g.outputOffered = true; Persist(); };
        Ask(T("outputOfferTitle"),body,T("outputOfferYes",SizeText(offer)),delegate {
            asked();
            Guard(delegate {
                var now = GraphicsSettings.Load(titleHome);
                now.Resolution = offer[0].ToString(CultureInfo.InvariantCulture) + "x" + offer[1].ToString(CultureInfo.InvariantCulture);
                now.Save(titleHome,"launcher"); SharedWritten();
                LogImage("the screen's size taken at Play",now);
            });
            Launch(g,playNow,run);
        },false,delegate {
            asked();
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Game settings: the screen's size offered at Play, the title's own kept");
            Launch(g,playNow,run);
        },T("outputOfferKeep",SizeText(output)));
        return true;
    }
    OutputShapes.OutputPlan OutputPlanNow(GraphicsSettings g) {
        var screen = GameMonitor(g);
        return OutputShapes.Plan(g,NextConsole(g),screen != null ? screen.Width : 0,screen != null ? screen.Height : 0);
    }
    int[] OutputNow(GraphicsSettings g) { return OutputPlanNow(g).Scene; }
    void ScaleRow(Panel card,GraphicsSettings g,bool edit,int[] output) {
        var s = Setting("scaling_mode");
        string reason = MenuLock(s), name = GameMenu.Label(s,locale.Code,false);
        string initial = OutputShapes.TitleScaleFor(NextConsole(g));
        string[] labels = new[]{M("menu.hint.default") + " · " + initial + " · " + SizeText(OutputShapes.Scaled(output,initial))}
            .Concat(s.Choices.Select(c => c + " · " + SizeText(OutputShapes.Scaled(output,c)))).ToArray();
        int index = Array.IndexOf(s.Choices,g.TitleChoice(s.Key,s.Choices)) + 1;
        Action<int> pick = i => { g.SetTitleChoice(s.Key,i == 0 ? null : s.Choices[i - 1]); SaveGraphics(g); RefreshSection(); };
        searchKeyNext = s.Key;
        Opt(card,name,WhenOf(s),LineOf(s),Choices(name,labels,index,pick,edit && reason == null,RowMarks(s.Key,new string[]{null}.Concat(s.Choices))),LockNote(reason));
    }
    internal string TitleAaWords(GraphicsSettings g) {
        bool byDefault = AdapterSettings.Enabled
            ? AdapterSettings.Rtx(SettingsGpu,EngineCapabilities()) && (demo || Engine.HasDlss(Engine.Folder))
            : demo || (NvidiaCard() && Engine.HasDlss(Engine.Folder));
        if (!OutputShapes.TitleAa(g,NextConsole(g),byDefault)) return null;
        bool dlss = g.Upscaler == "dlss" || ((g.Upscaler == GraphicsSettings.Auto || g.Upscaler == null) && (!AdapterSettings.Enabled || byDefault));
        return dlss ? GameMenu.Format(M("upscaler.status.title_aa"),M(GraphicsSettings.FullSizeKey("dlss"))) : M("upscaler.status.title_aa_native");
    }
    internal string TaaReason(GraphicsSettings g) { return !g.TaaHeld ? null : TitleAaWords(g) ?? M("menu.taa.required"); }
    string DlaaHeld(int[] output) {
        int[] most = GraphicsSettings.RenderSize(output[0],output[1],100);
        return GameMenu.Format(M("upscaler.dlaa_held"),most[0] + " × " + most[1]);
    }

    int[] OutputOf(GraphicsSettings g) {
        if (OutputShapes.ChosenSize) return OutputNow(g);
        var screen = GameMonitor(g);
        return OutputShapes.Parse(g.Resolution) ?? OutputShapes.ScreenFit(NextConsole(g),screen != null ? screen.Width : 0,screen != null ? screen.Height : 0);
    }

    void SharpenRow(Panel card,GraphicsSettings g,bool edit,bool dlss) {
        var s = Setting("upscaler_sharpening");
        string name = GameMenu.Label(s,locale.Code,false);
        double strength = Math.Max(0,Math.Min(1,g.Sharpen));
        int step = Enumerable.Range(0,GraphicsSettings.Sharpens.Length).OrderBy(i => Math.Abs(GraphicsSettings.Sharpens[i] - strength)).First();
        Func<int,string> said = i => GraphicsSettings.SharpenWords(GraphicsSettings.Sharpens[i]);
        var value = Text(said(step),13.5,P("Ink"),600); value.Width = 90; value.TextAlignment = TextAlignment.Right;
        var slider = new Slider { Minimum = 0, Maximum = GraphicsSettings.Sharpens.Length - 1, SmallChange = 1, LargeChange = 2, IsSnapToTickEnabled = true,
            TickFrequency = 1, Value = step, Width = 260, VerticalAlignment = VerticalAlignment.Center, Style = VolumeStyle(), IsEnabled = edit && MenuLock(s) == null };
        AutomationProperties.SetName(slider,name);
        var pending = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(400) };
        pending.Tick += delegate {
            if (slider.IsMouseCaptureWithin) return;
            pending.Stop();
            int i = (int)Math.Round(slider.Value);
            if (i != step) Guard(delegate { g.Sharpen = GraphicsSettings.Sharpens[i]; SaveGraphics(g); });
        };
        slider.ValueChanged += delegate { value.Text = said((int)Math.Round(slider.Value)); pending.Stop(); pending.Start(); };
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        row.Children.Add(slider); row.Children.Add(value);
        searchKeyNext = s.Key;
        Opt(card,name,When("sharpen"),LineOf(s),row,LockNote(MenuLock(s)));
        if (dlss) DlssSharpenerRow(card,g,edit);
        RayRegenerationRow(card,g,edit);
    }
    Action RenderScaleRow(Panel card,GraphicsSettings g,bool edit,Action<int> preview) {
        var s = Setting("render_scale");
        string name = GameMenu.Label(s,locale.Code,false);
        int[] output = OutputOf(g);
        int width = output[0], height = output[1];
        int top = Math.Max(GraphicsSettings.RenderScaleLeast,GraphicsSettings.RenderScaleMost(width,height));
        int percent = Math.Max(GraphicsSettings.RenderScaleLeast,Math.Min(top,g.RenderScale ?? GraphicsSettings.RenderScaleDefault));
        Func<int,string> said = p => GraphicsSettings.PartWords(p,GraphicsSettings.RenderSize(width,height,p),output);
        int requested = UpscalerModes.Selected(g) == UpscalerModes.Ultra ? UpscalerModes.Percent : percent;
        var value = Text(said(requested),13.5,P("Ink"),600); value.MinWidth = 230; value.TextAlignment = TextAlignment.Right;
        value.TextWrapping = TextWrapping.NoWrap;
        var slider = new Slider { Minimum = GraphicsSettings.RenderScaleLeast, Maximum = top, SmallChange = 1, LargeChange = 5,
            IsSnapToTickEnabled = true, TickFrequency = 1, Value = percent, Width = 260, VerticalAlignment = VerticalAlignment.Center,
            Style = VolumeStyle(), IsEnabled = edit && MenuLock(s) == null };
        AutomationProperties.SetName(slider,name);
        var pending = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(400) };
        pending.Tick += delegate {
            if (slider.IsMouseCaptureWithin) return;
            pending.Stop();
            int v = (int)Math.Round(slider.Value);
            if (v != percent || !g.RenderScale.HasValue) Guard(delegate { g.RenderScale = v; SaveGraphics(g); });
        };
        slider.ValueChanged += delegate {
            int v = (int)Math.Round(slider.Value);
            value.Text = said(v);
            preview(v);
            pending.Stop(); pending.Start();
        };
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        row.Children.Add(slider); row.Children.Add(value);
        UIElement below = LockNote(MenuLock(s));
        if (below == null && top < 100) {
            var held = Text(GameMenu.Format(M("upscaler.scale_held"),top + " %"),12.5,P("Muted"));
            held.Margin = new Thickness(0,6,0,0); below = held;
        }
        Opt(card,name,When("render_scale"),LineOf(s),row,below);
        return pending.Stop;
    }

    static readonly string[] RtEssentials = {"reflection_quality","rt_directional_shadows","rt_local_shadows"};
    void MenuRayTracingPage(Panel card,Panel adv,GraphicsSettings g,bool edit) {
        RayTracingRow(card,g,edit);
        foreach (var s in GameMenu.Settings.Where(x => x.Page == 2)) TitleRow(RtEssentials.Contains(s.Key) ? card : adv,s,g,edit);
    }
    static readonly string[] QualityEssentials = {"taa","motion_blur","gamma"};
    internal static readonly string[][] QualityGroups = {
        new[]{"menu.group.blur","motion_blur_limit","motion_blur_scale","sync_interval"},
        new[]{"menu.dlc","dlc"},
        new[]{"menu.group.lighting","lighting_quality","global_illumination_quality","directional_screen_space_shadow_quality","shadow_alpha_shadow_quality",
            "shadow_alpha_tinted_shadows","shadow_grass_shadows","shadow_long_shadows","shadow_particle_shadows","shadow_soft_shadows","world_height_shadow_quality",
            "volumetrics_lighting_quality","volumetrics_raymarch_resolution_unclamped","alpha_transmission","subsurface_scatter_quality"},
        new[]{"menu.group.water","water_quality","water_lighting_quality","water_simulation_quality","water_surface_wave_sim_quality","water_tessellation_quality",
            "water_reflection_ssr","water_reflection_res_x","water_reflection_res_y"},
        new[]{"menu.group.textures","texture_quality","texture_streaming_quality","max_tex_upgrades_per_frame","decoration_resolution_shift","ped_max_texture_quality",
            "ped_prop_max_texture_quality","vehicle_max_texture_quality","weapon_max_texture_quality","tex_lod_scale_global","tex_lod_scale_mat_high","tex_lod_scale_mat_med",
            "tex_lod_scale_mat_low","tex_lod_scale_buildings","tex_lod_scale_objects","tex_lod_scale_hd","tex_lod_scale_orphan_hd","tex_lod_scale_lod","tex_lod_scale_slod1",
            "tex_lod_scale_slod2","tex_lod_scale_slod3","tex_lod_scale_slod4"},
        new[]{"menu.group.detail","lod_scale","grass_lod","small_cull_threshold","imposter_quality","tree_quality","tree_tessellation_enabled","tessellation",
            "vehicle_lod_bias","vehicle_hd_count","damage_models_enabled"},
        new[]{"menu.group.effects","particle_quality","mirror_quality","decal_quality","deepsurface_quality","fur_display_quality","hair_simulation_quality",
            "hair_gpu_memory_budget","pom_quality","lens_flares_screen_res_div_exponent","timecycle_quality","map_msaa","ssro_sample_count"},
        new[]{"menu.group.engine","async_compute_enabled","transfer_queues_enabled","vrs_enabled","desired_fps","graphics_quality_preset","sharpen_intensity"},
    };
    void MenuQualityPage(Panel card,Panel adv,GraphicsSettings g,bool edit) {
        var page = GameMenu.Settings.Where(x => x.Page == 3 && x.Key != "scaling_mode").ToList();
        foreach (var s in page.Where(x => QualityEssentials.Contains(x.Key))) TitleRow(card,s,g,edit);
        var addons = DlcRows(card);
        PerformanceRows(card,g,edit);
        var grouped = new HashSet<string>(QualityGroups.SelectMany(x => x.Skip(1)));
        for (int i = 0; i < QualityGroups.Length; i++) {
            var group = QualityGroups[i];
            if (group[1] == "dlc") {
                if (addons.Count == 0) continue;
                Kicker(adv,M(group[0]));
                foreach (var row in addons) row(adv);
                continue;
            }
            Kicker(adv,M(group[0]));
            var keys = new HashSet<string>(group.Skip(1));
            bool last = i == QualityGroups.Length - 1;
            foreach (var s in page.Where(x => keys.Contains(x.Key) || (last && !grouped.Contains(x.Key) && !QualityEssentials.Contains(x.Key)))) TitleRow(adv,s,g,edit);
        }
    }

    internal static readonly string[] DlcAddons = {"specialedition","preorderpack"};
    internal static List<string> DlcDisabled(string said) {
        var off = new List<string>();
        if (said == null) return off;
        foreach (string raw in said.Trim().TrimStart('[').TrimEnd(']').Split(',')) {
            string word = raw.Trim().Trim('"','\'').Trim();
            string known = DlcAddons.FirstOrDefault(a => String.Equals(a,word,StringComparison.OrdinalIgnoreCase));
            if (known != null && !off.Contains(known)) off.Add(known);
        }
        return off;
    }
    internal static string DlcList(IEnumerable<string> off) {
        var set = new HashSet<string>(off);
        return "[" + String.Join(", ",DlcAddons.Where(set.Contains).Select(a => "\"" + a + "\"")) + "]";
    }
    List<Action<Panel>> DlcRows(Panel card) {
        var rows = new List<Action<Panel>>();
        string text = OverlayText();
        bool all = GameMenu.Truthy(GameMenu.SectionField(text,"dlc","enabled"),true);
        var off = DlcDisabled(GameMenu.SectionField(text,"dlc","disabled"));
        string env = (Environment.GetEnvironmentVariable("KELVAROQ_DLC") ?? "").Trim().ToLowerInvariant();
        bool imposed = env == "0" || env == "off" || env == "1" || env == "on";
        string forced = imposed ? GameMenu.Format(M("menu.status.forced"),"KELVAROQ_DLC") : null;
        if (imposed) all = env == "1" || env == "on";
        string[] found = demo || current != null ? DlcAddons : new string[0];
        if (found.Length == 0) { Opt(card,M("menu.dlc"),null,M("menu.dlc.none")); return rows; }
        Opt(card,M("menu.dlc.all"),"next",M("menu.dlc.help"),Switch(M("menu.dlc.all"),all,forced == null,
            v => { SetOverlayField("dlc","enabled",v ? "true" : "false"); RefreshSection(); }),LockNote(forced));
        foreach (string addon in found) {
            string word = addon;
            rows.Add(adv => Opt(adv,M("menu.dlc." + word),"next",null,Switch(M("menu.dlc." + word),all && !off.Contains(word),all && forced == null, v => {
                var now = DlcDisabled(GameMenu.SectionField(OverlayText(),"dlc","disabled"));
                now.Remove(word);
                if (!v) now.Add(word);
                SetOverlayField("dlc","disabled",DlcList(now));
            })));
        }
        return rows;
    }

    bool demoSimpleTopCenter;

    void MenuPanelPage(Panel card,Panel adv) {
        Opt(card,M("ui.show_perf"),null,M("ui.perf"),null,LockNote(T("perfInGame",CycleKeyName(CycleKeyNow()))));
        string view = demo ? demoView : OverlayKey.Field(SettingsHome,"view") ?? "simple";
        bool advanced = String.Equals(view,"advanced",StringComparison.OrdinalIgnoreCase);
        bool enabled = OverlayKey.SimpleCloseEnabled;
        bool close = enabled && (demo ? demoSimpleClose : OverlayKey.SimpleClose(SettingsHome));
        bool direct = close && !advanced;
        Opt(card,M("panel.adv.view"),"live",M(direct ? "panel.help.direct_cycle" : "panel.adv.help_view"),
            Segmented(M("panel.adv.view"),new[]{M("panel.adv.views.0"),M("panel.adv.views.1")},advanced ? 1 : 0,i => {
                SetPanelField("view",i == 1 ? "\"advanced\"" : "\"simple\"",() => demoView = i == 1 ? "advanced" : "simple");
                if (close) RefreshSection();
            }));
        if (enabled) {
            string label = M("panel.simple_close");
            Opt(card,label,"live",M("panel.help.simple_close"),Switch(label,close,true,on => {
                SetPanelField("simple_close",on ? "true" : "false",() => demoSimpleClose = on);
                RefreshSection();
            }));
        }
        string corner = demo ? demoCorner : OverlayKey.Field(SettingsHome,"corner") ?? "top-left";
        Opt(card,M("panel.position"),"live",M("panel.help.corner"),Segmented(M("panel.position"),
            Enumerable.Range(0,4).Select(i => M("panel.corners." + i)).ToArray(),Math.Max(0,Array.IndexOf(GameMenu.Corners,corner)),
            i => SetPanelField("corner","\"" + GameMenu.Corners[i] + "\"",() => demoCorner = GameMenu.Corners[i])));
        if (GameMenu.BandEnabled) {
            string label = M("panel.simple_top_center");
            bool band = demo ? demoSimpleTopCenter : GameMenu.SimpleTopCenter(SettingsHome);
            Opt(card,label,"live",M("panel.help.simple_top_center"),Switch(label,band,true,
                on => SetPanelField("simple_top_center",on ? "true" : "false",() => demoSimpleTopCenter = on)));
        }
        OverlayKeyRow(card,M("panel.cycle_key"),M(direct ? "panel.help.direct_cycle" : "panel.help.cycle_key"),"live","cycle_key");
        int scale = demo ? demoScale : GameMenu.ScaleOf(OverlayKey.Field(SettingsHome,"scale"));
        Opt(card,M("panel.scale"),"live",M("panel.help.scale"),Segmented(M("panel.scale"),
            GameMenu.Scales.Select(s => (s / 100.0).ToString("0.##",locale.Culture) + "\u00D7").ToArray(),Math.Max(0,Array.IndexOf(GameMenu.Scales,scale)),
            i => SetPanelField("scale",GameMenu.Scales[i].ToString(CultureInfo.InvariantCulture),() => demoScale = GameMenu.Scales[i])));
        PrepOverlayRow(card);
        string benchSize = demo ? demoBenchSize : (OverlayKey.Field(SettingsHome,"bench_size") ?? "compact").Trim().Trim('"').ToLowerInvariant();
        Opt(card,M("panel.bench_size"),"live",M("panel.help.bench_size"),Segmented(M("panel.bench_size"),new[]{M("panel.bench_sizes.0"),M("panel.bench_sizes.1")},
            benchSize == "full" ? 1 : 0,i => SetPanelField("bench_size","\"" + GameMenu.BenchSizes[i] + "\"",() => demoBenchSize = GameMenu.BenchSizes[i])));
        string benchAt = demo ? demoBenchAt : (OverlayKey.Field(SettingsHome,"bench_position") ?? "top-left").Trim().Trim('"').ToLowerInvariant();
        Opt(card,M("panel.bench_position"),"live",null,Segmented(M("panel.bench_position"),
            Enumerable.Range(0,4).Select(i => M("panel.corners." + i)).Concat(new[]{M("panel.centers.0"),M("panel.centers.1")}).ToArray(),
            Math.Max(0,Array.IndexOf(GameMenu.BenchPositions,benchAt)),
            i => SetPanelField("bench_position","\"" + GameMenu.BenchPositions[i] + "\"",() => demoBenchAt = GameMenu.BenchPositions[i])));
        PanelBackgroundRows(adv);
        OverlayKeyRow(adv,M("panel.key"),M("panel.help.key"),"live");
        string badge = (demo ? "true" : OverlayKey.Field(SettingsHome,"shader_badge") ?? "true").Trim().Trim('"').ToLowerInvariant();
        bool badgeOn = !(badge == "false" || badge == "off" || badge == "0" || badge == "no");
        Opt(adv,M("panel.shader_badge"),"live",M("panel.help.shader_badge"),Switch(M("panel.shader_badge"),badgeOn,true,
            on => Guard(delegate { SetPanelField("shader_badge",on ? "true" : "false",() => {}); })));
        Kicker(adv,M("menu.group.sections"));
        string hidden = demo ? demoHidden : OverlayKey.Field(SettingsHome,"hidden") ?? "";
        var off = new HashSet<string>(hidden.Split(',').Select(x => x.Trim().ToLowerInvariant()).Where(x => x.Length > 0));
        for (int i = 0; i < GameMenu.Sections.Length; i++) {
            string name = GameMenu.Sections[i];
            Opt(adv,M("panel.sections." + i),"live",M("panel.help.sections"),Switch(M("panel.sections." + i),!off.Contains(name),true,on => {
                if (on) off.Remove(name); else off.Add(name);
                string list = String.Join(",",GameMenu.Sections.Where(x => off.Contains(x)));
                SetPanelField("hidden","\"" + list + "\"",() => demoHidden = list);
            }));
        }
    }
    bool demoSimpleClose;
    string demoHidden = "";

    int bindAction = -1, bindSlot;
    int[][] demoKeys;
    int[][] PadKeys() {
        if (demo) return demoKeys ?? (demoKeys = GameMenu.DefaultKeys());
        string text = null;
        try { text = File.ReadAllText(OverlayKey.PathIn(SettingsHome)); }
        catch (Exception e) { if (!(e is FileNotFoundException || e is DirectoryNotFoundException || Diagnostics.Unavailable(e))) throw; }
        return GameMenu.ReadKeys(text);
    }
    void SavePadKeys(int[][] keys) {
        if (demo) { demoKeys = keys; return; }
        try { OverlayKey.Change(SettingsHome,before => GameMenu.WithKeys(before,keys)); } finally { KeyWritten(); }
    }
    void SaveLayout(int layout) {
        if (demo) {
            demoKeys = layout == 1 ? GameMenu.DefaultKeys() : GameMenu.ClassicKeys();
            if (layout == 1) demoMouse = GameMenu.WithSectionField(demoMouse,"mouse","enabled","true");
            return;
        }
        try { OverlayKey.Change(SettingsHome,before => GameMenu.WithLayout(before,layout)); } finally { KeyWritten(); }
    }
    void MenuControlsPage(Panel card,Panel adv) {
        string v = Environment.GetEnvironmentVariable("KELVAROQ_KEY_BINDINGS");
        string fixedReason = v == "0" || String.Equals(v,"off",StringComparison.OrdinalIgnoreCase) ? GameMenu.Format(M("menu.status.forced"),"KELVAROQ_KEY_BINDINGS") : null;
        var keys = PadKeys();
        int layout = GameMenu.LayoutOf(keys);
        var layouts = new[]{M("menu.keys.layout.classic"),M("menu.keys.layout.action")};
        if (layout < 0) layouts = layouts.Concat(new[]{M("menu.keys.layout.custom")}).ToArray();
        var picker = Segmented(M("menu.keys.layout"),layouts,layout < 0 ? 2 : layout,i => {
            if (i > 1) return;
            bindAction = -1; bindNote = null;
            SaveLayout(i); RefreshSection();
        },fixedReason == null);
        Opt(card,M("menu.keys.layout"),"live",M("menu.keys.layout.help"),picker,LockNote(fixedReason));
        KeyboardMouseRow(card);
        MouseRows(card,adv);
        PadMenuRow(card);
        if (EnginePrompts) PromptsRow(card);
        string group = null;
        keys = KeyContextRow(adv,fixedReason,keys);
        for (int a = 0; a < GameMenu.Actions.Length; a++) {
            int action = a;
            if (GameMenu.GroupOf(a) != group) {
                group = GameMenu.GroupOf(a);
                Kicker(adv,M("menu.group." + group));
            }
            var slots = new StackPanel { Orientation = Orientation.Horizontal };
            for (int s = 0; s < 2; s++) {
                int slot = s;
                bool waiting = bindAction == a && bindSlot == s;
                var b = Btn(waiting ? T("pressKey") : GameMenu.KeyLabel(keys[a][s]),delegate { bindAction = action; bindSlot = slot; RefreshSection(); },waiting ? "Primary" : "Button");
                b.MinWidth = 112; b.Margin = new Thickness(8,0,0,0); b.IsEnabled = fixedReason == null;
                AutomationProperties.SetName(b,M("bind." + GameMenu.Actions[a]) + ", " + (s + 1) + ", " + GameMenu.KeyLabel(keys[a][s]));
                slots.Children.Add(b);
            }
            TextBlock note = null;
            if (bindAction == a) { note = Text(bindNote ?? T("bindKeyHint"),12.5,bindNote != null ? P("Danger") : P("Muted")); note.Margin = new Thickness(0,6,0,0); }
            Opt(adv,M("bind." + GameMenu.Actions[a]),"live",null,slots,note);
        }
        var reset = Btn(M("menu.keys.reset"),delegate { bindAction = -1; ResetContextKeys(); RefreshSection(); },"Button","\uE777");
        reset.IsEnabled = fixedReason == null;
        Opt(adv,M("menu.keys.reset"),"live",M("menu.keys.reset.help"),reset);
        NativeKeyRows(adv,fixedReason);
        PadRows(adv);
        DualSenseRows(adv);
    }
    string demoMouse;
    string OverlayText() {
        if (demo) return demoMouse;
        try { return File.ReadAllText(OverlayKey.PathIn(SettingsHome)); }
        catch (Exception e) { if (!(e is FileNotFoundException || e is DirectoryNotFoundException || Diagnostics.Unavailable(e))) throw; return null; }
    }
    void SetMouseField(string name,string value) { SetOverlayField("mouse",name,value); }
    void SetOverlayField(string section,string name,string value) {
        if (demo) { demoMouse = GameMenu.WithSectionField(demoMouse,section,name,value); return; }
        try { OverlayKey.Change(SettingsHome,before => GameMenu.WithSectionField(before,section,name,value)); } finally { KeyWritten(); }
    }
    internal static readonly string[] VehicleCameras = {"auto","free","console"};
    void MouseRows(Panel card,Panel adv) {
        string text = OverlayText();
        bool on = GameMenu.Truthy(GameMenu.SectionField(text,"mouse","enabled"),true);
        bool invert = GameMenu.Truthy(GameMenu.SectionField(text,"mouse","invert_y"),false);
        double sensitivity;
        if (!Double.TryParse(GameMenu.SectionField(text,"mouse","sensitivity") ?? "1",NumberStyles.Float,CultureInfo.InvariantCulture,out sensitivity)) sensitivity = 1;
        int step = 0; double best = Double.MaxValue;
        for (int i = 0; i < GameMenu.MouseSteps.Length; i++) { double d = Math.Abs(GameMenu.MouseSteps[i] - sensitivity); if (d < best) { best = d; step = i; } }
        string env = Environment.GetEnvironmentVariable("KELVAROQ_MOUSE");
        string forced = String.IsNullOrEmpty(env) ? null : GameMenu.Format(M("menu.status.forced"),"KELVAROQ_MOUSE");
        bool active = forced != null ? GameMenu.Truthy(env,true) : on;
        Opt(card,M("menu.mouse"),"live",M("menu.mouse.help"),Switch(M("menu.mouse"),active,forced == null,v => { SetMouseField("enabled",v ? "true" : "false"); RefreshSection(); }),LockNote(forced));
        Opt(card,M("menu.mouse.sensitivity"),"live",M("menu.mouse.sensitivity.help"),Choices(M("menu.mouse.sensitivity"),
            GameMenu.MouseSteps.Select(s => "× " + s.ToString("0.##",locale.Culture)).ToArray(),step,
            i => SetMouseField("sensitivity",GameMenu.MouseSteps[i].ToString("0.##",CultureInfo.InvariantCulture)),active));
        Opt(card,M("menu.mouse.invert"),"live",M("menu.mouse.invert.help"),Switch(M("menu.mouse.invert"),invert,active,v => SetMouseField("invert_y",v ? "true" : "false")));
        Kicker(adv,M("menu.mouse"));
        bool wheelInvert = GameMenu.Truthy(GameMenu.SectionField(text,"mouse","wheel_invert"),false);
        Opt(adv,M("menu.mouse.wheel_invert"),"live",M("menu.mouse.wheel_invert.help"),Switch(M("menu.mouse.wheel_invert"),wheelInvert,active,
            v => SetMouseField("wheel_invert",v ? "true" : "false")));
        bool wheelZoom = GameMenu.WheelZoom(text);
        Opt(adv,M("menu.mouse.wheel_zoom"),"live",M("menu.mouse.wheel_zoom.help"),Switch(M("menu.mouse.wheel_zoom"),wheelZoom,active,
            v => SetMouseField("wheel_zoom",v ? "true" : "false")));
        string camera = (GameMenu.SectionField(text,"mouse","vehicle_camera") ?? "auto").Trim().Trim('"').ToLowerInvariant();
        Opt(adv,M("menu.mouse.vehicle_camera"),"live",M("menu.mouse.vehicle_camera.help"),Segmented(M("menu.mouse.vehicle_camera"),
            VehicleCameras.Select(c => M("menu.mouse.vehicle_camera." + c)).ToArray(),Math.Max(0,Array.IndexOf(VehicleCameras,camera)),
            i => SetMouseField("vehicle_camera","\"" + VehicleCameras[i] + "\""),active));
    }

    internal static readonly int[] TriggerSteps = {25,50,75,100};
    void DualSenseRows(Panel adv) {
        string text = OverlayText();
        bool triggers = GameMenu.Truthy(GameMenu.SectionField(text,"dualsense","adaptive_triggers"),true);
        bool light = GameMenu.Truthy(GameMenu.SectionField(text,"dualsense","light_bar"),true);
        int intensity = TriggerStep(GameMenu.SectionField(text,"dualsense","trigger_intensity"));
        Kicker(adv,M("menu.dualsense"));
        Opt(adv,M("menu.dualsense.triggers"),"live",M("menu.dualsense.triggers.help"),Switch(M("menu.dualsense.triggers"),triggers,true,
            v => { SetOverlayField("dualsense","adaptive_triggers",v ? "true" : "false"); RefreshSection(); }));
        Opt(adv,M("menu.dualsense.intensity"),"live",M("menu.dualsense.intensity.help"),Segmented(M("menu.dualsense.intensity"),
            TriggerSteps.Select(s => s + " %").ToArray(),Array.IndexOf(TriggerSteps,intensity),
            i => SetOverlayField("dualsense","trigger_intensity",TriggerSteps[i].ToString(CultureInfo.InvariantCulture)),triggers));
        Opt(adv,M("menu.dualsense.light"),"live",M("menu.dualsense.light.help"),Switch(M("menu.dualsense.light"),light,true,
            v => SetOverlayField("dualsense","light_bar",v ? "true" : "false")));
        bool haptics;
        int vibration;
        VibrationOf(text,out haptics,out vibration);
        Opt(adv,M("menu.dualsense.haptics"),"live",M("menu.dualsense.haptics.help"),Switch(M("menu.dualsense.haptics"),haptics,true,
            v => SetOverlayField("dualsense",HapticsField,v ? "true" : "false")));
        Opt(adv,M("menu.dualsense.vibration"),"live",M("menu.dualsense.vibration.help"),Segmented(M("menu.dualsense.vibration"),
            TriggerSteps.Select(s => s + " %").ToArray(),Array.IndexOf(TriggerSteps,vibration),
            i => SetOverlayField("dualsense",VibrationField,TriggerSteps[i].ToString(CultureInfo.InvariantCulture))));
    }
    const string DualSenseShot = "details-settings-dualsense";
    internal const string HapticsField = "haptics", VibrationField = "vibration_intensity";
    internal static void VibrationOf(string overlay,out bool on,out int percent) {
        on = GameMenu.Truthy(GameMenu.SectionField(overlay,"dualsense",HapticsField),true);
        percent = TriggerStep(GameMenu.SectionField(overlay,"dualsense",VibrationField));
    }
    internal static int TriggerStep(string said) {
        double v;
        if (said == null || !Double.TryParse(said.Trim().TrimEnd('%').Trim(),NumberStyles.Float,CultureInfo.InvariantCulture,out v) || Double.IsNaN(v) || Double.IsInfinity(v))
            return 100;
        v = Math.Max(0,Math.Min(100,Math.Round(v,MidpointRounding.AwayFromZero)));
        return TriggerSteps.OrderBy(s => Math.Abs(s - v)).First();
    }

    int[] demoPad;
    static readonly bool EnginePrompts = true;
    internal static readonly string[] PromptStyles = {"auto","xbox","playstation","keyboard"};
    void PromptsRow(Panel card) {
        string style = (GameMenu.SectionField(OverlayText(),"prompts","style") ?? "auto").Trim().ToLowerInvariant();
        int at = Math.Max(0,Array.IndexOf(PromptStyles,style));
        Opt(card,M("menu.prompts"),"live",M("menu.prompts.help"),Segmented(M("menu.prompts"),
            PromptStyles.Select(s => M("menu.prompts." + s)).ToArray(),at,i => { SetOverlayField("prompts","style","\"" + PromptStyles[i] + "\""); RefreshSection(); }));
    }
    internal static bool EnginePromptsForChecks { get { return EnginePrompts; } }
    void PadMenuRow(Panel card) {
        Opt(card,M("menu.pad.open"),"live",M("menu.pad.open.help"),Segmented(M("menu.pad.open"),PadMenuChoices(),
            GameMenu.ReadPadMenuOpen(OverlayText()),i => SavePadMenuOpen(i)));
    }
    string[] PadMenuChoices() { return new[]{M("menu.pad.open.auto"),M("menu.pad.open.guide"),M("menu.pad.open.view_menu"),M("off")}; }
    void SavePadMenuOpen(int way) {
        if (demo) { demoMouse = GameMenu.WithPadMenuOpen(demoMouse,way); return; }
        try { OverlayKey.Change(SettingsHome,before => GameMenu.WithPadMenuOpen(before,way)); } finally { KeyWritten(); }
    }
    int[] PadMap() {
        if (demo) return (demoPad ?? Enumerable.Range(0,GameMenu.PadButtons.Length).ToArray()).ToArray();
        string text = null;
        try { text = File.ReadAllText(OverlayKey.PathIn(SettingsHome)); }
        catch (Exception e) { if (!(e is FileNotFoundException || e is DirectoryNotFoundException || Diagnostics.Unavailable(e))) throw; }
        return GameMenu.ReadPad(text);
    }
    void SavePadMap(int[] map) {
        if (demo) { demoPad = map; return; }
        try { OverlayKey.Change(SettingsHome,before => GameMenu.WithPad(before,map)); } finally { KeyWritten(); }
    }
    string PadName(int i,bool playstation) { return playstation && i < GameMenu.PadPlayStation.Length ? GameMenu.PadPlayStation[i] : M("bind." + GameMenu.Actions[i]); }
    bool PadNamesPlayStation() { return EnginePrompts && GameMenu.SectionField(OverlayText(),"prompts","style") == "playstation"; }
    void PadRows(Panel adv) {
        var map = PadMap();
        bool fixedMap = Environment.GetEnvironmentVariable("KELVAROQ_PAD_MAP") == "0";
        Kicker(adv,M("menu.pad.title"));
        var forcedNote = LockNote(fixedMap ? GameMenu.Format(M("menu.status.forced"),"KELVAROQ_PAD_MAP") : null);
        if (forcedNote != null) adv.Children.Add(forcedNote);
        bool playstation = PadNamesPlayStation();
        var names = Enumerable.Range(0,GameMenu.PadButtons.Length).Select(i => PadName(i,playstation)).ToArray();
        for (int c = 0; c < GameMenu.PadButtons.Length; c++) {
            int console = c;
            int physical = Array.IndexOf(map,c); if (physical < 0) physical = c;
            int from = physical;
            var choice = Choices(M("bind." + GameMenu.Actions[c]),names,physical,q => {
                if (q == from) return;
                var m = PadMap();
                int was = Array.IndexOf(m,console); if (was < 0) was = console;
                int other = m[q]; m[q] = console; m[was] = other;
                SavePadMap(m); RefreshSection();
            },!fixedMap);
            Opt(adv,M("bind." + GameMenu.Actions[c]),"live",null,choice);
        }
        var reset = ResetBtn(delegate { SavePadMap(Enumerable.Range(0,GameMenu.PadButtons.Length).ToArray()); RefreshSection(); });
        Opt(adv,M("menu.pad.reset"),"live",null,reset);
    }
    string bindNote;
    internal void BindMousePressed(int vk) {
        if (bindAction == PressureBind) { PressurePressed(vk); return; }
        var keys = ContextKeys();
        GameMenu.Bind(keys,bindAction,bindSlot,vk);
        SaveContextKeys(keys);
        bindAction = -1; bindNote = null;
        RefreshSection();
    }
    void BindKeyPressed(KeyEventArgs e) {
        e.Handled = true;
        var key = e.Key == Key.System ? e.SystemKey : e.Key;
        if (bindAction == PressureBind) { PressureKey(key); return; }
        var keys = ContextKeys();
        if (key == Key.Escape) { bindAction = -1; bindNote = null; RefreshSection(); return; }
        if (key == Key.Delete) { keys[bindAction][bindSlot] = 0; SaveContextKeys(keys); bindAction = -1; bindNote = null; RefreshSection(); return; }
        int vk = KeyInterop.VirtualKeyFromKey(key);
        string why = GameMenu.Reserved(vk,OverlayKeyNow());
        if (why != null) { bindNote = T("bindRefused_" + why); RefreshSection(); return; }
        GameMenu.Bind(keys,bindAction,bindSlot,vk);
        SaveContextKeys(keys);
        bindAction = -1; bindNote = null;
        RefreshSection();
    }

    void MenuLanguagePage(Panel card) {
        var codes = new[]{"system"}.Concat(Locale.Codes).ToArray();
        var names = new[]{M("system")}.Concat(Locale.Names).ToArray();
        int at = Math.Max(0,Array.IndexOf(codes,prefs.language));
        for (int i = 0; i < codes.Length; i++) {
            string code = codes[i];
            var pick = Btn(i == at ? "●" : T("pickThis"),delegate { SetLanguage(code); RefreshSection(); },i == at ? "Primary" : "Button");
            pick.MinWidth = 96; pick.IsEnabled = i != at;
            Opt(card,names[i],When("language"),i == 0 ? M("menu.language.help") : null,pick);
        }
    }

    void MenuSoundPage(Panel card,Panel adv,GraphicsSettings g,bool edit) {
        string proxy = Environment.GetEnvironmentVariable("KELVAROQ_AUDIO_PROXY") != "0" ? null : GameMenu.Format(M("audio.needs_switch"),"KELVAROQ_AUDIO_PROXY=1");
        string v2 = Environment.GetEnvironmentVariable("KELVAROQ_XMA_V2") != "0" ? null : GameMenu.Format(M("audio.needs_switch"),"KELVAROQ_XMA_V2=1");
        var outputs = Outputs();
        string device = g.AudioValue("device") as string;
        bool followDefault = String.IsNullOrEmpty(device) || device == "default";
        var labels = new List<string> { M("audio.default") };
        labels.AddRange(outputs.Select(o => o.Name + (o.Default ? " · " + T("audioWindowsDefault") : "")));
        int at = followDefault ? 0 : outputs.FindIndex(o => o.Id == device) + 1;
        if (!followDefault && at == 0) {
            labels.Add(GameMenu.Format(M("audio.unplugged"),g.AudioValue("device_name") as string ?? device));
            at = labels.Count - 1;
        }
        Opt(card,M("audio.device"),When("audio.device"),M("audio.device.help"),Choices(M("audio.device"),labels.ToArray(),at,i => {
            if (i == 0) { g.SetAudio("device","default"); g.SetAudio("device_name",null); }
            else if (i <= outputs.Count) { g.SetAudio("device",outputs[i - 1].Id); g.SetAudio("device_name",outputs[i - 1].Name); }
            else return;
            SaveAudio(g);
        },edit && proxy == null),LockNote(proxy));
        var value = Text(T("percent",g.AudioVolume),13.5,P("Ink"),600); value.Width = 52; value.TextAlignment = TextAlignment.Right;
        var slider = new Slider { Minimum = 0, Maximum = 100, SmallChange = 5, LargeChange = 10, IsSnapToTickEnabled = true, TickFrequency = 5,
            Value = g.AudioVolume, Width = 260, VerticalAlignment = VerticalAlignment.Center, IsEnabled = edit && proxy == null, Style = VolumeStyle() };
        AutomationProperties.SetName(slider,M("audio.volume"));
        var pending = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(300) };
        pending.Tick += delegate { pending.Stop(); g.SetAudio("volume",(int)Math.Round(slider.Value)); Guard(delegate { SaveAudio(g); }); };
        slider.ValueChanged += delegate { value.Text = T("percent",(int)Math.Round(slider.Value)); pending.Stop(); pending.Start(); };
        var volume = new StackPanel { Orientation = Orientation.Horizontal };
        volume.Children.Add(slider); volume.Children.Add(value);
        Opt(card,M("audio.volume"),When("audio.volume"),M("audio.volume.help"),volume,LockNote(proxy));
        bool mute = g.AudioValue("mute_unfocused") is bool && (bool)g.AudioValue("mute_unfocused");
        Opt(card,M("audio.mute_unfocused"),When("audio.mute_unfocused"),M("audio.mute_unfocused.help"),Segmented(M("audio.mute_unfocused"),new[]{M("off"),M("on")},mute ? 1 : 0,
            i => { g.SetAudio("mute_unfocused",i == 1); SaveAudio(g); },edit && proxy == null),LockNote(proxy));
        string channels = g.AudioValue("channels") as string ?? "auto";
        Opt(adv,M("audio.channels"),When("audio.channels"),M("audio.channels.help"),Segmented(M("audio.channels"),new[]{M("audio.channels.auto"),M("audio.channels.stereo"),"5.1","7.1"},
            Math.Max(0,Array.IndexOf(GraphicsSettings.AudioChannels,channels)),i => { g.SetAudio("channels",GraphicsSettings.AudioChannels[i]); SaveAudio(g); },edit && proxy == null),LockNote(proxy));
        string latency = g.AudioValue("latency") as string ?? "auto";
        Opt(adv,M("audio.latency"),When("audio.latency"),M("audio.latency.help"),Segmented(M("audio.latency"),GraphicsSettings.AudioLatencies.Select(l => M("audio.latency." + l)).ToArray(),
            Math.Max(0,Array.IndexOf(GraphicsSettings.AudioLatencies,latency)),i => { g.SetAudio("latency",GraphicsSettings.AudioLatencies[i]); SaveAudio(g); },edit && v2 == null),LockNote(v2));
    }

    void MenuAboutPage(Panel card) {
        Row(card,"Kelvaroq","v" + Product.Version);
        Row(card,T("engineVersion"),EngineBuild() ?? T("unknown"));
        var where = Text(T("graphicsFile",demo ? @"%APPDATA%\Kelvaroq\graphics.json" : Product.Shown(GraphicsSettings.PathIn(SettingsHome))),12,P("Faint"));
        where.FontFamily = Mono; where.Margin = new Thickness(0,10,0,0);
        card.Children.Add(where);
        var credits = Text(M("menu.about.credits"),13,P("Muted")); credits.Margin = new Thickness(0,8,0,4);
        card.Children.Add(credits);
    }
    string EngineBuild() {
        if (demo) return "kv6 · 66735484";
        try {
            string file = Path.Combine(Engine.Folder,"COMMIT.txt");
            if (!File.Exists(file)) return null;
            string first = File.ReadAllText(file).Trim().Split(' ',(char)9)[0];
            return first.Length == 0 ? null : first;
        } catch (Exception e) { if (e is IOException || e is UnauthorizedAccessException) return null; throw; }
    }
}
}
