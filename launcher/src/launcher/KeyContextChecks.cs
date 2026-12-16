// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;

namespace Kelvaroq {
internal static class KeyContextChecks {
    static void Need(bool ok,string what) {
        if (!ok) throw new InvalidOperationException("keyContexts: " + what);
    }
    static int At(string action) { return Array.IndexOf(GameMenu.Actions,action); }
    static bool Pair(int[] keys,int first,int second) { return keys[0] == first && keys[1] == second; }
    internal static bool Same(int[][] a,int[][] b) {
        return a.Length == b.Length && Enumerable.Range(0,a.Length).All(i => a[i][0] == b[i][0] && a[i][1] == b[i][1]);
    }

    internal static void Run(string home) {
        Tables();
        Sections();
        Rebinding();
        PanelKeys(home);
        Switch();
        Texts();
        Shell.KeyContextWindowChecks(home);
        Console.WriteLine("keyContexts: six contexts, their defaults, one section each, read and written as the engine does, the controls page's row");
    }

    static void Tables() {
        const int W = 0x111, S = 0x11F, A = 0x11E, D = 0x120, G = 0x122, Q = 0x110, E = 0x112;
        Need(GameMenu.Contexts.SequenceEqual(new[]{"on_foot","vehicle","boat","aircraft","passenger","menu"}),"the engine's six contexts in its order");
        var v = GameMenu.ContextTable(1);
        Need(Pair(v[At("RB")],0x01,0x06) && !v[At("RT")].Contains(0x01),"vehicle: the left button fires (RB), never accelerates (RT)");
        Need(Pair(v[At("RT")],W,0) && Pair(v[At("LT")],S,0) && Pair(v[At("LB")],0x02,0x09),"vehicle: W the gas (RT), S the brake (LT), the right button aims (LB)");
        Need(Pair(v[At("A")],0x20,0x0D) && Pair(v[At("LS")],G,0xA0) && Pair(v[At("MoveUp")],0xA0,0xA1) && Pair(v[At("MoveDown")],0xA2,0xA3),
            "vehicle: Space the handbrake (A), G and Left Shift (LS), Shift and Ctrl lean");
        Need(Pair(v[At("MoveLeft")],A,0) && Pair(v[At("MoveRight")],D,0) && Pair(v[At("B")],0x123,0x08) && Pair(v[At("Y")],0x121,0),"vehicle: A and D steer, H the lights, F gets out");
        Need(KeyContextChecks.Same(GameMenu.ContextTable(2),v),"boat: the vehicle's keys");
        var f = GameMenu.ContextTable(3);
        Need(Pair(f[At("X")],A,0) && Pair(f[At("B")],D,0) && Pair(f[At("RB")],0x01,0x20) && Pair(f[At("LB")],0x02,0x09),"aircraft: A and D the rudder (X, B), the left button and Space fire (RB)");
        Need(Pair(f[At("RT")],W,0) && Pair(f[At("LT")],S,0) && Pair(f[At("LS")],G,0) && Pair(f[At("MoveUp")],0xA0,0x68) && Pair(f[At("MoveDown")],0xA2,0x65)
            && Pair(f[At("MoveLeft")],Q,0x64) && Pair(f[At("MoveRight")],E,0x66),"aircraft: W and S the throttle, G the gear, the nose and the roll");
        var foot = GameMenu.ContextTable(0);
        var m = GameMenu.ContextTable(5);
        Need(Pair(m[At("LB")],Q,0x09) && Pair(m[At("RB")],E,0x06) && Enumerable.Range(0,foot.Length).All(i => i == At("LB") || i == At("RB") || Pair(m[i],foot[i][0],foot[i][1])),
            "menu: the tabs on Q (LB) and E (RB), the rest on foot's");
        Need(KeyContextChecks.Same(GameMenu.ContextTable(4),foot) && KeyContextChecks.Same(GameMenu.ContextDefaults(0),GameMenu.DefaultKeys()),"passenger: on foot's keys");
        for (int c = 0; c < GameMenu.Contexts.Length; c++) {
            var t = GameMenu.ContextTable(c);
            var placed = GameMenu.ContextDefaults(c);
            string word = GameMenu.Contexts[c];
            Need(t.Length == GameMenu.Actions.Length && t.All(p => p.Length == 2 && p[0] != 0 && p[0] != p[1]),word + ": a first key each action, no key twice in one");
            Need(t.All(p => p.All(k => k < 0x100 || GameMenu.QwertyLetter(k - 0x100) != '\0')),word + ": a QWERTY letter for each place");
            Need(Enumerable.Range(0,t.Length).All(i => Enumerable.Range(0,2).All(s => (t[i][s] == 0) == (placed[i][s] == 0)
                && (t[i][s] >= 0x100 || placed[i][s] == t[i][s]))),word + ": its keys with the keyboard's layout now");
        }
        Need(GameMenu.QwertyLetter(0x22) == 'G' && GameMenu.KeyAtPlace(0x22) != 0,"G's place, the horn's and the gear's");
    }

