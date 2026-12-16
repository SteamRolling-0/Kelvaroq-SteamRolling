// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    const string RefreshTest = "ModsEmptyRefreshDiscoversFirstFile";
    static void CheckModRefresh(bool ok,string reason) {
        if (!ok) throw new InvalidOperationException(RefreshTest + ": " + reason);
    }

    internal static void ModsEmptyRefreshDiscoversFirstFile(string root) {
        UiContext();
        string profile = Environment.GetEnvironmentVariable("KELVAROQ_PROFILE_DIR");
        string previous = Environment.GetEnvironmentVariable(ModsEmptyRefreshSwitch);
        bool still = Motion.Still;
        try {
            Motion.Still = true;
            Environment.SetEnvironmentVariable(ModsEmptyRefreshSwitch,null);
            CheckModRefresh(ModsEmptyRefreshEnabled,"refresh disabled by default");
            Environment.SetEnvironmentVariable(ModsEmptyRefreshSwitch,"1");
            CheckModRefresh(ModsEmptyRefreshEnabled,"switch did not enable refresh");
            Console.WriteLine(RefreshTest + ": default=1 enabled=1");
            foreach (string scope in new[]{"common","own","inherited"}) {
                Environment.SetEnvironmentVariable(ModsEmptyRefreshSwitch,null);
                string folder = Directory.CreateDirectory(Path.Combine(root,scope)).FullName;
                Environment.SetEnvironmentVariable("KELVAROQ_PROFILE_DIR",folder);
                CheckModRefresh(Product.ProfileDir == folder && Mods.Folders().Single() == Path.Combine(folder,"Local","Kelvaroq","mods"),
                    "profile isolation");
                var p = new Preferences { onboarded = true, modsGuideSeen = true, lastVersion = Product.Version,
                    language = "fr", data = Path.Combine(folder,"data"), cache = Path.Combine(folder,"cache") };
                var shell = ShellIn(Directory.CreateDirectory(Path.Combine(folder,"settings")).FullName,p);
                try { shell.CheckFirstMod(scope); }
                finally { shell.Close(); }
                Console.WriteLine(RefreshTest + ": " + scope + " empty, first file off, second click, rollback");
            }
            CheckModsCaptureLayout(root);
        } finally {
            Motion.Still = still;
            Environment.SetEnvironmentVariable(ModsEmptyRefreshSwitch,previous);
            Environment.SetEnvironmentVariable("KELVAROQ_PROFILE_DIR",profile);
        }
    }

    void CheckFirstMod(string scope) {
        var game = new GameEntry { title = "Sample", ownMods = scope == "own", mods = new List<string>(), scriptHooks = new List<string>() };
        prefs.library.Add(game);
        var selected = scope == "common" ? null : game;
        var other = game.ownMods ? prefs.mods : game.mods;
        var order = new[]{"second.dll","before.dll"};
        other.AddRange(order);
        view = new Size(960,1500);
        Go("mods");
        Func<ComboBox> picker = () => LogicalAll<ComboBox>(stage).Single(c => NameOf(c) == T("modsScope"));
        if (selected != null) picker().SelectedIndex = 1;
        Action checkScope = delegate {
            CheckModRefresh(page == "mods" && navigation["mods"].IsChecked == true && modsGame == selected
                && picker().SelectedIndex == (selected == null ? 0 : 1)
                && game.ownMods == (scope == "own"),"selection changed");
            CheckModRefresh(ModList(selected).Count == 0 && (game.ownMods ? prefs.mods : game.mods).SequenceEqual(order) && prefs.scriptHooks.Count == 0
                && game.scriptHooks.Count == 0,"lists changed");
        };
        var refresh = CheckModsActions(true,true);
        ClickModRefresh(refresh);
        checkScope();
        Environment.SetEnvironmentVariable(ModsEmptyRefreshSwitch,"0");
        RenderPage(false);
        CheckModsActions(true,false);
        Environment.SetEnvironmentVariable(ModsEmptyRefreshSwitch,"1");
        RenderPage(false);
        refresh = CheckModsActions(true,true);
        const string file = "first.dll";
        string path = Path.Combine(Directory.CreateDirectory(ModsFolder).FullName,file);
        using (File.Open(path,FileMode.CreateNew,FileAccess.Write)) {}
        var written = File.GetLastWriteTimeUtc(path);
        for (int click = 0; click < 3; click++) {
            if (click == 2) {
                Environment.SetEnvironmentVariable(ModsEmptyRefreshSwitch,"0");
                RenderPage(false);
                refresh = CheckModsActions(false,true);
            }
            ClickModRefresh(refresh);
            checkScope();
            refresh = CheckModsActions(false,true);
            var toggle = Below<CheckBox>(stage).Single(c => NameOf(c) == file);
            var remove = Below<Button>(stage).Single(b => NameOf(b) == T("modsRemove") + " " + file);
            bool editable = scope != "inherited";
            CheckModRefresh(ModShown(toggle) && toggle.IsChecked == false && toggle.IsEnabled == editable && remove.IsEnabled == editable,
                "activation or editing rights");
            var text = Below<TextBlock>(stage).Where(ModShown).ToList();
            CheckModRefresh(text.Count(t => (t.ToolTip as string) == file && t.Text.StartsWith(file,StringComparison.Ordinal)) == 1
                && text.Count(t => t.Text == T("modOff")) == 1,
                "expected one visible inactive file");
            CheckModRefresh(Directory.GetFiles(ModsFolder).SequenceEqual(new[]{path}) && new FileInfo(path).Length == 0
                && File.GetLastWriteTimeUtc(path) == written,"file changed");
        }
        Environment.SetEnvironmentVariable(ModsEmptyRefreshSwitch,"1");
    }

    void ClickModRefresh(Button refresh) {
        var before = stage.Children[0];
        refresh.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        CheckModRefresh(stage.Children[0] != before,"click did not redraw the page");
    }

    bool ModShown(FrameworkElement element) {
        return VisibleInLayout(element) && element.ActualWidth > 0 && element.ActualHeight > 0
            && new Rect(stage.RenderSize).Contains(element.TransformToAncestor(stage).TransformBounds(new Rect(element.RenderSize)));
    }

    Button CheckModsActions(bool empty,bool expectRefresh) {
        root.Measure(view); root.Arrange(new Rect(view)); root.UpdateLayout();
        var texts = Below<TextBlock>(stage).Where(ModShown).Select(t => t.Text).ToList();
        CheckModRefresh(texts.Contains(T(empty ? "modsEmptyTitle" : "modsTitle")) && texts.Contains(T("modsWarning"))
            && texts.Contains(T("modsBenchAside")),"page or warning missing");
        var buttons = Below<Button>(stage).ToList();
        var matches = buttons.Where(b => NameOf(b) == T("refreshMods")).ToList();
        if (empty && expectRefresh) CheckModRefresh(matches.Count != 0,"missing refresh button on empty page");
        CheckModRefresh(matches.Count == (expectRefresh ? 1 : 0),"refresh count");
        var open = buttons.Single(b => NameOf(b) == T("openModsFolder"));
        var row = (WrapPanel)open.Parent;
        var keys = new List<string>();
        if (empty) keys.AddRange(new[]{"modsAdd","addScriptHook"});
        keys.Add("openModsFolder");
        if (expectRefresh) keys.Add("refreshMods");
        var actions = row.Children.Cast<Button>().ToList();
        CheckModRefresh(actions.Select(b => NameOf(b)).SequenceEqual(keys.Select(k => T(k))),"action order");
        CheckModRefresh(!Overflows(row).Any() && actions.All(ModShown),"clipped or overlapping actions");
        if (empty && expectRefresh && locale.Code == "fr" && view.Width == 960)
            CheckModRefresh(actions.Last().TranslatePoint(new Point(),row).Y >= actions.First().ActualHeight,"actions did not wrap");
        foreach (var b in actions) {
            var label = Below<TextBlock>(b).Single(t => t.Text == NameOf(b));
            CheckModRefresh(ModShown(label) && new Rect(b.RenderSize).Contains(label.TransformToAncestor(b).TransformBounds(new Rect(label.RenderSize))),
                "clipped caption");
        }
        CheckModRefresh(matches.All(b => b.IsEnabled),"refresh disabled");
        return matches.SingleOrDefault();
    }

    static void CheckModsCaptureLayout(string home) {
        foreach (string lang in new[]{"fr","en"}) foreach (double scale in new[]{1.0,1.5}) {
            var shell = new Shell(home,new Preferences { language = lang },true);
            try {
                shell.view = new Size(scale == 1 ? 1440 : 960,1500);
                foreach (bool night in new[]{true,false}) foreach (string shot in new[]{"mods","mods-empty"}) {
                    shell.dark = night;
                    Demo.Fill(shell.prefs);
                    shell.UxShot(shot);
                    VisualTreeHelper.SetRootDpi(shell.root,new DpiScale(scale,scale));
                    shell.CheckModsActions(shot == "mods-empty",true);
                }
                Console.WriteLine(RefreshTest + ": " + lang + " dpi=" + (int)(96 * scale) + " actions fit, dark and light");
            } finally { shell.Close(); }
        }
    }
}
}
