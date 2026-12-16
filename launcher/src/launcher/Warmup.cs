// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading.Tasks;

namespace Kelvaroq {
internal sealed class ManifestCount { internal int Total, Buildable, Waiting; }
internal sealed class ScopeCount { internal int Left, Total; }

internal sealed class WarmupProgress {
    internal int Done, Total, Failed;
    internal int Listed;
    internal int? SummaryFailed, Counted;
    internal int? Missing;
    internal bool Skipped, Finishing;
    internal int Waiting;
    internal int? ThreadsBusyMost, ThreadsAllowed, ThreadsMemory, ThreadsCap, ThreadsStarted, ThreadsFloor;
    internal bool MemoryBound { get { return ThreadsAllowed.HasValue && ThreadsMemory.HasValue && ThreadsAllowed == ThreadsMemory
        && (ThreadsCap == null || ThreadsCap == 0 || ThreadsMemory < ThreadsCap) && (ThreadsFloor == null || ThreadsMemory > ThreadsFloor); } }
    internal long? FreeMbLeast;
    internal string ThreadsBound, CardCapReason;
    internal int? ThreadsCardCap;
    internal long? EtaMs;
    internal WarmupProgress Copy() { return (WarmupProgress)MemberwiseClone(); }
}

internal sealed class PrepLast {
    public string level { get; set; }
    public string end { get; set; }
    public int asked { get; set; }
    public int made { get; set; }
    public int before { get; set; }
    public double seconds { get; set; }
    public int? threadsBusyMost { get; set; }
    public int? threadsAllowed { get; set; }
    public int? threadsMemory { get; set; }
    public int? threadsCap { get; set; }
    public int? threadsStarted { get; set; }
    public long? freeMbLeast { get; set; }
    public string console { get; set; }
    public string day { get; set; }
    internal static PrepLast Of(string level,string end,int asked,WarmupProgress run,int before,double seconds,string console,DateTime now) {
        return new PrepLast { level = level, end = end, asked = Math.Max(0,asked), made = Math.Max(0,run.Done), before = Math.Max(0,before),
            seconds = Math.Round(Math.Max(0,seconds),1), threadsBusyMost = run.ThreadsBusyMost, threadsAllowed = run.ThreadsAllowed,
            threadsMemory = run.ThreadsMemory, threadsCap = run.ThreadsCap, threadsStarted = run.ThreadsStarted, freeMbLeast = run.FreeMbLeast,
            console = console == "series-s" ? "series-s" : "series-x", day = now.ToString("yyyy-MM-dd",CultureInfo.InvariantCulture) };
    }
}

internal static class FirstPrep {
    internal const int TypicalPipelines = 100000;
    internal const double CoreLow = 3.0, CoreHigh = 5.5;
    internal const int LongDone = 5000, LongSeconds = 120;
    internal static double[] Seconds(int pipelines,double measured,int physical) {
        if (pipelines <= 0) pipelines = TypicalPipelines;
        if (measured > 0 && !Double.IsInfinity(measured)) { double s = Math.Max(60,pipelines / measured); return new[]{ s, s }; }
        int cores = Math.Max(1,physical);
        return new[]{ Five(pipelines / (cores * CoreHigh)), Five(pipelines / (cores * CoreLow)) };
    }
    internal static double? LeftToShow(int done,int total,double elapsed,double? seen,double[] model,out bool capped) {
        capped = false;
        if (total <= 0 || done >= total) return null;
        if (done < total * 0.02 && elapsed < 180) return null;
        double guess = model != null && model.Length == 2 ? (model[0] + model[1]) / 2 : 0;
        double weight = Math.Min(1.0,(double)done / total / 0.10);
        double left = seen.HasValue && guess > 0 ? weight * seen.Value + (1 - weight) * guess : seen ?? guess;
        if (left <= 0) return null;
        double bound = model != null && model.Length == 2 ? Math.Max(600,model[1] * 2) : Double.MaxValue;
        if (left > bound) { capped = true; left = bound; }
        return Math.Max(60,left);
    }
    static double Five(double seconds) { return seconds < 870 ? Math.Max(60,Math.Round(seconds / 60) * 60) : Math.Round(seconds / 300) * 300; }
    internal const int TypicalEssential = 5800;
    internal const double FastShare = 0.85, SlowShare = 0.6;
    internal static double EssentialPerThread(int threads) {
        if (threads <= 7) return 1.6;
        if (threads >= 12) return 1.2;
        return 1.6 - (threads - 7) * 0.08;
    }
    internal static double[] EssentialSeconds(int pipelines,double measured,int physical,int workers = 0) {
        if (pipelines <= 0) pipelines = TypicalEssential;
        if (measured > 0 && !Double.IsInfinity(measured)) { double s = Math.Max(60,pipelines / measured); return new[]{ s, s }; }
        int threads = Math.Max(1,physical - 1);
        if (workers > 0) threads = Math.Min(threads,workers);
        double pace = threads * EssentialPerThread(threads);
        return new[]{ Five(pipelines / (pace * FastShare)), Five(pipelines / (pace * SlowShare)) };
    }
}

internal sealed class PrecompileReport {
    static readonly Regex Colors = new Regex(((char)27).ToString() + @"\[[0-9;]*m",RegexOptions.Compiled);
    static readonly Regex ListedLine = new Regex(@"precompile: making the pipelines.*\blisted=([0-9]{1,9})\b",RegexOptions.Compiled);
    static readonly Regex Summary = new Regex(@"precompile: summary: [0-9]{1,9} jobs, [0-9]{1,9} made, ([0-9]{1,9}) failed \(([^)]*)\)",RegexOptions.Compiled);
    const string Missing = "shader container missing from created-shaders.bin", NoReceipt = "no receipt, blob not written or not stored",
        NoBlob = "made with no blob";
    static readonly Regex AtWork = new Regex(@"precompile: threads at work: ([0-9]{1,4}) busy, ([0-9]{1,4}) allowed \(memory ([0-9]{1,4}), (?:floor (none|[0-9]{1,4}), )?launcher cap (none|[0-9]{1,4}), started ([0-9]{1,4})\), free memory ([0-9]{1,9}) MB",RegexOptions.Compiled);
    static readonly Regex BoundTail = new Regex(@"free memory [0-9]{1,9} MB(?:, card cap ([0-9]{1,4}) \(([^)]*)\))?, bound ([a-z_]{1,16})",RegexOptions.Compiled);
    readonly object gate = new object();
    int? listed, failed, missing, noReceipt;
    int noBlobLines, otherLines;
    int? busyMost, allowed, memory, cap, started, floor, busyNow, cardCap;
    string bound, cardReason;
    long? freeLeast;
    internal void Add(string line) {
        if (String.IsNullOrEmpty(line)) return;
        string plain = Colors.Replace(line,"");
        lock (gate) {
            var m = ListedLine.Match(plain);
            if (m.Success) { listed = Int32.Parse(m.Groups[1].Value,CultureInfo.InvariantCulture); return; }
            m = AtWork.Match(plain);
            if (m.Success) {
                Func<int,int> n = i => Int32.Parse(m.Groups[i].Value,CultureInfo.InvariantCulture);
                busyNow = n(1); busyMost = Math.Max(busyMost ?? 0,n(1)); allowed = n(2); memory = n(3);
                floor = !m.Groups[4].Success || m.Groups[4].Value == "none" ? (int?)null : n(4);
                cap = m.Groups[5].Value == "none" ? 0 : n(5); started = n(6);
                long free = Int64.Parse(m.Groups[7].Value,CultureInfo.InvariantCulture);
                freeLeast = freeLeast.HasValue ? Math.Min(freeLeast.Value,free) : free;
                var t = BoundTail.Match(plain);
                if (t.Success) {
                    bound = t.Groups[3].Value;
                    cardCap = t.Groups[1].Success ? Int32.Parse(t.Groups[1].Value,CultureInfo.InvariantCulture) : 0;
                    string said = t.Groups[2].Success ? t.Groups[2].Value : null;
                    int colon = said == null ? -1 : said.IndexOf(": ",StringComparison.Ordinal);
                    cardReason = said == null ? null : colon >= 0 ? said.Substring(colon + 2).Trim() : said.Trim();
                }
                return;
            }
            m = Summary.Match(plain);
            if (m.Success) {
                failed = Int32.Parse(m.Groups[1].Value,CultureInfo.InvariantCulture); missing = 0; noReceipt = 0;
                foreach (var cause in m.Groups[2].Value.Split(new[]{"; "},StringSplitOptions.RemoveEmptyEntries)) {
                    int colon = cause.LastIndexOf(": ",StringComparison.Ordinal), n;
                    if (colon < 0 || !Int32.TryParse(cause.Substring(colon + 2).Trim(),NumberStyles.None,CultureInfo.InvariantCulture,out n)) continue;
                    string name = cause.Substring(0,colon).Trim();
                    if (name == Missing) missing = n; else if (name == NoReceipt) noReceipt = n;
                }
                return;
            }
            int at = plain.IndexOf("not made (",StringComparison.Ordinal);
            if (at >= 0 && plain.IndexOf(NoReceipt,at,StringComparison.Ordinal) >= 0) {
                if (plain.IndexOf(NoBlob,at,StringComparison.Ordinal) >= 0) noBlobLines++; else otherLines++;
            }
        }
    }
    internal int? Counted {
        get {
            lock (gate) {
                if (!failed.HasValue) return null;
                int exempt = noReceipt.HasValue && noReceipt.Value > 0 && noBlobLines > 0 && otherLines == 0 ? noReceipt.Value : 0;
                return Math.Max(0,failed.Value - (missing ?? 0) - exempt);
            }
        }
    }
    internal void Into(WarmupProgress p) {
        int? counted = Counted;
        lock (gate) {
            p.Listed = listed ?? 0; p.SummaryFailed = failed; p.Counted = counted; p.Missing = missing;
            p.ThreadsBusyMost = busyMost; p.ThreadsAllowed = allowed; p.ThreadsMemory = memory; p.ThreadsCap = cap; p.ThreadsStarted = started; p.FreeMbLeast = freeLeast;
            p.ThreadsFloor = floor; p.ThreadsBound = bound; p.ThreadsCardCap = cardCap; p.CardCapReason = cardReason;
        }
    }
    internal void Threads(WarmupProgress p) {
        lock (gate) { p.ThreadsAllowed = allowed; p.ThreadsStarted = started; p.ThreadsMemory = memory; p.ThreadsCap = cap; p.ThreadsFloor = floor;
            p.ThreadsBound = bound; p.ThreadsCardCap = cardCap; p.CardCapReason = cardReason; }
    }
}

internal sealed class WarmClock {
    const double Window = 90, Settle = 10;
    readonly Queue<KeyValuePair<double,int>> samples = new Queue<KeyValuePair<double,int>>();
    double last = -1;
    int lastDone;
    internal double LastAdvance { get; private set; }
    internal void Add(double seconds,int done) {
        if (seconds < last) return;
        last = seconds;
        if (done != lastDone) { LastAdvance = seconds; lastDone = done; }
        samples.Enqueue(new KeyValuePair<double,int>(seconds,done));
        while (samples.Count > 2 && seconds - samples.Peek().Key > Window) samples.Dequeue();
    }
    internal double? Rate {
        get {
            if (samples.Count < 2) return null;
            KeyValuePair<double,int> first = samples.Peek(), newest = default(KeyValuePair<double,int>);
            foreach (var s in samples) newest = s;
            double span = newest.Key - first.Key;
            int built = newest.Value - first.Value;
            if (span < Settle || built <= 0) return null;
            return built / span;
        }
    }
    internal double? Remaining(int done,int total,double earlier) {
        double? rate = Rate;
        if (!rate.HasValue && earlier > 0) rate = earlier;
        if (!rate.HasValue || rate.Value <= 0) return null;
        return Math.Max(1,(total - done) / rate.Value);
    }
}

internal static class Precompile {
    internal static bool Available {
        get { return Product.PreloadAllowed && File.Exists(Product.EngineIn(Engine.Folder)); }
    }
    internal static bool HasRecipes(string cache,string console = null) {
        return console != null ? Engine.Recorded(cache,console) : Engine.Recorded(cache,"series-x") || Engine.Recorded(cache,"series-s");
    }
    internal static string Arguments(string args,string console,string manifest = null) {
        return args + " --console " + (console == "series-s" ? "series-s" : "series-x") + (manifest != null ? " --manifest \"" + manifest + "\"" : "");
    }
    internal static string ManifestIn(string folder,string console) {
        string path = Path.Combine(folder,"manifest","pipelines-" + (console == "series-s" ? "series-s" : "series-x") + ".kvm");
        return File.Exists(path) ? path : null;
    }
    internal const string SharedVariable = "KELVAROQ_WARM_SHARED_COUNT";
    internal static int? SharedCount(string folder,string console) {
        if (!Product.Enabled(SharedVariable) || String.IsNullOrEmpty(folder)) return null;
        try {
            string path = Path.Combine(folder,"manifest","pipelines-" + (console == "series-s" ? "series-s" : "series-x") + ".json");
            var info = new FileInfo(path);
            if (!info.Exists || info.Length > 4096) return null;
            return SharedIn(File.ReadAllText(path));
        } catch (IOException) { return null; } catch (UnauthorizedAccessException) { return null; }
    }
    internal static int? SharedIn(string json) {
        try {
            var d = Files.Json.Deserialize<Dictionary<string,object>>(json);
            if (d == null || !(d.Get("total") is int) || !(d.Get("shared") is int)) return null;
            int total = (int)d["total"], shared = (int)d["shared"];
            return shared > 0 && total > 0 && shared <= total ? (int?)shared : null;
        } catch (ArgumentException) { return null; } catch (InvalidOperationException) { return null; }
    }
    internal static WarmupProgress Parse(string line) {
        var m = Regex.Match(line ?? "",@"\A\s*precompile ([0-9]{1,9}) ([0-9]{1,9}) ([0-9]{1,9})\s*\z");
        if (!m.Success) return null;
        var p = new WarmupProgress { Done = Int(m.Groups[1].Value), Total = Int(m.Groups[2].Value), Failed = Int(m.Groups[3].Value) };
        return p.Done <= p.Total && p.Failed <= p.Done ? p : null;
    }
    internal static int? WaitingOnly(string line) {
        if (line == null || line.IndexOf("precompile: summary:",StringComparison.Ordinal) < 0) return null;
        string plain = Regex.Replace(line,((char)27).ToString() + @"\[[0-9;]*m","");
        var m = Regex.Match(plain,@"precompile: summary: [0-9]{1,9} jobs, [0-9]{1,9} made, ([0-9]{1,9}) failed \(([^)]*)\)");
        if (!m.Success) return null;
        int failed = Int(m.Groups[1].Value), waiting = -1;
        foreach (var cause in m.Groups[2].Value.Split(new[]{"; "},StringSplitOptions.RemoveEmptyEntries)) {
            int colon = cause.LastIndexOf(": ",StringComparison.Ordinal), n;
            if (colon < 0 || !Int32.TryParse(cause.Substring(colon + 2).Trim(),NumberStyles.None,CultureInfo.InvariantCulture,out n)) return null;
            if (cause.Substring(0,colon).Trim() == "shader container missing from created-shaders.bin") waiting = n;
            else if (n != 0) return null;
        }
        return failed > 0 && waiting == failed ? (int?)failed : null;
    }
    internal static int? ParseCheck(string output) {
        foreach (string line in (output ?? "").Split((char)10)) {
            var m = Regex.Match(line,@"\A\s*precompile-check ([0-9]{1,9})\s*\z");
            if (m.Success) return Int(m.Groups[1].Value);
        }
        return null;
    }
    internal const string Essential = "essential", ScopeVariable = "KELVAROQ_PRECOMPILE_SCOPE";
    internal const string PlayScopeVariable = "KELVAROQ_PLAY_ESSENTIAL";

