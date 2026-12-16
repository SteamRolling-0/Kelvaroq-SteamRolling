// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Linq;
using System.Collections.Generic;

namespace Kelvaroq {
internal static class AmdReflexChecks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("amdReflex: " + what); }
    static Tuning Tuned(bool nvidia) {
        return new Tuning { Tier = "medium", Console = "series-x", StreamBudget = 0, CardBudget = 0, Upscaler = nvidia ? "dlss" : "fsr", DlssMode = "quality",
            Reflex = nvidia ? "on" : "off", FrameRate = "30", TextureDetail = 0, FrameGeneration = "2x", RayTracing = false };
    }
    static void CheckAdapterSettings() {
        string[] reasons = {null,"NVIDIA",null};
        Need(AdapterSettings.AvailablePick(1,reasons) == -1 && AdapterSettings.AvailablePick(2,reasons) == 2,
            "an unavailable stored choice stays disabled");
        var card = new Dictionary<string,object> { {"tier","rtx50"}, {"device_id",42}, {"reflex_available",true} };
        var caps = new Dictionary<string,object> { {"card",card} };
        foreach (var vendor in new[]{0x1002,0x8086,0}) {
            var gpu = new Gpu { vendor = vendor, name = "RTX 5080", device = 42 };
            Need(!AdapterSettings.Matches(gpu,caps),"stale NVIDIA capabilities");
            Need(!AdapterSettings.Reflex(gpu,caps),"Reflex on a different vendor");
            Need(!AdapterSettings.Rtx(gpu,caps),"DLSS on a different vendor");
            var f = FrameGen.From(caps);
            f.Available["dlss"] = true;
            f.Accepts["dlss"].Add("4x");
            f.DlssNeedsHags = true;
            AdapterSettings.Restrict(f,gpu,true);
            Need(!f.Dlss && !f.DlssNeedsHags && f.Locked("4x","dlss") != null,"stale multipliers");
        }
        var nvidia = new Gpu { vendor = 0x10de, name = "RTX 5080", device = 42 };
        Need(AdapterSettings.Matches(nvidia,caps) && AdapterSettings.Reflex(nvidia,caps),"NVIDIA adapter");
        card["reflex_available"] = false;
        Need(!AdapterSettings.Reflex(nvidia,caps),"Xe Low Latency");
        nvidia.EngineSeries = 30;
        nvidia.device = null;
        Need(AdapterSettings.Family(nvidia,true,null).RtxSeries == 50,"stale family");
        nvidia.device = 42;
        card["device_id"] = 43;
        Need(!AdapterSettings.Matches(nvidia,caps),"different PCI device");
        foreach (int series in new[]{20,30,40,50}) {
            var gpu = new Gpu { vendor = 0x10de, name = "RTX " + series + "80" };
            var f = FrameGen.For(gpu,true,null);
            AdapterSettings.Restrict(f,gpu,true);
            Need(f.Dlss == (series >= 40) && f.Fsr,"native generators " + series);
            Need((f.Locked("4x","dlss") == null) == (series == 50),"native multipliers " + series);
            AdapterSettings.Restrict(f,gpu,false);
            Need(!f.Dlss,"missing component");
        }
        Need(AdapterSettings.Limit(8192,12288) == 8192 && AdapterSettings.Limit(0,12288) == 12288,"launch limit");
        Need(AdapterSettings.Size(8192,k => GameMenu.Tr("fr",k)) == "8 Gio","French limit");
        Need(AdapterSettings.Size(7300,k => GameMenu.Tr("en",k)) == "7300 MiB","English budget");
        Console.WriteLine("adapter settings: AMD Intel NVIDIA, PCI, XeLL, 8 GiB, 7300 MiB");
    }

    internal static void Run() {
        CheckAdapterSettings();
        foreach (string word in new[]{ "on", "boost", "off", null, "bogus" })
            Need(Shell.ReflexShown(word,false) == 0,"not NVIDIA, the file says " + (word ?? "null") + ": the row shows Off");
        Need(Shell.ReflexShown("off",true) == 0 && Shell.ReflexShown("on",true) == 1 && Shell.ReflexShown("boost",true) == 2,"NVIDIA: the file's choice");

        var game = new GameEntry { console = "series-x", shaders = "ready", prepared = 100 };
        var p = new Preferences();
        var amd = Tuned(false);
        var g = GraphicsSettings.Defaults();
        g.Upscaler = "fsr"; g.DlssMode = "quality"; g.FrameGeneration = "2x"; g.TitleFrameRate = "30"; g.TextureDetail = 0; g.RayTracingMode = "off";
        foreach (string word in new[]{ "on", "boost", "off" }) {
            g.Reflex = word;
            var diff = Optimizer.Diff(amd,g,game,p,false);
            Need(diff.All(c => c.Key != "reflex") && Optimizer.Same(amd,g,game,p,false).All(k => k != "reflex"),"AMD, Reflex " + word + ": not counted ("
                + String.Join(",",diff.Select(c => c.Key)) + ")");
            Optimizer.Apply(diff,amd,g,game,p,false);
            Need(g.Reflex == word,"AMD, Reflex " + word + ": the recommendation applied leaves it");
        }

        var nvidia = Tuned(true);
        g.Upscaler = "dlss"; g.Reflex = "off";
        var nv = Optimizer.Diff(nvidia,g,game,p,false);
        Need(nv.Any(c => c.Key == "reflex" && (string)c.Now == "off" && (string)c.Picked == "on"),"NVIDIA, Reflex off: a difference");
        Optimizer.Apply(nv,nvidia,g,game,p,false);
        Need(g.Reflex == "on" && Optimizer.Same(nvidia,g,game,p,false).Contains("reflex"),"NVIDIA: applied, then the same");
        Console.WriteLine("amdReflex: Off shown and never counted or applied on a card that is not NVIDIA's, whatever the file says; NVIDIA's as before");
    }
}
}
