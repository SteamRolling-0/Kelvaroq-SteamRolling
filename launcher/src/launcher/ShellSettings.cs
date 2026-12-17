// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using Forms = System.Windows.Forms;

namespace Kelvaroq {
internal sealed partial class Shell {
    List<string> Sections() {
        var list = new List<string> { "general" };
        if (Hardware.Enabled || (demo && mfgDriverPreview)) list.Add("hardware");
        if (demo || Product.Enabled("KELVAROQ_LAUNCHER_STORAGE") || Product.Enabled("KELVAROQ_SAVE_HISTORY")) list.Add("storage");
        if (Product.Enabled("KELVAROQ_LAUNCHER_UPDATES")) list.Add("updates");
        if (Diagnostics.Enabled) list.Add("diagnostics");
        if (AgentsOffered) list.Add("agents");
        list.Add("about");
        return list;
    }
    FrameworkElement SettingsPage() {
        var pageFrame = new DockPanel();
        var header = new StackPanel();
        header.Children.Add(Heading(T("settings"),30,P("Ink")));
        var edge = new Border { Child = header, Margin = new Thickness(40,10,40,0),
            MaxWidth = ContentMax - 80, BorderThickness = new Thickness(0,0,0,1) };
        DockPanel.SetDock(edge,Dock.Top);
        pageFrame.Children.Add(edge);

        var sections = Sections();
        if (!sections.Contains(section)) section = "general";
        var searchBar = (FrameworkElement)SettingsSearchBar();
        searchBar.Margin = new Thickness(0,12,0,12);
        sectionHost = new Border { Margin = new Thickness(40,8,40,40), Child = Section() };
        var scroll = Scroll(sectionHost);
        settingsTabs = (FrameworkElement)Segmented(T("settings"),sections.Select(s => T("section_" + s)).ToArray(),sections.IndexOf(section),i => {
            section = sections[i]; var content = Section(); sectionHost.Child = content; Motion.Enter(content,8,0,220);
            scroll.ScrollToTop();
        });
        settingsTabs.Margin = new Thickness(0,12,0,0);
        header.Children.Add(settingsTabs);
        header.Children.Add(searchBar);
        if (settingsQuery.Length > 0) settingsTabs.Visibility = Visibility.Collapsed;
        settingsSearch.TextChanged += delegate { scroll.ScrollToTop(); };
        scroll.ScrollChanged += (sender,e) => {
            if (e.OriginalSource == scroll) edge.BorderBrush = scroll.VerticalOffset > 0 ? P("Edge") : null;
        };
        pageFrame.Children.Add(scroll);
        return pageFrame;
    }
    Border sectionHost;
    FrameworkElement Section() {
        if (settingsQuery.Length > 0 && SearchablePage) return page == "details" ? GameSearchView() : SearchView();
        var panel = new Columns();
        var frame = panel;
        keyCapture = false;
        BuildSection(section,panel);
        UpdateStatus();
        return frame;
    }
    void BuildSection(string which,Panel panel) {
        string kept = section;
        section = which;
        try {
            BuildSectionCards(panel);
            if (FailProbe != null && FailProbe("section:" + which)) throw new InvalidOperationException("self-test: the section " + which + " fails");
        } catch (Exception ex) { SectionFailed(panel,which,ex); }
        finally { section = kept; }
    }
    void BuildSectionCards(Panel panel) {
        switch (section) {
            case "hardware": HardwareSection(panel); break;
            case "game": GameSection(panel); break;

            case "storage": StorageSection(panel); break;
            case "updates": UpdatesSection(panel); break;
            case "diagnostics": DiagnosticsSection(panel); break;
            case "agents": AgentsSection(panel); break;
            case "about": AboutSection(panel); break;
            default: GeneralSection(panel); break;
        }
    }

