// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;

namespace Kelvaroq {
internal static class PcDefaultsChecks {
    const long G = 1L << 30;

    static Hardware Pc(string name,int vendor,long vram,long ram,bool rebar = true,string driver = null) {
        var gpu = new Gpu { name = name, vendor = vendor, vram = vram * G, fl12 = true, uma = false, sm66 = true, mesh = true, bindless = true,
            root11 = true, upload_heap = rebar, dxr = 11, probed = true, cpu_visible = rebar ? vram * G : 256L << 20, driver = driver };
        return new Hardware { gpus = new[]{ gpu }, physical = 8, logical = 16, ram = ram * G, available_ram = ram * G / 2, Build = "26100" };
    }
    static Tuning At(Hardware h,int width,int height,bool xess = true) {
        var t = Tuning.For(h,true,xess);
        if (t != null) t.FitOutput(width,height);
        return t;
    }
    static string Said(Tuning t) {
        return t == null ? "none" : t.Console + "/" + t.ConsoleBy + (t.ConsoleFamily != null ? "(" + t.ConsoleFamily + ")" : "") + " " + t.Resolution
            + (t.ResolutionBy != null ? "/" + t.ResolutionBy : "") + " " + t.Upscaler + " " + t.DlssMode + " fg " + t.FrameGeneration + " textures -" + t.TextureDetail
            + " stream " + t.StreamBudget;
    }

