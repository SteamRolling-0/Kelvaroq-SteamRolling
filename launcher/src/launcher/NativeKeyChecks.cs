// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;

namespace Kelvaroq {
internal static class NativeKeyChecks {
    static void Need(bool ok,string what) {
        if (!ok) throw new InvalidOperationException("nativeKeys: " + what);
    }
    static int At(string action) { return Array.IndexOf(GameMenu.Actions,action); }
    const int LAlt = 0xA4, RAlt = 0xA5, CapsLock = 0x14;

    internal static void Run(string home) {
        Defaults();
        Section();
        Holders();
        Switch();
        Texts();
        Map();
        Shell.NativeKeyWindowChecks(home);
        Console.WriteLine("nativeKeys: the gauge on Left Alt by default, [keys.native] read and written as the engine does, a context's key refused, the control map, the controls page");
    }

    static void Defaults() {
        Need(GameMenu.PressureDefault == LAlt && GameMenu.KeyName(GameMenu.PressureDefault) == "LAlt","the gauge's key: Left Alt by default");
        Need(GameMenu.ReadPressure(null) == LAlt && GameMenu.ReadPressure("") == LAlt && GameMenu.ReadPressure("[keys]\nA = \"Enter\"\n") == LAlt,"no section: Left Alt");
        Need(GameMenu.NativeText(LAlt) == null && GameMenu.WithNativeKeys(null,LAlt) == "","nothing written at the default");
        Need(GameMenu.ParseKey("LAlt") == LAlt && GameMenu.ParseKey("RAlt") == RAlt && GameMenu.ParseKey("CapsLock") == CapsLock,"the keys' names, [keys]'s");
        Need(GameMenu.KeyHolder(GameMenu.AllContextKeys(null,true),LAlt) == null,"Left Alt in no context's defaults");
    }

    static void Section() {
        string nl = ((char)10).ToString();
        string head = "[overlay]" + nl + "key = \"Insert\"" + nl + "[keys]" + nl + "X = \"G\"" + nl + "[keys.vehicle]" + nl + GameMenu.ContextComment + nl + "RB = \"Mouse1, Mouse4\"" + nl;
        string tail = "[keys.submarine]" + nl + "RT = \"K\"" + nl + "[mouse]" + nl + "enabled = false" + nl + "[pad]" + nl + "A = \"B\"" + nl + "[window]" + nl + "x = 42" + nl;
        string file = head + "[keys.native]" + nl + GameMenu.NativeComment + nl + "pressure = \"RAlt\" # mine" + nl + tail;
        Need(GameMenu.ReadPressure(file) == RAlt,"the section read");
        Need(GameMenu.ReadPressure("[keys.native]" + nl + "pressure = \"\"" + nl) == 0,"\"\": no key");
        Need(GameMenu.ReadPressure("[keys.native]" + nl + "pressure = \"Nonsense\"" + nl) == LAlt,"a word the engine does not know: Left Alt");
        Need(GameMenu.ReadPressure("[keys.native]" + nl + "Pressure = \"capslock\"" + nl + "pressure = \"RAlt\"" + nl) == RAlt
            && GameMenu.ReadPressure("[keys.native]" + nl + "Pressure = \"capslock\"" + nl) == CapsLock,"any case, the last line");
        Need(GameMenu.ReadPressure("[keys]" + nl + "pressure = \"RAlt\"" + nl + "[keys.natives]" + nl + "pressure = \"RAlt\"" + nl) == LAlt,"another section never read");
        string section = GameMenu.NativeText(CapsLock);
        Need(section == "[keys.native]" + nl + GameMenu.NativeComment + nl + "pressure = \"CapsLock\"" + nl,"written after the engine's comment");
        Need(GameMenu.NativeText(0) == "[keys.native]" + nl + GameMenu.NativeComment + nl + "pressure = \"\"" + nl,"no key written \"\"");
        string written = GameMenu.WithNativeKeys(file,CapsLock);
        Need(GameMenu.ReadPressure(written) == CapsLock && GameMenu.WithNativeKeys(written,CapsLock) == written,"read back the same, written again the same");
        Need(written.EndsWith(section) && written.Split((char)10).Count(l => l.Trim() == "[keys.native]") == 1,"one section, last");
        Need(written.Contains(head) && written.Contains(tail) && KeyContextChecks.Same(GameMenu.ReadKeys(written),GameMenu.ReadKeys(file))
            && KeyContextChecks.Same(GameMenu.ReadContextKeys(written,1),GameMenu.ReadContextKeys(file,1)) && GameMenu.SectionField(written,"mouse","enabled") == "false"
            && GameMenu.SectionField(written,"window","x") == "42" && GameMenu.ReadPad(written)[0] == 1 && OverlayKey.Read(written) == OverlayKey.Insert,
            "the rest of the file as it was");
        string back = GameMenu.WithNativeKeys(written,LAlt);
        Need(!back.Contains("[keys.native]") && !back.Contains(GameMenu.NativeComment) && GameMenu.ReadPressure(back) == LAlt && back.Contains(head) && back.Contains(tail),
            "at the default again: the section gone, the rest kept");
        Need(GameMenu.WithNativeKeys("",0) == GameMenu.NativeText(0),"no file: the section alone");
        var mine = GameMenu.DefaultKeys(); mine[At("Y")] = new[]{0x47,0};
        var flying = GameMenu.ContextDefaults(3); flying[At("RB")] = new[]{0x01,0};
        var others = new[]{GameMenu.WithKeys(written,mine),GameMenu.WithContextKeys(written,flying,3),GameMenu.WithLayout(written,0),
            GameMenu.WithSectionField(written,"mouse","enabled","true"),GameMenu.WithPad(written,new[]{1,0,2,3,4,5,6,7,8,9,10,11,12,13,14,15}),OverlayKey.Merge(written,0x71)};
        foreach (string other in others)
            Need(GameMenu.ReadPressure(other) == CapsLock && other.Contains(section),"another section written: the gauge's kept");
        Need(KeyContextChecks.Same(GameMenu.ReadKeys(others[0]),mine) && KeyContextChecks.Same(GameMenu.ReadContextKeys(others[1],3),flying),"on foot's and the aircraft's written");
    }