    void GeneralSection(Panel panel) {
        var card = Card(panel,T("appearance"),null);
        if (demo || Product.Enabled("KELVAROQ_LAUNCHER_I18N")) {
            var combo = new ComboBox { MinWidth = 220 };
            combo.Items.Add(T("system")); foreach (string s in Locale.Names) combo.Items.Add(s);
            combo.SelectedIndex = Array.IndexOf(Locale.Codes,prefs.language) + 1;
            AutomationProperties.SetName(combo,T("language"));
            combo.SelectionChanged += delegate { Guard(delegate {
                SetLanguage(combo.SelectedIndex == 0 ? "system" : Locale.Codes[combo.SelectedIndex - 1]);
            }); };
            Row(card,T("language"),T("languageHint") + (Array.IndexOf(Locale.Codes,locale.Code) >= 2 ? "  ·  " + T("review") : ""),combo);
        }
        Row(card,T("theme"),null,Segmented(T("theme"),new[]{T("themeSystem"),T("dark"),T("light")},Array.IndexOf(Preferences.Themes,prefs.theme),i => {
            prefs.theme = Preferences.Themes[i]; Persist(); bool next = ThemeDark();
            if (next != dark) { dark = next; Chrome(); Draw(); }
        }));
        var start = Card(panel,T("startBehaviour"),null);
        Row(start,T("onStart"),null,Segmented(T("onStart"),new[]{T("library"),T("lastPlayedGame")},Array.IndexOf(Preferences.StartPages,prefs.startPage),
            i => { prefs.startPage = Preferences.StartPages[i]; Persist(); }));
        Row(start,T("minimizeWhilePlaying"),T("minimizeWhilePlayingHint"),Switch(T("minimizeWhilePlaying"),!prefs.stayOpenWhilePlaying,true,
            on => { prefs.stayOpenWhilePlaying = !on; if (!demo) Persist(); }));
        PresenceCard(panel);
        ConsoleCard(panel);
    }

    readonly HashSet<string> settingsOpen = new HashSet<string>();
    internal const string MemoryFold = "memory", TracesFold = "traces";
    void SettingsFold(Panel card,string key,Action<Panel> rows) {
        if (searchRows != null) { rows(card); return; }
        var adv = new StackPanel();
        rows(adv);
        int count = AdvancedRows(adv);
        if (count == 0) return;
        bool open = settingsOpen.Contains(key);
        if (card.Children.Count > 0) card.Children.Add(Separator());
        card.Children.Add(FoldButton(M("menu.advanced"),count,open,false,delegate { if (!settingsOpen.Remove(key)) settingsOpen.Add(key); RefreshSection(); }));
        if (!open) return;
        card.Children.Add(new Border { Height = 1, Background = P("Edge"), Margin = new Thickness(-24,0,-24,0) });
        card.Children.Add(new Border { Background = Faded("Field",0.38), Margin = new Thickness(-24,0,-24,-14), Padding = new Thickness(24,0,24,8), Child = adv });
    }

    GraphicsSettings demoGraphics;
    GraphicsSettings CurrentGraphics() {
        if (demo) return demoGraphics ?? (demoGraphics = GraphicsSettings.Defaults());
        string path = GraphicsSettings.PathIn(SettingsHome);
        var g = GraphicsSettings.LoadFile(path);
        SayRefused(path,g);
        return g;
    }
    void SayRefused(string path,GraphicsSettings g) {
        if (!demo && Diagnostics.Enabled) GraphicsRefusals.Say(path,g,line => Diagnostics.LauncherLog(home,line));
    }
    void LogImage(string gesture,GraphicsSettings g) {
        if (demo || !Diagnostics.Enabled) return;
        Diagnostics.LauncherLog(home,"Game settings: " + gesture + " (upscaler " + g.Upscaler + " " + g.DlssMode + ", ray tracing " + (g.RayTracingMode ?? "default")
            + ", resolution " + (g.Resolution ?? "the game's") + ", texture detail " + g.TextureDetail + ")");
    }
    void SaveGraphics(GraphicsSettings s) {
        if (demo) demoGraphics = s;
        else try { s.Save(SettingsHome,"launcher"); } finally { SharedWritten(); }
        RefreshSection();
    }
    string DlssName(string mode) {
        if (mode == "custom") return GameMenu.Choice("custom",locale.Code);
        return mode == "dlaa" ? "DLAA" : T(mode == "quality" ? "qQuality" : mode == "balanced" ? "qBalanced" : mode == "ultra_performance" ? "qUltraPerformance" : "qPerformance");
    }
    string ModeName(string upscaler,string mode) {
        return mode == "dlaa" && !GraphicsSettings.DlssChosen(upscaler) ? M("choice.native_aa") : DlssName(mode);
    }
    bool NvidiaCard() {
        if (AdapterSettings.Enabled) return SettingsGpu != null && SettingsGpu.Nvidia;
        if (demo) return true;
        var gpu = hardware == null ? null : hardware.Preferred;
        return gpu == null || gpu.vendor == 0x10de;
    }
    bool AmdCard() {
        var gpu = hardware == null ? null : hardware.Preferred;
        return gpu != null && gpu.vendor == 0x1002;
    }

