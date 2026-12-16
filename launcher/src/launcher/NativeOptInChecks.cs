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
internal static class NativeOptInChecks {
    static void Need(bool ok,string what) {
        if (!ok) throw new InvalidOperationException("nativeOptIn: " + what);
    }
    const int LAlt = 0xA4, CapsLock = 0x14;
    const bool Default = GameMenu.NativeKbmDefault;
    internal static string Word(bool on) { return on ? "true" : "false"; }
    static string OnOff(bool on) { return on ? "on" : "off"; }

    internal static void Run(string home) {
        Read();
        Write();
        Effective();
        Texts();
        Shell.NativeOptInWindowChecks(home);
        Console.WriteLine("nativeOptIn: [keys.native] enabled read and written as the engine does, written only while it differs, the gauge's key kept, off with KELVAROQ_NATIVE_KBM=0, the switch on the controls page");
    }

    static void Read() {
        string nl = ((char)10).ToString(), section = "[keys.native]" + nl;
        Need(GameMenu.ReadNativeEnabled(null) == Default && GameMenu.ReadNativeEnabled("") == Default
            && GameMenu.ReadNativeEnabled("[keys]" + nl + "A = \"Enter\"" + nl) == Default && GameMenu.ReadNativeEnabled(section) == Default,"absent: the default");
        var said = new Dictionary<string,bool> { {"true",true}, {"TRUE",true}, {"on",true}, {"1",true}, {"yes",true}, {"\"true\"",true},
            {"false",false}, {"Off",false}, {"0",false}, {"no",false}, {"\"off\"",false} };
        foreach (var pair in said)
            Need(GameMenu.ReadNativeEnabled(section + "enabled = " + pair.Key + nl) == pair.Value,"enabled = " + pair.Key);
        foreach (string word in new[]{"maybe","2",""})
            Need(GameMenu.ReadNativeEnabled(section + "enabled = " + word + nl) == Default,"enabled = " + word + ": the default");
        Need(!GameMenu.ReadNativeEnabled(section + "enabled = true" + nl + "enabled = false" + nl)
            && GameMenu.ReadNativeEnabled(section + "Enabled = false" + nl + "enabled = true" + nl),"any case, the last line wins");
        Need(GameMenu.ReadNativeEnabled(section + "enabled = " + Word(!Default) + " # mine" + nl) == !Default,"a comment after it");
        Need(GameMenu.ReadNativeEnabled("[keys]" + nl + "enabled = " + Word(!Default) + nl + "[mouse]" + nl + "enabled = " + Word(!Default) + nl
            + "[keys.natives]" + nl + "enabled = " + Word(!Default) + nl) == Default,"another section never read");
    }