    internal static void ConfigurePlay(ProcessStartInfo command,bool prepared,bool playNow) {
        var env = command.EnvironmentVariables;
        if (playNow) { env["KELVAROQ_SKIP_PRELOAD"] = "1"; return; }
        if (prepared && Product.Enabled(PlayScopeVariable) && env["KELVAROQ_SKIP_PRELOAD"] != "1"
            && env["KELVAROQ_PIPELINE_PRECOMPILE"] == "1" && String.IsNullOrEmpty(env[ScopeVariable]))
            env[ScopeVariable] = Essential;
    }

    internal static ScopeCount ParseScope(string output) {
        foreach (string line in (output ?? "").Split((char)10)) {
            var m = Regex.Match(line,@"\A\s*precompile scope essential ([0-9]{1,9}) ([0-9]{1,9})\s*\z");
            if (!m.Success) continue;
            var s = new ScopeCount { Left = Int(m.Groups[1].Value), Total = Int(m.Groups[2].Value) };
            return s.Left <= s.Total ? s : null;
        }
        return null;
    }
    internal static ManifestCount ParseManifest(string output) {
        foreach (string line in (output ?? "").Split((char)10)) {
            var m = Regex.Match(line,@"\A\s*precompile-manifest ([0-9]{1,9}) ([0-9]{1,9}) ([0-9]{1,9})\s*\z");
            if (m.Success) return new ManifestCount { Total = Int(m.Groups[1].Value), Buildable = Int(m.Groups[2].Value), Waiting = Int(m.Groups[3].Value) };
        }
        return null;
    }
    internal static WarmupProgress ParseLog(string text) {
        var m = Regex.Match(text ?? "",@"\Aprecompile done=([0-9]{1,9}) total=([0-9]{1,9}) failed=([0-9]{1,9})");
        if (!m.Success) return null;
        return new WarmupProgress { Done = Int(m.Groups[1].Value), Total = Int(m.Groups[2].Value), Failed = Int(m.Groups[3].Value) };
    }
    static int Int(string s) { return Int32.Parse(s,CultureInfo.InvariantCulture); }
    internal static string State(WarmupProgress p) {
        return p != null && !p.Skipped && p.Done >= p.Total && p.Failed == 0 ? "ready" : "needed";
    }
    internal static bool Ended(WarmupProgress p) { return p != null && !p.Skipped; }
    internal static bool Partial(WarmupProgress p) { return Ended(p) && p.Failed > 0 && p.Failed != p.Waiting; }
    internal static WarmupProgress Twice(Func<WarmupProgress> run,Func<bool> paused,Action<int> failed,Action retry = null) {
        for (int attempt = 1; ; attempt++) {
            try { return run(); }
            catch (Problem p) {
                if (p.Message != "warmupFailed" || (paused != null && paused())) throw;
                if (failed != null) failed(attempt);
                if (attempt >= 2) return null;
                if (retry != null) retry();
            }
        }
    }
    internal static WarmupProgress Crashed(WarmupProgress last,int total) {
        var p = last != null ? last.Copy() : new WarmupProgress();
        p.Total = Math.Max(p.Total,total); p.Skipped = false;
        if (p.Failed <= p.Waiting) p.Failed = p.Waiting + 1;
        return p;
    }
    internal static bool FewFailed(WarmupProgress p) {
        if (p == null || p.Skipped) return false;
        if (p.Failed <= p.Waiting && (p.SummaryFailed ?? 0) <= p.Waiting) return false;
        int counted = p.Counted ?? (p.Failed - p.Waiting);
        return counted <= Math.Max(1,Math.Max(p.Listed,p.Total) / 100);
    }
    internal static bool Whole(WarmupProgress p) {
        return p != null && !p.Skipped && (p.Failed == 0 || p.Failed == p.Waiting || FewFailed(p));
    }
    internal static WarmupProgress Outcome(int exitCode,string refused,WarmupProgress last) {
        if (exitCode == 2 && !String.IsNullOrEmpty(refused)) throw new Problem("warmupUnsupported",refused);
        if (WarmSnapshot.Enabled && !last.Skipped && last.Done < last.Total) throw new Problem("warmupFailed");
        if (exitCode == 1 && !last.Skipped && last.Waiting > 0) { last.Failed = last.Waiting; return last; }
        if (exitCode != 0 && last.Skipped) return last;
        if (exitCode == 1 && FewFailed(last)) return last;
        if (exitCode != 0) throw new Problem("warmupFailed");
        return last;
    }
    internal static string ProgressFooter(int exitCode,WarmupProgress last) {
        return "exit code " + exitCode + (BenchPrepDetail.Enabled ? ", processed " : ", prepared ")
            + last.Done + " of " + last.Total + ", failed " + last.Failed + (last.Skipped ? ", paused" : "");
    }
    internal static void Record(GameEntry g,WarmupProgress result) {
        bool whole = Whole(result), partly = !whole && Partial(result);
        g.waiting = whole ? Math.Max(result.Waiting,Math.Max(result.Failed,result.SummaryFailed ?? 0)) : 0;
        g.shaders = whole || partly ? "ready" : State(result); g.prepPartial = partly;
        g.prepMissing = Math.Max(0,result.Missing ?? result.Waiting);
        g.prepFailed = Math.Max(0,result.Counted ?? (result.Failed - result.Waiting));
        g.pipelines = result.Total;
        g.prepared = Math.Max(0,(whole ? result.Total : result.Done) - g.prepMissing - g.prepFailed);
        g.prepAt = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
    }
    internal static bool NothingRead(int total,int buildable,bool refused) { return !refused && total > 0 && buildable == 0; }
    internal static bool NothingRead(GameEntry g) { return NothingRead(g.manifestTotal,g.manifestBuildable,g.manifestRefused); }
    internal static bool PreloadReady(string state,string before,bool levels) { return state == "ready" && (before == "ready" || !levels); }
    internal static bool HasPreparedSet(bool recorded,ManifestCount manifest,ScopeCount scoped,int left) {
        return recorded || (WarmRetry.Enabled && left == 0 && scoped != null && scoped.Total > 0
            && scoped.Left == 0 && manifest != null && manifest.Buildable > 0);
    }

