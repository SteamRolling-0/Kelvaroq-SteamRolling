// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class ReflexOffer43Checks {
    internal static Dictionary<string,object> AfterGame(bool xell) {
        var caps = Demo.GameCaps("rtx50",12227,null);
        ((Dictionary<string,object>)caps["card"])["reflex_available"] = false;
        ((Dictionary<string,object>)caps["frame_generation"])["reflex_forced"] = false;
        ((Dictionary<string,object>)caps["frame_generation"])["xess"] = xell
            ? new Dictionary<string,object> { {"available",true}, {"most","2x"}, {"reason",null}, {"reason_id",null}, {"version","frame generation 1.3.1, low latency 1.3.2"} }
            : new Dictionary<string,object> { {"available",null}, {"most",null}, {"reason",null}, {"reason_id","not_asked"}, {"version",null} };
        return caps;
    }
    internal static Gpu Rtx5070() { return new Gpu { name = "NVIDIA GeForce RTX 5070", vendor = 0x10de, vram = 12L << 30 }; }

    internal static void Run() {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("reflexOffer43: " + what); };
        string forcedBefore = Environment.GetEnvironmentVariable("KELVAROQ_FRAME_GENERATOR"), earlyBefore = Environment.GetEnvironmentVariable(ReflexOffer.Variable);
        try {
            Environment.SetEnvironmentVariable("KELVAROQ_FRAME_GENERATOR",null);
            var gpu = Rtx5070();
            var xell = AfterGame(true);
            var driver = AfterGame(false);
            string word = ReflexOffer.Lock(gpu,xell,null,false,true);
            need(word == null,"RTX 5070, the last game with XeSS as the generator, Automatique now: Reflex offered at the next start (" + (word ?? "null") + ")");
            foreach (string generator in new[]{"dlss","fsr"}) {
                word = ReflexOffer.Lock(gpu,xell,generator,false,true);
                need(word == null,"RTX 5070, " + generator + " now: Reflex offered at the next start (" + (word ?? "null") + ")");
            }
            need(ReflexOffer.XellRan(xell) && !ReflexOffer.XellRan(driver) && !ReflexOffer.XellRan(null),"Xe Low Latency read from frame_generation.xess");
            need(ReflexOffer.Lock(gpu,xell,"xess",false,true) == ReflexOffer.Xell,"XeSS still the generator: Xe Low Latency's lock");
            need(ReflexOffer.Lock(gpu,xell,null,true,true) == ReflexOffer.Xell,"the game with Xe Low Latency in progress: its lock");
            foreach (string generator in new[]{null,"dlss","fsr","xess"})
                need(ReflexOffer.Lock(gpu,driver,generator,false,true) == ReflexOffer.Refused,"the driver's refusal, " + (generator ?? "Automatique") + ": not offered");
            var ran = Demo.GameCaps("rtx50",12227,null);
            ((Dictionary<string,object>)ran["card"])["reflex_available"] = true;
            foreach (string generator in new[]{null,"xess"}) {
                need(ReflexOffer.Lock(gpu,null,generator,false,true) == null,"before any game, " + (generator ?? "Automatique") + ": offered");
                need(ReflexOffer.Lock(gpu,ran,generator,false,true) == null,"after a game that ran Reflex, " + (generator ?? "Automatique") + ": offered");
            }
            Environment.SetEnvironmentVariable("KELVAROQ_FRAME_GENERATOR"," XeSS ");
            need(ReflexOffer.XessNext("dlss") && ReflexOffer.Lock(gpu,xell,"dlss",false,true) == ReflexOffer.Xell,"KELVAROQ_FRAME_GENERATOR=XeSS: Xe Low Latency's lock");
            Environment.SetEnvironmentVariable("KELVAROQ_FRAME_GENERATOR","dlss");
            need(!ReflexOffer.XessNext("xess") && ReflexOffer.Lock(gpu,xell,"xess",false,true) == null,"KELVAROQ_FRAME_GENERATOR=dlss: Reflex offered");
            Environment.SetEnvironmentVariable("KELVAROQ_FRAME_GENERATOR",null);
            foreach (string generator in new[]{null,"xess"})
                need(ReflexOffer.Lock(gpu,xell,generator,false,false) == ReflexOffer.Refused,"without early, " + (generator ?? "Automatique") + ": test.42's lock");
            Environment.SetEnvironmentVariable(ReflexOffer.Variable,null);
            need(ReflexOffer.Early,ReflexOffer.Variable + ": on by default");
            Environment.SetEnvironmentVariable(ReflexOffer.Variable,"0");
            need(!ReflexOffer.Early,ReflexOffer.Variable + "=0: off");
            var amd = new Gpu { name = "AMD Radeon RX 9070 XT", vendor = 0x1002, vram = 16L << 30 };
            need(ReflexOffer.Lock(amd,null,null,false,true) == ReflexOffer.Refused && ReflexOffer.Lock(null,null,null,false,true) == ReflexOffer.Refused,"no NVIDIA card: no Reflex");
        } finally {
            Environment.SetEnvironmentVariable("KELVAROQ_FRAME_GENERATOR",forcedBefore);
            Environment.SetEnvironmentVariable(ReflexOffer.Variable,earlyBefore);
        }
        Console.WriteLine("reflexOffer43: after a game with XeSS as the generator, Reflex offered at the next start once XeSS is no longer it, Xe Low Latency's lock while it is or"
            + " while that game runs; the driver's refusal locked as before; offered before any game; KELVAROQ_FRAME_GENERATOR as the engine takes it; " + ReflexOffer.Variable + "=0 test.42's lock");
    }
}