    ComboBox Choices(string name,string[] labels,int selected,Action<int> changed,bool enabled,string[] marks = null) {
        var combo = new ComboBox { MinWidth = 150, IsEnabled = enabled };
        for (int i = 0; i < labels.Length; i++) combo.Items.Add(WithMark(labels[i],marks != null && i < marks.Length ? marks[i] : null));
        combo.SelectedIndex = Math.Max(0,selected);
        AutomationProperties.SetName(combo,name);
        combo.SelectionChanged += delegate { if (combo.SelectedIndex >= 0) Guard(delegate { changed(combo.SelectedIndex); }); };
        return combo;
    }
    static string WithMark(string label,string mark) { return mark == null ? label : label + "  ·  " + mark; }

    bool keyCapture;
    Button keyButton;
    TextBlock keyNote;
    string keyField = "key";
    int demoCycle = OverlayKey.F9;
    int CycleKeyNow() { return demo ? demoCycle : OverlayKey.LoadCycle(SettingsHome); }
    int demoKey = OverlayKey.Insert;
    int OverlayKeyNow() { return demo ? demoKey : OverlayKey.Load(SettingsHome); }
    string KeyName(int vk) { return vk == OverlayKey.Insert ? T("keyInsert") : OverlayKey.Name(vk); }
    string CycleKeyName(int vk) { return vk == OverlayKey.F9 ? OverlayKey.CycleName(vk) : KeyName(vk); }
    void OverlayKeyRow(Panel card,string caption = null,string hint = null,string when = "next",string field = "key") {
        bool cycle = field == "cycle_key";
        int vk = cycle ? CycleKeyNow() : OverlayKeyNow(), restore = cycle ? OverlayKey.F9 : OverlayKey.Insert;
        string shown = cycle ? CycleKeyName(vk) : KeyName(vk);
        var actions = new StackPanel { Orientation = Orientation.Horizontal };
        var name = Text(shown,13.5,P("Ink"),600); name.FontFamily = Mono;
        actions.Children.Add(new Border { BorderBrush = P("Edge"), BorderThickness = new Thickness(1,1,1,2),
            Padding = new Thickness(10,3,10,4), Margin = new Thickness(0,0,10,0), VerticalAlignment = VerticalAlignment.Center, Child = name });
        AutomationProperties.SetName(actions,(caption ?? T("overlayKey")) + " " + shown);
        var note = Text("",12.5,P("Muted")); note.Margin = new Thickness(0,6,0,0); note.Visibility = Visibility.Collapsed;
        Button change = null;
        change = Btn(T("changeKey"),delegate { keyButton = change; keyNote = note; keyField = field; BeginKeyCapture(); },"Button","");
        actions.Children.Add(change);
        if (!cycle) { keyButton = change; keyNote = note; }
        if (vk != restore) {
            var back = Btn(cycle ? T("restoreKeyTo","F9") : T("restoreInsert"),delegate { keyField = field; SetOverlayKey(restore); },"Ghost");
            back.Margin = new Thickness(8,0,0,0); actions.Children.Add(back);
        }
        Opt(card,caption ?? T("overlayKey"),when,hint ?? T("overlayKeyHint"),actions,note);
    }
    internal static bool KeyFits(string field,int vk,int other,bool held) {
        bool taken = field == "cycle_key" ? OverlayKey.CycleAllowed(vk) : OverlayKey.Offered(vk);
        return taken && !held && vk != other;
    }
    void BeginKeyCapture() {
        keyCapture = true;
        keyButton.Content = T("pressKey");
        keyNote.Text = T("pressKeyHint"); keyNote.Foreground = P("Muted"); keyNote.Visibility = Visibility.Visible;
    }
    void OverlayKeyPressed(KeyEventArgs e) {
        e.Handled = true;
        var key = e.Key == Key.System ? e.SystemKey : e.Key;
        if (key == Key.Escape) { keyCapture = false; var content = Section(); sectionHost.Child = content; return; }
        int vk = KeyInterop.VirtualKeyFromKey(key);
        bool cycle = keyField == "cycle_key";
        if (!KeyFits(keyField,vk,cycle ? OverlayKeyNow() : CycleKeyNow(),!demo && OverlayKey.Held(SettingsHome,vk))) {
            keyNote.Text = T("overlayKeyRefusedCurrent"); keyNote.Foreground = P("Danger"); keyNote.Visibility = Visibility.Visible;
            return;
        }
        SetOverlayKey(vk);
    }
    void SetOverlayKey(int vk) {
        keyCapture = false;
        bool cycle = keyField == "cycle_key"; keyField = "key";
        if (demo) { if (cycle) demoCycle = vk; else demoKey = vk; }
        else try { if (cycle) OverlayKey.SaveCycle(SettingsHome,vk); else OverlayKey.Save(SettingsHome,vk); } finally { KeyWritten(); }
        var content = Section(); sectionHost.Child = content;
    }