    static void Sections() {
        string nl = ((char)10).ToString();
        for (int c = 1; c < GameMenu.Contexts.Length; c++) {
            Need(GameMenu.ContextSection(c) == "keys." + GameMenu.Contexts[c] && GameMenu.ContextOfSection("keys." + GameMenu.Contexts[c]) == c,"the sections' names");
            Need(GameMenu.ContextText(GameMenu.ContextDefaults(c),c) == null,GameMenu.Contexts[c] + ": nothing written at its defaults");
        }
        Need(GameMenu.ContextSection(0) == "keys" && GameMenu.ContextOfSection("keys") == 0 && GameMenu.ContextOfSection(" keys.boat ") == 2
            && GameMenu.ContextOfSection("keys. aircraft") == 3 && GameMenu.ContextOfSection("keys.on_foot") < 0 && GameMenu.ContextOfSection("keys.submarine") < 0
            && GameMenu.ContextOfSection("Keys.Vehicle") < 0 && GameMenu.ContextOfSection("keys.") < 0 && GameMenu.ContextOfSection("mouse") < 0,
            "a section's context as the engine finds it");
        string head = "[overlay]" + nl + "key = \"Insert\"" + nl + "[keys]" + nl + "A = \"Enter\"" + nl;
        string tail = "[keys.submarine]" + nl + "RT = \"K\"" + nl + "[mouse]" + nl + "enabled = false" + nl + "[pad]" + nl + "A = \"B\"" + nl + "[window]" + nl + "x = 42" + nl;
        string file = head + "[keys.vehicle]" + nl + GameMenu.ContextComment + nl + "RT = \"Up, Numpad0\"" + nl + "rb = \"Mouse1, Mouse4\" # mine" + nl + tail;
        var read = GameMenu.ReadContextKeys(file,1);
        var want = GameMenu.ContextDefaults(1);
        want[At("RT")] = new[]{0x26,0x60}; want[At("RB")] = new[]{0x01,0x05};
        Need(Same(read,want),"vehicle: its section read, its defaults elsewhere");
        Need(Enumerable.Range(2,4).All(c => Same(GameMenu.ReadContextKeys(file,c),GameMenu.ContextDefaults(c))),"the other contexts at their defaults");
        var foot = GameMenu.ReadContextKeys(file,0);
        Need(Pair(foot[At("A")],0x0D,0) && Same(foot,GameMenu.ReadKeys(file)),"on foot: [keys] alone");
        Need(Enumerable.Range(0,GameMenu.Contexts.Length).All(c => !GameMenu.ReadContextKeys(file,c)[At("RT")].Contains((int)'K')),"a context the engine does not know, never read");
        string section = GameMenu.ContextText(read,1);
        Need(section == "[keys.vehicle]" + nl + GameMenu.ContextComment + nl + "RB = \"Mouse1, Mouse4\"" + nl + "RT = \"Up, Numpad0\"" + nl,
            "vehicle: its differences alone, after the engine's comment");
        string written = GameMenu.WithContextKeys(file,read,1);
        Need(Same(GameMenu.ReadContextKeys(written,1),read) && GameMenu.WithContextKeys(written,read,1) == written,"vehicle: read back the same, written again the same");
        Need(written.EndsWith(section) && written.Split((char)10).Count(l => l.Trim() == "[keys.vehicle]") == 1,"vehicle: one section");
        Need(written.Contains(head) && written.Contains(tail) && Same(GameMenu.ReadKeys(written),foot) && GameMenu.SectionField(written,"mouse","enabled") == "false"
            && GameMenu.SectionField(written,"window","x") == "42" && GameMenu.ReadPad(written)[0] == 1,"vehicle written: the rest of the file as it was");
        string back = GameMenu.WithContextKeys(written,GameMenu.ContextDefaults(1),1);
        Need(!back.Contains("[keys.vehicle]") && Same(GameMenu.ReadContextKeys(back,1),GameMenu.ContextDefaults(1)) && back.Contains(head) && back.Contains(tail),
            "vehicle at its defaults again: its section gone, the rest kept");
        Need(GameMenu.WithContextKeys(null,GameMenu.ContextDefaults(4),4) == "" && GameMenu.WithContextKeys("",want,1) == section,"no file: nothing, or the section alone");
        var mine = GameMenu.DefaultKeys(); mine[At("X")] = new[]{0x47,0};
        var flying = GameMenu.ContextDefaults(3); flying[At("RB")] = new[]{0x01,0};
        var others = new[]{GameMenu.WithKeys(written,mine),GameMenu.WithLayout(written,0),GameMenu.WithSectionField(written,"mouse","enabled","true"),
            GameMenu.WithPad(written,new[]{1,0,2,3,4,5,6,7,8,9,10,11,12,13,14,15}),GameMenu.WithPadMenuOpen(written,2),GameMenu.WithContextKeys(written,flying,3)};
        foreach (string other in others)
            Need(Same(GameMenu.ReadContextKeys(other,1),read) && other.Contains(section) && other.Contains("[keys.submarine]" + nl + "RT = \"K\""),"another section written: the vehicle's kept");
        Need(Same(GameMenu.ReadKeys(others[0]),mine) && Same(GameMenu.ReadContextKeys(others[5],3),flying) && Same(GameMenu.ReadKeys(others[5]),foot),"on foot's and the aircraft's written");
    }

