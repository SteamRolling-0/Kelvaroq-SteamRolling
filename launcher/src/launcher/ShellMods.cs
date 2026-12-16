// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using Rectangle = System.Windows.Shapes.Rectangle;

namespace Kelvaroq {
internal sealed partial class Shell {
    GameEntry modsGame;
    bool demoModsEmpty;
    List<string> ModList(GameEntry g) { return g != null && g.ownMods ? (g.mods ?? (g.mods = new List<string>())) : prefs.mods; }
    List<string> HookList(GameEntry g) { return g != null && g.ownMods ? (g.scriptHooks ?? (g.scriptHooks = new List<string>())) : prefs.scriptHooks; }
    bool ModsEditable { get { return modsGame == null || modsGame.ownMods; } }
    string ModsFolder { get { return Mods.Folders()[0]; } }
    string RemovedFolder { get { return Path.Combine(ModsFolder,"removed"); } }

    internal const string ModsEmptyRefreshSwitch = "KELVAROQ_MODS_EMPTY_REFRESH";
    internal static bool ModsEmptyRefreshEnabled {
        get { return Product.Enabled(ModsEmptyRefreshSwitch); }
    }
    Button RefreshModsButton() {
        return Btn(T("refreshMods"),delegate { RenderPage(false); },"Ghost","\uE72C");
    }