    string Known(string value) { return String.IsNullOrWhiteSpace(value) ? T("unknown") : value; }
    string Capability(bool? value) { return T(!value.HasValue ? "unknown" : value.Value ? "featureYes" : "featureNo"); }
    void HardwareSection(Panel panel) {
        if (hardware == null) { Card(panel,T("detected"),null).Children.Add(Detecting()); return; }
        var gpu = hardware.Preferred;
        HardwareSummary(panel,false);
        NvCard(panel);
        if (!ProfileRule.Enabled) return;
        var profile = Card(panel,T("hardwareProfile"),T("profileHint"));
        Row(profile,T("profileMode"),prefs.customProfile ? T("customHint") : T("automaticHint"),
            Segmented(T("hardwareProfile"),new[]{T("automatic"),T("custom")},prefs.customProfile ? 1 : 0,i => {
                prefs.customProfile = i == 1; Persist(); var content = Section(); sectionHost.Child = content;
            }));
        if (gpu == null || !gpu.Compatible) { var d = Text(T("defaultsUsed"),13.5,P("Muted")); d.Margin = new Thickness(0,4,0,10); profile.Children.Add(d); }
        var list = new StackPanel();
        foreach (var rule in ProfileRule.Rules) {
            var value = rule.Value(hardware,prefs);
            string inherited = Environment.GetEnvironmentVariable(rule.Key);
            if (!value.HasValue && inherited == null) continue;
            UIElement control;
            if (inherited != null) control = Text(T("environmentValue",inherited),13.5,P("Ink"));
            else if (prefs.customProfile) {
                var combo = new ComboBox { Width = 96, ItemsSource = rule.Choices, SelectedItem = value.Value };
                AutomationProperties.SetName(combo,T(rule.Label));
                combo.SelectionChanged += delegate { Guard(delegate {
                    if (prefs.profileValues == null) prefs.profileValues = new Dictionary<string,int>();
                    prefs.profileValues[rule.Key] = (int)combo.SelectedItem; Persist();
                }); };
                control = combo;
            } else {
                var v = Text(value.Value.ToString(locale.Culture),14,P("Ink")); v.FontFamily = Mono; control = v;
            }
            list.Children.Add(RuleLine(T(rule.Label),rule.Key,control));
        }
        if (list.Children.Count > 0)
            profile.Children.Add(new Border { Background = P("Field"), Padding = new Thickness(16,4,14,4), Child = list, Margin = new Thickness(0,2,0,10) });
    }
    FrameworkElement Chip(string glyph,string text) {
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        row.Children.Add(Glyph(glyph,12,P("Faint")));
        var t = Text(text,12.5,P("Ink"),500); t.Margin = new Thickness(7,0,0,0); row.Children.Add(t);
        return new Border { Child = row, Background = P("Field"), BorderBrush = P("Edge"), BorderThickness = new Thickness(1),
            Padding = new Thickness(10,5,11,6), Margin = new Thickness(0,0,8,8) };
    }
    FrameworkElement Callout(string text) {
        var row = new DockPanel();
        var icon = Glyph("\uE7BA",14,P("Amber")); icon.VerticalAlignment = VerticalAlignment.Top; icon.Margin = new Thickness(0,1,10,0);
        DockPanel.SetDock(icon,Dock.Left); row.Children.Add(icon);
        row.Children.Add(Text(text,13.5,P("Ink"),500));
        return new Border { Child = row, Background = P("AmberSoft"), Padding = new Thickness(14,10,14,11), Margin = new Thickness(0,4,0,6) };
    }

