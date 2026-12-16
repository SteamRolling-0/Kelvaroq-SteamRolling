// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class OptimizeChecks {
    static void Check(bool ok,string what) { if (!ok) throw new InvalidOperationException("optimize: " + what); }
    internal static void Run(string home) {
        var t = new Tuning { Tier = "low", Console = "series-s", StreamBudget = 0, CardBudget = 0, Upscaler = "dlss", DlssMode = "performance",
            Reflex = "on", FrameRate = "30", TextureDetail = 0, FrameGeneration = "off", RayTracing = true };
        var g = GraphicsSettings.Defaults(); g.DlssMode = "quality";
        var game = new GameEntry { console = "series-x", shaders = "ready", prepared = 4210 };
        var p = new Preferences { streamBudget = 5000 };
        var diff = Optimizer.Diff(t,g,game,p,false);
        Check(diff.Select(c => c.Key).SequenceEqual(new[]{"upscalerMode","frameRate","console","streamBudget"}),"diff, by importance: " + String.Join(",",diff.Select(c => c.Key)));
        var rtOff = GraphicsSettings.Defaults(); rtOff.DlssMode = "quality"; rtOff.RayTracingMode = "off";
        Check(Optimizer.Diff(t,rtOff,game,p,false).Any(c => c.Key == "rayTracing") && !diff.Any(c => c.Key == "rayTracing"),"ray tracing: off is a difference, absent is not");
        var console = diff.First(c => c.Key == "console");
        Check((string)console.Now == "series-x" && (string)console.Picked == "series-s" && console.Reason == "vram","console change");
        Check(Optimizer.Same(t,g,game,p,false).SequenceEqual(new[]{"upscaler","rayTracing","frameGeneration","textureDetail","reflex","cardBudget","display"}),"same");
        Check(Optimizer.Diff(t,g,game,p,true).Any(c => c.Key == "display"),"wide display");
        var before = Optimizer.Remember(g,game,p);
        Optimizer.Apply(diff.Where(c => c.Key != "console" && c.Key != "streamBudget"),t,g,game,p,false);
        Check(g.DlssMode == "performance" && g.TitleFrameRate == "30" && GraphicsSettings.RayTracingInEffect(g.RayTracingMode) == "dxr","partial: image applied");
        Check(game.console == "series-x" && game.shaders == "ready" && game.prepared == 4210 && p.streamBudget == 5000,"partial: rest kept");
        Check(Optimizer.Diff(t,g,game,p,false).Select(c => c.Key).SequenceEqual(new[]{"console","streamBudget"}),"partial: what is left");
        Optimizer.Apply(Optimizer.Diff(t,g,game,p,false),t,g,game,p,false);
        Check(game.console == "series-s" && game.shaders == "never" && game.prepared == 0 && p.streamBudget == 0,"rest applied");
        Check(Optimizer.Diff(t,g,game,p,false).Count == 0,"nothing left: already optimal");
        g.Save(home,"launcher");
        var read = GraphicsSettings.Load(home);
        Check(Optimizer.Diff(t,read,game,p,false).Count == 0,"saved and read again");
        Optimizer.Undo(before,read,game,p);
        Check(read.DlssMode == "quality" && read.Cap == 0 && read.TitleFrameRate == null && read.RayTracingMode == null,"undo: image");
        Check(game.console == "series-x" && game.shaders == "ready" && game.prepared == 4210 && p.streamBudget == 5000,"undo: console and memory");
        Check(Optimizer.Diff(t,read,game,p,false).Select(c => c.Key).SequenceEqual(diff.Select(c => c.Key)),"undo: the same changes again");
        read.SetDisplay("monitor",@"\\.\DISPLAY2");
        Check(Optimizer.Diff(t,read,game,p,false).Any(c => c.Key == "display" && (string)c.Now == "borderless,own"),"own display");
        Optimizer.Apply(Optimizer.Diff(t,read,game,p,false).Where(c => c.Key == "display"),t,read,game,p,false);
        Check(read.DisplayValue("monitor") == null && !Optimizer.Diff(t,read,game,p,false).Any(c => c.Key == "display"),"display defaults");
        Heavier(home);
        Reasons();
    }
    static void Reasons() {
        const long G = 1L << 30;
        Func<string,long,long,Hardware> pc = (name,vram,ram) => new Hardware { gpus = new[]{ new Gpu { name = name, vendor = 0x10de, vram = vram * G, dxr = 11 } },
            physical = 8, logical = 16, ram = ram * G, available_ram = ram * G * 3 / 4 };
        Func<Tuning,GameEntry,Preferences,GraphicsSettings,string,TuneChange> change = (tuned,entry,prefs,graphics,key) =>
            Optimizer.Diff(tuned,graphics,entry,prefs,false).FirstOrDefault(c => c.Key == key);
        var rtx4070 = pc("NVIDIA GeForce RTX 4070",12,32);
        var t = Tuning.For(rtx4070,true); t.FitOutput(2560,1440);
        var g = GraphicsSettings.Defaults(); g.DlssMode = t.DlssMode == "dlaa" ? "performance" : "dlaa"; g.FrameGeneration = t.FrameGeneration == "2x" ? "off" : "2x";
        var game = new GameEntry { console = "series-x" };
        var mode = change(t,game,new Preferences(),g,"upscalerMode");
        Check(mode != null && mode.Reason == "estimated" && mode.BaseFps == t.AdvisedBase && mode.BaseFps > 0 && mode.Target == 45,"the mode by the estimated base");
        var fg = change(t,game,new Preferences(),g,"frameGeneration");
        Check(t.FrameGeneration == "off" && fg != null && fg.Reason == "unmeasured" && (string)fg.Picked == "off","frame generation: off until measured");
        var measured = FrameGen.From(Files.Json.Deserialize<System.Collections.Generic.Dictionary<string,object>>(
            "{\"format\":\"kelvaroq-capabilities\",\"base_fps\":{\"stable_minute\":38},\"measured_with\":{\"segment_since_s\":600,\"seconds\":600," +
            "\"base_fps\":{\"median\":38,\"low_1pct\":20.5,\"run_average\":38},\"fg_paused_share\":0.0,\"console\":\"series-x\"," +
            "\"upscaler\":{\"running\":\"dlss\",\"mode\":\"quality\",\"custom_percent\":null,\"scale\":0.67},\"render\":{\"width\":1706,\"height\":960,\"from\":\"dlss_feature\"}," +
            "\"output\":{\"width\":2560,\"height\":1440},\"frame_generation\":null,\"ray_tracing\":\"dxr\",\"title_rate\":60,\"frame_rate_cap\":null}}"));
        var after = Tuning.For(rtx4070,true); after.AfterGame(measured); after.FitOutput(2560,1440);
        g.DlssMode = after.DlssMode == "dlaa" ? "performance" : "dlaa";
        mode = change(after,game,new Preferences(),g,"upscalerMode");
        Check(after.BaseMeasured && mode != null && mode.Reason == "measured" && mode.BaseFps == after.AdvisedBase && mode.Target == 45,"the mode by the measured base");
        var radeon = Tuning.For(new Hardware { gpus = new[]{ new Gpu { name = "AMD Radeon RX 7800 XT", vendor = 0x1002, vram = 16 * G, dxr = 11 } },
            physical = 8, logical = 16, ram = 32 * G, available_ram = 24 * G },false);
        radeon.FitOutput(2560,1440);
        var plain = GraphicsSettings.Defaults(); plain.DlssMode = radeon.DlssMode == "dlaa" ? "performance" : "dlaa";
        var none = change(radeon,game,new Preferences(),plain,"upscalerMode");
        Check(radeon.Upscaler == "off" && (none == null || none.Reason == null),"no upscaler: no reason for its mode");
        var shortRam = Tuning.For(pc("NVIDIA GeForce RTX 4070",12,8),true);
        var p = new Preferences { streamBudget = 0 };
        var gs = GraphicsSettings.Defaults(); gs.TitleFrameRate = "60";
        Check(shortRam.Console == "series-s" && change(shortRam,game,p,gs,"console").Reason == "ram" && change(shortRam,game,p,gs,"streamBudget").Reason == "ram"
            && change(shortRam,game,p,gs,"frameRate").Reason == "ram","8 GB of memory with a 12 GB card: the memory said");
        var shortVram = Tuning.For(pc("NVIDIA GeForce RTX 4060",8,32),true);
        Check(shortVram.Console == "series-s" && change(shortVram,game,p,gs,"console").Reason == "vram" && change(shortVram,game,p,gs,"frameRate").Reason == "vram"
            && change(shortVram,game,p,gs,"streamBudget") == null,"an 8 GB card: the card said");
        foreach (string code in Locale.Codes) {
            var l = new Locale(code);
            foreach (string key in new[]{"optReasonMeasured","optReasonEstimated"})
                Check(l.T(key,"38","45").Contains("38") && l.T(key,"38","45").Contains("45"),code + ": " + key);
            Check(l.T("optReasonRam",8).Contains("8"),code + ": optReasonRam");
            Check(l.T("optReasonFamily","RX 9000").Contains("RX 9000") && l.T("optReasonLaptop").Length > 0 && l.T("optReasonUnmeasured").Length > 0,code + ": the new reasons");
        }
        Console.WriteLine("optimize: the upscaler mode and frame generation by the base (measured " + after.AdvisedBase.ToString("0.0",System.Globalization.CultureInfo.InvariantCulture)
            + ", estimated " + t.AdvisedBase.ToString("0.0",System.Globalization.CultureInfo.InvariantCulture) + ", target 45); the console, the budget and the frame rate by the memory that held them");
    }
    static void Heavier(string home) {
        var t = new Tuning { Tier = "medium", Console = "series-x", Upscaler = "dlss", DlssMode = "performance", Reflex = "on", FrameRate = "60",
            TextureDetail = 0, FrameGeneration = "off", RayTracing = true };
        var tester = GraphicsSettings.Defaults(); tester.Upscaler = "off"; tester.Resolution = "3840x2160"; tester.RayTracingMode = "dxr";
        Check(Optimizer.Heavier(t,tester,1440,19.6) == "native" && Optimizer.Heavier(t,tester,1440,null) == "native","the tester's 4K without upscaling");
        Check(t.Target == 45 && Optimizer.Heavier(t,tester,1440,56.7) == null && Optimizer.Heavier(t,tester,1440,45.0) == null
            && Optimizer.Heavier(t,tester,1440,44.9) == "native","the base holds the target: no upscaler is not heavier");
        var native1440 = GraphicsSettings.Defaults(); native1440.Upscaler = "off";
        Check(Optimizer.Heavier(t,native1440,1440,null) == "native" && Optimizer.Heavier(t,native1440,1080,null) == null,"no upscaler: from 1440 lines");
        Check(Optimizer.Heavier(t,native1440,1440,null,"series-x") == "native" && Optimizer.Heavier(t,native1440,1440,null,"series-s") == null
            && Optimizer.Heavier(t,native1440,2160,null,"series-s") == null && Optimizer.Heavier(t,tester,1440,null,"series-s") == "native","none chosen: the console's own at most");
        var picked = GraphicsSettings.Defaults(); picked.Recommend(t);
        Check(Optimizer.Heavier(t,picked,2160,19.6) == null && Optimizer.HeavierSettings(t,picked,2160).Count == 0,"the recommendation itself");
        var quality = GraphicsSettings.Defaults(); quality.Recommend(t); quality.DlssMode = "quality";
        Check(Optimizer.HeavierSettings(t,quality,1440).SequenceEqual(new[]{"upscalerMode"}) && Optimizer.Heavier(t,quality,1440,24.0) == "slow"
            && Optimizer.Heavier(t,quality,1440,45.0) == null && Optimizer.Heavier(t,quality,1440,null) == null,"a heavier mode, slow or not");
        var t8 = new Tuning { Tier = "low", Console = "series-s", Upscaler = "dlss", DlssMode = "performance", Reflex = "on", FrameRate = "30", TextureDetail = 2, RayTracing = false };
        var heavy8 = GraphicsSettings.Defaults(); heavy8.Recommend(t8); heavy8.RayTracingMode = "dxr"; heavy8.TextureDetail = 0; heavy8.Resolution = "2560x1440";
        Check(Optimizer.HeavierSettings(t8,heavy8,1080).SequenceEqual(new[]{"rayTracing","textureDetail","resolution"}),"heavier: " + String.Join(",",Optimizer.HeavierSettings(t8,heavy8,1080)));
        var none = new Tuning { Tier = "medium", Console = "series-x", Upscaler = "off", DlssMode = "performance", Reflex = "off", FrameRate = "60", RayTracing = true };
        Check(Optimizer.Heavier(none,native1440,2160,null) == null && Optimizer.Lines("3840x2160") == 2160 && Optimizer.Lines(null) == 0 && Optimizer.Lines("x") == 0,"no upscaler picked");
        string fresh = Path.Combine(home,"heavier-fresh");
        Directory.CreateDirectory(fresh);
        var made = GraphicsSettings.Ensure(fresh,"en",t);
        Check(made.MenuFrameRate == "0","new hardware-tuned profile stays unlocked");
        made.MenuFrameRate = "40";
        made.RecommendPicture(t);
        Check(made.MenuFrameRate == "40","hardware tuning preserves the chosen clock");
        Check(made.Upscaler == "dlss" && made.DlssMode == "performance" && made.RayTracingMode == "dxr" && made.HasRecommended(t)
            && GraphicsSettings.Load(fresh).DlssMode == "performance","fresh file recommended");
        var kept = GraphicsSettings.Load(fresh); kept.Upscaler = "off"; kept.Save(fresh,"launcher");
        Check(GraphicsSettings.Ensure(fresh,"en",t).Upscaler == "off","existing file kept");
    }
}
}