    static void Holders() {
        string nl = ((char)10).ToString();
        string file = "[keys.vehicle]" + nl + "X = \"CapsLock\"" + nl + "[keys.aircraft]" + nl + "A = \"RAlt\"" + nl;
        var all = GameMenu.AllContextKeys(file,true);
        Need(all.Length == GameMenu.Contexts.Length && GameMenu.AllContextKeys(file,false).Length == 1,"every context's keys, on foot's alone with the contexts off");
        var vehicle = GameMenu.KeyHolder(all,CapsLock);
        Need(vehicle != null && vehicle[0] == 1 && vehicle[1] == At("X"),"a vehicle's key: the vehicle's X");
        var aircraft = GameMenu.KeyHolder(all,RAlt);
        Need(aircraft != null && aircraft[0] == 3 && aircraft[1] == At("A"),"an aircraft's key: the aircraft's A");
        var space = GameMenu.KeyHolder(all,0x20);
        Need(space != null && space[0] == 0 && space[1] == At("A"),"Space: on foot's A first");
        Need(GameMenu.KeyHolder(GameMenu.AllContextKeys(file,false),CapsLock) == null && GameMenu.KeyHolder(all,LAlt) == null && GameMenu.KeyHolder(all,0) == null,
            "a key no context has, or none");
    }

    static void Switch() {
        string before = Environment.GetEnvironmentVariable("KELVAROQ_NATIVE_KBM");
        try {
            var said = new Dictionary<string,bool> { {"0",false}, {" 0 ",false}, {"off",false}, {"OFF",false}, {" Off ",false}, {"1",true}, {"on",true}, {"",true}, {"false",true}, {"00",true} };
            foreach (var pair in said) {
                Environment.SetEnvironmentVariable("KELVAROQ_NATIVE_KBM",pair.Key);
                Need(GameMenu.NativeOn == pair.Value,"KELVAROQ_NATIVE_KBM=\"" + pair.Key + "\"");
            }
            Environment.SetEnvironmentVariable("KELVAROQ_NATIVE_KBM",null);
            Need(GameMenu.NativeOn,"KELVAROQ_NATIVE_KBM absent: on");
        } finally { Environment.SetEnvironmentVariable("KELVAROQ_NATIVE_KBM",before); }
    }

