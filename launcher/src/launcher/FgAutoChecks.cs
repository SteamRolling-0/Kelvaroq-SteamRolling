// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class FgAutoChecks {
    internal static void Run() {
        var failed = new List<string>();
        Action<string,bool,string> rule = (id,ok,what) => { if (!ok) failed.Add(id + " " + what); };
        const long G = 1L << 30;

        var g = GraphicsSettings.Defaults();
        rule("A1",!FgAuto.On(g) && g.Field(FgAuto.Field) == null,"off without the key");
        FgAuto.Set(g,true);
        rule("A1",FgAuto.On(g) && Equals(g.Field(FgAuto.Field),true),"true written");
        string effect;
        rule("A1",GraphicsSettings.Effects.TryGetValue(FgAuto.Field,out effect) && effect == "live","live");

        rule("A2",FgAuto.ForcedOn("0") == false && FgAuto.ForcedOn("off") == false && FgAuto.ForcedOn("1") == true && FgAuto.ForcedOn("yes") == true
            && FgAuto.ForcedOn(null) == null && FgAuto.ForcedOn("") == null,"the variable's words");
        var off = GraphicsSettings.Defaults();
        rule("A2",FgAuto.Effective(g,"0") == false && FgAuto.Effective(off,"1") == true && FgAuto.Effective(g,null) == true && FgAuto.Effective(off,null) == false,"the variable over the option");
        rule("A2",FgAuto.Lock("1","{0}") == FgAuto.Env && FgAuto.Lock(null,"{0}") == null,"locked while the variable is set");

        Func<string,int,long,long,Tuning> tuned = (name,vendor,vram,ram) => Tuning.For(new Hardware { gpus = new[]{ new Gpu { name = name, vendor = vendor, vram = vram * G, dxr = 11 } },
            physical = 8, logical = 16, ram = ram * G, available_ram = ram * G / 2 },true);
        var pcs = new[]{ tuned("NVIDIA GeForce RTX 3060",0x10de,8,16), tuned("NVIDIA GeForce RTX 4060 Laptop GPU",0x10de,8,16), tuned("AMD Radeon RX 6600",0x1002,8,16),
            tuned("AMD Radeon RX 9070 XT",0x1002,16,16), tuned("Intel(R) Arc(TM) B580 Graphics",0x8086,12,32), tuned("NVIDIA GeForce RTX 5080",0x10de,16,32) };
        foreach (var t in pcs) {
            var fresh = GraphicsSettings.Defaults(); fresh.Recommend(t);
            var perf = GraphicsSettings.Defaults(); perf.Recommend(GraphicsGoal.For(t,GraphicsGoal.Performance));
            rule("A3",fresh.Field(FgAuto.Field) == null && !FgAuto.On(fresh) && perf.Field(FgAuto.Field) == null
                && !GraphicsSettings.RecommendedBlock(t).ContainsKey(FgAuto.Field),"the first start, the recommended block and Performance leave it off (" + t.Tier + ")");
        }

        var rtx = tuned("NVIDIA GeForce RTX 4070",0x10de,12,32);
        var file = GraphicsSettings.Defaults();
        var game = new GameEntry { console = rtx.Console };
        var prefs = new Preferences { console = rtx.Console };
        rule("A4",!Optimizer.Diff(rtx,file,game,prefs,false).Any(c => c.Key == "frameGenerationAuto"),"Optimize: not listed while off");
        foreach (bool chosen in new[]{ true, false }) {
            FgAuto.Set(file,chosen);
            var all = Optimizer.Diff(rtx,file,game,prefs,false);
            rule("A4",!all.Any(c => c.Key == "frameGenerationAuto"),"Optimize: not listed while the player has it " + (chosen ? "on" : "off"));
            var before = Optimizer.Remember(file,game,prefs);
            Optimizer.Apply(all,rtx,file,game,prefs,false);
            rule("A4",Equals(file.Field(FgAuto.Field),chosen),"Optimize applied: the player's " + (chosen ? "on" : "off") + " kept");
            Optimizer.Undo(before,file,game,prefs);
            rule("A4",Equals(file.Field(FgAuto.Field),chosen),"Optimize undone: the player's " + (chosen ? "on" : "off") + " kept");
        }

        var contract = SettingsContractChecks.Contract();
        var keys = contract.Get("keys") as Dictionary<string,object>;
        var key = keys == null ? null : keys.Get(FgAuto.Field) as Dictionary<string,object>;
        rule("A5",key != null && key.Get("type") as string == "bool" && Equals(key.Get("default"),false) && key.Get("effect") as string == "live"
            && key.Get("label") as string == FgAuto.MenuKey,"the contract's key");
        foreach (string code in Locale.Codes) {
            var menu = GameMenu.Texts(code);
            foreach (string k in new[]{ FgAuto.MenuKey, FgAuto.MenuKey + ".help", "search." + FgAuto.MenuKey })
                rule("A5",menu.ContainsKey(k) && menu[k].Length > 0,code + ": " + k);
        }

        if (failed.Count > 0) throw new InvalidOperationException("fgAuto: " + failed.Count + " failed: " + String.Join(" | ",failed));
        Console.WriteLine("fgAuto: off without the key, true written, live; KELVAROQ_FG_AUTO locks it and decides; no key at the first start, in the recommended block or under"
            + " Performance on every typical PC; Optimize never lists it and keeps the player's choice; the contract's key; F10's words in " + Locale.Codes.Length + " languages");
    }
}