    static void Rebinding() {
        string nl = ((char)10).ToString();
        string file = "[keys]" + nl + "X = \"G\"" + nl + "[keys.boat]" + nl + "LT = \"Numpad2\"" + nl + "[mouse]" + nl + "sensitivity = 1.5" + nl;
        var keys = GameMenu.ReadContextKeys(file,1);
        Need(Same(keys,GameMenu.ContextDefaults(1)),"vehicle: at its defaults");
        GameMenu.Bind(keys,At("RB"),1,0x05);
        Need(GameMenu.ContextText(keys,1) == "[keys.vehicle]" + nl + GameMenu.ContextComment + nl + "RB = \"Mouse1, Mouse4\"" + nl,"vehicle: the key given, written alone");
        string after = GameMenu.WithContextKeys(file,keys,1);
        Need(Same(GameMenu.ReadContextKeys(after,1),keys) && Same(GameMenu.ReadKeys(after),GameMenu.ReadKeys(file)) && Pair(GameMenu.ReadContextKeys(after,2)[At("LT")],0x62,0)
            && Enumerable.Range(3,3).All(c => Same(GameMenu.ReadContextKeys(after,c),GameMenu.ContextDefaults(c))) && GameMenu.SectionField(after,"mouse","sensitivity") == "1.5",
            "a key given in the vehicle: that context alone changes");
        var swap = GameMenu.ContextDefaults(1);
        int gas = swap[At("RT")][0];
        GameMenu.Bind(swap,At("RT"),0,0x01);
        Need(Pair(swap[At("RT")],0x01,0) && Pair(swap[At("RB")],gas,0x06),"vehicle: a key another action has, swapped");
    }