internal sealed partial class Shell {
    internal static void ReflexOffer43WindowChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("reflexOffer43: " + what); };
        var kept = new Dictionary<string,string>();
        foreach (string name in new[]{"KELVAROQ_FRAME_GENERATOR",ReflexOffer.Variable,"KELVAROQ_OVERLAY_ADAPTER"}) {
            kept[name] = Environment.GetEnvironmentVariable(name);
            Environment.SetEnvironmentVariable(name,null);
        }
        try {
            foreach (string code in new[]{"en","fr"}) {
                var shell = new Shell(home,new Preferences { onboarded = true, language = code },true);
                string reflexName = GameMenu.Label(Setting("reflex"),code,false), warpName = shell.M("menu.frame_warp");
                string xellWhy = shell.T("reflexXell"), notOffered = shell.T("fgNotOffered");
                Func<string,GraphicsSettings> settings = generator => {
                    var g = GraphicsSettings.Defaults(); g.Upscaler = "dlss"; g.FrameGeneration = "off"; g.FrameGenerator = generator; g.Reflex = "on"; return g;
                };
                Func<OptRow> reflexRow = () => RowNamed(shell,reflexName);
                Func<CheckBox> warp = () => { var row = RowNamed(shell,warpName); return row == null ? null : Logical(row).OfType<CheckBox>().FirstOrDefault(); };
                Func<string> reflexSays = () => {
                    var row = reflexRow();
                    if (row == null) return "no row";
                    return RowSays(row,xellWhy) ? "Xe Low Latency" : RowSays(row,notOffered) ? notOffered : RowOpen(row,reflexName) ? "free" : "locked";
                };
                const string gpu = "NVIDIA GeForce RTX 5070";

                BuildUpscaling(shell,"reflexOffer43",gpu,0x10de,12,ReflexOffer43Checks.AfterGame(true),settings(null));
                need(reflexRow() != null && RowOpen(reflexRow(),reflexName) && !RowSays(reflexRow(),notOffered) && ChoicesOf(reflexRow())[1].IsChecked == true,
                    code + ": after a game with XeSS as the generator, Automatique now: Reflex free, the file's On (" + reflexSays() + ")");
                need(warp() != null && warp().IsEnabled && !RowSays(RowNamed(shell,warpName),notOffered),code + ": Frame Warp free");
                BuildUpscaling(shell,"reflexOffer43",gpu,0x10de,12,ReflexOffer43Checks.AfterGame(true),settings("xess"));
                need(!RowOpen(reflexRow(),reflexName) && RowSays(reflexRow(),xellWhy) && !RowSays(reflexRow(),notOffered),code + ": XeSS chosen: Reflex locked with Xe Low Latency's reason (" + reflexSays() + ")");
                need(warp() != null && warp().IsEnabled,code + ": XeSS chosen: Frame Warp free");
                BuildUpscaling(shell,"reflexOffer43",gpu,0x10de,12,ReflexOffer43Checks.AfterGame(false),settings(null));
                need(!RowOpen(reflexRow(),reflexName) && RowSays(reflexRow(),notOffered),code + ": the driver's refusal: Reflex not offered (" + reflexSays() + ")");
                need(warp() != null && !warp().IsEnabled && RowSays(RowNamed(shell,warpName),notOffered),code + ": the driver's refusal: Frame Warp not offered");
                BuildUpscaling(shell,"reflexOffer43",gpu,0x10de,12,null,settings("xess"));
                need(RowOpen(reflexRow(),reflexName) && warp() != null && warp().IsEnabled,code + ": before any game: Reflex and Frame Warp free (" + reflexSays() + ")");
                Environment.SetEnvironmentVariable(ReflexOffer.Variable,"0");
                BuildUpscaling(shell,"reflexOffer43",gpu,0x10de,12,ReflexOffer43Checks.AfterGame(true),settings(null));
                need(!RowOpen(reflexRow(),reflexName) && RowSays(reflexRow(),notOffered) && warp() != null && !warp().IsEnabled,
                    code + ": " + ReflexOffer.Variable + "=0: test.42's lock (" + reflexSays() + ")");
                Environment.SetEnvironmentVariable(ReflexOffer.Variable,null);
            }
        } finally { foreach (var pair in kept) Environment.SetEnvironmentVariable(pair.Key,pair.Value); }
        Console.WriteLine("reflexOffer43 (window): on an RTX 5070 after a game with XeSS as the generator, Reflex and Frame Warp free with Automatique, Reflex locked with Xe Low Latency's"
            + " reason while XeSS is chosen; the driver's refusal locks both; free before any game; " + ReflexOffer.Variable + "=0 test.42's lock; English and French");
    }
}
}