    internal static void RecordAlreadyPrepared(GameEntry g,ScopeCount scoped,int left) {
        if (WarmRetry.Enabled && g.shaders == "ready" && (g.prepMissing > 0 || (left > 0 && g.prepFailed > 0))) return;
        g.prepMissing = 0;
        if (WarmRetry.Enabled && scoped != null && left == 0) g.pipelines = scoped.Total;
        g.prepared = g.pipelines;
        g.shaders = "ready"; g.prepPartial = false; g.prepFailed = 0;
    }

    internal static bool AlreadyPrepared(GameEntry g,int total) {
        return total == 0 || (g.shaders == "ready" && g.waiting > 0 && total <= g.waiting
            && (!WarmRetry.Enabled || !g.WorldSincePrep));
    }

    internal sealed class EngineLog {
        const int Lines = 400;
        readonly Queue<string> tail = new Queue<string>();
        readonly string path, header;
        internal EngineLog(string path,string header) { this.path = path; this.header = header; }
        internal void Add(string line) {
            if (line == null) return;
            lock (tail) { tail.Enqueue(line.Length > 2000 ? line.Substring(0,2000) : line); while (tail.Count > Lines) tail.Dequeue(); }
        }
        internal void Save(string footer) {
            if (path == null) return;
            try {
                var text = new StringBuilder(DateTime.UtcNow.ToString("s",CultureInfo.InvariantCulture) + "Z " + header + "\n");
                lock (tail) foreach (var line in tail) text.Append(line).Append('\n');
                text.Append(footer).Append('\n');
                Files.NoLinks(path);
                File.WriteAllText(path,text.ToString(),new UTF8Encoding(false));
            } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        }
    }