    static void Write() {
        string nl = ((char)10).ToString(), head = "[keys.native]" + nl + GameMenu.NativeComment + nl;
        string flip = "enabled = " + Word(!Default) + nl, caps = "pressure = \"CapsLock\"" + nl;
        Need(GameMenu.NativeText(LAlt,Default) == null && GameMenu.WithNativeEnabled(null,Default) == "" && GameMenu.WithNativeEnabled("",Default) == "",
            "both at their defaults: nothing written");
        Need(GameMenu.NativeText(LAlt,!Default) == head + flip && GameMenu.WithNativeEnabled(null,!Default) == head + flip,"enabled alone");
        Need(GameMenu.NativeText(CapsLock,Default) == head + caps && GameMenu.NativeText(CapsLock) == head + caps,"the gauge's key alone");
        Need(GameMenu.NativeText(CapsLock,!Default) == head + caps + flip,"both, the gauge's key first");
        Need(GameMenu.NativeText(0,!Default) == head + "pressure = \"\"" + nl + flip,"no gauge key, and enabled");
        string rest = "[overlay]" + nl + "key = \"Insert\"" + nl + "[keys]" + nl + "X = \"G\"" + nl + "[mouse]" + nl + "enabled = false" + nl;
        string on = GameMenu.WithNativeEnabled(rest,!Default);
        Need(on == rest + head + flip && GameMenu.ReadNativeEnabled(on) == !Default && GameMenu.ReadPressure(on) == LAlt,"enabled written last, the rest as it was");
        Need(GameMenu.ReadNativeEnabled(rest) == Default && GameMenu.SectionField(on,"mouse","enabled") == "false","[mouse] enabled neither read nor written for it");
        Need(GameMenu.WithNativeEnabled(on,!Default) == on,"written again the same");
        string both = GameMenu.WithNativeKeys(on,CapsLock);
        Need(both == rest + head + caps + flip && GameMenu.ReadNativeEnabled(both) == !Default && GameMenu.ReadPressure(both) == CapsLock,
            "the gauge's key written: enabled kept");
        string gauge = GameMenu.WithNativeEnabled(both,Default);
        Need(gauge == rest + head + caps && GameMenu.ReadPressure(gauge) == CapsLock && GameMenu.ReadNativeEnabled(gauge) == Default,
            "enabled back to its default: its line gone, the gauge's key kept");
        Need(GameMenu.WithNativeKeys(both,LAlt) == on,"the gauge's key back to Left Alt: enabled kept");
        Need(GameMenu.WithNativeEnabled(on,Default) == rest && GameMenu.WithNativeKeys(GameMenu.WithNativeEnabled(both,Default),LAlt) == rest,
            "both at their defaults again: the section gone, the rest as it was");
        string hand = rest + "[keys.native]" + nl + "enabled = " + OnOff(!Default) + nl + "pressure = \"CapsLock\"" + nl;
        Need(GameMenu.WithNativeKeys(hand,CapsLock) == both,"a section written by hand: its words read, written back in the engine's order");
    }

    static void Effective() {
        string before = Environment.GetEnvironmentVariable("KELVAROQ_NATIVE_KBM");
        string nl = ((char)10).ToString(), on = "[keys.native]" + nl + "enabled = true" + nl, off = "[keys.native]" + nl + "enabled = false" + nl;
        try {
            Environment.SetEnvironmentVariable("KELVAROQ_NATIVE_KBM",null);
            Need(GameMenu.NativeEffective(on) && !GameMenu.NativeEffective(off) && GameMenu.NativeEffective(null) == Default,"KELVAROQ_NATIVE_KBM absent: the switch");
            Environment.SetEnvironmentVariable("KELVAROQ_NATIVE_KBM","1");
            Need(GameMenu.NativeEffective(on) && !GameMenu.NativeEffective(off),"KELVAROQ_NATIVE_KBM=1: the switch");
            foreach (string word in new[]{"0","off"," OFF "}) {
                Environment.SetEnvironmentVariable("KELVAROQ_NATIVE_KBM",word);
                Need(!GameMenu.NativeEffective(on) && !GameMenu.NativeEffective(off) && !GameMenu.NativeEffective(null),"KELVAROQ_NATIVE_KBM=" + word + ": off whatever the switch");
            }
        } finally { Environment.SetEnvironmentVariable("KELVAROQ_NATIVE_KBM",before); }
    }

    static void Texts() {
        var said = new Dictionary<string,string> {
            {"en","Native keyboard and mouse (experimental)"}, {"fr","Clavier-souris natif (expérimental)"},
            {"de","Native Tastatur und Maus (experimentell)"}, {"es","Teclado y ratón nativos (experimental)"},
            {"it","Tastiera e mouse nativi (sperimentale)"}, {"pt-BR","Teclado e mouse nativos (experimental)"},
            {"ru","Нативная клавиатура и мышь (экспериментально)"}, {"pl","Natywna klawiatura i mysz (eksperymentalne)"},
            {"zh-CN","原生键鼠（实验性）"} };
        Need(Locale.Codes.All(said.ContainsKey),"every interface language");
        foreach (string code in Locale.Codes) {
            string text;
            Need(GameMenu.Texts(code).TryGetValue("menu.keys.native.enabled",out text) && text == said[code],code + ": menu.keys.native.enabled as the engine says it");
        }
    }
}

