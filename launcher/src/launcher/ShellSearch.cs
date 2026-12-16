// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;

namespace Kelvaroq {
internal sealed partial class Shell {
    sealed class SearchRow {
        internal FrameworkElement Row; internal Panel Card; internal string Caption; internal List<string> Texts;
        internal int Category; internal bool Advanced; internal TextBlock Name;
    }
    sealed class SearchGroup { internal FrameworkElement Head; internal Panel Panel; internal List<SearchRow> Rows; }
    string settingsQuery = "";
    TextBox settingsSearch;
    TextBlock searchCount, searchHint, searchNone;
    FrameworkElement settingsTabs;
    List<SearchGroup> searchGroups;
    List<SearchRow> searchRows;
    string searchKeyNext;
    bool padLast, padSending;
    List<SearchRow> gameRows;
    StackPanel gameResults;
    FrameworkElement gameResultsCard;
    TextBlock gameResultsTitle;
    Grid gameSearchBody;
    int searchCategory;
    Panel searchAdvancedPanel;

    internal static string Fold(string text) {
        if (String.IsNullOrEmpty(text)) return "";
        var plain = new StringBuilder();
        foreach (char c in text.Normalize(NormalizationForm.FormD))
            if (CharUnicodeInfo.GetUnicodeCategory(c) != UnicodeCategory.NonSpacingMark) plain.Append(c);
        return plain.ToString().Normalize(NormalizationForm.FormC).ToLowerInvariant();
    }
    static readonly Regex NotWord = new Regex(@"[^\p{L}\p{Nd}]+",RegexOptions.Compiled);
    internal static bool SearchMatches(string query,IEnumerable<string> texts) {
        var asked = NotWord.Split(Fold(query)).Where(w => w.Length > 0).ToList();
        if (asked.Count == 0) return true;
        var words = new List<string>();
        foreach (var t in texts ?? new string[0]) words.AddRange(NotWord.Split(Fold(t)).Where(w => w.Length > 0));
        return asked.All(q => words.Any(w => w.StartsWith(q,StringComparison.Ordinal)));
    }
    internal static bool OpensSearch(bool ctrl,Key key,string typed,bool inTextField) {
        return (ctrl && key == Key.F) || (typed == "/" && !inTextField);
    }
    internal string SearchHintFor(bool pad,bool typing) { return !typing ? "" : pad ? "Ⓑ" : T("search.escHint"); }

    static Locale englishLocale;
    static Locale English { get { return englishLocale ?? (englishLocale = new Locale("en","en")); } }
    Dictionary<string,string> textKeys, menuTextKeys;
    string textKeysOf;
    static string Get(Dictionary<string,string> table,string key) { string v; return key != null && table != null && table.TryGetValue(key,out v) ? v : null; }
    string KeyOf(string text,bool menu) {
        if (String.IsNullOrEmpty(text)) return null;
        if (textKeys == null || textKeysOf != locale.Code) {
            textKeysOf = locale.Code;
            textKeys = new Dictionary<string,string>();
            foreach (var pair in locale.Strings) if (!textKeys.ContainsKey(pair.Value)) textKeys[pair.Value] = pair.Key;
            menuTextKeys = new Dictionary<string,string>();
            foreach (var pair in GameMenu.Texts(locale.Code)) if (!menuTextKeys.ContainsKey(pair.Value)) menuTextKeys[pair.Value] = pair.Key;
        }
        string key; return (menu ? menuTextKeys : textKeys).TryGetValue(text,out key) ? key : null;
    }
    List<string> SearchTexts(string caption,string detail,string setting) {
        var texts = new List<string> { caption, detail };
        var en = English.Strings;
        string key = KeyOf(caption,false), help = KeyOf(detail,false);
        if (key != null) { texts.Add(Get(en,key)); texts.Add(Get(locale.Strings,"search." + key)); texts.Add(Get(en,"search." + key)); }
        if (help != null) texts.Add(Get(en,help));
        var menuMine = GameMenu.Texts(locale.Code); var menuEn = GameMenu.Texts("en");
        string mkey = KeyOf(caption,true), mhelp = KeyOf(detail,true);
        if (mkey != null) texts.Add(Get(menuEn,mkey));
        if (mhelp != null) texts.Add(Get(menuEn,mhelp));
        if (setting == null && mkey != null) {
            var m = Regex.Match(mkey,@"^title\.([a-z0-9_]+)\.label$");
            setting = m.Success ? m.Groups[1].Value : mkey;
        }
        if (setting != null) {
            var s = GameMenu.Settings.FirstOrDefault(x => x.Key == setting);
            if (s != null) { texts.Add(GameMenu.Label(s,"en",false)); texts.Add(s.About); }
            foreach (var k in new[]{ "search." + setting, mkey == null ? null : "search." + mkey }) { if (k == null) continue; texts.Add(Get(menuMine,k)); texts.Add(Get(menuEn,k)); }
        }
        return texts.Where(t => !String.IsNullOrEmpty(t)).ToList();
    }
    void RegisterSearchRow(Panel card,FrameworkElement row,string caption,string detail,TextBlock name = null,Panel head = null) {
        string setting = searchKeyNext; searchKeyNext = null;
        if (searchRows == null) return;
        bool advanced = searchAdvancedPanel != null && card == searchAdvancedPanel;
        if (advanced && head != null) {
            var tag = Badge(M("menu.advanced"),P("Hover"),P("Faint")); tag.Margin = new Thickness(8,0,0,0);
            head.Children.Add(tag);
        }
        searchRows.Add(new SearchRow { Row = row, Card = card, Caption = caption, Texts = SearchTexts(caption,detail,setting), Category = searchCategory,
            Advanced = advanced, Name = name });
    }