    static EngineChild StartEngine(ProcessStartInfo start) {
        if (WarmRetry.Enabled) lock (own) return StartRegisteredEngine(start);
        return StartRegisteredEngine(start);
    }

    static EngineChild StartRegisteredEngine(ProcessStartInfo start) {
        EngineChild child;
        try { child = EngineChild.Start(start); }
        catch (System.ComponentModel.Win32Exception e) { throw new Problem("engineStartFailed",Product.Shown(start.FileName),e.Message); }
        if (child != null) {
            RegisterRoot(child.Worker);
            int id = child.Id;
            try {
                bool synchronized = WarmRetry.Enabled;
                if (!synchronized) child.Worker.EnableRaisingEvents = true;
                child.Worker.Exited += delegate { Forget(id); };
                if (synchronized) child.Worker.EnableRaisingEvents = true;
            }
            catch (Exception e) { if (!(e is InvalidOperationException || e is System.ComponentModel.Win32Exception)) throw; }
        }
        return child;
    }
    internal static void RegisterRoot(Process child) { lock (own) { own.Add(child.Id); roots[child.Id] = child; } }
    static readonly HashSet<int> own = new HashSet<int>();
    internal static void Register(int pid) { lock (own) own.Add(pid); }
    internal static void Forget(int pid) { lock (own) { own.Remove(pid); roots.Remove(pid); } }
    static readonly Dictionary<int,Process> roots = new Dictionary<int,Process>();
    internal static bool ForeignNow(Func<IEnumerable<int>> pids) {
        if (WarmRetry.Enabled) lock (own) return Foreign(pids());
        return Foreign(pids());
    }