internal sealed partial class Shell {
    internal static void FgAutoRowChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("fgAuto (window): " + what); };
        string variableBefore = Environment.GetEnvironmentVariable(FgAuto.Env);
        try {
            Environment.SetEnvironmentVariable(FgAuto.Env,null);
            foreach (string code in new[]{"fr","en","ru"}) {
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,p,true);
                string caption = shell.M(FgAuto.MenuKey), generatorName = GameMenu.Label(Setting("frame_generator"),code,false),
                    reflexName = GameMenu.Label(Setting("reflex"),code,false);
                Action<GraphicsSettings> build = g => {
                    shell.hardware = Hardware.Sample();
                    shell.hardware.gpus[0].name = "NVIDIA GeForce RTX 4070"; shell.hardware.gpus[0].vram = 12L << 30;
                    shell.demoCapabilities = null; shell.demoGraphics = g;
                    shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 1;
                    shell.advancedOpen.Clear(); shell.unavailableOpen.Clear(); shell.lastPageFailure = null;
                    shell.RenderPage(false);
                    need(shell.lastPageFailure == null,code + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
                };
                Func<CheckBox> toggle = () => shell.fgAutoRow == null ? null : Logical(shell.fgAutoRow).OfType<CheckBox>().FirstOrDefault(c => NameOf(c) == caption);
                Func<GraphicsSettings> twoX = () => { var g = GraphicsSettings.Defaults(); g.Upscaler = "dlss"; g.FrameGeneration = "2x"; return g; };

                build(twoX());
                need(shell.fgAutoRow != null && Logical(shell.stage).Contains(shell.fgAutoRow),code + ": the row shown");
                var holder = shell.fgAutoRow.Parent as Panel;
                var rows = holder == null ? new List<FrameworkElement>() : holder.Children.OfType<FrameworkElement>().Where(e => (e.Tag as string) == RowTag).ToList();
                int at = rows.IndexOf(shell.fgAutoRow), generatorAt = rows.FindIndex(r => NameOf(r).StartsWith(generatorName,StringComparison.Ordinal)),
                    reflexAt = rows.FindIndex(r => NameOf(r).StartsWith(reflexName,StringComparison.Ordinal));
                need(generatorAt >= 0 && at > generatorAt && reflexAt > at,code + ": after the frame generator, before Reflex (" + String.Join(" | ",rows.Select(NameOf)) + ")");
                var texts = Logical(shell.fgAutoRow).OfType<TextBlock>().Select(t => t.Text ?? "").ToList();
                need(texts.Contains(caption) && texts.Contains(shell.M(FgAuto.MenuKey + ".help")),code + ": F10's name and line");
                need(toggle() != null && toggle().IsEnabled && toggle().IsChecked == false,code + ": its switch, off without the key");
                need(!Logical(shell.fgAutoRow).OfType<Button>().Any(b => NameOf(b).StartsWith(shell.T("recoApply") + ": ",StringComparison.Ordinal)),code + ": no recommendation's line, off");
                var on = twoX(); FgAuto.Set(on,true); build(on);
                need(toggle() != null && toggle().IsChecked == true
                    && !Logical(shell.fgAutoRow).OfType<Button>().Any(b => NameOf(b).StartsWith(shell.T("recoApply") + ": ",StringComparison.Ordinal)),code + ": on, the player's, no recommendation's line");
                build(twoX());
                var sw = toggle();
                sw.IsChecked = true; sw.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
                need(Equals(shell.demoGraphics.Field(FgAuto.Field),true),code + ": on written true");
                sw = toggle();
                sw.IsChecked = false; sw.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
                need(Equals(shell.demoGraphics.Field(FgAuto.Field),false),code + ": off written false");

                Environment.SetEnvironmentVariable(FgAuto.Env,"1");
                try {
                    build(twoX());
                    need(toggle() != null && !toggle().IsEnabled && toggle().IsChecked == true
                        && Logical(shell.fgAutoRow).OfType<TextBlock>().Any(t => (t.Text ?? "").Contains(FgAuto.Env)),code + ": locked by the variable, on");
                } finally { Environment.SetEnvironmentVariable(FgAuto.Env,null); }
            }
        } finally { Environment.SetEnvironmentVariable(FgAuto.Env,variableBefore); }
        Console.WriteLine("fgAuto (window): the row after the frame generator and before Reflex, F10's name and line, no recommendation's line on or off, true and false written, the variable's lock");
    }
}
}