    void StorageSection(Panel panel) {
        ShadersCard(panel);
        DiskUseCard(panel);
        if (demo || Product.Enabled("KELVAROQ_LAUNCHER_STORAGE")) {
            var card = Card(panel,T("storageFolders"),null);
            StorageRow(card,true); StorageRow(card,false);
        }
        if (demo || Product.Enabled("KELVAROQ_SAVE_HISTORY")) {
            var retention = Card(panel,T("retention"),null);
            Count(retention,true); Count(retention,false);
        }
    }
    void Count(Panel card,bool recent) {
        var combo = new ComboBox { Width = 96, ItemsSource = Enumerable.Range(recent ? 1 : 0,recent ? 100 : 366), SelectedItem = recent ? prefs.recent : prefs.days };
        string key = recent ? "recent" : "days"; AutomationProperties.SetName(combo,T(key)); Row(card,T(key),null,combo);
        combo.SelectionChanged += delegate { Guard(delegate { if (recent) prefs.recent = (int)combo.SelectedItem; else prefs.days = (int)combo.SelectedItem; Persist(); }); };
    }
    async void StorageRow(Panel card,bool cache) {
        string path = cache ? prefs.cache : prefs.ActiveData;
        string shown = demo ? (cache ? @"D:\Kelvaroq\cache" : @"D:\Kelvaroq\data") : Product.Shown(path);
        var size = new Border { Width = 70, Height = 14, Background = Motion.Shimmer(pal),
            HorizontalAlignment = HorizontalAlignment.Left };
        var below = new StackPanel();
        var where = Text(shown,12.5,P("Muted")); where.FontFamily = Mono; where.Margin = new Thickness(0,4,0,0); below.Children.Add(where);
        var sizeHost = new Border { Child = size, Margin = new Thickness(0,8,0,0), MinHeight = 18 }; below.Children.Add(sizeHost);
        var oldHost = new Border { Margin = new Thickness(0,4,0,0) }; below.Children.Add(oldHost);
        var actions = new WrapPanel { Margin = new Thickness(0,12,0,0) };
        Add(actions,Btn(T("open"),delegate { Reveal(path); },"Button","\uE838"));
        if (!cache && PlayerProfiles.InUse(prefs) == null) WhilePlaying(Add(actions,Btn(T("move"),delegate { MoveStorage(false); },"Button","\uE8DE")));
        if (cache || Product.Enabled("KELVAROQ_SAVE_HISTORY")) WhilePlaying(Add(actions,Btn(T(cache ? "clear" : "clearData"),delegate {
            if (demo) return;
            Ask(T(cache ? "clear" : "clearData").TrimEnd('\u2026'),T(cache ? "confirmClear" : "confirmData"),T(cache ? "clear" : "clearData").TrimEnd('\u2026'),delegate {
                Work(() => Task.Run(delegate {
                    if (cache) Files.ClearCache(path);
                    else Archives.ClearData(prefs,history,BuildId);
                }),T("busy"),delegate { if (cache) foreach (var g in prefs.library) { g.shaders = "never"; g.pipelines = 0; } Persist(); });
            },true);
        },"DangerStyle","\uE74D")));
        below.Children.Add(actions);
        Row(card,T(cache ? "cache" : "data"),null,null,below);
        long old = 0;
        Func<string> measure = () => {
            if (demo) return Size(cache ? 524288000 : 87040);
            long all = Files.Size(path);
            old = cache ? CacheKeeper.OldSize(path) : 0;
            return Size(Math.Max(0,all - old));
        };
        try { sizeHost.Child = Text(demo || Motion.Still ? measure() : await Task.Run(measure),13.5,P("Ink"),600); }
        catch (Exception ex) { sizeHost.Child = Text(locale.Error(ex),13,P("Danger")); }
        if (old > 0 && !StoreClean.Enabled) {
            var line = new WrapPanel();
            var words = Text(T("cacheOld",Size(old)),12.5,P("Muted")); words.VerticalAlignment = VerticalAlignment.Center; words.Margin = new Thickness(0,0,12,0);
            line.Children.Add(words);
            var delete = Btn(T("cacheOldDelete"),delegate { DeleteOldCache(RefreshSection); },"Ghost",GlyphOf(0xE74D));
            delete.IsEnabled = !oldCacheDeleting;
            WhilePlaying(delete);
            line.Children.Add(delete);
            oldHost.Child = line;
        }
    }
    internal static List<StoreClean.Kind> DemoDiskUse() {
        Func<string,long,long,StoreClean.Kind> kind = (k,bytes,free) => new StoreClean.Kind { Key = k, Bytes = bytes, Freeable = free, Measured = true };
        return new List<StoreClean.Kind> { kind("shaders",4402L << 20,0), kind("oldShaders",3820L << 20,3820L << 20), kind("updates",181L << 20,172L << 20),
            kind("logs",46L << 20,0), kind("benches",612L << 20,95L << 20), kind("saves",3L << 20,0), kind("install",432L << 20,0) };
    }
    internal List<StoreClean.Kind> diskUse;
    internal Button diskClean;
    async void DiskUseCard(Panel panel) {
        var card = Card(panel,T("diskUse"),null);
        var host = new StackPanel();
        host.Children.Add(new Border { Width = 160, Height = 14, Background = Motion.Shimmer(pal), HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(0,8,0,12) });
        card.Children.Add(host);
        var places = demo ? null : StoreClean.Places.Of(prefs,home);
        List<StoreClean.Kind> kinds;
        try { kinds = demo || Motion.Still ? (demo ? DemoDiskUse() : StoreClean.Measure(places,DateTime.UtcNow)) : await Task.Run(() => StoreClean.Measure(places,DateTime.UtcNow)); }
        catch (Exception ex) { if (ex is OutOfMemoryException) throw; host.Children.Clear(); host.Children.Add(Text(locale.Error(ex),13,P("Danger"))); return; }
        diskUse = kinds;
        host.Children.Clear();
        foreach (var k in kinds) {
            var size = Text(k.Measured ? Size(k.Bytes) : "\u2014",13.5,P("Ink"),600);
            Row(host,T("diskUse." + k.Key),k.Freeable > 0 ? T("diskFreeable",Size(k.Freeable)) : null,size);
        }
        long freeable = kinds.Sum(k => k.Freeable);
        var actions = Actions(host,4);
        diskClean = Add(actions,Btn(T("diskClean"),delegate {
            if (demo) return;
            Ask(T("diskCleanTitle"),T("diskCleanConfirm",Size(freeable)),T("diskCleanTitle"),delegate { CleanDisk(places); },true);
        },"Button","\uE74D"));
        diskClean.IsEnabled = freeable > 0;
        if (demo || Product.Enabled("KELVAROQ_LAUNCHER_STORAGE")) WhilePlaying(Add(actions,Btn(T("diskMove"),delegate { MoveStorage(true,RefreshSection); },"Button","\uE8DE")));
        if (freeable <= 0) { var none = Text(T("diskNothing"),12.5,P("Muted")); none.Margin = new Thickness(0,0,0,8); host.Children.Add(none); }
        WhilePlaying(diskClean);
    }
    internal async void CleanDisk(StoreClean.Places places) {
        if (demo || working) return;
        Func<bool> busy = () => playing || warmGame != null || (EnginePidsProbe != null ? EnginePidsProbe() : Product.EnginePids()).Any();
        if (busy()) { Toast(T("diskCleanTitle"),T("whilePlaying"),"info"); return; }
        string cache = prefs.ActiveCache, failure = null;
        bool deleting = oldCacheDeleting;
        long freed = 0;
        working = true; SetBusy(true,T("busy"));
        try {
            await Task.Run(delegate {
                var done = StoreClean.Run(places,busy,DateTime.UtcNow,line => { if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,line); });
                freed = done.Bytes;
                if (done.Busy || deleting || StoreClean.Updating(places.Updates)) return;
                long old = CacheKeeper.OldSize(cache);
                if (old <= 0) return;
                CacheKeeper.DeleteOld(cache);
                freed += old;
                if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Storage: old shaders deleted on the player's request (" + (old >> 20) + " MB)");
            });
        } catch (Exception ex) { if (ex is OutOfMemoryException) throw; failure = locale.Error(ex); }
        finally { working = false; SetBusy(false,null); }
        cleaned = freed;
        RefreshSection();
        if (failure != null) Toast(T("failedTitle"),failure,"error");
        else Toast(T("done"),T("diskFreed",Size(freed)),"success");
    }
    internal long cleaned = -1;
    void MoveStorage(bool cache,Action after = null) {
        if (demo) return;
        {
            string chosen = FolderPicker.Show(this,T("chooseDestination"),null);
            if (chosen == null) return;
            if (StorageChoice.Enabled && (working || playing || warmGame != null || warmQueue.Count > 0))
                throw new Problem("storageBusy");
            var original = prefs;
            var next = StorageChoice.Select(original,home,chosen,cache);
            string dest = cache ? next.cache : next.data;
            var reporter = new System.Progress<int>(v => { if (busyText != null) busyText.Text = T("move").TrimEnd('…') + "  " + v + " %"; if (busyFill != null) Motion.To(busyFill,ScaleTransform.ScaleXProperty,v / 100.0,200); });
            Work(async delegate {
                if (StoreClean.Enabled) await Task.Run(() => Relocation.Room(cache ? prefs.cache : prefs.data,dest,FormerFolders.Free));
                await Task.Run(() => Relocation.Move(cache ? prefs.cache : prefs.data,dest,((IProgress<int>)reporter).Report,useNew => {
                    var selected = useNew ? next : original;
                    selected.library = original.library;
                    WriteSettings(selected).GetAwaiter().GetResult(); prefs = selected;
                }));
            },T("busy"),after);
        }
    }
    void MoveFormerFolders() {
        if (demo || !Product.Enabled("KELVAROQ_LAUNCHER_STORAGE")) return;
        List<FormerFolders.Outcome> outcomes = null;
        QueueSettings(() => outcomes = FormerFolders.Run(prefs,home,Product.Local,
            () => playing || working || warmGame != null || (EngineRunningProbe != null ? EngineRunningProbe() : Product.Engines() != EngineState.None),
            FormerFolders.SameDisk,FormerFolders.Free,DateTime.Now)).GetAwaiter().GetResult();
        if (outcomes.Count > 0 && CliRun == null) Loaded += delegate { Guard(delegate { FormerNotice(outcomes); }); };
    }
    void FormerNotice(List<FormerFolders.Outcome> outcomes) {
        var moved = outcomes.Where(o => o.Result == "moved" || o.Result == "merged").ToList();
        if (moved.Count > 0) {
            string body = T("formerMoved",String.Join(", ",moved.Select(o => Product.Shown(o.To))));
            string backup = moved.Select(o => o.Backup).FirstOrDefault(b => b != null);
            if (backup != null) body += "\n" + T("formerSaves",Product.Shown(backup));
            Toast(T("formerMovedTitle"),body,"success");
        }
        var kept = outcomes.Where(o => o.Result == "kept").ToList();
        foreach (var disk in kept.Where(o => FormerBecause(o,"formerNoRoom")).GroupBy(o => Path.GetPathRoot(o.To).TrimEnd('\\'),StringComparer.OrdinalIgnoreCase))
            Toast(T("formerNoRoom",disk.Key,Size(disk.Sum(o => o.Need))),null,"info");
        var taken = kept.Where(o => FormerBecause(o,"formerTaken")).Select(o => Product.Shown(o.To)).ToList();
        if (taken.Count > 0) Toast(T("formerTaken",String.Join(", ",taken)),null,"info");
        foreach (string reason in kept.Where(o => !FormerBecause(o,"formerNoRoom") && !FormerBecause(o,"formerTaken")).Select(o => FormerReason(o.Error)).Distinct())
            Toast(T("formerFailed",reason),null,"info");
    }
    static bool FormerBecause(FormerFolders.Outcome o,string key) { var p = o.Error as Problem; return p != null && p.Message == key; }
    string FormerReason(Exception e) { return (e is Problem ? locale.Error(e) : Files.Reason(e)).Replace("\r"," ").Replace("\n"," ").Trim().TrimEnd('.'); }