    static void PanelKeys(string home) {
        string nl = ((char)10).ToString(), path = OverlayKey.PathIn(home);
        Directory.CreateDirectory(home);
        File.WriteAllText(path,"[keys.vehicle]" + nl + "Y = \"F2\"" + nl + "[keys.submarine]" + nl + "Y = \"F3\"" + nl);
        Need(OverlayKey.Held(home,0x71) && !OverlayKey.Held(home,0x72),"a panel key a context has, refused; a key of an unknown section, not");
        File.Delete(path);
    }

    static void Switch() {
        Need(GameMenu.ContextsSwitch(null) && GameMenu.ContextsSwitch("") && GameMenu.ContextsSwitch("1") && GameMenu.ContextsSwitch("on")
            && GameMenu.ContextsSwitch("false") && GameMenu.ContextsSwitch("00"),"KELVAROQ_KEY_CONTEXTS: on unless 0 or off");
        Need(!GameMenu.ContextsSwitch("0") && !GameMenu.ContextsSwitch(" 0 ") && !GameMenu.ContextsSwitch("off") && !GameMenu.ContextsSwitch("OFF")
            && !GameMenu.ContextsSwitch(" Off "),"KELVAROQ_KEY_CONTEXTS: off for 0 and off, any case");
        string before = Environment.GetEnvironmentVariable("KELVAROQ_KEY_CONTEXTS");
        try {
            Environment.SetEnvironmentVariable("KELVAROQ_KEY_CONTEXTS","Off");
            bool off = GameMenu.ContextsOn;
            Environment.SetEnvironmentVariable("KELVAROQ_KEY_CONTEXTS",null);
            Need(!off && GameMenu.ContextsOn,"KELVAROQ_KEY_CONTEXTS read from the environment");
        } finally { Environment.SetEnvironmentVariable("KELVAROQ_KEY_CONTEXTS",before); }
    }