    FrameworkElement ModsPage() {
        if (modsGame != null && !prefs.library.Contains(modsGame)) modsGame = null;
        var body = Page();
        PageTitle(body,T("modsPageTitle"),null);
        body.Children.Add(ModsScopeBar(body));
        var files = demoModsEmpty ? new List<ModFile>() : ModFiles();
        var removed = demoModsEmpty ? new List<ModFile>() : RemovedMods();
        var hooks = HookList(modsGame);
        var notes = new StackPanel { Margin = new Thickness(0,0,0,18) };
        var trust = Callout(T("modsWarning")); trust.Margin = new Thickness(0,0,0,12);
        notes.Children.Add(trust);
        notes.Children.Add(ModsNote(GlyphOf(0xEC4A),"Teal",T("modsBenchAside")));
        body.Children.Add(notes);
        if (files.Count == 0 && hooks.Count == 0 && removed.Count == 0 && ModList(modsGame).Count == 0) {
            var add = Btn(T("modsAdd"),AddModDialog,"Primary",Icons.Of("package-plus"));
            var hook = Btn(T("addScriptHook"),AddHookDialog,"Button","\uE710");
            var open = Btn(T("openModsFolder"),OpenModsFolder,"Ghost","\uE838");
            var actions = new List<Button> { add,hook,open };
            if (ModsEmptyRefreshEnabled) actions.Add(RefreshModsButton());
            body.Children.Add(EmptyState(Icons.Of("puzzle"),T("modsEmptyTitle"),T("modsEmptyBody"),actions.ToArray()));
            body.Children.Add(ModsDropZone());
            BenchModCard(body);
            return Scroll(body);
        }
        var columns = new Columns { MinColumn = 520 };
        var loads = LastSessionLoads();
        ModsCard(columns,files,loads);
        HooksCard(columns,hooks,loads);
        if (removed.Count > 0) RemovedCard(columns,removed);
        body.Children.Add(columns);
        BenchModCard(body);
        return Scroll(body);
    }
    FrameworkElement ModsNote(string glyph,string tone,string text) {
        var row = new DockPanel { Margin = new Thickness(0,0,0,8) };
        var icon = Glyph(glyph,15,P(tone)); icon.Margin = new Thickness(0,1,10,0); icon.VerticalAlignment = VerticalAlignment.Top;
        DockPanel.SetDock(icon,Dock.Left); row.Children.Add(icon);
        row.Children.Add(Text(text,13,P("Muted")));
        return row;
    }
    FrameworkElement ModsScopeBar(FrameworkElement pageRoot = null) {
        var outer = new StackPanel { Margin = new Thickness(0,-6,0,18) };
        var line = new DockPanel();
        string localGuide = demo ? @"docs\mods.md" : Mods.Guide(locale.Code);
        var guide = ModsGuideButton(localGuide);
        if (guide != null) { DockPanel.SetDock(guide,Dock.Right); line.Children.Add(guide); }
        var bar = new WrapPanel { VerticalAlignment = VerticalAlignment.Center };
        line.Children.Add(bar);
        outer.Children.Add(line);
        if (guide != null && ModsGuideIntroEnabled && !prefs.modsGuideSeen) AttachModsGuideHint(outer,guide,pageRoot ?? outer);
        var choices = new List<string> { T("modsAllGames") };
        choices.AddRange(prefs.library.Select(g => g.Title + (g.ownMods ? "" : "  ·  " + T("modsFollows"))));
        var scope = new ComboBox { MinWidth = 300, ItemsSource = choices, SelectedIndex = modsGame == null ? 0 : prefs.library.IndexOf(modsGame) + 1 };
        AutomationProperties.SetName(scope,T("modsScope"));
        scope.SelectionChanged += delegate { Guard(delegate {
            modsGame = scope.SelectedIndex <= 0 ? null : prefs.library[scope.SelectedIndex - 1];
            RenderPage(false);
        }); };
        bar.Children.Add(scope);
        string means = T("modsCommonHint");
        if (modsGame != null) {
            var own = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(20,0,0,0), VerticalAlignment = VerticalAlignment.Center };
            var sw = Switch(T("modsOwnList"),modsGame.ownMods,!playing,on => {
                if (on && modsGame.mods == null) modsGame.mods = new List<string>(prefs.mods);
                if (on && modsGame.scriptHooks == null) modsGame.scriptHooks = new List<string>(prefs.scriptHooks);
                modsGame.ownMods = on; Persist(); RenderPage(false);
            });
            sw.ToolTip = T("modsOwnListHint");
            own.Children.Add(sw);
            var t = Text(T("modsOwnList"),13.5,P("Ink"),600); t.Margin = new Thickness(10,0,0,0); own.Children.Add(t);
            bar.Children.Add(own);
            means = T(modsGame.ownMods ? "modsOwnOnly" : "modsFollowsCommon");
        }
        var said = Hints.Mark(Text(means,12.5,P("Faint"))); said.Margin = new Thickness(0,10,0,0); said.MaxWidth = 760;
        said.HorizontalAlignment = HorizontalAlignment.Left;
        outer.Children.Add(said);
        return outer;
    }
    Button ModsGuideButton(string guide) {
        var b = GuideButton(guide,T("modsGuide"),"Ghost");
        if (b != null) b.VerticalAlignment = VerticalAlignment.Center;
        return b;
    }
    internal static bool ModsGuideIntroEnabled {
        get { return Product.Enabled("KELVAROQ_MODS_GUIDE_INTRO"); }
    }
    void AttachModsGuideHint(StackPanel bar,Button guide,FrameworkElement pageRoot) {
        string words = T("modsFirstGuideHint");
        var hint = Callout(words);
        hint.Margin = new Thickness(0,8,0,0);
        bar.Children.Add(hint);
        AutomationProperties.SetHelpText(guide,words);
        Action present = delegate {
            if (!guide.IsLoaded || !guide.IsVisible || prefs.modsGuideSeen) return;
            prefs.modsGuideSeen = true;
            Persist();
            guide.Focus();
        };
        guide.Loaded += delegate { present(); };
        guide.IsVisibleChanged += delegate { present(); };
        Action dismiss = delegate {
            hint.Visibility = Visibility.Collapsed;
            AutomationProperties.SetHelpText(guide,"");
        };
        guide.Click += delegate { dismiss(); };
        pageRoot.PreviewKeyDown += (sender,e) => {
            if (e.Key == Key.Escape && hint.IsVisible) { dismiss(); guide.Focus(); e.Handled = true; }
        };
    }
    void ModsCard(Panel column,List<ModFile> files,Dictionary<string,LoadNote> loads) {
        var add = Btn(T("modsAdd"),AddModDialog,"Primary",Icons.Of("package-plus"));
        add.MinHeight = 34; WhilePlaying(add);
        var card = Card(column,T("modsTitle"),T("modsOrderHint"),add);
        var list = ModList(modsGame);
        var rows = Mods.Rows(list,files);
        if (rows.Count == 0) { var empty = Text(T("modsEmpty"),13.5,P("Muted")); empty.Margin = new Thickness(0,10,0,6); card.Children.Add(empty); }
        var host = new StackPanel();
        foreach (var row in rows) host.Children.Add(ModLine(row,list,loads));
        card.Children.Add(host);
        card.Children.Add(ModsDropZone());
        var actions = Actions(card,10);
        Add(actions,Btn(T("openModsFolder"),OpenModsFolder,"Button","\uE838"));
        Add(actions,RefreshModsButton());
        var where = Text(T("modsFolder",demo ? @"%LOCALAPPDATA%\Kelvaroq\mods" : Product.Shown(ModsFolder)),12,P("Faint"));
        where.FontFamily = Mono; where.Margin = new Thickness(2,0,0,6); card.Children.Add(where);
    }
    FrameworkElement ModLine(ModRow mod,List<string> list,Dictionary<string,LoadNote> loads) {
        bool on = mod.Order > 0, edit = ModsEditable && !playing;
        var info = DllInfo(mod.File != null ? mod.File.Path : null,mod.Name);
        var controls = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
        if (on) {
            controls.Children.Add(OrderArrow("\uE70E","modUp",mod.Name,edit && mod.Order > 1,delegate { Mods.Move(list,mod.Name,-1); Persist(); RenderPage(false); }));
            controls.Children.Add(OrderArrow("\uE70D","modDown",mod.Name,edit && mod.Order < list.Count,delegate { Mods.Move(list,mod.Name,1); Persist(); RenderPage(false); }));
        }
        if (mod.File != null) {
            var remove = Btn("",delegate { RemoveMod(mod.File); },"IconStyle","\uE74D");
            remove.ToolTip = T("modsRemove"); AutomationProperties.SetName(remove,T("modsRemove") + " " + mod.Name); remove.Margin = new Thickness(4,0,0,0);
            if (!edit) Unavailable(remove,playing ? T("whilePlaying") : T("modsFollowsCommon"));
            controls.Children.Add(remove);
        }
        var toggle = Switch(mod.Name,on,edit,value => { Mods.Toggle(list,mod.Name,value); Persist(); RenderPage(false); });
        toggle.Margin = new Thickness(12,0,0,0); if (!edit) toggle.ToolTip = playing ? T("whilePlaying") : T("modsFollowsCommon");
        ToolTipService.SetShowOnDisabled(toggle,true);
        controls.Children.Add(toggle);
        string state = on ? null : T("modOff");
        if (on && mod.File == null) state = T("modMissing");
        return DllLine(on ? mod.Order : 0,info.Title,mod.Name,info,state,on ? LoadOf(loads,mod.Name,false) : null,controls,on && edit ? "mod:" + mod.Name : null,list);
    }