    List<ModFile> ModFiles() { return demo ? Demo.ModFiles() : Mods.Scan(Mods.Folders()); }
    void RefreshSection() {
        if (sectionHost == null || (page == "details" && detailsTab != "settings")) { RenderPage(false); return; }
        var content = Section(); sectionHost.Child = content;
    }
    void UpdatesSection(Panel panel) {
        var card = Card(panel,T("updates"),null);
        Row(card,T("installedVersion","v" + Product.Version),null);
        KeptRow(card);
    }

    void DiagnosticsSection(Panel panel) {
        var card = Card(panel,T("diagnostics"),T("diagnosticsHint"));
        Row(card,T("exportDiagnostics"),T("reportUnavailable"),ExportButton());
        Row(card,T("logsFolder"),demo ? @"%APPDATA%\Kelvaroq" : Product.Shown(home),Btn(T("open"),delegate { Reveal(home); },"Button","\uE838"));
        ClearLogsRow(card);
        Row(card,T("sessionLog"),T("sessionLogHint"),Switch(T("sessionLog"),prefs.sessionLog && Product.Enabled("KELVAROQ_LAUNCHER_SESSION_LOG"),
            Product.Enabled("KELVAROQ_LAUNCHER_SESSION_LOG"),on => { prefs.sessionLog = on; Persist(); }));
        Row(card,T("journalWindow"),T("journalWindowHint"),JournalSwitch());
        SettingsFold(card,TracesFold,adv => {
            Row(adv,T("cardDiagnostics"),T("cardDiagnosticsHint"),Switch(T("cardDiagnostics"),prefs.cardDiagnostics,true,on => { prefs.cardDiagnostics = on; Persist(); }),
                null,CardDiagnosticsCost());
            Row(adv,T("mipTiming"),T("mipTimingHint"),Switch(T("mipTiming"),prefs.mipTiming,true,on => { prefs.mipTiming = on; Persist(); }));
        });
        var guide = DocsButton("crash-reports");
        if (guide != null) Add(Actions(card,6),guide);
    }

