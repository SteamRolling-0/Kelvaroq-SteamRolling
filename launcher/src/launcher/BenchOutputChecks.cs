// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;

namespace Kelvaroq {
internal static class BenchOutputChecks {
    static void Require(bool ok,string detail) {
        if (!ok) throw new InvalidOperationException("benchOutput: " + detail);
    }

    static string Size(int[] pixels) { return pixels[0] + "x" + pixels[1]; }

    static GraphicsSettings RunFile(string file,string folder,string mode,Gpu card,bool fsr) {
        string copy = BenchStandard.WriteGraphics(file,folder,mode,card,fsr);
        var route = Benchmark.Builtin;
        var env = Shell.BenchVariables(folder,Benchmark.Plan(false,1,route),route,false,copy);
        string path = env["KELVAROQ_GRAPHICS_FILE"];
        Require(path == GraphicsSettings.PathIn(folder) && path != file,"private run file");
        var run = GraphicsSettings.LoadFile(path);
        Require(run.Exists && !run.ReadOnly,"readable run file");
        return run;
    }

    static void Sizes(GraphicsSettings run,string label,string upscaler,string output,string render) {
        Require(run.Upscaler == upscaler && run.FrameGeneration == "off",label + " render path");
        foreach (var monitor in new[]{new[]{5120,2160},new[]{3440,1440},new[]{7680,2160},new[]{3840,2160}}) {
            string where = label + " " + Size(monitor);
            var actual = OutputShapes.OutputOf(run,BenchStandard.Console,monitor[0],monitor[1]);
            Require(Size(actual) == output,where + " output " + Size(actual) + ", expected " + output);
            string internalSize = Size(OutputShapes.RenderOf(actual,run,BenchStandard.Console));
            Require(internalSize == render,where + " render " + internalSize + ", expected " + render);
        }
        Require(run.Resolution == output && (string)run.DisplayValue("shape") == "16:9" &&
            (string)run.DisplayValue("aspect") == "wide",label + " explicit 16:9");
        Require(run.DisplayValue("lines") == null && run.DisplayValue("wide_ui") == null,label + " wide settings");
        Require((string)run.DisplayValue("mode") == "borderless" && (string)run.DisplayValue("monitor") == "secondary" &&
            (OutputShapes.ChosenSize
                ? run.DisplayValue("width") == null && run.DisplayValue("height") == null
                : run.DisplayNumber("width") == 3840 && run.DisplayNumber("height") == 2160),label + " presentation settings");
        if (run.Upscaler == "off")
            Require(run.TitleChoice("scaling_mode",OutputShapes.TitleScales) == "1/1",label + " explicit native scale");
    }

    internal static void Run(string home) {
        const string selection = "KELVAROQ_CHOSEN_SIZE";
        string previous = Environment.GetEnvironmentVariable(selection);
        try {
            Environment.SetEnvironmentVariable(selection,null);
            Require(OutputShapes.ChosenSize,"selected output enabled by default");
            CheckOutputs(home);
            Environment.SetEnvironmentVariable(selection,"0");
            Require(!OutputShapes.ChosenSize,"selected output disabled");
            CheckOutputs(home);
        } finally { Environment.SetEnvironmentVariable(selection,previous); }
        Console.WriteLine("benchOutput: 4 monitors, 5 shapes, GPU native, CPU DLSS/FSR/native, comparison and rollback");
    }

    static void CheckOutputs(string home) {
        const string key = "KELVAROQ_BENCH_16_9";
        string prior = Environment.GetEnvironmentVariable(key);
        var card = new Gpu { name = "RTX 5090", vendor = 0x10de, dxr = 11 };
        try {
            foreach (string shape in new[]{"21:9","32:9","screen","16:9",null}) {
                string folder = Files.Unique(home);
                Directory.CreateDirectory(folder);
                var player = GraphicsSettings.Defaults();
                player.Resolution = "3840x2160";
                player.SetTitleChoice("scaling_mode","2/3");
                player.SetDisplay("mode","borderless");
                player.SetDisplay("monitor","secondary");
                player.SetDisplay("width",3840);
                player.SetDisplay("height",2160);
                if (shape != null) OutputShapes.SetShape(player,shape);
                player.SetDisplay("lines",shape == "21:9" ? 2160 : 1440);
                player.SetDisplay("wide_ui","centered");
                player.Save(folder,"launcher");
                string file = GraphicsSettings.PathIn(folder), before = File.ReadAllText(file);

                Environment.SetEnvironmentVariable(key,null);
                Sizes(RunFile(file,Path.Combine(folder,"gpu"),"gpu",card,true),"gpu","off","3840x2160","3840x2160");
                Sizes(RunFile(file,Path.Combine(folder,"cpu"),"cpu",card,true),"cpu","dlss","1280x720","640x360");
                Environment.SetEnvironmentVariable(key,"1");
                Sizes(RunFile(file,Path.Combine(folder,"fsr"),"cpu",null,true),"fsr","fsr","1280x720","640x360");
                Sizes(RunFile(file,Path.Combine(folder,"native"),"cpu",null,false),"native","off","1280x720","1280x720");

                var comparison = BenchConfigs.WriteGraphics(file,Path.Combine(folder,"comparison"),BenchConfig.Of(player,true));
                var kept = GraphicsSettings.LoadFile(comparison);
                Require((string)kept.DisplayValue("shape") == shape && kept.DisplayNumber("lines") == player.DisplayNumber("lines")
                    && kept.DisplayNumber("width") == 3840 && kept.DisplayNumber("height") == 2160
                    && kept.TitleChoice("scaling_mode",OutputShapes.TitleScales) == "2/3","comparison settings");
                Environment.SetEnvironmentVariable(key,"0");
                var legacy = RunFile(file,Path.Combine(folder,"legacy"),"gpu",card,true);
                Require(legacy.DisplayValue("shape") == null && legacy.DisplayValue("aspect") == null &&
                    legacy.DisplayNumber("lines") == player.DisplayNumber("lines") && (string)legacy.DisplayValue("wide_ui") == "centered"
                    && !legacy.TitleSettings.ContainsKey("scaling_mode"),"disabled switch");
                Require(File.ReadAllText(file) == before,"player file unchanged");
            }
        } finally { Environment.SetEnvironmentVariable(key,prior); }
    }
}
}