    static void Texts() {
        var keys = new[]{"menu.keys.native","menu.keys.native.help","menu.keys.native.pressure","menu.keys.native.pressure.help","menu.keys.map","search.menu.keys.native"};
        var fr = new[]{"Clavier-souris natif","Chaque touche envoie au jeu ses propres actions, selon la situation.","Jauge de pression",
            "Touche tapée : la jauge s'ouvre, la souris règle la pression des gâchettes. Touche tenue : réglage tant qu'elle est tenue.","Carte des contrôles",
            "clavier, souris, natif, pression, jauge, gâchette, alt"};
        var en = new[]{"Native keyboard and mouse","Each key sends the game its own actions for what you are doing.","Pressure gauge",
            "Tap: the gauge opens and the mouse sets the triggers' pressure. Hold: adjust while held.","Control map","keyboard, mouse, native, pressure, gauge, trigger, alt"};
        for (int i = 0; i < keys.Length; i++) {
            Need(GameMenu.Text("fr",keys[i]) == fr[i],"fr: " + keys[i] + " as the engine says it");
            Need(GameMenu.Text("en",keys[i]) == en[i],"en: " + keys[i] + " as the engine says it");
        }
        foreach (string code in Locale.Codes) {
            var texts = GameMenu.Texts(code);
            for (int i = 0; i < keys.Length; i++) {
                string said;
                Need(texts.TryGetValue(keys[i],out said) && !String.IsNullOrWhiteSpace(said),code + ": " + keys[i]);
                Need(code == "en" || keys[i].StartsWith("search.",StringComparison.Ordinal) || said != en[i],code + ": " + keys[i] + " translated");
            }
            string held;
            Need(new Locale(code).Strings.TryGetValue("nativeKeyHeld",out held) && held.Contains("{0}") && held.Contains("{1}"),code + ": nativeKeyHeld");
        }
    }