internal sealed partial class Shell {
    internal static void NativeOptInWindowChecks(string home) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("nativeOptIn: " + what); };
        bool still = Motion.Still, byDefault = GameMenu.NativeKbmDefault;
        string nativeWas = Environment.GetEnvironmentVariable("KELVAROQ_NATIVE_KBM"), contextsWas = Environment.GetEnvironmentVariable("KELVAROQ_KEY_CONTEXTS"),
            bindingsWas = Environment.GetEnvironmentVariable("KELVAROQ_KEY_BINDINGS");
        int x = Array.IndexOf(GameMenu.Actions,"X");
        try {
            Motion.Still = true;
            Environment.SetEnvironmentVariable("KELVAROQ_NATIVE_KBM",null);
            Environment.SetEnvironmentVariable("KELVAROQ_KEY_CONTEXTS",null);
            Environment.SetEnvironmentVariable("KELVAROQ_KEY_BINDINGS",null);
            foreach (string code in new[]{"fr","en"}) {
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,p,true);
                need(shell.locale.Code == code,code + ": the window in its language (" + shell.locale.Code + ")");
                shell.hardware = Hardware.Sample();
                shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings";
                shell.demoGraphics = GraphicsSettings.Defaults();
                shell.gamePage = 5; shell.advancedOpen.Add(5);
                string label = GameMenu.Tr(code,"menu.keys.native.enabled"), gauge = GameMenu.Tr(code,"menu.keys.native.pressure"),
                    mapName = GameMenu.Tr(code,"menu.keys.map"), reset = GameMenu.Tr(code,"menu.keys.reset");
                Action build = () => {
                    shell.RenderPage(false);
                    need(shell.lastPageFailure == null,code + ": the controls page built (" + (shell.lastPageFailure == null ? "" : shell.lastPageFailure.Message) + ")");
                };
                Func<List<string>> rowNames = () => Logical(shell.sectionHost).OfType<FrameworkElement>().Where(e => (e.Tag as string) == RowTag).Select(NameOf).ToList();
                Func<List<string>> texts = () => Logical(shell.sectionHost).OfType<TextBlock>().Select(t => t.Text).ToList();
                Func<CheckBox> toggle = () => Logical(shell.sectionHost).OfType<CheckBox>().FirstOrDefault(c => NameOf(c) == label);
                string kicker = GameMenu.Tr(code,"menu.keys.native").ToUpper(shell.locale.Culture);
                need(shell.demoNativeEnabled == byDefault,code + ": the demo at the default");
                build();
                var rows = rowNames();
                int at = rows.IndexOf(label);
                need(at > 0 && rows[at - 1] == reset && rows.LastIndexOf(label) == at,code + ": the switch after Restore all keys (" + String.Join(" | ",rows.Skip(Math.Max(0,at - 1)).Take(3)) + ")");
                need(texts().Contains(kicker) && texts().Contains(GameMenu.Tr(code,"menu.keys.native.help")),code + ": the intertitle and its help");
                need(toggle() != null && toggle().IsEnabled && toggle().IsChecked == byDefault,code + ": the switch at the default");
                need(rows.Contains(gauge) == byDefault && rows.Contains(mapName) == byDefault,code + ": the gauge and the map as the default says");
                need(SearchMatches(code == "fr" ? "natif" : "native",shell.SearchTexts(label,null,"menu.keys.native"))
                    && SearchMatches("experimental",shell.SearchTexts(label,null,"menu.keys.native")),code + ": found by its words");
                foreach (bool on in new[]{!byDefault,byDefault,true,false}) {
                    var sw = toggle();
                    sw.IsChecked = on; sw.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                    need(shell.demoNativeEnabled == on,code + ": a click puts " + NativeOptInChecks.Word(on));
                    build();
                    rows = rowNames();
                    need(toggle() != null && toggle().IsChecked == on && rows.Contains(gauge) == on && rows.Contains(mapName) == on,
                        code + ": the gauge and the map " + (on ? "shown" : "gone") + " (" + String.Join(" | ",rows.Skip(Math.Max(0,rows.IndexOf(label))).Take(3)) + ")");
                    if (on) need(rows.IndexOf(gauge) == rows.IndexOf(label) + 1 && rows.IndexOf(mapName) == rows.IndexOf(gauge) + 1,code + ": the gauge after the switch, the map after it");
                }
                shell.demoNativeEnabled = true;
                build();
                var key = Logical(shell.sectionHost).OfType<Button>().FirstOrDefault(b => NameOf(b) == gauge + ", " + GameMenu.KeyLabel(GameMenu.PressureDefault));
                need(key != null,code + ": the gauge's key");
                key.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                need(shell.bindAction == PressureBind,code + ": the gauge's key waited for");
                var off = toggle();
                off.IsChecked = false; off.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                need(shell.bindAction == -1 && shell.bindNote == null && !shell.demoNativeEnabled,code + ": the switch off gives the wait up");
                foreach (bool on in new[]{true,false}) {
                    shell.demoNativeEnabled = on;
                    Environment.SetEnvironmentVariable("KELVAROQ_NATIVE_KBM","0");
                    build();
                    rows = rowNames();
                    need(!rows.Contains(label) && toggle() == null && !rows.Contains(gauge) && !rows.Contains(mapName) && !texts().Contains(kicker) && rows.Contains(reset),
                        code + ": KELVAROQ_NATIVE_KBM=0, no switch with the switch " + NativeOptInChecks.Word(on));
                    Environment.SetEnvironmentVariable("KELVAROQ_NATIVE_KBM",null);
                }
            }
            string nl = ((char)10).ToString(), path = OverlayKey.PathIn(home);
            File.WriteAllText(path,"[keys]" + nl + "X = \"G\"" + nl + "[mouse]" + nl + "enabled = false" + nl);
            var real = ShellIn(home,new Preferences { onboarded = true, language = "en" });
            need(real.NativeEnabledNow() == byDefault,"the file: the default");
            real.SaveNativeEnabled(!byDefault);
            string text = File.ReadAllText(path);
            need(real.NativeEnabledNow() == !byDefault && text.EndsWith(GameMenu.NativeText(GameMenu.PressureDefault,!byDefault)) && GameMenu.ReadKeys(text)[x][0] == 0x47
                && GameMenu.SectionField(text,"mouse","enabled") == "false","the file: enabled written, the rest kept");
            real.SavePressure(0x14);
            text = File.ReadAllText(path);
            need(real.NativeEnabledNow() == !byDefault && real.PressureNow() == 0x14 && text.EndsWith(GameMenu.NativeText(0x14,!byDefault)),"the file: the gauge's key written, enabled kept");
            real.SaveNativeEnabled(byDefault);
            text = File.ReadAllText(path);
            need(real.NativeEnabledNow() == byDefault && real.PressureNow() == 0x14 && text.EndsWith(GameMenu.NativeText(0x14,byDefault))
                && text.Split((char)10).Count(l => l.Trim() == "[keys.native]") == 1,"the file: enabled at the default, its line gone, the gauge's key kept");
            real.SavePressure(GameMenu.PressureDefault);
            text = File.ReadAllText(path);
            need(!text.Contains("[keys.native]") && GameMenu.ReadKeys(text)[x][0] == 0x47 && GameMenu.SectionField(text,"mouse","enabled") == "false","the file: both at their defaults, the section gone");
            File.Delete(path);
        } finally {
            Motion.Still = still;
            Environment.SetEnvironmentVariable("KELVAROQ_NATIVE_KBM",nativeWas);
            Environment.SetEnvironmentVariable("KELVAROQ_KEY_CONTEXTS",contextsWas);
            Environment.SetEnvironmentVariable("KELVAROQ_KEY_BINDINGS",bindingsWas);
        }
    }
}
}