    void AboutSection(Panel panel) {
        var brand = new Grid { Height = 170, Margin = new Thickness(0,0,0,20) };
        var clip = new Grid { Background = new SolidColorBrush(Color.FromRgb(0x05,0x0B,0x16)) };
        clip.Children.Add(new Image { Source = fibres, Stretch = Stretch.UniformToFill, HorizontalAlignment = HorizontalAlignment.Right, Opacity = 0.95 });
        var scrim = new LinearGradientBrush { StartPoint = new Point(0,0.5), EndPoint = new Point(1,0.5) };
        scrim.GradientStops.Add(new GradientStop(Color.FromArgb(235,5,11,22),0)); scrim.GradientStops.Add(new GradientStop(Color.FromArgb(0,5,11,22),0.85));
        clip.Children.Add(new Border { Background = scrim });
        var row = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(40,0,0,0) };
        row.Children.Add(new Image { Source = mark, Width = 64, Height = 64, VerticalAlignment = VerticalAlignment.Center });
        var words = new StackPanel { Margin = new Thickness(22,0,0,0), VerticalAlignment = VerticalAlignment.Center };
        words.Children.Add(Heading("Kelvaroq",36,Brushes.White));
        words.Children.Add(Text(T("tagline"),14,P("OnArtMuted")));
        row.Children.Add(words);
        clip.Children.Add(row);
        Chamfer under, edge;
        brand.Children.Add(CutBox("banner",clip,P("Surface"),pal.Shadow(40,12,0.45),P("GlassEdge"),out under,out edge));
        panel.Children.Add(brand);