    static void Texts() {
        var keys = new[]{"menu.keys.context","menu.keys.context.help","search.menu.keys.context"}.Concat(GameMenu.Contexts.Select(c => "menu.keys.context." + c)).ToArray();
        string english;
        Need(new Locale("en").Strings.TryGetValue("keyboardGroup",out english) && english == "Keyboard","en: keyboardGroup");
        foreach (string code in Locale.Codes) {
            var texts = GameMenu.Texts(code);
            foreach (string key in keys) {
                string said;
                Need(texts.TryGetValue(key,out said) && !String.IsNullOrWhiteSpace(said),code + ": " + key);
            }
            foreach (string key in new[]{"menu.keys.context","menu.keys.context.help"})
                Need(code == "en" || GameMenu.Text(code,key) != GameMenu.Text("en",key),code + ": " + key + " translated");
            string group;
            Need(new Locale(code).Strings.TryGetValue("keyboardGroup",out group) && !String.IsNullOrWhiteSpace(group) && (code == "en" || group != english),code + ": keyboardGroup");
        }
    }
}

internal sealed partial class Shell {
    internal static void KeyContextWindowChecks(string home) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("keyContexts: " + what); };
        bool still = Motion.Still;
        string contextsWas = Environment.GetEnvironmentVariable("KELVAROQ_KEY_CONTEXTS"), bindingsWas = Environment.GetEnvironmentVariable("KELVAROQ_KEY_BINDINGS");
        int rb = Array.IndexOf(GameMenu.Actions,"RB"), lt = Array.IndexOf(GameMenu.Actions,"LT"), x = Array.IndexOf(GameMenu.Actions,"X");
        try {
            Motion.Still = true;
            Environment.SetEnvironmentVariable("KELVAROQ_KEY_CONTEXTS",null);
            Environment.SetEnvironmentVariable("KELVAROQ_KEY_BINDINGS",null);
            foreach (string code in Locale.Codes) {
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,p,true);
                need(shell.locale.Code == code,code + ": the window in its language (" + shell.locale.Code + ")");
                shell.hardware = Hardware.Sample();
                shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings";
                shell.demoGraphics = GraphicsSettings.Defaults();
                shell.gamePage = 5; shell.advancedOpen.Add(5);
                string name = GameMenu.Tr(code,"menu.keys.context");
                Func<List<RadioButton>> build = () => {
                    shell.RenderPage(false);
                    need(shell.lastPageFailure == null,code + ": the controls page built (" + (shell.lastPageFailure == null ? "" : shell.lastPageFailure.Message) + ")");
                    var track = Logical(shell.sectionHost).OfType<Border>().FirstOrDefault(b => NameOf(b) == name);
                    return track == null ? null : Logical(track).OfType<RadioButton>().ToList();
                };
                Func<string,int,int,Button> key = (action,slot,vk) => Logical(shell.sectionHost).OfType<Button>()
                    .FirstOrDefault(b => NameOf(b) == GameMenu.Tr(code,"bind." + action) + ", " + (slot + 1) + ", " + GameMenu.KeyLabel(vk));
                Func<List<RadioButton>> layouts = () => {
                    var track = Logical(shell.sectionHost).OfType<Border>().FirstOrDefault(b => NameOf(b) == GameMenu.Tr(code,"menu.keys.layout"));
                    return track == null ? new List<RadioButton>() : Logical(track).OfType<RadioButton>().ToList();
                };
                string kicker = shell.T("keyboardGroup").ToUpper(shell.locale.Culture);
                var options = build();
                var words = GameMenu.Contexts.Select(c => GameMenu.Tr(code,"menu.keys.context." + c)).ToList();
                need(options != null && options.Select(o => o.Content as string).SequenceEqual(words),code + ": the six contexts in F10's order");
                need(options.Count(o => o.IsChecked == true) == 1 && options[0].IsChecked == true && shell.keyContext == 0,code + ": on foot at first");
                var rows = Logical(shell.sectionHost).OfType<FrameworkElement>().Where(e => (e.Tag as string) == RowTag).Select(NameOf).ToList();
                int at = rows.IndexOf(name);
                need(at > 0 && at + 1 < rows.Count && rows[at + 1] == GameMenu.Tr(code,"bind.A") && rows.LastIndexOf(name) == at,
                    code + ": right before the keys' rows (" + String.Join(" | ",rows.Skip(Math.Max(0,at - 2)).Take(4)) + ")");
                var texts = Logical(shell.sectionHost).OfType<TextBlock>().Select(t => t.Text).ToList();
                need(texts.Contains(GameMenu.Tr(code,"menu.keys.context.help")) && texts.Contains(kicker),code + ": its help and its intertitle");
                need(SearchMatches("driving",shell.SearchTexts(name,null,null)),code + ": found by its keywords");
                if (code != "fr") continue;
                need(SearchMatches("conduite",shell.SearchTexts(name,null,null)) && SearchMatches("helicoptere",shell.SearchTexts(name,null,null)),"fr: found by its French keywords");
                var vehicle = GameMenu.ContextDefaults(1);
                options[1].IsChecked = true;
                options = build();
                need(shell.keyContext == 1 && options[1].IsChecked == true && options.Count(o => o.IsChecked == true) == 1,"fr: the vehicle chosen");
                need(key("RB",0,0x01) != null && key("RT",0,vehicle[Array.IndexOf(GameMenu.Actions,"RT")][0]) != null && key("A",0,0x20) != null && key("LT",0,0x02) == null,
                    "fr: the vehicle's keys shown");
                need(layouts().Count == 2 && layouts()[1].IsChecked == true,"fr: the layout's row says on foot's keys");
                var second = key("RB",1,0x06);
                need(second != null,"fr: the vehicle's RB, second place");
                second.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                need(shell.bindAction == rb && shell.bindSlot == 1,"fr: a key waited for");
                options = build();
                options[2].IsChecked = true;
                need(shell.keyContext == 2 && shell.bindAction == -1,"fr: another context gives up the key waited for");
                options = build();
                options[1].IsChecked = true;
                build();
                second = key("RB",1,0x06);
                need(second != null,"fr: the vehicle again");
                second.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                shell.BindMousePressed(0x05);
                need(shell.bindAction == -1 && shell.demoContextKeys != null && shell.demoContextKeys[1] != null && Pair(shell.demoContextKeys[1][rb],0x01,0x05),
                    "fr: the key given in the vehicle");
                need(GameMenu.LayoutOf(shell.PadKeys()) == 1 && shell.demoContextKeys[2] == null,"fr: on foot and the boat unchanged");
                build();
                need(key("RB",1,0x05) != null,"fr: the vehicle's new key shown");
                shell.demoKeys = GameMenu.DefaultKeys(); shell.demoKeys[x] = new[]{0x47,0};
                build();
                var reset = Logical(shell.sectionHost).OfType<Button>().FirstOrDefault(b => NameOf(b) == GameMenu.Tr(code,"menu.keys.reset"));
                need(reset != null,"fr: Restore all keys");
                reset.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                need(KeyContextChecks.Same(shell.demoContextKeys[1],vehicle) && Pair(shell.demoKeys[x],0x47,0),"fr: Restore all keys, the vehicle's alone");
                build();
                need(layouts().Count == 3 && layouts()[2].IsChecked == true,"fr: on foot's keys bound otherwise, the layout's row says so");
                Environment.SetEnvironmentVariable("KELVAROQ_KEY_BINDINGS","0");
                build();
                var locked = Logical(shell.sectionHost).OfType<Border>().FirstOrDefault(b => NameOf(b) == name);
                string forced = GameMenu.Format(GameMenu.Tr(code,"menu.status.forced"),"KELVAROQ_KEY_BINDINGS");
                need(locked != null && !locked.IsEnabled && Logical(shell.sectionHost).OfType<TextBlock>().Count(t => t.Text == forced) >= 2,"fr: locked by KELVAROQ_KEY_BINDINGS=0");
                Environment.SetEnvironmentVariable("KELVAROQ_KEY_BINDINGS",null);
                Environment.SetEnvironmentVariable("KELVAROQ_KEY_CONTEXTS","0");
                need(build() == null && !Logical(shell.sectionHost).OfType<TextBlock>().Any(t => t.Text == kicker),"fr: KELVAROQ_KEY_CONTEXTS=0, no row");
                need(key("LT",0,0x02) != null && key("A",0,0x0D) != null,"fr: KELVAROQ_KEY_CONTEXTS=0, on foot's keys");
                shell.bindAction = lt; shell.bindSlot = 1;
                shell.BindMousePressed(0x05);
                need(Pair(shell.demoKeys[lt],0x02,0x05) && KeyContextChecks.Same(shell.demoContextKeys[1],vehicle),"fr: KELVAROQ_KEY_CONTEXTS=0, a key given on foot");
                Environment.SetEnvironmentVariable("KELVAROQ_KEY_CONTEXTS",null);
            }
            string nl = ((char)10).ToString(), path = OverlayKey.PathIn(home);
            File.WriteAllText(path,"[keys]" + nl + "X = \"G\"" + nl + "[mouse]" + nl + "enabled = false" + nl);
            var real = ShellIn(home,new Preferences { onboarded = true, language = "en" });
            real.keyContext = 1;
            var keys = real.ContextKeys();
            need(KeyContextChecks.Same(keys,GameMenu.ContextDefaults(1)),"the file: the vehicle at its defaults");
            GameMenu.Bind(keys,rb,1,0x05);
            real.SaveContextKeys(keys);
            string text = File.ReadAllText(path);
            need(KeyContextChecks.Same(GameMenu.ReadContextKeys(text,1),keys) && KeyContextChecks.Same(real.ContextKeys(),keys) && GameMenu.ReadKeys(text)[x][0] == 0x47
                && GameMenu.SectionField(text,"mouse","enabled") == "false","the file: the vehicle's section written, the rest kept");
            real.ResetContextKeys();
            text = File.ReadAllText(path);
            need(!text.Contains("[keys.vehicle]") && GameMenu.ReadKeys(text)[x][0] == 0x47,"the file: the vehicle at its defaults, its section gone");
            File.Delete(path);
        } finally {
            Motion.Still = still;
            Environment.SetEnvironmentVariable("KELVAROQ_KEY_CONTEXTS",contextsWas);
            Environment.SetEnvironmentVariable("KELVAROQ_KEY_BINDINGS",bindingsWas);
        }
    }
    static bool Pair(int[] keys,int first,int second) { return keys[0] == first && keys[1] == second; }
}
}
