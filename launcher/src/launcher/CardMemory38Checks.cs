// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class CardMemory38Checks {
    internal static void Run(string root) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("cardMemory38: " + what); };
        string folder = Path.Combine(root,"cardmem38"); Directory.CreateDirectory(folder);
        const long hz = 10000000, s = hz;
        var rows = new List<string> { "qpc_ticks,qpc_hz,card_used_mb,card_budget_mb,cache_mb,shared_used_mb,moved_out_mb,private_mb,commit_mb,past_cap_mb" };
        int[] budgets = { 5700,5700,5700,5700,5600,5600,5700,5800,5800,5900,5500,5600,5600,5700,5700,5800,5900 };
        for (int i = 0; i < budgets.Length; i++) rows.Add((1000 * s + i * s) + "," + hz + ",5000," + budgets[i] + ",100,0,0,9000,20000," + (i == 12 ? 300 : 0));
        rows[1] = (1000 * s) + "," + hz + ",5000,5700,100,0,0,9000,20000,900";
        rows.Add("garbage,line"); rows.Add("0,0,1,2,3,4,5,6,7,8");
        Func<long,long> ns = second => second * 1000000000L;
        var flights = new List<KeyValuePair<long,long>> { new KeyValuePair<long,long>(ns(1010),ns(1014)), new KeyValuePair<long,long>(ns(1030),ns(1032)) };
        var mem = new BenchMem();
        BenchMemory.Cut(rows,flights,mem);
        need(mem.BudgetMin == 5500 && mem.BudgetMedian == 5600 && mem.PastCapMax == 300 && mem.Samples == (RunMetrics.Enabled ? 4 : 5),
            "memory.csv in the flights: " + mem.BudgetMin + "," + mem.BudgetMedian + "," + mem.PastCapMax + "," + mem.Samples);
        var none = new BenchMem(); BenchMemory.Cut(rows,new List<KeyValuePair<long,long>> { new KeyValuePair<long,long>(ns(5),ns(6)) },none);
        need(none.Empty,"no second in a flight: nothing");
        var other = new List<string> { "qpc_hz,qpc_ticks,extra,card_budget_mb", hz + "," + (1010 * s) + ",x,4096", hz + "," + (1011 * s) + ",x,4200" };
        var byName = new BenchMem(); BenchMemory.Cut(other,flights,byName);
        need(byName.BudgetMin == 4096 && byName.BudgetMedian == 4200 && !byName.PastCapMax.HasValue,"columns found by their names, past_cap_mb missing");
        need(new BenchMem().Empty,"empty");

        string log = Path.Combine(folder,"session.log");
        Func<string[],SessionFacts> read = lines => { File.WriteAllLines(log,lines); return SessionFacts.Read(log); };
        string c1 = "INFO commit margin caps: commit margin 9000 MB (15000 of 24000 MB committed, the tightest of the PC's and the job's), available 3000 MB, the job's commit limit none";
        string c2 = "INFO commit margin caps: on, what grows with the machine is capped on the commit margin; commit margin 3500 MB (20500 of 24000 MB committed, the tightest of the PC's and the job's), available 3000 MB of 24000 MB";
        var f = read(new[]{ c1,c2 });
        need(f.CommitLimitMb == 24000 && f.CommitMarginLeastMb == 3500 && f.CapSource == "dxgi","the journal's commit figures, no cap line: dxgi (" + f.CapSource + ")");
        f = read(new[]{ c1,"INFO card memory: budget 5600 MB; the lower of it and the system's holds" });
        need(f.CapSource == "launcher","the launcher's budget");
        f = read(new[]{ c1,"INFO card memory: budget 5600 MB; the lower of it and the system's holds","INFO commit margin: the card's budget held at 5200 MB (its own 8000 MB, 5000 MB in use), the card giving back what the margin lacks; margin 2500 MB" });
        need(f.CapSource == "margin","held by the commit margin, over the launcher's");
        f = read(new[]{ "INFO commit margin: the card's budget held at 5200 MB (its own 8000 MB)","INFO card memory: physically tense: NVML 7900 of 8192 MB for every program" });
        need(f.CapSource == "physical" && f.CommitLimitMb == null,"the card's physical room over the others");
        need(SessionFacts.Read(Path.Combine(folder,"nothing.log")).CapSource == null,"no journal: no source");
        need(BenchMem.Sources.SequenceEqual(new[]{"dxgi","launcher","margin","physical"}),"the closed list");

        f = read(new[]{ c1,"INFO card memory: cap source launcher, budget 5600 MB","INFO card memory: cap source physical, budget 5100 MB","INFO card memory: cap source margin, budget 5400 MB" });
        need(f.CapSource == "margin" && f.CommitLimitMb == 24000,"the last cap source line of the run wins");
        f = read(new[]{ "INFO card memory: physically tense: NVML 7900 of 8192 MB","INFO card memory: cap source dxgi, budget 8000 MB" });
        need(f.CapSource == "dxgi","the engine's word over the deduction from other lines");
        f = read(new[]{ "INFO card memory: cap source somewhere, budget 5600 MB","INFO card memory: cap source launcher, budget -4 MB" });
        need(f.CapSaid == null && f.CapSource == "dxgi","a word out of the list, a bad number: not read, the deduction stands");
        var withLimit = new List<string> { "qpc_ticks,qpc_hz,card_used_mb,card_budget_mb,cache_mb,shared_used_mb,moved_out_mb,private_mb,commit_mb,past_cap_mb,commit_limit_mb" };
        withLimit.Add((1010 * s) + "," + hz + ",5000,5600,0,0,0,0,0,0,0");
        withLimit.Add((1011 * s) + "," + hz + ",5000,5600,0,0,0,0,0,0,30000");
        withLimit.Add((1012 * s) + "," + hz + ",5000,5700,0,0,0,0,0,0,31000");
        withLimit.Add((1013 * s) + "," + hz + ",5000,5700,0,0,0,0,0,0,0");
        withLimit.Add((1040 * s) + "," + hz + ",5000,5700,0,0,0,0,0,0,99999");
        var byLimit = new BenchMem(); BenchMemory.Cut(withLimit,flights,byLimit);
        need(byLimit.CommitLimit == 31000,"commit_limit_mb: the last known in the flights (" + byLimit.CommitLimit + ")");
        var noLimit = new BenchMem(); BenchMemory.Cut(rows,flights,noLimit);
        need(noLimit.CommitLimit == null,"an older csv has no limit column");
        string limitRun = Path.Combine(folder,"limitrun"); Directory.CreateDirectory(limitRun);
        File.WriteAllLines(Path.Combine(limitRun,BenchMemory.FileName),withLimit);
        File.WriteAllLines(log,new[]{ c1,c2 });
        string keptLog = BenchMemory.LogPath;
        try {
            BenchMemory.LogPath = log;
            var viaCsv = BenchMemory.Of(limitRun,flights);
            need(viaCsv != null && viaCsv.CommitLimit == 31000 && viaCsv.CommitMargin == 3500,"the csv's limit over the journal's 24000, the margin from the journal");
            File.WriteAllLines(Path.Combine(limitRun,BenchMemory.FileName),rows);
            var viaLog = BenchMemory.Of(limitRun,flights);
            need(viaLog != null && viaLog.CommitLimit == 24000,"no column: the journal's limit");
        } finally { BenchMemory.LogPath = keptLog; }
        string run = Path.Combine(folder,"run"); Directory.CreateDirectory(run);
        File.WriteAllLines(Path.Combine(run,BenchMemory.FileName),rows);
        File.WriteAllLines(log,new[]{ c1,c2,"INFO card memory: budget 5600 MB; the lower of it and the system's holds" });
        string was = BenchMemory.LogPath;
        try {
            BenchMemory.LogPath = null;
            var csvOnly = BenchMemory.Of(run,flights);
            need(csvOnly != null && csvOnly.BudgetMedian == 5600 && csvOnly.CommitLimit == null && csvOnly.CapSource == null,"the csv alone");
            BenchMemory.LogPath = log;
            var both = BenchMemory.Of(run,flights);
            need(both != null && both.BudgetMedian == 5600 && both.CommitLimit == 24000 && both.CommitMargin == 3500 && both.CapSource == "launcher","the csv and the journal");
            File.SetLastWriteTimeUtc(log,DateTime.UtcNow.AddDays(-2));
            var old = BenchMemory.Of(run,flights);
            need(old != null && old.CapSource == null && old.CommitLimit == null,"a journal older than the run is another session's");
        } finally { BenchMemory.LogPath = was; }

        var full = new BenchMem { BudgetMin = 5500, BudgetMedian = 5600, PastCapMax = 300, Samples = 5, CommitLimit = 24000, CommitMargin = 3500, CapSource = "launcher" };
        var back = BenchMem.FromJson(Files.Json.Deserialize<Dictionary<string,object>>(Files.Json.Serialize(full.ToJson())));
        need(back != null && back.BudgetMin == 5500 && back.BudgetMedian == 5600 && back.PastCapMax == 300 && back.Samples == 5 && back.CommitLimit == 24000
            && back.CommitMargin == 3500 && back.CapSource == "launcher","results.json round trip");

        Console.WriteLine("cardMemory38: memory.csv cut into the flights, the journal's commit limit and margin and the cap's source, results.json and back");
    }
}
}