    void HooksCard(Panel column,List<string> hooks,Dictionary<string,LoadNote> loads) {
        var add = Btn(T("addScriptHook"),AddHookDialog,"Button","\uE710");
        add.MinHeight = 34; WhilePlaying(add); if (!ModsEditable) Unavailable(add,T("modsFollowsCommon"));
        var guide = DocsButton("script-hooks");
        UIElement head = add;
        if (guide != null) {
            var both = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
            guide.MinHeight = 34; guide.Margin = new Thickness(0,0,8,0);
            both.Children.Add(guide); both.Children.Add(add);
            head = both;
        }
        var card = Card(column,T("scriptHooks"),T("scriptHooksHint"),head);
        if (hooks.Count == 0) { var empty = Text(T("scriptHooksEmpty"),13.5,P("Muted")); empty.Margin = new Thickness(0,10,0,6); card.Children.Add(empty); }
        bool edit = ModsEditable && !playing;
        var host = new StackPanel();
        for (int i = 0; i < hooks.Count; i++) {
            string path = hooks[i]; int index = i;
            var controls = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
            controls.Children.Add(OrderArrow("\uE70E","modUp",Path.GetFileName(path),edit && index > 0,delegate { MoveIn(hooks,index,-1); }));
            controls.Children.Add(OrderArrow("\uE70D","modDown",Path.GetFileName(path),edit && index < hooks.Count - 1,delegate { MoveIn(hooks,index,1); }));
            var remove = Btn("",delegate {
                Ask(T("modsRemoveTitle",Path.GetFileName(path)),T("modsHookRemoveBody"),T("modsRemove"),delegate { hooks.Remove(path); Persist(); RenderPage(false); },true);
            },"IconStyle","\uE74D");
            remove.ToolTip = T("modsRemove"); AutomationProperties.SetName(remove,T("modsRemove") + " " + Path.GetFileName(path)); remove.Margin = new Thickness(4,0,0,0);
            if (!edit) Unavailable(remove,playing ? T("whilePlaying") : T("modsFollowsCommon"));
            controls.Children.Add(remove);
            var info = DllInfo(path,Path.GetFileName(path));
            string state = demo || File.Exists(path) ? null : T("modMissing");
            host.Children.Add(DllLine(index + 1,info.Title,path,info,state,LoadOf(loads,Path.GetFileName(path),true),controls,edit ? "hook:" + path : null,hooks));
        }
        card.Children.Add(host);
    }
    void MoveIn(List<string> list,int index,int by) {
        int to = index + by;
        if (to < 0 || to >= list.Count) return;
        string item = list[index]; list.RemoveAt(index); list.Insert(to,item);
        Persist(); RenderPage(false);
    }

