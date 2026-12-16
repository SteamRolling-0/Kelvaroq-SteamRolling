// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    ChangelogFile changelog;
    string newsQuery = "";
    readonly HashSet<string> newsOpen = new HashSet<string>();
    bool Preview { get { return Preferences.PreviewChannel(prefs.channel); } }

    ChangelogFile News {
        get {
            if (demo) return DemoChangelog();
            if (changelog == null) try { changelog = Changelog.Cached(home,Preview); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
            return changelog;
        }
    }
    string GroupName(string group) { return T("newsGroup_" + group); }

    FrameworkElement NewsPage() {
        var body = Page();
        PageTitle(body,T("news"),null);
        var search = new TextBox { Style = S("FieldStyle"), Tag = T("newsSearch"), Text = newsQuery, Width = 420, HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(0,18,0,18) };
        AutomationProperties.SetName(search,T("newsSearch"));
        var list = new StackPanel();
        Action fill = delegate { NewsList(list); };
        search.TextChanged += delegate { newsQuery = search.Text ?? ""; fill(); };
        body.Children.Add(search);
        body.Children.Add(list);
        fill();
        return Scroll(body);
    }
    void NewsList(StackPanel list) {
        list.Children.Clear();
        var file = News;
        if (file == null || file.releases == null || file.releases.Count == 0) {
            Card(list,T("newsNone"),T("newsNoneHint"));
            return;
        }
        string q = newsQuery.Trim();
        bool first = true;
        foreach (var r in file.releases) {
            var notes = Changelog.In(r.notes,locale.Code);
            var high = Changelog.In(r.highlights,locale.Code);
            var groups = Changelog.Groups.Select(g => new { g, items = (notes == null ? null : notes.Group(g)) ?? new List<string>() })
                .Select(x => new { x.g, items = q.Length == 0 ? x.items : x.items.Where(i => i.IndexOf(q,StringComparison.CurrentCultureIgnoreCase) >= 0).ToList() })
                .Where(x => x.items.Count > 0).ToList();
            bool titleMatch = q.Length > 0 && ((high != null && high.title != null && high.title.IndexOf(q,StringComparison.CurrentCultureIgnoreCase) >= 0) || r.version.IndexOf(q,StringComparison.OrdinalIgnoreCase) >= 0);
            if (q.Length > 0 && groups.Count == 0 && !titleMatch) continue;
            bool open = q.Length > 0 || newsOpen.Contains(r.version) || (first && !newsOpen.Contains("-" + r.version));
            first = false;
            var card = Card(list,null,null);
            var head = new DockPanel();
            string version = r.version;
            var toggle = Btn("",delegate {
                if (open) { newsOpen.Remove(version); newsOpen.Add("-" + version); } else { newsOpen.Add(version); newsOpen.Remove("-" + version); }
                NewsList(list);
            },"Ghost",open ? "" : "");
            toggle.MinHeight = 30; toggle.Width = 34; toggle.Padding = new Thickness(0);
            AutomationProperties.SetName(toggle,T(open ? "newsCollapse" : "newsExpand") + " " + version);
            DockPanel.SetDock(toggle,Dock.Right); head.Children.Add(toggle);
            var line = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
            line.Children.Add(Heading("v" + r.version,17,P("Ink")));
            if (r.version == Product.Version) { var cur = Badge(T("newsInstalled"),P("AccentSoft"),P("AccentLine")); cur.Margin = new Thickness(10,0,0,0); line.Children.Add(cur); }
            DateTime date;
            if (DateTime.TryParse(r.date,System.Globalization.CultureInfo.InvariantCulture,System.Globalization.DateTimeStyles.AssumeUniversal,out date)) {
                var d = Text(date.ToString("D",locale.Culture),12.5,P("Faint")); d.Margin = new Thickness(12,2,0,0); line.Children.Add(d);
            }
            head.Children.Add(line);
            card.Children.Add(head);
            if (high != null && !String.IsNullOrEmpty(high.title)) { var t = Text(high.title,13.5,P("Muted")); t.Margin = new Thickness(0,4,0,0); card.Children.Add(t); }
            if (!open) continue;
            foreach (var grp in groups) {
                var name = Text(GroupName(grp.g),12.5,P(grp.g == "known" ? "Amber" : "AccentLine"),700); name.Margin = new Thickness(0,14,0,4); card.Children.Add(name);
                foreach (string item in grp.items) card.Children.Add(Bullet(item));
            }
        }
        if (list.Children.Count == 0) Card(list,T("newsNoMatch"),null);
    }
    FrameworkElement Bullet(string text) {
        var row = new DockPanel { Margin = new Thickness(2,3,0,3) };
        var dot = new TextBlock { Text = "•", Foreground = P("Faint"), Margin = new Thickness(0,0,10,0), FontSize = 13.5 };
        DockPanel.SetDock(dot,Dock.Left); row.Children.Add(dot);
        row.Children.Add(Text(text,13.5,P("Ink")));
        return row;
    }

    void ShowWhatsNew(bool atStart) {
        if (demo || prefs.whatsNewOff || prefs.whatsNewSeen == Product.Version) return;
        if (page == "setup" || prefs.library.Count == 0) { prefs.whatsNewSeen = Product.Version; Guard(Persist); return; }
        var file = News;
        var release = file == null || file.releases == null ? null : file.releases.FirstOrDefault(r => r.version == Product.Version);
        if (release == null) return;
        prefs.whatsNewSeen = Product.Version; Guard(Persist);
        WhatsNewCard(release);
    }
    void WhatsNewCard(ChangelogRelease r) {
        var high = Changelog.In(r.highlights,locale.Code);
        var shade = new Grid { Background = P("Shade") };
        var card = new Grid { Width = 560, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        var face = DialogFace(card,new Thickness(0),true);
        var stack = new StackPanel();
        var text = new StackPanel { Margin = new Thickness(28,24,28,22) };
        var eyebrow = Text(T("whatsNewEyebrow","v" + r.version).ToUpper(locale.Culture),11.5,P("AccentLine"),700); text.Children.Add(eyebrow);
        var title = Heading(high != null && !String.IsNullOrEmpty(high.title) ? high.title : T("whatsNewTitle","v" + r.version),22,P("Ink"));
        title.Margin = new Thickness(0,8,0,12); text.Children.Add(title);
        foreach (string item in (high == null || high.items == null ? new List<string>() : high.items).Take(6)) text.Children.Add(Bullet(item));
        var off = new DockPanel { Margin = new Thickness(0,16,0,0) };
        var sw = Switch(T("whatsNewOff"),prefs.whatsNewOff,true,on => { prefs.whatsNewOff = on; if (!demo) Guard(Persist); });
        DockPanel.SetDock(sw,Dock.Right); off.Children.Add(sw);
        var label = Text(T("whatsNewOff"),13,P("Muted")); label.VerticalAlignment = VerticalAlignment.Center; off.Children.Add(label);
        text.Children.Add(off);
        var actions = new WrapPanel { Margin = new Thickness(0,18,0,0) };
        Action close = delegate { overlay.Children.Remove(shade); };
        var ok = Btn(T("ok"),delegate { close(); },"Primary"); ok.Margin = new Thickness(0,0,10,0); ok.MinWidth = 90;
        actions.Children.Add(ok);
        actions.Children.Add(Btn(T("whatsNewAll"),delegate { close(); Go("news"); },"Ghost",GlyphOf(0xE8F1)));
        text.Children.Add(actions);
        stack.Children.Add(text);
        card.Children.Add(face); FitDialog(card,face,stack,actions);
        shade.Children.Add(card);
        shade.MouseDown += (s,e) => { if (e.OriginalSource == shade) close(); };
        shade.KeyDown += (s,e) => { if (e.Key == Key.Escape) { close(); e.Handled = true; } };
        overlay.Children.Add(shade);
        Motion.Enter(card,14);
        ok.Focus();
    }

    ChangelogFile DemoChangelog() {
        Func<string,string,string,string[],string[],string[],string[],ChangelogRelease> make = (v,date,title,nw,imp,fix,known) => new ChangelogRelease {
            version = v, date = date, channel = "testers",
            highlights = new Dictionary<string,ChangelogHighlights> { { locale.Code, new ChangelogHighlights { title = title, items = nw.Concat(imp).Take(5).ToList() } } },
            notes = new Dictionary<string,ChangelogNotes> { { locale.Code, new ChangelogNotes { @new = nw.ToList(), improved = imp.ToList(), @fixed = fix.ToList(), known = known.ToList() } } } };
        return new ChangelogFile { format = "kelvaroq-changelog", version = 1, product = "kelvaroq", channel = "testers", releases = new List<ChangelogRelease> {
            make(Product.Version,"2026-12-07",T("demoNewsTitle1"),T("demoNewsNew1").Split('|'),T("demoNewsImproved1").Split('|'),T("demoNewsFixed1").Split('|'),T("demoNewsKnown1").Split('|')),
            make("0.3.1-test.8","2026-12-06",T("demoNewsTitle2"),T("demoNewsNew2").Split('|'),T("demoNewsImproved2").Split('|'),T("demoNewsFixed2").Split('|'),new string[0]),
            make("0.3.1-test.7","2026-12-06",T("demoNewsTitle3"),T("demoNewsNew3").Split('|'),new string[0],T("demoNewsFixed3").Split('|'),new string[0]) } };
    }
}
}