    internal static bool Foreign(IEnumerable<int> pids) {
        HashSet<int> mine; List<Process> started;
        lock (own) { mine = new HashSet<int>(own); started = System.Linq.Enumerable.ToList(roots.Values); }
        var asked = System.Linq.Enumerable.ToList(pids);
        if (System.Linq.Enumerable.All(asked,mine.Contains)) return false;
        foreach (var root in started) {
            try { foreach (int id in ProcessTree.Of(root)) mine.Add(id); }
            catch (Exception e) { if (!(e is InvalidOperationException || e is ObjectDisposedException || e is System.ComponentModel.Win32Exception)) throw; }
        }
        return System.Linq.Enumerable.Any(asked,p => !mine.Contains(p));
    }
    internal static void Abort() {
        lock (inputLock) {
            if (running == null) return;
            try { running.Kill(); } catch (Exception e) { if (!(e is InvalidOperationException || e is System.ComponentModel.Win32Exception)) throw; }
        }
    }
    static ProcessStartInfo Start(Installation game,Preferences p,Locale locale,bool dark,Hardware hardware,string args,string console,string graphicsFile = null) {
        string engine = Product.EngineIn(Engine.Folder);
        if (!File.Exists(engine)) throw new Problem("engineMissing");
        Engine.Check(Engine.Folder);
        var start = new ProcessStartInfo(engine,Arguments(args,console,ManifestIn(Engine.Folder,console))) { UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true,
            StandardOutputEncoding = new UTF8Encoding(false), StandardErrorEncoding = new UTF8Encoding(false),
            WorkingDirectory = Path.GetDirectoryName(engine) };
        Product.Configure(start,game,p,locale,dark,hardware,console);
        PreparationSwitches(start,Engine.Folder);
        if (graphicsFile != null) start.EnvironmentVariables["KELVAROQ_GRAPHICS_FILE"] = graphicsFile;
        return start;
    }
    internal static void PreparationSwitches(ProcessStartInfo start,string engineFolder) {
        if (Product.EngineSwitchesForGames) EngineSwitches.ForGame(start,engineFolder);
    }
    internal static int? Check(Installation game,Preferences p,Locale locale,bool dark,Hardware hardware,string console,string logPath = null,string graphicsFile = null,
                               Action<ManifestCount> manifest = null,string scope = null,Action<ScopeCount> scoped = null) {
        if (CheckProbe != null) {
            int? left = CheckProbe(console,scope);
            if (left.HasValue && scope != null && scoped != null && ScopeProbe != null) scoped(new ScopeCount { Left = left.Value, Total = ScopeProbe(console) });
            return left;
        }
        var log = new EngineLog(logPath,"precompile --check" + (scope != null ? " (" + scope + ")" : ""));
        var start = Start(game,p,locale,dark,hardware,"precompile --check",console,graphicsFile);
        if (scope != null) start.EnvironmentVariables[ScopeVariable] = scope;
        using (var child = StartEngine(start)) {
            child.StandardInput.Close();
            child.ReadErrors(log.Add);
            var output = child.StandardOutput.ReadToEndAsync();
            if (!child.WaitForExit(120000)) {
                try { child.Kill(); } catch (InvalidOperationException) {}
                log.Save("timed out after 120 s");
                return null;
            }
            child.WaitForExit();
            var count = child.ExitCode == 0 ? ParseCheck(output.Result) : null;
            if (!count.HasValue) log.Save("exit code " + child.ExitCode + ", output: " + output.Result.Trim());
            var found = count.HasValue ? ParseManifest(output.Result) : null;
            if (found != null && manifest != null) manifest(found);
            var level = count.HasValue ? ParseScope(output.Result) : null;
            if (level != null && scoped != null) scoped(level);
            return count;
        }
    }
    internal static string Tool(Installation game,Preferences p,Locale locale,bool dark,Hardware hardware,string args,string console,int timeout) {
        using (var child = StartEngine(Start(game,p,locale,dark,hardware,args,console))) {
            Priority(child.Worker,true);
            child.StandardInput.Close();
            child.ReadErrors(delegate {});
            var output = child.StandardOutput.ReadToEndAsync();
            if (!child.WaitForExit(timeout)) {
                try { child.Kill(); } catch (InvalidOperationException) {}
                return null;
            }
            child.WaitForExit();
            return output.Result.Trim();
        }
    }
    internal static bool FirstReading(string cache,string console) {
        return ManifestIn(Engine.Folder,console) != null && !HasRecipes(cache,console);
    }
    internal static bool NeedsReading(bool full,bool demo,string cache,string console,GameEntry g) {
        return !full && !demo && (FirstReading(cache,console) || NothingRead(g));
    }
    internal static Func<string,IProgress<int>,int> ReadProbe;
    internal static Func<string,string,int?> CheckProbe;
    internal static Func<string,int> ScopeProbe;
    internal static Func<string,int,WarmupProgress> RunProbe;
    internal static Func<ProcessStartInfo> RunStartProbe;
    internal static string FirstState(bool recorded,bool manifestFile,bool manifestRefused) {
        if (recorded) return "recorded";
        return manifestFile && !manifestRefused ? "beforeGame" : "launchOnce";
    }
    internal static int ReadShaders(Installation game,Preferences p,Locale locale,bool dark,Hardware hardware,string console,
                                    IProgress<int> report,Func<bool> skip,string logPath = null,string graphicsFile = null,string home = null) {
        if (ReadProbe != null) return ReadProbe(console,report);
        var log = new EngineLog(logPath,"prepare --stop menu");
        var start = Start(game,p,locale,dark,hardware,"prepare --stop menu --follow-stdin \"" + game.Image + "\"",console,graphicsFile);
        bool closed = false;
        using (var child = StartEngine(start)) {
            var errors = new EngineErrors();
            child.ReadErrors(line => { errors.Read(line); log.Add(line); });
            var reader = Task.Run(delegate {
                string line;
                while ((line = child.StandardOutput.ReadLine()) != null) {
                    var m = Regex.Match(line,@"\A\s*prepare ([0-9]{1,9}) ([0-9]{1,9}) ([a-z]{1,10})\s*\z");
                    if (m.Success) report.Report(Int(m.Groups[1].Value));
                }
            });
            while (!child.WaitForExit(200)) {
                if (!closed && skip()) {
                    closed = true;
                    try { child.StandardInput.Close(); } catch (IOException) {}
                }
            }
            child.WaitForExit();
            reader.Wait(2000);
            int code = child.ExitCode;
            log.Save("exit code " + code + (closed ? ", skipped" : ""));
            errors.Flush(home,null);
            var until = DateTime.UtcNow + TimeSpan.FromSeconds(30);
            while (Product.Engines() == EngineState.Live && DateTime.UtcNow < until) System.Threading.Thread.Sleep(250);
            return code;
        }
    }
    [System.Runtime.InteropServices.DllImport("kernel32.dll",SetLastError = true)]
    static extern bool SetProcessInformation(IntPtr process,int infoClass,ref int info,int size);
    [System.Runtime.InteropServices.DllImport("ntdll.dll")]
    static extern int NtSetInformationProcess(IntPtr process,int infoClass,ref int info,int size);
    [System.Runtime.InteropServices.DllImport("kernel32.dll",SetLastError = true)]
    static extern bool SetProcessInformation(IntPtr process,int infoClass,ref PowerThrottling info,int size);
    [System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)]
    internal struct PowerThrottling { internal uint Version, ControlMask, StateMask; }
    static EngineChild running;
    static int runningWorkers;
    static bool inputClosed;
    static bool runningQuiet, runningFullClock, runningDiscreet;
    static readonly object inputLock = new object();
    static bool Tell(string line) {
        lock (inputLock) {
            if (running == null || inputClosed) return false;
            try { running.StandardInput.WriteLine(line); running.StandardInput.Flush(); return true; }
            catch (Exception e) { if (!(e is IOException || e is InvalidOperationException || e is ObjectDisposedException)) throw; return false; }
        }
    }
    static void CloseInput(EngineChild child) {
        lock (inputLock) {
            if (inputClosed) return;
            inputClosed = true;
            try { child.StandardInput.Close(); } catch (Exception e) { if (!(e is IOException || e is InvalidOperationException || e is ObjectDisposedException)) throw; }
        }
    }
    internal static int QuietThreads { get { return Math.Max(2,Environment.ProcessorCount - 2); } }
    internal static readonly string[] Intensities = {"gentle","quiet","fast"};
    internal static bool CompleteCores { get { return Product.Enabled("KELVAROQ_PREP_COMPLETE_CORES"); } }
    internal static bool FullClockOn { get { return Product.Enabled("KELVAROQ_PREP_FULL_CLOCK"); } }
    internal static bool FullClock(string mode) { return mode != "gentle" && FullClockOn; }
    internal const string QuietSwitch = "KELVAROQ_PREP_QUIET";
    internal static string QuietForced {
        get {
            string value = (Environment.GetEnvironmentVariable(QuietSwitch) ?? "").Trim();
            if (value == "1" || value == "0") return value;
            return EngineSwitches.OffForLauncher(QuietSwitch,Engine.Folder) ? "0" : null;
        }
    }
    internal static string Intensity(string chosen) { return QuietForced == "1" ? "gentle" : chosen ?? "quiet"; }
    internal static bool Discreet(string mode) { return mode == "gentle" && QuietForced != "0"; }
    internal static int Workers(string mode,int processors) {
        if (mode == "fast") return 0;
        int n = mode == "gentle" ? Math.Max(1,processors / 2) : Math.Max(2,processors - 2);
        return Math.Min(24,n);
    }
    internal static Action<int,int> SetWorkersProbe;
    internal static void SetWorkers(int calm,int now) {
        if (SetWorkersProbe != null) SetWorkersProbe(calm,now);
        lock (inputLock) { if (running == null || inputClosed) return; runningWorkers = calm; }
        Tell("threads " + now.ToString(CultureInfo.InvariantCulture));
    }
    internal static void Priority(Process child,bool quiet) { Priority(child,quiet,false); }
    internal static void Priority(Process child,bool quiet,bool fullClock) { Priority(child,quiet,fullClock,false); }
    internal static void Priority(Process child,bool quiet,bool fullClock,bool discreet) {
        if (child == null) return;
        try {
            if (child.HasExited) return;
            child.PriorityClass = discreet ? ProcessPriorityClass.Idle : quiet ? ProcessPriorityClass.BelowNormal : ProcessPriorityClass.Normal;
            bool low = quiet && !fullClock;
            int memory = discreet ? 1 : low ? 2 : 5, io = discreet ? 0 : low ? 1 : 2;
            SetProcessInformation(child.Handle,0,ref memory,4);
            NtSetInformationProcess(child.Handle,33,ref io,4);
            if (discreet || FullClockOn) {
                var throttling = new PowerThrottling { Version = 1, ControlMask = discreet || fullClock ? 1u : 0u, StateMask = discreet ? 1u : 0u };
                SetProcessInformation(child.Handle,4,ref throttling,12);
            }
        } catch (Exception e) { if (!(e is InvalidOperationException || e is System.ComponentModel.Win32Exception || e is NotSupportedException)) throw; }
    }
    internal static void Hurry(int workers = 0) {
        var child = running; bool fullClock, discreet;
        lock (inputLock) { runningQuiet = false; fullClock = runningFullClock; discreet = runningDiscreet; }
        if (child != null) Priority(child.Worker,false,fullClock,discreet);
        Tell("threads " + workers.ToString(CultureInfo.InvariantCulture));
    }
    internal static void Calm() {
        var child = running; bool fullClock, discreet;
        lock (inputLock) { runningQuiet = true; fullClock = runningFullClock; discreet = runningDiscreet; }
        if (child != null) Priority(child.Worker,true,fullClock,discreet);
        if (runningWorkers > 0) Tell("threads " + runningWorkers.ToString(CultureInfo.InvariantCulture));
    }
    internal static Action<bool> SetClockProbe;
    internal static void SetClock(bool fullClock) {
        if (SetClockProbe != null) SetClockProbe(fullClock);
        EngineChild child; bool quiet, discreet;
        lock (inputLock) {
            if (running == null || inputClosed) return;
            child = running; runningFullClock = fullClock; quiet = runningQuiet; discreet = runningDiscreet;
        }
        if (quiet || fullClock || discreet) Priority(child.Worker,quiet,fullClock,discreet);
    }
    internal static Action<bool> SetQuietProbe;
    internal static void SetQuiet(bool discreet) {
        if (SetQuietProbe != null) SetQuietProbe(discreet);
        EngineChild child; bool quiet, fullClock;
        lock (inputLock) {
            if (running == null || inputClosed || runningDiscreet == discreet) return;
            child = running; runningDiscreet = discreet; quiet = runningQuiet; fullClock = runningFullClock;
        }
        Tell(discreet ? "quiet 1" : "quiet 0");
        Priority(child.Worker,quiet,fullClock,discreet);
    }
    internal static bool QuietSaid(string line) {
        string text = (line ?? "").Trim();
        return text == "precompile-quiet 0" || text == "precompile-quiet 1";
    }
    static void Settle(EngineChild child) {
        bool quiet, fullClock, discreet;
        lock (inputLock) {
            if (running != child || inputClosed) return;
            quiet = runningQuiet; fullClock = runningFullClock; discreet = runningDiscreet;
        }
        Priority(child.Worker,quiet,fullClock,discreet);
    }