    bool SearchablePage { get { return page == "settings" || (page == "details" && detailsTab == "settings"); } }
    UIElement SettingsSearchBar() {
        var bar = new DockPanel { LastChildFill = false, Margin = new Thickness(0,16,0,0) };
        settingsSearch = new TextBox { Style = S("FieldStyle"), Tag = T("search.title"), Text = settingsQuery, Width = 340 };
        AutomationProperties.SetName(settingsSearch,T("search.title"));
        settingsSearch.TextChanged += delegate { Guard(delegate { SearchChanged(settingsSearch.Text); }); };
        settingsSearch.GotKeyboardFocus += delegate { UpdateSearchHint(); };
        settingsSearch.LostKeyboardFocus += delegate { UpdateSearchHint(); };
        bar.Children.Add(settingsSearch);
        searchCount = Text("",13,P("Muted"),600); searchCount.Margin = new Thickness(12,0,0,0); searchCount.VerticalAlignment = VerticalAlignment.Center;
        bar.Children.Add(searchCount);
        searchHint = Text("",12.5,P("Faint")); searchHint.Margin = new Thickness(12,0,0,0); searchHint.VerticalAlignment = VerticalAlignment.Center;
        bar.Children.Add(searchHint);
        UpdateSearchHint();
        return bar;
    }
    void UpdateSearchHint() {
        if (searchHint == null || settingsSearch == null) return;
        searchHint.Text = SearchHintFor(padLast,settingsSearch.IsKeyboardFocused && settingsSearch.Text.Length > 0);
    }
    void OpenSettingsSearch(bool fromPad) {
        if (!SearchablePage || settingsSearch == null) return;
        padLast = fromPad;
        settingsSearch.Focus(); settingsSearch.SelectAll();
        if (fromPad && !demo) {
            try {
                string tip = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonProgramFiles),"microsoft shared","ink","TabTip.exe");
                if (File.Exists(tip)) Process.Start(new ProcessStartInfo(tip) { UseShellExecute = true });
            } catch (Exception e) { if (!(e is System.ComponentModel.Win32Exception || e is InvalidOperationException)) throw; }
        }
        UpdateSearchHint();
    }
    internal string SearchEscape() {
        if (settingsSearch != null && settingsSearch.Text.Length > 0) { settingsSearch.Text = ""; UpdateSearchHint(); return "cleared"; }
        if (stage != null) Keyboard.Focus(stage);
        UpdateSearchHint();
        return "closed";
    }
    void SearchChanged(string text) {
        string before = settingsQuery;
        settingsQuery = (text ?? "").Trim();
        if (settingsTabs != null) settingsTabs.Visibility = settingsQuery.Length > 0 ? Visibility.Collapsed : Visibility.Visible;
        bool built = page == "details" ? gameRows != null : searchGroups != null;
        if (settingsQuery.Length == 0) {
            searchGroups = null; gameRows = null;
            if (before.Length > 0 && sectionHost != null) sectionHost.Child = Section();
            if (searchCount != null) searchCount.Text = "";
        } else if (!built || before.Length == 0) { if (sectionHost != null) sectionHost.Child = Section(); }
        else ApplySettingsSearch();
        UpdateSearchHint();
    }

    List<KeyValuePair<string,Action<Panel>>> SearchSources() {
        var list = new List<KeyValuePair<string,Action<Panel>>>();
        foreach (var s in Sections()) {
            if (s == "about") continue;
            string one = s;
            list.Add(new KeyValuePair<string,Action<Panel>>(T("section_" + one),p => BuildSection(one,p)));
        }
        return list;
    }
    FrameworkElement SearchView() {
        var view = new StackPanel();
        searchNone = Text(T("search.none"),14,P("Muted")); searchNone.Margin = new Thickness(2,4,0,12);
        view.Children.Add(searchNone);
        searchGroups = new List<SearchGroup>();
        string kept = section; int keptPage = gamePage;
        try {
            foreach (var source in SearchSources()) {
                var panel = new Columns();
                searchRows = new List<SearchRow>();
                source.Value(panel);
                var head = Heading(source.Key,19,P("Ink")); head.Margin = new Thickness(2,8,0,12);
                view.Children.Add(head); view.Children.Add(panel);
                searchGroups.Add(new SearchGroup { Head = head, Panel = panel, Rows = searchRows });
            }
        } finally { searchRows = null; searchKeyNext = null; section = kept; gamePage = keptPage; recoDiff = null; }
        ApplySettingsSearch();
        return view;
    }
    static FrameworkElement TopOf(DependencyObject e,DependencyObject root) {
        while (e != null) {
            var up = LogicalTreeHelper.GetParent(e) ?? System.Windows.Media.VisualTreeHelper.GetParent(e);
            if (up == root) return e as FrameworkElement;
            e = up;
        }
        return null;
    }
    internal int ApplySettingsSearch() {
        if (page == "details" && gameRows != null) return ApplyGameSearch();
        int found = 0;
        if (searchGroups == null) return 0;
        foreach (var group in searchGroups) {
            int hits = 0;
            var shown = new HashSet<FrameworkElement>();
            var rows = new HashSet<FrameworkElement>(group.Rows.Select(r => r.Row));
            foreach (var card in group.Rows.Select(r => r.Card).Distinct())
                foreach (UIElement child in card.Children) if (!rows.Contains(child as FrameworkElement)) child.Visibility = Visibility.Collapsed;
            foreach (var row in group.Rows) {
                bool hit = SearchMatches(settingsQuery,row.Texts);
                row.Row.Visibility = hit ? Visibility.Visible : Visibility.Collapsed;
                if (!hit) continue;
                hits++;
                var top = TopOf(row.Card,group.Panel);
                if (top != null) shown.Add(top);
            }
            foreach (UIElement child in group.Panel.Children) child.Visibility = shown.Contains(child as FrameworkElement) ? Visibility.Visible : Visibility.Collapsed;
            group.Head.Visibility = group.Panel.Visibility = hits > 0 ? Visibility.Visible : Visibility.Collapsed;
            found += hits;
        }
        if (searchCount != null) searchCount.Text = found > 0 ? found.ToString(locale.Culture) : "";
        if (searchNone != null) searchNone.Visibility = found == 0 ? Visibility.Visible : Visibility.Collapsed;
        return found;
    }
    internal List<string> SearchFound() {
        if (page == "details" && gameRows != null) return gameRows.Where(r => r.Row.Parent != null).Select(r => r.Caption).ToList();
        return searchGroups == null ? new List<string>() : searchGroups.SelectMany(g => g.Rows).Where(r => r.Row.Visibility == Visibility.Visible).Select(r => r.Caption).ToList();
    }

    FrameworkElement GameSearchField() {
        var frame = new Border { Width = 360, MinHeight = 40, Background = P("Field"), BorderThickness = new Thickness(1) };
        var dock = new DockPanel { Margin = new Thickness(12,0,6,0) };
        var icon = Glyph(Icons.Of("search"),16,P("Muted")); icon.Margin = new Thickness(0,0,10,0); icon.VerticalAlignment = VerticalAlignment.Center;
        DockPanel.SetDock(icon,Dock.Left); dock.Children.Add(icon);
        var keys = KeyCap("Ctrl F"); keys.Margin = new Thickness(8,0,6,0); keys.VerticalAlignment = VerticalAlignment.Center;
        var clear = Btn("",null,"IconStyle",Icons.Of("x"));
        clear.MinWidth = 28; clear.MinHeight = 28; clear.ToolTip = M("menu.hint.clear"); AutomationProperties.SetName(clear,M("menu.hint.clear"));
        var right = new Grid { VerticalAlignment = VerticalAlignment.Center };
        right.Children.Add(keys); right.Children.Add(clear);
        DockPanel.SetDock(right,Dock.Right); dock.Children.Add(right);
        settingsSearch = new TextBox { Style = BareField(), Tag = T("search.title"), Text = settingsQuery, VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetName(settingsSearch,T("search.title"));
        dock.Children.Add(settingsSearch);
        frame.Child = dock;
        var box = settingsSearch;
        Action look = delegate {
            bool typed = box.Text.Length > 0;
            keys.Visibility = typed || box.IsKeyboardFocused ? Visibility.Collapsed : Visibility.Visible;
            clear.Visibility = typed ? Visibility.Visible : Visibility.Collapsed;
            frame.BorderBrush = P(box.IsKeyboardFocused ? "Focus" : typed ? "AccentEdge" : "EdgeStrong");
        };
        clear.Click += delegate { Guard(delegate { box.Text = ""; box.Focus(); }); };
        box.TextChanged += delegate { Guard(delegate { SearchChanged(box.Text); }); look(); };
        box.GotKeyboardFocus += delegate { look(); };
        box.LostKeyboardFocus += delegate { look(); };
        searchCount = null; searchHint = null;
        look();
        return frame;
    }
    static Style bareField;
    static Style BareField() {
        return bareField ?? (bareField = (Style)System.Windows.Markup.XamlReader.Parse(
            "<Style xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation' xmlns:x='http://schemas.microsoft.com/winfx/2006/xaml' TargetType='TextBox'>" +
            "<Setter Property='FocusVisualStyle' Value='{x:Null}'/><Setter Property='Foreground' Value='{DynamicResource Ink}'/>" +
            "<Setter Property='CaretBrush' Value='{DynamicResource Ink}'/><Setter Property='SelectionBrush' Value='{DynamicResource AccentLine}'/>" +
            "<Setter Property='FontSize' Value='14'/><Setter Property='Template'><Setter.Value><ControlTemplate TargetType='TextBox'><Grid Background='Transparent'>" +
            "<TextBlock x:Name='Hint' Text='{TemplateBinding Tag}' Foreground='{DynamicResource Faint}' VerticalAlignment='Center' Margin='2,0,0,0'" +
            " IsHitTestVisible='False' Visibility='Collapsed' TextTrimming='CharacterEllipsis'/>" +
            "<ScrollViewer x:Name='PART_ContentHost' VerticalAlignment='Center' Focusable='False' HorizontalScrollBarVisibility='Hidden' VerticalScrollBarVisibility='Hidden'/>" +
            "</Grid><ControlTemplate.Triggers><Trigger Property='Text' Value=''><Setter TargetName='Hint' Property='Visibility' Value='Visible'/></Trigger>" +
            "</ControlTemplate.Triggers></ControlTemplate></Setter.Value></Setter></Style>"));
    }
    FrameworkElement GameSearchView() {
        var g = CurrentGraphics(); bool edit = !g.ReadOnly;
        consoleValues = demo ? DemoConsoleValues() : current != null ? ConsoleValues.Take(TitleHome(current)) : null;
        RecoBegin(g);
        GameHead(g,edit);
        gameRows = new List<SearchRow>();
        int kept = gamePage;
        try {
            searchRows = gameRows; NextChangedRows();
            for (int n = 0; n < GameMenu.Tabs.Length - 1; n++) {
                var card = new StackPanel(); var adv = new StackPanel();
                searchCategory = n; searchAdvancedPanel = adv;
                PageRows(n,card,adv,g,edit);
            }
        } finally { searchRows = null; searchKeyNext = null; searchAdvancedPanel = null; recoDiff = null; gamePage = kept; }
        var view = new StackPanel();
        gameResultsTitle = Heading("",20,P("Ink")); gameResultsTitle.Margin = new Thickness(0,4,0,0);
        view.Children.Add(gameResultsTitle);
        var holder = new StackPanel { Margin = new Thickness(0,14,0,0) };
        view.Children.Add(holder);
        gameResults = Card(holder,null);
        gameResultsCard = (FrameworkElement)holder.Children[0];
        gameSearchBody = GameBody(new StackPanel(),view);
        ApplyGameSearch();
        return gameSearchBody;
    }
    int ApplyGameSearch() {
        var counts = new int[GameMenu.Tabs.Length];
        foreach (var r in gameRows) { var parent = r.Row.Parent as Panel; if (parent != null) parent.Children.Remove(r.Row); }
        gameResults.Children.Clear();
        int found = 0;
        for (int n = 0; n < GameMenu.Tabs.Length; n++) {
            var hits = gameRows.Where(r => r.Category == n && SearchMatches(settingsQuery,r.Texts)).ToList();
            counts[n] = hits.Count;
            if (hits.Count == 0) continue;
            Kicker(gameResults,M(GameMenu.Tabs[n]),true);
            foreach (var r in hits) {
                if (!AfterKicker(gameResults)) gameResults.Children.Add(Separator());
                if (r.Name != null) ShowFound(r.Name,r.Caption,settingsQuery);
                gameResults.Children.Add(r.Row);
            }
            found += hits.Count;
        }
        foreach (var r in gameRows) r.Row.Visibility = r.Row.Parent != null ? Visibility.Visible : Visibility.Collapsed;
        gameResultsTitle.Text = found == 0 ? T("search.none") : found == 1 ? M("search.results_one") : GameMenu.Format(M("search.results"),found.ToString(locale.Culture));
        gameResultsCard.Visibility = found > 0 ? Visibility.Visible : Visibility.Collapsed;
        var column = CategoryColumn(counts);
        gameSearchBody.Children.RemoveAt(0);
        column.VerticalAlignment = VerticalAlignment.Top;
        gameSearchBody.Children.Insert(0,column);
        return found;
    }
    void ShowFound(TextBlock name,string caption,string query) {
        var marks = FoundLetters(caption,query);
        if (marks == null) { name.Text = caption; return; }
        name.Inlines.Clear();
        int at = 0;
        while (at < caption.Length) {
            int end = at;
            while (end < caption.Length && marks[end] == marks[at]) end++;
            var run = new System.Windows.Documents.Run(caption.Substring(at,end - at));
            if (marks[at]) run.Foreground = P("AccentLine");
            name.Inlines.Add(run);
            at = end;
        }
    }
    internal static bool[] FoundLetters(string text,string query) {
        if (String.IsNullOrEmpty(text)) return null;
        string folded = Fold(text);
        if (folded.Length != text.Length) return null;
        var marks = new bool[text.Length];
        bool any = false;
        foreach (string w in NotWord.Split(Fold(query)).Where(x => x.Length > 0))
            for (int i = 0; i + w.Length <= folded.Length; i++) {
                bool start = i == 0 || !Char.IsLetterOrDigit(folded[i - 1]);
                if (!start || String.CompareOrdinal(folded,i,w,0,w.Length) != 0) continue;
                for (int k = 0; k < w.Length; k++) marks[i + k] = true;
                any = true;
            }
        return any ? marks : null;
    }
}
}