        var columns = new Grid();
        columns.ColumnDefinitions.Add(new ColumnDefinition());
        columns.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(20) });
        columns.ColumnDefinitions.Add(new ColumnDefinition());
        var left = new StackPanel(); var right = new StackPanel(); Grid.SetColumn(right,2);
        columns.Children.Add(left); columns.Children.Add(right);
        var info = Card(left,T("versionCard"),null);
        Row(info,T("aboutLauncher"),null,Value(Product.Version));
        Row(info,T("aboutEngine"),null,Value(EngineVersion));
        Row(info,"Build identity",null,Value("SteamRolling's Experimental Continuation"));
        var links = Card(left,T("aboutCommunity"),null);
        var actions = Actions(links,4);
        Add(actions,IconBtn(T("fluxerCommunity"),delegate { Open(Brand.Fluxer); },"Button",Brand.FluxerMark));
        Add(actions,Btn("kelvaroq.eu",delegate { Open(Brand.Site); },"Button",GlyphOf(0xE774)));
        HelpCard(left);
        var credits = Card(right,T("credits"),null);
        var steamRollingCredit = Text(T("steamRollingCredit"),13.5,P("Text")); steamRollingCredit.Margin = new Thickness(0,4,0,4); steamRollingCredit.TextWrapping = TextWrapping.Wrap; credits.Children.Add(steamRollingCredit);
        var benchCredit = Text(T("benchCredit"),12.5,P("Muted")); benchCredit.Margin = new Thickness(0,4,0,2); benchCredit.TextWrapping = TextWrapping.Wrap; credits.Children.Add(benchCredit);
        var openSource = Card(right,T("openSourceLicences"),null);
        Row(openSource,T("licence"),null,Value("GPL-3.0-or-later"));
        var statement = Text(T("licencesStatement"),13,P("Muted")); statement.Margin = new Thickness(0,8,0,2);
        openSource.Children.Add(statement);
        var files = Actions(openSource,8);
        foreach (string name in LicenceFiles) {
            string path = Path.Combine(Product.Base,name);
            if (demo || File.Exists(path)) Add(files,Btn(Path.GetFileNameWithoutExtension(name) == "LICENSE" ? "LICENSE" : name,delegate { OpenLicenceFile(path); },"Ghost",GlyphOf(0xE8A5)));
        }
        var folder = Text(T("licencesFolder"),12,P("Faint")); folder.Margin = new Thickness(0,2,0,2);
        openSource.Children.Add(folder);
        var trademark = Text(T("trademarkNotice"),12,P("Faint")); trademark.Margin = new Thickness(0,8,0,2);
        openSource.Children.Add(trademark);
        panel.Children.Add(columns);
    }
    internal static readonly string[] LicenceFiles = { "LICENSE.txt", "NOTICE", "THIRD_PARTY.md" };
    internal static Action<string> LicenceProbe;
    void OpenLicenceFile(string path) {
        if (LicenceProbe != null) { LicenceProbe(path); return; }
        if (demo || !File.Exists(path)) return;
        System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows),"notepad.exe"),"\"" + path + "\"") { UseShellExecute = false });
    }
    TextBlock Value(string text) { var t = Text(text,13.5,P("Muted")); t.FontFamily = Mono; return t; }
}
}