    internal static WarmupProgress Run(Installation game,Preferences p,Locale locale,bool dark,Hardware hardware,string console,int total,
                                       IProgress<WarmupProgress> report,Func<bool> skip,string logPath = null,string graphicsFile = null,bool quiet = false,string scope = null,
                                       int threads = -1,PrepFinishState finish = null) {
        if (RunProbe != null) return RunProbe(console,total);
        int workers = threads >= 0 ? threads : Math.Min(24,QuietThreads);
        string mode = Intensity(p != null ? p.warmMode : null);
        bool discreet = Discreet(mode);
        var log = new EngineLog(logPath,"precompile, " + total + " pipelines outstanding" + (quiet ? ", quiet (" + workers + " workers)" : "")
            + (discreet ? ", Discreet" : ""));
        var start = RunStartProbe != null ? RunStartProbe() : Start(game,p,locale,dark,hardware,"precompile",console,graphicsFile);
        if ((quiet || threads > 0) && workers > 0) start.EnvironmentVariables["KELVAROQ_PRECOMPILE_THREADS"] = workers.ToString(CultureInfo.InvariantCulture);
        if (scope != null) start.EnvironmentVariables[ScopeVariable] = scope;
        if (discreet) start.EnvironmentVariables[QuietSwitch] = "1";
        return RunProcess(start,total,workers,quiet,threads > 0,report,skip,log,finish,FullClock(mode),discreet);
    }

