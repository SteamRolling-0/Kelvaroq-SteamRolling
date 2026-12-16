using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using Doc = System.Collections.Generic.Dictionary<string,object>;

namespace Kelvaroq {
internal static class OverlayMetricsChecks {
    internal static void Run(string root) {
        string folder = Directory.CreateDirectory(Path.Combine(root,"observations")).FullName;
        Action<bool,string> need = (ok,name) => {
            if (!ok) throw new InvalidOperationException(name);
        };
        var intervals = Enumerable.Repeat(10.0,500).Concat(Enumerable.Repeat(20.0,499)).Concat(new[]{120.0}).ToList();
        var summary = Benchmark.Summarize(intervals);
        need(summary.P50 == 10 && summary.Low1 == 1000.0 / 30 && summary.Low01 == 1000.0 / 120,"overlay percentiles");
        need(!Benchmark.Summarize(intervals.Take(99).ToList()).HasLow1 && !Benchmark.Summarize(intervals.Take(999).ToList()).Low01.HasValue,"overlay minimum samples");
        var sample = RunMetrics.Snapshot(new Doc {{"limiter_index",3},{"console_active","series-s"}},new[]{1280,720},new[]{2560,1440});
        need(sample.Bound == "vram" && sample.Value("render_width") == 1280 && sample.Value("output_height") == 1440,"overlay F9 and F10 observation");
        var mem = new BenchMem();
        BenchMemory.Cut(new[]{"qpc_ticks,qpc_hz,card_used_mb,card_budget_mb,private_mb,commit_mb,commit_limit_mb",
            "9,1,16000,6000,64000,40000,40000","10,1,6000,7000,8000,16000,24000","11,1,5800,9000,7900,15000,24000","12,1,20000,6000,64000,40000,40000"},
            new List<KeyValuePair<long,long>> {new KeyValuePair<long,long>(10000000000L,12000000000L)},mem);
        summary.Displayed = 120; summary.Generated = 60;
        summary.GpuBusy = Benchmark.Busy.Of(new List<double>{9.5});
        var result = new Benchmark.Result { Overall = summary, CardMemory = mem, Status = "complete", FpsOfZones = 75 };
        File.WriteAllLines(Path.Combine(folder,BenchPipelines.FileName),new[] {
            Files.Json.Serialize(new Doc {{"event","pass"},{"name","1"}}),
            Files.Json.Serialize(new Doc {{"event","phase"},{"name","flight"},{"compiled",new[]{new[]{5,0,0}}}}),
            Files.Json.Serialize(new Doc {{"event","finish"},{"name","flyover"},{"compiled",new[]{new[]{7,0,0}}},
                {"console_active","series-s"},{"limiter_index",2},{"card_total_mb",16384},{"game_output",new[]{2560,1440}}}),
            Files.Json.Serialize(new Doc {{"event","finish"},{"name","session"},{"compiled",new[]{new[]{17,0,0}}}})
        });
        result.Metrics = RunMetrics.Observe(folder,Benchmark.Plan(false),result,null);
        need(result.Metrics.Value("compiled_pipelines") == 2 && result.Metrics.Value("output_width") == 2560,"overlay last flight");
        result.Metrics.Values["other"] = "discard";
        Benchmark.Save(folder,result);
        var d = RunMetrics.Read(result.Metrics.Values);
        need(d.Bound == "gpu" && !d.Values.ContainsKey("other"),"stored limiter");
        need(RunMetrics.Estimate(60,60,16,15,12,true,true) == "frame_cap","frame cap");
        foreach (var code in Locale.Codes) {
            var words = new Locale(code);
            need(words.T("benchLow01","8").Contains("8") && words.T("benchBound","GPU").Contains("GPU"),"overlay locales " + code);
        }
        result.Overall = Benchmark.Summarize(intervals.Take(99).ToList());
        Benchmark.Save(folder,result);
        var shortRun = BenchHistory.Read(folder);
        need(shortRun != null && shortRun.TooFewIntervals && !shortRun.Low1.HasValue,"overlay short history");
        Console.WriteLine("overlay metrics: 1000 intervals, rendered and displayed rates, saved lows, flight memory");
    }
}
}