    internal static void Run() {
        var failed = new List<string>();
        Action<string,bool,string> rule = (id,ok,what) => { if (!ok) failed.Add(id + " " + what); };

        var rtx3060x12 = At(Pc("NVIDIA GeForce RTX 3060",0x10de,12,16),2560,1440);
        rule("R1",rtx3060x12.Console == "series-s" && rtx3060x12.ConsoleBy == "ram","RTX 3060 12 GB, 16 GB: " + Said(rtx3060x12));
        var rx9070ram16 = At(Pc("AMD Radeon RX 9070 XT",0x1002,16,16),2560,1440);
        rule("R1",rx9070ram16.Console == "series-s" && rx9070ram16.ConsoleBy == "ram","RX 9070 XT, 16 GB: " + Said(rx9070ram16));
        var rtx4070 = At(Pc("NVIDIA GeForce RTX 4070",0x10de,12,32),2560,1440);
        rule("R1",rtx4070.Console == "series-x" && rtx4070.StreamBudget == 5000,"RTX 4070 12 GB, 32 GB: " + Said(rtx4070));
        var rtx5080 = At(Pc("NVIDIA GeForce RTX 5080",0x10de,16,32),3840,2160);
        rule("R1",rtx5080.Console == "series-x" && rtx5080.StreamBudget == 0 && rtx5080.Resolution == "3840x2160","RTX 5080, 32 GB: " + Said(rtx5080));

        var rtx3060x8 = At(Pc("NVIDIA GeForce RTX 3060",0x10de,8,16),2560,1440);
        rule("R2",rtx3060x8.Console == "series-s" && rtx3060x8.ConsoleBy == "vram" && rtx3060x8.Resolution == "1920x1080" && rtx3060x8.ResolutionBy == "vram"
            && rtx3060x8.DlssMode == "quality","RTX 3060 8 GB on 1440p: " + Said(rtx3060x8));
        var rx6600 = At(Pc("AMD Radeon RX 6600",0x1002,8,16,true,"32.0.21045.29003"),3840,2160);
        rule("R2",rx6600.Console == "series-s" && rx6600.Resolution == "1920x1080" && rx6600.ResolutionBy == "vram" && rx6600.Upscaler == "fsr" && rx6600.DlssMode == "quality",
            "RX 6600 8 GB on 4K: " + Said(rx6600));
        var laptop4060 = At(Pc("NVIDIA GeForce RTX 4060 Laptop GPU",0x10de,8,16),1920,1080);
        rule("R2",laptop4060.Console == "series-s" && laptop4060.Resolution == "1920x1080" && laptop4060.ResolutionBy == null && laptop4060.DlssMode == "quality",
            "RTX 4060 laptop on its 1080p screen (the screen held it): " + Said(laptop4060));
        var six = At(Pc("NVIDIA GeForce RTX 2060",0x10de,6,16),2560,1440);
        rule("R2",six.Console == "series-s" && six.Resolution == "1920x1080" && six.ResolutionBy == "vram","6 GB on 1440p: " + Said(six));
        rule("R2",rtx3060x12.Resolution == "2560x1440" && rtx3060x12.ResolutionBy == null,"12 GB keeps its 1440p screen: " + Said(rtx3060x12));

        rule("R3",rtx3060x8.TextureDetail == 1 && rx6600.TextureDetail == 1 && laptop4060.TextureDetail == 1,"8 GB: one level down: " + Said(rtx3060x8));
        rule("R3",six.TextureDetail == 2 && six.StreamBudget == Tuning.SeriesSFloor,"6 GB: two levels down, the Series S floor: " + Said(six));
        rule("R3",rtx3060x12.TextureDetail == 0 && rtx4070.TextureDetail == 0 && rtx5080.TextureDetail == 0,"12 GB and more: full: " + Said(rtx4070));
        var noBar12 = At(Pc("NVIDIA GeForce RTX 4070",0x10de,12,32,false),2560,1440);
        rule("R3",noBar12.NoRebar && noBar12.TextureDetail == 1 && noBar12.StreamBudget == 4000,"12 GB without Resizable BAR: " + Said(noBar12));
        var noBar8 = At(Pc("NVIDIA GeForce RTX 3060",0x10de,8,16,false),2560,1440);
        rule("R3",noBar8.TextureDetail == 2 && noBar8.StreamBudget == Tuning.SeriesSFloor,"8 GB without Resizable BAR: " + Said(noBar8));

        var rtx4080 = At(Pc("NVIDIA GeForce RTX 4080",0x10de,16,32),3840,2160);
        rule("R4",rtx4080.TwoX && rtx4080.AdvisedBase >= ScalingAdvice.FgLeast && rtx4080.AdvisedBase < rtx4080.Target,"the RTX 4080's estimate would take x2: " + Said(rtx4080));
        foreach (var t in new[]{ rtx3060x12, rtx3060x8, rx6600, laptop4060, six, rtx4070, rtx5080, rx9070ram16, rtx4080 })
            rule("R4",t.FrameGeneration == "off" && !t.BaseMeasured,"no frame generation at the first start: " + Said(t));

        rule("R5",rtx5080.DlssMode == "quality" && rtx4070.DlssMode != "dlaa","no DLAA before a measure: " + Said(rtx5080));

        var rtx2060x12 = At(Pc("NVIDIA GeForce RTX 2060",0x10de,12,32),2560,1440);
        rule("R6",rtx2060x12.Console == "series-s" && rtx2060x12.ConsoleBy == "family" && rtx2060x12.ConsoleFamily == "RTX 20","RTX 2060 12 GB, 32 GB: " + Said(rtx2060x12));
        var laptop4080 = At(Pc("NVIDIA GeForce RTX 4080 Laptop GPU",0x10de,12,32),2560,1600);
        rule("R6",laptop4080.Console == "series-s" && laptop4080.ConsoleBy == "laptop","RTX 4080 laptop 12 GB, 32 GB: " + Said(laptop4080));
        rule("R6",ScalingAdvice.IsLaptop(new Gpu { name = "AMD Radeon RX 7600M XT" }) && ScalingAdvice.IsLaptop(new Gpu { name = "AMD Radeon RX 6800S" })
            && !ScalingAdvice.IsLaptop(new Gpu { name = "AMD Radeon RX 7900 XTX" }) && !ScalingAdvice.IsLaptop(new Gpu { name = "NVIDIA GeForce RTX 4070" }),
            "laptop cards by their name");
        var arc = At(Pc("Intel(R) Arc(TM) B580 Graphics",0x8086,12,32),2560,1440);
        rule("R6",arc.Console == "series-s" && arc.ConsoleBy == "family" && arc.ConsoleFamily == "Arc" && arc.Upscaler == "xess" && arc.FrameGeneration == "off",
            "Arc B580 12 GB, 32 GB: " + Said(arc));
        var arcNoXess = At(Pc("Intel(R) Arc(TM) B580 Graphics",0x8086,12,32),2560,1440,false);
        rule("R6",arcNoXess.Upscaler == "fsr","Arc B580 without XeSS in the package: FSR: " + Said(arcNoXess));
        var rx9070 = At(Pc("AMD Radeon RX 9070 XT",0x1002,16,32),2560,1440);
        rule("R6",rx9070.Console == "series-s" && rx9070.ConsoleBy == "family" && rx9070.ConsoleFamily == "RX 9000" && rx9070.Upscaler == "fsr","RX 9070 XT, 32 GB: " + Said(rx9070));

        var rx7700 = At(Pc("AMD Radeon RX 7700 XT",0x1002,12,32),2560,1440);
        rule("R7",rx7700.Console == "series-s" && rx7700.ConsoleBy == "vram","RX 7700 XT 12 GB, 32 GB: " + Said(rx7700));
        var rx7900 = At(Pc("AMD Radeon RX 7900 XT",0x1002,20,32),3440,1440);
        var rx6800 = At(Pc("AMD Radeon RX 6800 XT",0x1002,16,32),2560,1440);
        rule("R7",rx7900.Console == "series-x" && rx6800.Console == "series-x","RX 7900 XT 20 GB and RX 6800 XT 16 GB, 32 GB: " + Said(rx7900) + " / " + Said(rx6800));

        var game = new GameEntry { console = "series-s" };
        var prefs = new Preferences { console = "series-s" };
        var big = GraphicsSettings.Defaults(); big.Resolution = "3840x2160";
        var change = Optimizer.Diff(rtx3060x8,big,game,prefs,false).FirstOrDefault(c => c.Key == "resolution");
        rule("R8",change != null && (string)change.Now == "3840x2160" && (string)change.Picked == "1920x1080" && change.Reason == "vram","4K on 8 GB: a change, by the card");
        var before = Optimizer.Remember(big,game,prefs);
        Optimizer.Apply(Optimizer.Diff(rtx3060x8,big,game,prefs,false).Where(c => c.Key == "resolution"),rtx3060x8,big,game,prefs,false);
        rule("R8",big.Resolution == "1920x1080" && !Optimizer.Diff(rtx3060x8,big,game,prefs,false).Any(c => c.Key == "resolution"),"4K on 8 GB: applied");
        Optimizer.Undo(before,big,game,prefs);
        rule("R8",big.Resolution == "3840x2160","4K on 8 GB: undone");
        var left = GraphicsSettings.Defaults();
        var gameX = new GameEntry { console = "series-x" };
        rule("R8",Optimizer.Same(rtx4070,left,gameX,new Preferences { console = "series-x" },false).Contains("resolution"),
            "an output left to the engine, which fits the 1440p screen on a Series X: the same as the picked one");
        rule("R8",Optimizer.Diff(rtx3060x8,left,game,prefs,false).All(c => c.Key != "resolution"),
            "an output left to the engine on a Series S, 1080p there: the same as the picked one");
        rule("R8",Optimizer.Diff(new Tuning { Console = "series-s", Upscaler = "dlss", DlssMode = "quality", FrameRate = "30", Reflex = "on" },big,game,prefs,false)
            .All(c => c.Key != "resolution"),"no monitor, no output picked: not a change");

        var ram16 = Pc("NVIDIA GeForce RTX 3060",0x10de,12,16);
        var storedX = new Preferences { onboarded = true, console = "series-x" }; storedX.TakeStream(5000);
        rule("R9",Tuning.Settle(storedX,ram16).Count == 0 && storedX.streamBudget == 5000 && Tuning.StreamFor(ram16,"series-x") == 5000
            && Tuning.StreamFor(ram16,"series-s") == 0,"a stored Series X on 12 GB and 16 GB of memory: 5000 MB kept");

        if (failed.Count > 0) throw new InvalidOperationException("pcDefaults: " + failed.Count + " failed: " + String.Join(" | ",failed));
        Console.WriteLine("pcDefaults: Series S with 16 GB of memory and on RTX 20, laptops, Arc and RX 9000; 1080p and Quality on 8 GB; textures -1 on 8 GB, -2 on 6 GB;"
            + " no frame generation nor DLAA before a measure; RX 6000/7000 on Series X from 16 GB; Optimize applies the output; a stored Series X keeps its budget");
    }
}
}
