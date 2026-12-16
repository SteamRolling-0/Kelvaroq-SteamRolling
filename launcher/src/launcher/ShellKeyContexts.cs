// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    int keyContext;
    int[][][] demoContextKeys;
    const string KeyContextShot = "details-settings-keys-vehicle";
    int KeyContextNow { get { return GameMenu.ContextsOn ? keyContext : 0; } }
    int[][] ContextKeys() { return KeysIn(KeyContextNow); }
    void SaveContextKeys(int[][] keys) {
        int context = KeyContextNow;
        if (context == 0) { SavePadKeys(keys); return; }
        if (demo) {
            if (demoContextKeys == null) demoContextKeys = new int[GameMenu.Contexts.Length][][];
            demoContextKeys[context] = keys;
            return;
        }
        string path = OverlayKey.PathIn(SettingsHome), before = null;
        try { before = File.ReadAllText(path); }
        catch (Exception e) { if (!(e is FileNotFoundException || e is DirectoryNotFoundException)) throw; }
        try { Files.WriteAtomic(path,GameMenu.WithContextKeys(before,keys,context)); } finally { KeyWritten(); }
    }
    void ResetContextKeys() { SaveContextKeys(GameMenu.ContextDefaults(KeyContextNow)); }
    int[][] KeyContextRow(Panel adv,string fixedReason,int[][] onFoot) {
        if (!GameMenu.ContextsOn) return onFoot;
        string name = M("menu.keys.context");
        int context = KeyContextNow;
        Kicker(adv,T("keyboardGroup"));
        var choices = GameMenu.Contexts.Select(c => M("menu.keys.context." + c)).ToArray();
        Opt(adv,name,"live",M("menu.keys.context.help"),Segmented(name,choices,context,i => {
            keyContext = i; bindAction = -1; bindNote = null;
            RefreshSection();
        },fixedReason == null),LockNote(fixedReason));
        return context == 0 ? onFoot : ContextKeys();
    }
    void ShowKeyContextShot() {
        string caption = M("menu.keys.context");
        var row = LogicalAll<OptRow>(root).Single(r => NameOf(r) == caption);
        ScrollToRowTop(row);
        var rows = LogicalAll<OptRow>(root).ToList();
        int at = rows.IndexOf(row);
        OptRow first = at >= 0 && at + 1 < rows.Count ? rows[at + 1] : null;
        if (first == null || NameOf(first) != M("bind.A")) throw new InvalidOperationException("Keys for: the keys' rows do not follow it.");
        foreach (var shown in new FrameworkElement[]{row,first}) {
            var bounds = shown.TransformToAncestor(root).TransformBounds(new Rect(shown.RenderSize));
            if (bounds.Height <= 0 || !new Rect(view).Contains(bounds)) throw new InvalidOperationException("Keys for or the first keys are outside the capture.");
        }
        var chosen = LogicalAll<RadioButton>(row).Where(r => r.IsChecked == true).Select(r => r.Content as string).ToList();
        if (chosen.Count != 1 || chosen[0] != M("menu.keys.context.vehicle")) throw new InvalidOperationException("Keys for: the vehicle is not chosen.");
    }
    void ScrollToRowTop(FrameworkElement row) {
        root.Measure(view); root.Arrange(new Rect(view)); root.UpdateLayout();
        ScrollViewer scroller = null;
        for (DependencyObject up = row; up != null && scroller == null; up = VisualTreeHelper.GetParent(up)) scroller = up as ScrollViewer;
        var content = scroller == null ? null : scroller.Content as Visual;
        if (content == null || !row.IsDescendantOf(content)) return;
        double top = row.TransformToAncestor(content).Transform(new Point(0,0)).Y;
        scroller.ScrollToVerticalOffset(Math.Max(0,top - scroller.ViewportHeight * 0.2));
        root.UpdateLayout();
    }
}
}