    static void Map() {
        string nl = ((char)10).ToString();
        string file = "[keys.vehicle]" + nl + "RB = \"Mouse1, Mouse4\"" + nl + "[keys.native]" + nl + "pressure = \"CapsLock\"" + nl;
        int rb = At("RB");
        var vehicle = GameMenu.ControlMap("fr",GameMenu.ReadContextKeys(file,1),GameMenu.ReadPressure(file));
        var foot = GameMenu.ControlMap("fr",GameMenu.ReadContextKeys(file,0),GameMenu.ReadPressure(file));
        string given = GameMenu.KeyLabel(0x01) + ", " + GameMenu.KeyLabel(0x05);
        Need(vehicle.Count == GameMenu.Actions.Length + 1 && Enumerable.Range(0,GameMenu.Actions.Length).All(a => vehicle[a].Key == GameMenu.Tr("fr","bind." + GameMenu.Actions[a])),
            "the 24 functions in the rows' order");
        Need(vehicle[GameMenu.Actions.Length].Key == "Jauge de pression" && vehicle[GameMenu.Actions.Length].Value == GameMenu.KeyLabel(CapsLock),"the gauge's key last");
        Need(vehicle[rb].Value == given && given == "Left Click, Mouse 4","the vehicle: the key given in its map");
        Need(foot[rb].Value == GameMenu.KeysLabel(GameMenu.DefaultKeys()[rb]) && foot[rb].Value != given,"on foot: the vehicle's key not in its map");
        Need(GameMenu.KeysLabel(new[]{0,0}) == "—" && GameMenu.KeysLabel(new[]{0,0x0D}) == "Enter" && GameMenu.KeysLabel(new[]{0x20,0x0D}) == "Space, Enter","a place's keys as the map says them");
        Need(GameMenu.ControlMap("en",GameMenu.ContextDefaults(3),0).Last().Value == "—","no gauge key: the dash");
    }
}

internal sealed partial class Shell {
    internal static void NativeKeyWindowChecks(string home) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("nativeKeys: " + what); };
        bool still = Motion.Still;
        string nativeWas = Environment.GetEnvironmentVariable("KELVAROQ_NATIVE_KBM"), contextsWas = Environment.GetEnvironmentVariable("KELVAROQ_KEY_CONTEXTS"),
            bindingsWas = Environment.GetEnvironmentVariable("KELVAROQ_KEY_BINDINGS");
        int rb = Array.IndexOf(GameMenu.Actions,"RB"), x = Array.IndexOf(GameMenu.Actions,"X");
        try {
            Motion.Still = true;
            Environment.SetEnvironmentVariable("KELVAROQ_NATIVE_KBM",null);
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
                shell.demoNativeEnabled = true;
                string gauge = GameMenu.Tr(code,"menu.keys.native.pressure"), mapName = GameMenu.Tr(code,"menu.keys.map");
                Action build = () => {
                    shell.RenderPage(false);
                    need(shell.lastPageFailure == null,code + ": the controls page built (" + (shell.lastPageFailure == null ? "" : shell.lastPageFailure.Message) + ")");
                };
                Func<int,Button> gaugeKey = vk => Logical(shell.sectionHost).OfType<Button>().FirstOrDefault(b => NameOf(b) == gauge + ", " + GameMenu.KeyLabel(vk));
                Func<string,List<string>> mapOf = context => {
                    var block = Logical(shell.sectionHost).OfType<Border>().FirstOrDefault(b => NameOf(b) == mapName + ", " + GameMenu.Tr(code,"menu.keys.context." + context));
                    return block == null ? null : Logical(block).OfType<StackPanel>().Select(NameOf).Where(n => n.Length > 0).ToList();
                };
                Func<List<string>> rowNames = () => Logical(shell.sectionHost).OfType<FrameworkElement>().Where(e => (e.Tag as string) == RowTag).Select(NameOf).ToList();
                Func<List<string>> texts = () => Logical(shell.sectionHost).OfType<TextBlock>().Select(t => t.Text).ToList();
                string kicker = GameMenu.Tr(code,"menu.keys.native").ToUpper(shell.locale.Culture);
                build();
                var rows = rowNames();
                int at = rows.IndexOf(gauge);
                need(at > 1 && at + 1 < rows.Count && rows[at - 2] == GameMenu.Tr(code,"menu.keys.reset") && rows[at - 1] == GameMenu.Tr(code,"menu.keys.native.enabled")
                    && rows[at + 1] == mapName && rows.LastIndexOf(gauge) == at,
                    code + ": the switch after Restore all keys, the gauge after it, the map after the gauge (" + String.Join(" | ",rows.Skip(Math.Max(0,at - 2)).Take(4)) + ")");
                need(texts().Contains(kicker) && texts().Contains(GameMenu.Tr(code,"menu.keys.native.pressure.help")) && texts().Contains(GameMenu.Tr(code,"menu.keys.native.help")),
                    code + ": the intertitle and the helps");
                var shown = gaugeKey(GameMenu.PressureDefault);
                need(shown != null && (shown.Content as string) == "Left Alt" && shown.IsEnabled,code + ": Left Alt shown");
                var foot = mapOf("on_foot");
                var footDefaults = GameMenu.ControlMap(code,GameMenu.DefaultKeys(),GameMenu.PressureDefault).Select(l => l.Key + ", " + l.Value).ToList();
                need(foot != null && foot.SequenceEqual(footDefaults),code + ": on foot's map (" + (foot == null ? "none" : String.Join(" | ",foot.Take(3))) + ")");
                need(SearchMatches("gauge",shell.SearchTexts(gauge,null,"menu.keys.native")) && SearchMatches("alt",shell.SearchTexts(gauge,null,"menu.keys.native")),
                    code + ": found by its keywords");
                if (code != "fr") continue;
                need(SearchMatches("jauge",shell.SearchTexts(gauge,null,"menu.keys.native")) && SearchMatches("gachette",shell.SearchTexts(gauge,null,"menu.keys.native")),
                    "fr: found by its French keywords");
                Func<List<RadioButton>> contexts = () => {
                    var track = Logical(shell.sectionHost).OfType<Border>().FirstOrDefault(b => NameOf(b) == GameMenu.Tr(code,"menu.keys.context"));
                    return track == null ? new List<RadioButton>() : Logical(track).OfType<RadioButton>().ToList();
                };
                contexts()[1].IsChecked = true;
                build();
                var vehicleDefaults = GameMenu.ControlMap(code,GameMenu.ContextDefaults(1),GameMenu.PressureDefault).Select(l => l.Key + ", " + l.Value).ToList();
                need(shell.keyContext == 1 && mapOf("on_foot") == null && mapOf("vehicle") != null && mapOf("vehicle").SequenceEqual(vehicleDefaults),"fr: the vehicle's map");
                var second = Logical(shell.sectionHost).OfType<Button>().FirstOrDefault(b => NameOf(b) == GameMenu.Tr(code,"bind.RB") + ", 2, " + GameMenu.KeyLabel(0x06));
                need(second != null,"fr: the vehicle's RB, second place");
                second.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                shell.BindMousePressed(0x05);
                build();
                string given = GameMenu.Tr(code,"bind.RB") + ", " + GameMenu.KeyLabel(0x01) + ", " + GameMenu.KeyLabel(0x05);
                need(mapOf("vehicle") != null && mapOf("vehicle")[rb] == given,"fr: the key given in the vehicle's map (" + (mapOf("vehicle") == null ? "none" : mapOf("vehicle")[rb]) + ")");
                contexts()[0].IsChecked = true;
                build();
                need(shell.keyContext == 0 && mapOf("on_foot") != null && mapOf("on_foot")[rb] == footDefaults[rb] && !mapOf("on_foot").Contains(given),
                    "fr: not in on foot's map (" + (mapOf("on_foot") == null ? "none" : mapOf("on_foot")[rb]) + ")");
                gaugeKey(GameMenu.PressureDefault).RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                need(shell.bindAction == PressureBind && texts().Contains(shell.T("bindKeyHint")),"fr: the gauge's key waited for");
                shell.PressurePressed(0x20);
                string onFoot = shell.T("nativeKeyHeld",GameMenu.Tr(code,"bind.A"),GameMenu.Tr(code,"menu.keys.context.on_foot"));
                need(shell.bindNote == onFoot && shell.bindAction == PressureBind && shell.demoPressure == GameMenu.PressureDefault && texts().Contains(onFoot),
                    "fr: Space refused, on foot's A (" + shell.bindNote + ")");
                int lights = GameMenu.KeyAtPlace(0x23);
                shell.PressurePressed(lights);
                string inVehicle = shell.T("nativeKeyHeld",GameMenu.Tr(code,"bind.B"),GameMenu.Tr(code,"menu.keys.context.vehicle"));
                need(shell.bindNote == inVehicle && shell.bindAction == PressureBind && shell.demoPressure == GameMenu.PressureDefault,"fr: H refused, the vehicle's lights (" + shell.bindNote + ")");
                shell.PressurePressed(0x79);
                need(shell.bindNote == shell.T("bindRefused_panel") && shell.bindAction == PressureBind,"fr: F10 refused, the panel's");
                shell.BindMousePressed(0x02);
                need(shell.bindAction == PressureBind && shell.demoPressure == GameMenu.PressureDefault,"fr: the right button refused, on foot's aim");
                shell.PressurePressed(0x14);
                need(shell.bindAction == -1 && shell.bindNote == null && shell.demoPressure == 0x14,"fr: Caps Lock taken");
                build();
                var back = Logical(shell.sectionHost).OfType<Button>().FirstOrDefault(b => NameOf(b) == shell.T("restoreKeyTo",GameMenu.KeyLabel(GameMenu.PressureDefault)));
                need(gaugeKey(0x14) != null && back != null && mapOf("on_foot").Last() == gauge + ", " + GameMenu.KeyLabel(0x14),"fr: Caps Lock shown, in the map, Left Alt one click away");
                back.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                need(shell.demoPressure == GameMenu.PressureDefault,"fr: back to Left Alt");
                build();
                need(gaugeKey(GameMenu.PressureDefault) != null && !Logical(shell.sectionHost).OfType<Button>().Any(b => NameOf(b) == shell.T("restoreKeyTo",GameMenu.KeyLabel(GameMenu.PressureDefault))),
                    "fr: at the default, no way back");
                gaugeKey(GameMenu.PressureDefault).RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                shell.PressureKey(Key.Delete);
                need(shell.bindAction == -1 && shell.demoPressure == 0,"fr: Delete, no key");
                build();
                need(gaugeKey(0) != null && mapOf("on_foot").Last() == gauge + ", " + GameMenu.KeyLabel(0),"fr: no key shown");
                gaugeKey(0).RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                shell.PressureKey(Key.Escape);
                need(shell.bindAction == -1 && shell.demoPressure == 0,"fr: Escape gives up");
                build();
                gaugeKey(0).RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                contexts()[2].IsChecked = true;
                need(shell.bindAction == -1 && shell.keyContext == 2 && shell.demoPressure == 0,"fr: another context gives up the gauge's wait");
                shell.demoPressure = GameMenu.PressureDefault; shell.keyContext = 0;
                Environment.SetEnvironmentVariable("KELVAROQ_KEY_BINDINGS","0");
                build();
                string forced = GameMenu.Format(GameMenu.Tr(code,"menu.status.forced"),"KELVAROQ_KEY_BINDINGS");
                var locked = Logical(shell.sectionHost).OfType<OptRow>().FirstOrDefault(r => NameOf(r) == gauge);
                need(gaugeKey(GameMenu.PressureDefault) != null && !gaugeKey(GameMenu.PressureDefault).IsEnabled && locked != null
                    && Logical(locked).OfType<TextBlock>().Any(t => t.Text == forced),"fr: locked by KELVAROQ_KEY_BINDINGS=0");
                Environment.SetEnvironmentVariable("KELVAROQ_KEY_BINDINGS",null);
                Environment.SetEnvironmentVariable("KELVAROQ_NATIVE_KBM","0");
                build();
                rows = rowNames();
                need(!rows.Contains(gauge) && !rows.Contains(mapName) && !texts().Contains(kicker) && rows.Contains(GameMenu.Tr(code,"menu.keys.reset"))
                    && rows.Contains(GameMenu.Tr(code,"menu.keys.context")),"fr: KELVAROQ_NATIVE_KBM=0, no gauge and no map");
                Environment.SetEnvironmentVariable("KELVAROQ_NATIVE_KBM",null);
            }
            string nl = ((char)10).ToString(), path = OverlayKey.PathIn(home);
            File.WriteAllText(path,"[keys]" + nl + "X = \"G\"" + nl + "[keys.vehicle]" + nl + "RB = \"Mouse1, Mouse4\"" + nl + "[mouse]" + nl + "enabled = false" + nl);
            var real = ShellIn(home,new Preferences { onboarded = true, language = "en" });
            need(real.PressureNow() == GameMenu.PressureDefault,"the file: Left Alt");
            need(real.PressureRefusal(0x47) == real.T("nativeKeyHeld",GameMenu.Tr("en","bind.X"),GameMenu.Tr("en","menu.keys.context.on_foot"))
                && real.PressureRefusal(0x14) == null,"the file: G refused (on foot's X), Caps Lock free");
            real.SavePressure(0x14);
            string text = File.ReadAllText(path);
            need(GameMenu.ReadPressure(text) == 0x14 && real.PressureNow() == 0x14 && text.EndsWith(GameMenu.NativeText(0x14)) && GameMenu.ReadKeys(text)[x][0] == 0x47
                && KeyContextChecks.Same(GameMenu.ReadContextKeys(text,1),real.KeysIn(1)) && real.KeysIn(1)[rb][1] == 0x05 && GameMenu.SectionField(text,"mouse","enabled") == "false",
                "the file: [keys.native] written, the rest kept");
            real.SavePressure(GameMenu.PressureDefault);
            text = File.ReadAllText(path);
            need(!text.Contains("[keys.native]") && GameMenu.ReadKeys(text)[x][0] == 0x47 && real.KeysIn(1)[rb][1] == 0x05,"the file: at the default, the section gone");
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
