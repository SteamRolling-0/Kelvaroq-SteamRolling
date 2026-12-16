// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void Launch38Checks(string root) {
        UiContext();
        var failed = new List<string>();
        Action<string,Action> part = (name,run) => { try { run(); } catch (Exception e) { failed.Add(name + ": " + e.Message); } };
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException(what); };
        string home = Path.Combine(root,"launch38"); Directory.CreateDirectory(home);

        part("locales",() => {
            foreach (string key in new[]{"gpuEnginePicks","fsr4Rule","benchCfgFgLowered","benchCfgFgLoweredOne","benchWaitNotice","screenShapeHelp","benchCapTitle"}) {
                string english = new Locale("en").T(key,"AAA","BBB","CCC");
                need(english != key && english.Length > 0,"en: " + key);
                foreach (string code in Locale.Codes) {
                    string said = new Locale(code).T(key,"AAA","BBB","CCC");
                    need(said != key && said.Length > 0,code + ": " + key + " missing");
                    need(code == "en" || said != english,code + ": " + key + " not translated");
                    foreach (string hole in new[]{"AAA","BBB","CCC"}) need(english.Contains(hole) == said.Contains(hole),code + ": " + key + " " + hole);
                }
            }
        });

        part("B37",() => {
            var refused = EngineOffer.Of(new Dictionary<string,object> { {"available",false}, {"reason","FSR 3.1 not offered on this card"} });
            need(EngineOffer.Refusal(refused,false) == "FSR 3.1 not offered on this card","a fresh refusal greys the upscaler");
            need(EngineOffer.Refusal(refused,true) == null,"a refusal older than the last launch no longer greys it");
            need(EngineOffer.Refusal(EngineOffer.Of(new Dictionary<string,object> { {"available",false} }),false) == "","a refusal without words still greys");
            need(EngineOffer.Refusal(EngineOffer.Of(new Dictionary<string,object> { {"available",true} }),false) == null,"an offer greys nothing");
            need(EngineOffer.Refusal(EngineOffer.Of(new Dictionary<string,object> { {"available",false}, {"reason_id","not_asked"} }),false) == null,"not asked: no word");
            need(EngineOffer.Refusal(EngineOffer.Of(null),false) == null,"no block: no word");
            var written = new DateTime(2026,12,10,10,0,0,DateTimeKind.Utc);
            need(EngineOffer.Stale(written,written.AddMinutes(5)) && !EngineOffer.Stale(written,written) && !EngineOffer.Stale(written,written.AddMinutes(-5)) && !EngineOffer.Stale(written,null),
                "the file is stale only when written before the last launch");
            need(ConfigReasons.FsrNoteShown(new Gpu { name = "AMD Radeon RX 6600", vendor = 0x1002 }) && !ConfigReasons.FsrNoteShown(new Gpu { name = "NVIDIA GeForce RTX 4060", vendor = 0x10de })
                && !ConfigReasons.FsrNoteShown(null),"the line is for a Radeon only");
            need(new Locale("en").T("fsr4Rule") == "FSR 4: if AMD offers it for this card. Otherwise FSR 3.1.","the fixed words");
        });

        part("B08",() => {
            Func<string,string,BenchConfig> cfg = (choice,gen) => new BenchConfig { Upscaler = "dlss", Mode = "quality", FrameGeneration = choice, Generator = choice == "off" ? null : gen, RayTracing = "off" };
            var list = new List<BenchConfig> { cfg("3x","dlss"), cfg("3x","dlss"), cfg("4x","dlss"), cfg("2x","fsr"), cfg("off","dlss"), cfg("2x","dlss") };
            list[0].Current = true;
            Func<string,string,string> locked = (choice,gen) => choice == "3x" || choice == "4x" || (gen == "fsr" && choice == "2x") ? "fgNotOffered" : null;
            var changed = BenchConfigs.Revalidate(list,locked);
            need(changed.Count == 3 && changed.Select(c => c.Key).SequenceEqual(new[]{1,2,3}),"the configurations refused: " + String.Join(",",changed.Select(c => c.Key)));
            need(list[0].FrameGeneration == "3x","the player's own column untouched");
            need(list[1].FrameGeneration == "2x" && list[1].Generator == "dlss" && list[2].FrameGeneration == "2x","x3 and x4 fall back to x2");
            need(list[3].FrameGeneration == "off" && list[3].Generator == null,"x2 refused too: off");
            need(list[4].FrameGeneration == "off" && list[5].FrameGeneration == "2x","what was fine stays");
            need(changed[0].Value.FrameGeneration == "3x" && changed[2].Value.Generator == "fsr","the configuration before the change is kept for the message");
            need(BenchConfigs.Revalidate(list,locked).Count == 0,"a second pass changes nothing");
            need(BenchConfigs.Revalidate(null,locked).Count == 0 && BenchConfigs.Revalidate(list,null).Count == 0,"no list, no offer");
        });

        part("B40",() => {
            string was = Environment.GetEnvironmentVariable(BenchWait.Variable);
            try {
                Environment.SetEnvironmentVariable(BenchWait.Variable,null);
                var warm = new GameEntry { title = "Stand-in", shaders = "ready", essentialTotal = 5792, pipelines = 5792, prepared = 5792 };
                need(!BenchWait.Needed(warm,false),"a warm cache says nothing");
                need(BenchWait.Needed(warm,true),"a Preparation under way says it");
                need(BenchWait.Needed(new GameEntry { title = "New", shaders = "never" },false),"never prepared says it");
                need(BenchWait.Needed(new GameEntry { title = "Old", shaders = "needed" },false),"a Preparation to take up says it");
                Environment.SetEnvironmentVariable(BenchWait.Variable,"0");
                need(!BenchWait.Needed(warm,true) && !BenchWait.Needed(new GameEntry { title = "New", shaders = "never" },false),"switched off");
            } finally { Environment.SetEnvironmentVariable(BenchWait.Variable,was); }
        });

        part("B05",() => {
            var start = new System.Diagnostics.ProcessStartInfo();
            start.EnvironmentVariables.Remove(Product.GpuMarkersVariable);
            Product.ApplyMarkersAfterLoss(start,false);
            need(!start.EnvironmentVariables.ContainsKey(Product.GpuMarkersVariable),"a clean last session adds nothing");
            Product.ApplyMarkersAfterLoss(start,true);
            need(start.EnvironmentVariables[Product.GpuMarkersVariable] == "1","after a lost session: markers on");
            start.EnvironmentVariables[Product.GpuMarkersVariable] = "0";
            Product.ApplyMarkersAfterLoss(start,true);
            need(start.EnvironmentVariables[Product.GpuMarkersVariable] == "0","a value set beforehand stays");
            bool clean = Product.CleanEngineEnvironment;
            try {
                Product.CleanEngineEnvironment = true;
                var agent = new System.Diagnostics.ProcessStartInfo(); agent.EnvironmentVariables.Remove(Product.GpuMarkersVariable);
                Product.ApplyMarkersAfterLoss(agent,true);
                need(!agent.EnvironmentVariables.ContainsKey(Product.GpuMarkersVariable),"never for an agent's measure");
            } finally { Product.CleanEngineEnvironment = clean; }
            GpuMarkers.EngineProbe = () => false;
            try {
                string h = Path.Combine(home,"markers"); Directory.CreateDirectory(h);
                need(UnfinishedSession(h) == null,"no mark: clean");
                File.WriteAllText(Path.Combine(h,RunningMark),"unix time 1796851200, process 12345, kelvaroq 0.3.8\n");
                need(UnfinishedSession(h) != null,"the mark: unfinished");
            } finally { GpuMarkers.EngineProbe = null; }
        });

        part("B42",() => {
            need(OutputShapes.ScreenHelp("series-s","16:9",3440,1440) && OutputShapes.ScreenHelp("series-s","21:9",5120,1440),"Series S, a wide monitor, no shape chosen");
            need(!OutputShapes.ScreenHelp("series-s","screen",3440,1440),"the shape Screen already chosen");
            need(!OutputShapes.ScreenHelp("series-x","16:9",3440,1440),"Series X: not this help");
            need(!OutputShapes.ScreenHelp("series-s","16:9",2560,1440) && !OutputShapes.ScreenHelp("series-s","16:9",1920,1200) && !OutputShapes.ScreenHelp("series-s","16:9",0,0),
                "a 16:9 monitor, a taller one, none read");
            if (OutputShapes.WideLinesWanted()) {
                var settings = GraphicsSettings.Defaults();
                OutputShapes.SetShape(settings,"21:9");
                OutputShapes.SetSize(settings,new[]{3440,1440});
                var native = OutputShapes.Plan(settings,"series-s",3440,1440,true);
                var legacy = OutputShapes.Plan(settings,"series-s",3440,1440,false);
                need(!OutputShapes.ScreenHelp("series-s","21:9",3440,1440,native),"native size already selected");
                need(OutputShapes.ScreenHelp("series-s","21:9",3440,1440,legacy),"legacy resolution list");
                OutputShapes.SetSize(settings,new[]{2560,1080});
                var smaller = OutputShapes.Plan(settings,"series-s",3440,1440,true);
                need(OutputShapes.ScreenHelp("series-s","21:9",3440,1440,smaller),"smaller output on a wide monitor");
            }
        });

        part("B27",() => {
            need(BenchFacts.RouteSteps.Length == 12 && BenchFacts.RouteSteps.Contains("no_interposer") && BenchFacts.RouteSteps.Contains("swap_chain"),"the closed list");
            need(DlssFgRtx2030Report.From(Files.Json.Deserialize<Dictionary<string,object>>("{\"" + DlssFgRtx2030.Field + "\":{\"state\":\"failed\",\"step\":\"load\"}}")).Step == "load","the report reads it");
        });

        part("toast",() => {
            var p = new Preferences { onboarded = true, language = "en" };
            var shell = new Shell(home,p,true);
            need(shell.BenchValue("frame_rate_cap","30") == "30 (the title decides)" && shell.BenchValue("frame_rate_cap","60") == "60" && shell.BenchValue("frame_rate_cap","0") == shell.T("benchNo"),
                "frame_rate_cap 30 said as the title's");
        });

        if (failed.Count > 0) throw new InvalidOperationException("launch38: " + String.Join(" | ",failed));
        Console.WriteLine("launch38: B05, B08, B27, B37, B40, B42 and the cap's words");
    }
}
}