    List<ModFile> RemovedMods() {
        if (demo) return new List<ModFile> { new ModFile { Name = "old-hud.dll", Path = @"%LOCALAPPDATA%\Kelvaroq\mods\removed\old-hud.dll" } };
        return Mods.Scan(new[]{ RemovedFolder });
    }
    void RemovedCard(Panel column,List<ModFile> removed) {
        var card = Card(column,T("modsRemovedTitle"),T("modsRemovedHint"));
        foreach (var file in removed) {
            var f = file;
            var info = DllInfo(f.Path,f.Name);
            var controls = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
            var back = Btn(T("modsRestore"),delegate { RestoreMod(f); },"Button",Icons.Of("undo-2")); back.MinHeight = 34; WhilePlaying(back);
            controls.Children.Add(back);
            var delete = Btn(T("modsDelete"),delegate {
                Ask(T("modsDeleteTitle",f.Name),T("modsDeleteBody"),T("modsDelete").TrimEnd('…','.'),delegate { if (!demo) File.Delete(f.Path); RenderPage(false); },true);
            },"DangerStyle","\uE74D");
            delete.MinHeight = 34; delete.Margin = new Thickness(8,0,0,0); WhilePlaying(delete);
            controls.Children.Add(delete);
            card.Children.Add(DllLine(0,info.Title,f.Name,info,null,null,controls,null,null));
        }
    }