    internal static WarmupProgress RunProcess(ProcessStartInfo start,int total,int workers,bool quiet,bool capped,
                                             IProgress<WarmupProgress> report,Func<bool> skip,EngineLog log,PrepFinishState finish = null,
                                             bool fullClock = false,bool discreet = false) {
        var last = new WarmupProgress { Total = total };
        string refused = null;
        string progressFile = Path.Combine(Path.GetTempPath(),"kelvaroq-precompile-" + Guid.NewGuid().ToString("N").Substring(0,12) + ".json");
        start.EnvironmentVariables["KELVAROQ_PRECOMPILE_PROGRESS"] = progressFile;
        bool showTail = WarmSnapshot.Enabled;
        bool live = WarmSnapshot.Live;
        int displayed = 0;
        DateTime snapshotRead = DateTime.MinValue;
        using (var child = StartEngine(start)) {
            if (quiet || fullClock || discreet) Priority(child.Worker,quiet,fullClock,discreet);
            lock (inputLock) { running = child; runningWorkers = quiet || capped ? workers : 0; runningQuiet = quiet; runningFullClock = fullClock; runningDiscreet = discreet; inputClosed = false; }
            var tally = new PrecompileReport();
            child.ReadErrors(line => {
                log.Add(line);
                tally.Add(line);
                int? waiting = WaitingOnly(line);
                if (waiting.HasValue) lock (last) last.Waiting = waiting.Value;
            });
            var reader = Task.Run(delegate {
                string line;
                while ((line = child.StandardOutput.ReadLine()) != null) {
                    if (line.StartsWith("precompile-unsupported ",StringComparison.Ordinal)) { refused = line.Substring(23).Trim(); continue; }
                    if (QuietSaid(line)) { Settle(child); continue; }
                    var value = Parse(line);
                    if (value == null) continue;
                    lock (last) {
                        if (last.Total != value.Total) displayed = 0;
                        last.Done = value.Done; last.Total = value.Total; last.Failed = value.Failed;
                        if (live && value.Done < displayed) continue;
                        displayed = value.Done;
                        value.EtaMs = last.EtaMs;
                        value.Finishing = last.Finishing;
                        tally.Threads(value);
                        report.Report(value);
                    }
                }
            });
            bool closed = false;
            DateTime closedAt = DateTime.MaxValue;
            while (!reader.Wait(100) || (showTail && !child.WaitForExit(100))) {
                if (DateTime.UtcNow - snapshotRead > TimeSpan.FromSeconds(1)) {
                    snapshotRead = DateTime.UtcNow;
                    var snapshot = WarmSnapshot.Read(progressFile);
                    lock (last) {
                        last.EtaMs = snapshot.EtaMs;
                        int next = live && !last.Finishing ? snapshot.Advance(child.Id,displayed,last.Total) : displayed;
                        if (next > displayed || (showTail && snapshot.Finishing && !last.Finishing)) {
                            displayed = next;
                            last.Finishing = snapshot.Finishing;
                            var value = last.Copy();
                            if (live) value.Done = displayed;
                            tally.Threads(value);
                            report.Report(value);
                        }
                    }
                    if (finish != null) finish.Sample(child.Worker,reader.IsCompleted,last);
                }
                if (!closed && skip()) {
                    closed = true; last.Skipped = true; closedAt = DateTime.UtcNow;
                    CloseInput(child);
                }
                if (closed && DateTime.UtcNow - closedAt > TimeSpan.FromSeconds(60)) {
                    try { child.Kill(); } catch (InvalidOperationException) {} catch (System.ComponentModel.Win32Exception) {}
                    reader.Wait(5000);
                    break;
                }
            }
            if (finish != null) finish.Sample(child.Worker,reader.IsCompleted,last);
            child.WaitForExit();
            lock (inputLock) { running = null; runningWorkers = 0; inputClosed = true; }
            lock (last) log.Save(ProgressFooter(child.ExitCode,last));
            WarmupProgress seen;
            lock (last) seen = last.Copy();
            tally.Into(seen);
            if (finish != null) {
                finish.Observe(seen,reader.IsCompleted,true);
                finish.Result(child.ExitCode,seen,reader.IsCompleted);
            }
            try { File.Delete(progressFile); } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; }
            return Outcome(child.ExitCode,refused,seen);
        }
    }
}
}
