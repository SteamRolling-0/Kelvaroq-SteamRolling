// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    const string NativeKeysShot = "details-settings-keys-native";
    const string NativeOffShot = "details-settings-keys-native-off";
    static int PressureBind { get { return GameMenu.Actions.Length; } }
    int demoPressure = GameMenu.PressureDefault;
    bool demoNativeEnabled = GameMenu.NativeKbmDefault;
    const double MapCell = 150;

    int PressureNow() { return demo ? demoPressure : GameMenu.ReadPressure(OverlayText()); }
    bool NativeEnabledNow() { return demo ? demoNativeEnabled : GameMenu.ReadNativeEnabled(OverlayText()); }
    int[][] KeysIn(int context) {
        if (context == 0) return PadKeys();
        if (demo) {
            var kept = demoContextKeys == null ? null : demoContextKeys[context];
            return (kept ?? GameMenu.ContextDefaults(context)).Select(pair => pair.ToArray()).ToArray();
        }
        return GameMenu.ReadContextKeys(OverlayText(),context);
    }
    void SavePressure(int vk) {
        if (demo) { demoPressure = vk; return; }
        string path = OverlayKey.PathIn(SettingsHome), before = null;
        try { before = File.ReadAllText(path); }
        catch (Exception e) { if (!(e is FileNotFoundException || e is DirectoryNotFoundException)) throw; }
        try { Files.WriteAtomic(path,GameMenu.WithNativeKeys(before,vk)); } finally { KeyWritten(); }
    }
    void SaveNativeEnabled(bool on) {
        if (demo) { demoNativeEnabled = on; return; }
        string path = OverlayKey.PathIn(SettingsHome), before = null;
        try { before = File.ReadAllText(path); }
        catch (Exception e) { if (!(e is FileNotFoundException || e is DirectoryNotFoundException)) throw; }
        try { Files.WriteAtomic(path,GameMenu.WithNativeEnabled(before,on)); } finally { KeyWritten(); }
    }
    string PressureRefusal(int vk) {
        string why = GameMenu.Reserved(vk,OverlayKeyNow());
        if (why == null && vk == CycleKeyNow()) why = "panel";
        if (why != null) return T("bindRefused_" + why);
        var contexts = Enumerable.Range(0,GameMenu.ContextsOn ? GameMenu.Contexts.Length : 1).Select(c => KeysIn(c)).ToList();
        var holder = GameMenu.KeyHolder(contexts,vk);
        if (holder == null) return null;
        return T("nativeKeyHeld",M("bind." + GameMenu.Actions[holder[1]]),M("menu.keys.context." + GameMenu.Contexts[holder[0]]));
    }
    internal void PressurePressed(int vk) {
        string why = PressureRefusal(vk);
        if (why != null) { bindNote = why; RefreshSection(); return; }
        SavePressure(vk);
        bindAction = -1; bindNote = null;
        RefreshSection();
    }
    void PressureKey(Key key) {
        if (key == Key.Escape) { bindAction = -1; bindNote = null; RefreshSection(); return; }
        if (key == Key.Delete) { SavePressure(0); bindAction = -1; bindNote = null; RefreshSection(); return; }
        PressurePressed(KeyInterop.VirtualKeyFromKey(key));
    }
    void NativeKeyRows(Panel adv,string fixedReason) {
        if (!GameMenu.NativeOn) return;
        bool enabled = NativeEnabledNow();
        string label = M("menu.keys.native.enabled");
        Kicker(adv,M("menu.keys.native"));
        searchKeyNext = "menu.keys.native";
        Opt(adv,label,"live",M("menu.keys.native.help"),Switch(label,enabled,true,on => {
            if (bindAction == PressureBind) { bindAction = -1; bindNote = null; }
            SaveNativeEnabled(on);
            RefreshSection();
        }));
        if (!enabled) return;
        int pressure = PressureNow(), context = KeyContextNow;
        string name = M("menu.keys.native.pressure");
        bool waiting = bindAction == PressureBind;
        var actions = new StackPanel { Orientation = Orientation.Horizontal };
        var key = Btn(waiting ? T("pressKey") : GameMenu.KeyLabel(pressure),delegate { bindAction = PressureBind; bindSlot = 0; bindNote = null; RefreshSection(); },
            waiting ? "Primary" : "Button");
        key.MinWidth = 112; key.IsEnabled = fixedReason == null;
        AutomationProperties.SetName(key,name + ", " + GameMenu.KeyLabel(pressure));
        actions.Children.Add(key);
        if (pressure != GameMenu.PressureDefault) {
            var back = Btn(T("restoreKeyTo",GameMenu.KeyLabel(GameMenu.PressureDefault)),delegate {
                bindAction = -1; bindNote = null; SavePressure(GameMenu.PressureDefault); RefreshSection();
            },"Ghost");
            back.Margin = new Thickness(8,0,0,0); back.IsEnabled = fixedReason == null;
            actions.Children.Add(back);
        }
        TextBlock note = null;
        if (waiting) { note = Text(bindNote ?? T("bindKeyHint"),12.5,bindNote != null ? P("Danger") : P("Muted")); note.Margin = new Thickness(0,6,0,0); }
        searchKeyNext = "menu.keys.native";
        Opt(adv,name,"live",M("menu.keys.native.pressure.help"),actions,Below(note,LockNote(fixedReason)));
        searchKeyNext = "menu.keys.native";
        Opt(adv,M("menu.keys.map"),null,null,null,ControlMapBlock(context,KeysIn(context),pressure));
    }
    FrameworkElement ControlMapBlock(int context,int[][] keys,int pressure) {
        string word = M("menu.keys.context." + GameMenu.Contexts[context]);
        var cells = new WrapPanel { ItemWidth = MapCell, MaxWidth = MapCell * 4, HorizontalAlignment = HorizontalAlignment.Left };
        foreach (var line in GameMenu.ControlMap(locale.Code,keys,pressure)) {
            var cell = new StackPanel { Margin = new Thickness(0,0,12,10) };
            cell.Children.Add(Line(line.Key,12,P("Muted")));
            var shown = Text(line.Value,12,P("Ink"),600); shown.FontFamily = Mono; shown.Margin = new Thickness(0,1,0,0);
            cell.Children.Add(shown);
            AutomationProperties.SetName(cell,line.Key + ", " + line.Value);
            cells.Children.Add(cell);
        }
        var stack = new StackPanel();
        stack.Children.Add(new TextBlock { Text = word.ToUpper(locale.Culture), FontFamily = Mono, FontSize = 11, Foreground = P("Faint"), Margin = new Thickness(0,0,0,8) });
        stack.Children.Add(cells);
        var block = new Border { Background = P("Field"), Padding = new Thickness(14,12,2,2), Margin = new Thickness(0,10,0,0), Child = stack };
        AutomationProperties.SetName(block,M("menu.keys.map") + ", " + word);
        return block;
    }
    void ShowNativeKeysShot() {
        var toggle = NativeSwitchRow(true);
        var gauge = LogicalAll<OptRow>(root).Single(r => NameOf(r) == M("menu.keys.native.pressure"));
        var map = LogicalAll<OptRow>(root).Single(r => NameOf(r) == M("menu.keys.map"));
        if (!ScrollShows(toggle,new FrameworkElement[]{toggle,gauge,map}) && !ScrollShows(gauge,new FrameworkElement[]{gauge,map}))
            throw new InvalidOperationException("The pressure gauge or the control map is outside the capture.");
        if (!LogicalAll<Border>(map).Any(b => NameOf(b) == M("menu.keys.map") + ", " + M("menu.keys.context.vehicle")))
            throw new InvalidOperationException("The control map does not show the vehicle.");
    }
    void ShowNativeOffShot() {
        var toggle = NativeSwitchRow(false);
        if (LogicalAll<OptRow>(root).Any(r => NameOf(r) == M("menu.keys.native.pressure") || NameOf(r) == M("menu.keys.map")))
            throw new InvalidOperationException("The gauge or the control map shown with the native keyboard off.");
        if (!ScrollShows(toggle,new FrameworkElement[]{toggle})) throw new InvalidOperationException("The native keyboard's switch is outside the capture.");
    }
    OptRow NativeSwitchRow(bool on) {
        string label = M("menu.keys.native.enabled");
        var row = LogicalAll<OptRow>(root).Single(r => NameOf(r) == label);
        var check = LogicalAll<CheckBox>(row).Single(c => NameOf(c) == label);
        if (check.IsChecked != on) throw new InvalidOperationException("The native keyboard's switch is not " + (on ? "on." : "off."));
        return row;
    }
    bool ScrollShows(FrameworkElement top,FrameworkElement[] shown) {
        root.Measure(view); root.Arrange(new Rect(view)); root.UpdateLayout();
        ScrollViewer scroller = null;
        for (DependencyObject up = top; up != null && scroller == null; up = VisualTreeHelper.GetParent(up)) scroller = up as ScrollViewer;
        var content = scroller == null ? null : scroller.Content as Visual;
        if (content == null || !top.IsDescendantOf(content)) throw new InvalidOperationException("The native keyboard's rows are not on the page.");
        double at = top.TransformToAncestor(content).Transform(new Point(0,0)).Y;
        scroller.ScrollToVerticalOffset(Math.Max(0,at - scroller.ViewportHeight * 0.08));
        root.UpdateLayout();
        var shownArea = new Rect(0,0,scroller.ActualWidth,scroller.ActualHeight);
        foreach (var one in shown) {
            var bounds = one.TransformToAncestor(scroller).TransformBounds(new Rect(one.RenderSize));
            if (bounds.Height <= 0 || !shownArea.Contains(bounds)) return false;
        }
        return true;
    }
}
}