    sealed class DllDetails { internal string Title, Version, Size, Date; }
    DllDetails DllInfo(string path,string name) {
        var d = new DllDetails { Title = Path.GetFileNameWithoutExtension(name) };
        if (demo) {
            int seed = Math.Abs(name.GetHashCode() % 900);
            d.Size = Size((seed + 120) * 1024L); d.Date = Demo.Clock.AddDays(-(seed % 40) - 1).ToLocalTime().ToString("d",locale.Culture);
            d.Version = (1 + seed % 3) + "." + (seed % 10);
            d.Title = CultureInfo.InvariantCulture.TextInfo.ToTitleCase(d.Title.Replace('-',' '));
            return d;
        }
        try {
            if (path == null || !File.Exists(path)) return d;
            var fi = new FileInfo(path);
            d.Size = Size(fi.Length); d.Date = fi.LastWriteTime.ToString("d",locale.Culture);
            var v = FileVersionInfo.GetVersionInfo(path);
            if (!String.IsNullOrWhiteSpace(v.FileDescription)) d.Title = v.FileDescription.Trim();
            else if (!String.IsNullOrWhiteSpace(v.ProductName)) d.Title = v.ProductName.Trim();
            if (!String.IsNullOrWhiteSpace(v.FileVersion)) d.Version = v.FileVersion.Trim();
        } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is NotSupportedException)) throw; }
        return d;
    }
    sealed class LoadState { internal string Tag, Tone, Text; }
    FrameworkElement DllLine(int order,string title,string file,DllDetails info,string state,LoadState load,FrameworkElement controls,string dragKey,List<string> list) {
        var line = new Border { Padding = new Thickness(0,10,0,10), BorderBrush = P("Edge"), BorderThickness = new Thickness(0,1,0,0), Background = Brushes.Transparent };
        var dock = new DockPanel();
        var lead = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0,0,12,0) };
        if (dragKey != null) {
            var grip = Glyph(Icons.Of("grip-vertical"),16,P("Faint")); grip.Cursor = Cursors.SizeAll; grip.ToolTip = T("modsDrag"); grip.Margin = new Thickness(-4,0,6,0);
            lead.Children.Add(grip);
        } else lead.Children.Add(new Border { Width = 18 });
        lead.Children.Add(new TextBlock { Text = order > 0 ? order.ToString("00") : "--", FontFamily = Theme.Pixel, FontSize = 14, Width = 30,
            Foreground = order > 0 ? P("AccentLine") : P("Faint"), VerticalAlignment = VerticalAlignment.Center });
        DockPanel.SetDock(lead,Dock.Left); dock.Children.Add(lead);
        DockPanel.SetDock(controls,Dock.Right); dock.Children.Add(controls);
        var words = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        var head = new WrapPanel();
        head.Children.Add(new TextBlock { Text = title, FontSize = 14, FontWeight = FontWeights.SemiBold, Foreground = P("Ink"), VerticalAlignment = VerticalAlignment.Center });
        if (info.Version != null) { var v = Text("v" + info.Version,12,P("Faint")); v.FontFamily = Mono; v.Margin = new Thickness(8,1,0,0); head.Children.Add(v); }
        if (load != null) { var tag = Badge(load.Tag,P(load.Tone + "Soft"),P(load.Tone == "Accent" ? "AccentLine" : load.Tone)); tag.Margin = new Thickness(10,0,0,0); tag.ToolTip = load.Text; head.Children.Add(tag); }
        words.Children.Add(head);
        var parts = new List<string> { file };
        if (info.Size != null) parts.Add(info.Size);
        if (info.Date != null) parts.Add(info.Date);
        var meta = Line(String.Join("  ·  ",parts),11.5,P("Muted")); meta.FontFamily = Mono; meta.Margin = new Thickness(0,3,0,0); meta.ToolTip = file;
        words.Children.Add(meta);
        if (state != null) { var s = Text(state,12.5,P("Faint")); s.Margin = new Thickness(0,3,0,0); words.Children.Add(s); }
        if (load != null && load.Text != null && load.Tone != "Accent") { var why = Text(load.Text,12.5,P(load.Tone)); why.Margin = new Thickness(0,3,0,0); words.Children.Add(why); }
        dock.Children.Add(words);
        line.Child = dock;
        if (dragKey != null && list != null) Reorderable(line,dragKey,list);
        return line;
    }
    Button OrderArrow(string glyph,string label,string name,bool enabled,Action act) {
        var b = Btn("",act,"IconStyle",glyph);
        b.MinHeight = 32; b.Width = 32; b.IsEnabled = enabled; b.ToolTip = T(label);
        AutomationProperties.SetName(b,T(label) + " " + name);
        return b;
    }
    const string DragFormat = "Kelvaroq.ModLine";
    void Reorderable(Border line,string key,List<string> list) {
        Point start = new Point(); bool armed = false;
        line.AllowDrop = true;
        line.PreviewMouseLeftButtonDown += (s,e) => { if (e.OriginalSource is DependencyObject && !(FindButton((DependencyObject)e.OriginalSource))) { start = e.GetPosition(line); armed = true; } };
        line.PreviewMouseLeftButtonUp += delegate { armed = false; };
        line.MouseMove += (s,e) => {
            if (!armed || e.LeftButton != MouseButtonState.Pressed) return;
            var at = e.GetPosition(line);
            if (Math.Abs(at.X - start.X) < 6 && Math.Abs(at.Y - start.Y) < 6) return;
            armed = false;
            line.Opacity = 0.55;
            DragDrop.DoDragDrop(line,new DataObject(DragFormat,key),DragDropEffects.Move);
            line.Opacity = 1;
        };
        line.DragOver += (s,e) => {
            if (!e.Data.GetDataPresent(DragFormat)) return;
            e.Effects = DragDropEffects.Move; e.Handled = true;
            line.BorderBrush = P("Accent"); line.BorderThickness = new Thickness(0,2,0,0);
        };
        line.DragLeave += delegate { line.BorderBrush = P("Edge"); line.BorderThickness = new Thickness(0,1,0,0); };
        line.Drop += (s,e) => {
            line.BorderBrush = P("Edge"); line.BorderThickness = new Thickness(0,1,0,0);
            var dragged = e.Data.GetData(DragFormat) as string;
            if (dragged == null) return;
            e.Handled = true;
            Guard(delegate {
                string from = dragged.Substring(dragged.IndexOf(':') + 1), to = key.Substring(key.IndexOf(':') + 1);
                if (dragged.Split(':')[0] != key.Split(':')[0]) return;
                int a = list.FindIndex(n => Files.Names.Equals(n,from)), b = list.FindIndex(n => Files.Names.Equals(n,to));
                if (a < 0 || b < 0 || a == b) return;
                string item = list[a]; list.RemoveAt(a); list.Insert(b,item);
                Persist(); RenderPage(false);
            });
        };
    }
    static bool FindButton(DependencyObject node) {
        for (var n = node; n != null; n = VisualTreeHelper.GetParent(n) ?? LogicalTreeHelper.GetParent(n)) {
            if (n is System.Windows.Controls.Primitives.ButtonBase) return true;
            if (n is Border && ((Border)n).AllowDrop) return false;
        }
        return false;
    }
    FrameworkElement ModsDropZone() {
        var zone = new Grid { Height = 64, Margin = new Thickness(0,12,0,4) };
        zone.Children.Add(new Border { Background = P("Field"), Opacity = 0.6 });
        zone.Children.Add(new Rectangle { Stroke = P("EdgeStrong"), StrokeThickness = 1.5, StrokeDashArray = new DoubleCollection { 5, 4 } });
        var row = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        row.Children.Add(Glyph("\uE896",17,P("AccentLine")));
        var t = Text(T("modsDrop"),13,P("Muted"),500); t.Margin = new Thickness(10,0,0,0); row.Children.Add(t);
        zone.Children.Add(row);
        return zone;
    }

    sealed class LoadNote { internal bool Loaded, Conflict; internal string Reason; }
    Dictionary<string,LoadNote> LastSessionLoads() {
        var notes = new Dictionary<string,LoadNote>(StringComparer.OrdinalIgnoreCase);
        if (demo) {
            notes["free-camera.dll"] = new LoadNote { Loaded = true };
            notes["loose-files.dll"] = new LoadNote { Loaded = false, Reason = "file missing from mods folder" };
            notes["scripthook.dll"] = new LoadNote { Loaded = true };
            notes["frame-counter.dll"] = new LoadNote { Loaded = true, Conflict = true };
            return notes;
        }
        string log = Path.Combine(home,"session.log");
        string[] lines;
        DateTime ended;
        try { if (!File.Exists(log)) return notes; lines = File.ReadAllLines(log); ended = File.GetLastWriteTimeUtc(log); }
        catch (Exception e) { if (e is IOException || e is UnauthorizedAccessException) return notes; throw; }
        var line = new Regex(@"^\s*(mod|host dll)\s+""?(.+?)""?\s+(loaded|did not load|refused|not found)\b:?(.*)$");
        var hooks = new List<string>();
        DateTime? began = null;
        var stamp = new Regex(@"\b(20\d\d-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z)");
        foreach (string raw in lines) {
            if (!began.HasValue) { var s = stamp.Match(raw); DateTime t; if (s.Success && DateTime.TryParse(s.Groups[1].Value,CultureInfo.InvariantCulture,DateTimeStyles.AdjustToUniversal | DateTimeStyles.AssumeUniversal,out t)) began = t; }
            var m = line.Match(raw);
            if (!m.Success) continue;
            string name = m.Groups[2].Value.Trim().Replace(@"\\",@"\"), verb = m.Groups[3].Value, rest = m.Groups[4].Value.Trim();
            if (m.Groups[1].Value == "host dll" && verb == "loaded") hooks.Add(name);
            name = Path.GetFileName(name);
            bool loaded = verb == "loaded" && !rest.Contains("no entry") && !rest.Contains("(refused");
            string reason = loaded ? null : (verb == "refused" ? rest : (verb + " " + rest)).Replace("; running without it","").Replace("; the title runs on","").Trim();
            notes[name] = new LoadNote { Loaded = loaded, Reason = String.IsNullOrEmpty(reason) ? verb : reason };
        }
        if (hooks.Count >= 2) foreach (string hook in hooks) {
            try {
                string shvi = Path.Combine(Path.GetDirectoryName(hook),"shvi.log");
                if (!File.Exists(shvi)) continue;
                DateTime written = File.GetLastWriteTimeUtc(shvi);
                if (written > ended.AddMinutes(1) || (began.HasValue && written < began.Value.AddSeconds(-5)) || (!began.HasValue && written < ended.AddHours(-12))) continue;
                string text = File.ReadAllText(shvi);
                if (text.Contains("tick hook failed") || text.Contains(" 0 raw hits") || text.Contains("tick needs the script_call detour")) {
                    LoadNote note;
                    if (notes.TryGetValue(Path.GetFileName(hook),out note)) note.Conflict = true;
                }
            } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is NotSupportedException)) throw; }
        }
        return notes;
    }
    LoadState LoadOf(Dictionary<string,LoadNote> loads,string name,bool hook) {
        LoadNote note;
        if (!loads.TryGetValue(name,out note)) return null;
        if (note.Conflict) return new LoadState { Tag = T("modsTagConflict"), Tone = "Amber", Text = T("modsStateConflict") };
        if (note.Loaded) return new LoadState { Tag = T("modsTagLoaded"), Tone = "Accent", Text = T("modsStateLoaded") };
        return new LoadState { Tag = T("modsTagRefused"), Tone = "Danger", Text = T("modsStateRefused",note.Reason) };
    }

    void AddModDialog() {
        if (demo || playing) return;
        var dialog = new Microsoft.Win32.OpenFileDialog { Filter = T("dllFilter") + "|*.dll", CheckFileExists = true, Multiselect = true, Title = T("modsAdd") };
        if (dialog.ShowDialog(this) != true) return;
        AddMods(dialog.FileNames);
    }
    void AddMods(IEnumerable<string> paths) {
        if (demo || playing) return;
        paths = paths.ToList();
        var dlls = paths.Where(p => File.Exists(p) && p.EndsWith(".dll",StringComparison.OrdinalIgnoreCase)).ToList();
        bool scripts = Mods.Scripts(paths);
        if (dlls.Count == 0) throw new Problem(scripts ? "modsAsi" : "modsNotDll");
        string folder = ModsFolder;
        Files.NoLinks(folder); Directory.CreateDirectory(folder);
        foreach (string source in dlls) {
            string name = Path.GetFileName(source), dest = Path.Combine(folder,name);
            if (!Mods.ValidName(name)) throw new Problem("modsNotDll");
            if (Files.Names.Equals(Path.GetFullPath(source),Path.GetFullPath(dest))) continue;
            if (File.Exists(dest)) {
                string from = source;
                Ask(T("modsReplaceTitle",name),T("modsReplaceBody"),T("modsReplace"),delegate {
                    SetAside(dest); File.Copy(from,dest); Added(name);
                });
                continue;
            }
            File.Copy(source,dest);
            Added(name);
        }
        if (scripts) throw new Problem("modsAsi");
    }
    void Added(string name) {
        RenderPage(false);
        var list = ModList(modsGame);
        Button enable = null;
        if (ModsEditable && !list.Contains(name,Files.Names))
            enable = Btn(T("modsEnable"),delegate { Mods.Toggle(list,name,true); Persist(); RenderPage(false); },"Primary","\uE73E");
        Toast(T("modsAdded",name),T("modsAddedBody"),"success",enable);
    }
    void AddHookDialog() {
        if (demo || playing || !ModsEditable) return;
        var dialog = new Microsoft.Win32.OpenFileDialog { Filter = T("dllFilter") + "|*.dll", CheckFileExists = true, Multiselect = false, Title = T("addScriptHook") };
        if (dialog.ShowDialog(this) != true) return;
        string path = Path.GetFullPath(dialog.FileName);
        if (!Preferences.HookPath(path)) throw new Problem("scriptHookRefused");
        var hooks = HookList(modsGame);
        if (!hooks.Contains(path,StringComparer.OrdinalIgnoreCase)) { hooks.Add(path); Persist(); }
        RenderPage(false);
    }
    void RemoveMod(ModFile file) {
        if (demo || playing) return;
        Ask(T("modsRemoveTitle",file.Name),T("modsRemoveBody"),T("modsRemove"),delegate {
            SetAside(file.Path);
            Mods.Toggle(prefs.mods,file.Name,false);
            foreach (var g in prefs.library) if (g.mods != null) Mods.Toggle(g.mods,file.Name,false);
            Persist(); RenderPage(false);
        },true);
    }
    void SetAside(string path) {
        Directory.CreateDirectory(RemovedFolder);
        string dest = Path.Combine(RemovedFolder,Path.GetFileName(path));
        if (File.Exists(dest)) dest = Path.Combine(RemovedFolder,Path.GetFileNameWithoutExtension(path) + "-" + DateTime.Now.ToString("yyyyMMdd-HHmmss",CultureInfo.InvariantCulture) + ".dll");
        File.Move(path,dest);
    }
    void RestoreMod(ModFile file) {
        if (demo || playing) return;
        string dest = Path.Combine(ModsFolder,file.Name);
        if (File.Exists(dest)) {
            Ask(T("modsReplaceTitle",file.Name),T("modsReplaceBody"),T("modsReplace"),delegate { SetAside(dest); File.Move(file.Path,dest); RenderPage(false); });
            return;
        }
        File.Move(file.Path,dest);
        RenderPage(false);
    }
    void OpenModsFolder() {
        if (demo) return;
        string folder = ModsFolder;
        Files.NoLinks(folder); Directory.CreateDirectory(folder); Reveal(folder);
    }
    int ModsOn { get { return prefs.mods.Count + prefs.scriptHooks.Count; } }
}
}
