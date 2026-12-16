// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class AgentStore {
    internal const string Folder = "agent";
    internal const string Profiles = "profiles", Backups = "backups", View = "view", Jobs = "jobs";
    internal const string AuditFile = "audit.jsonl", StopFile = "stop.request", CurrentFile = "current.json", HolderFile = "holder.json", LedgerFile = "send-ledger.json";
    internal const string RunRequest = "agent-run.request", RunAnswer = "agent-run.answer", OpenRequest = "open.request";
    internal const long MostResults = 2L << 20, MostImage = 16L << 20;
    internal const int MostAudit = 1 << 20, MostText = 4096;

    internal static string Agent(string home) { return Path.Combine(home,Folder); }
    internal static string Sub(string home,string name) { return Path.Combine(home,Folder,name); }

    static readonly Regex RunWord = new Regex(@"^[0-9]{8}-[0-9]{6}(-[a-z0-9]{1,32})?$");
    static readonly Regex StepWord = new Regex(@"^(step|run|config)-[0-9]{1,3}$");
    static readonly Regex ShotWord = new Regex(@"^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$");
    static readonly Regex SessionWord = new Regex(@"^[A-Za-z0-9][A-Za-z0-9_.-]{0,79}$");
    static readonly Regex JobWord = new Regex(@"^job:[0-9]{8}-[0-9]{6}-[0-9a-f]{4}$");
    static readonly Regex BackupWord = new Regex(@"^[0-9]{8}-[0-9]{6}(-[0-9]{1,3})?$");
    internal static bool IsJob(string id) { return id != null && JobWord.IsMatch(id); }
    internal static bool IsStep(string name) { return name != null && StepWord.IsMatch(name); }
    internal static bool IsShot(string name) { return name != null && ShotWord.IsMatch(name) && !name.Contains(".."); }
    internal static bool IsBackup(string id) { return id != null && BackupWord.IsMatch(id); }
    internal static string NewJob(DateTime now) {
        var bytes = new byte[2]; using (var rng = System.Security.Cryptography.RandomNumberGenerator.Create()) rng.GetBytes(bytes);
        return "job:" + now.ToUniversalTime().ToString("yyyyMMdd-HHmmss",CultureInfo.InvariantCulture) + "-" + bytes[0].ToString("x2") + bytes[1].ToString("x2");
    }
    internal static string JobStem(string id) { return id.Substring(4); }

    internal sealed class RunRef {
        internal string Kind, Id, Folder, Parent;
    }
    internal static RunRef Resolve(string home,string id,out string reason) {
        reason = "bad_id";
        if (String.IsNullOrWhiteSpace(id) || id.Length > 160) return null;
        string kind = null, rest = id.Trim();
        int colon = rest.IndexOf(':');
        if (colon > 0) { kind = rest.Substring(0,colon); rest = rest.Substring(colon + 1); if (kind != "run" && kind != "sweep") return null; }
        var parts = rest.Split('/');
        if (parts.Length > 2 || !RunWord.IsMatch(parts[0]) || (parts.Length == 2 && !StepWord.IsMatch(parts[1]))) return null;
        bool sweep = parts[0].EndsWith("-sweep",StringComparison.Ordinal);
        if (kind == "sweep" && !sweep) return null;
        if (kind == "run" && sweep && parts.Length == 1) return null;
        string runs = Benchmark.Runs(home);
        string folder = Confined.Check(home,Path.Combine(runs,parts[0]),out reason);
        if (folder == null) return null;
        if (parts.Length == 2) {
            if (Confined.FolderExists(home,folder) && Confined.Folder(home,folder,out reason) == null) return null;
            folder = Confined.Check(home,Path.Combine(folder,parts[1]),out reason); if (folder == null) return null;
        }
        if (!Confined.FolderExists(home,folder)) { reason = "not_found"; return null; }
        folder = Confined.Folder(home,folder,out reason);
        if (folder == null) return null;
        var r = new RunRef { Folder = folder, Kind = parts.Length == 2 ? "step" : sweep ? "sweep" : "run" };
        r.Id = (sweep ? "sweep:" : "run:") + parts[0] + (parts.Length == 2 ? "/" + parts[1] : "");
        if (parts.Length == 2) r.Parent = (sweep ? "sweep:" : "run:") + parts[0];
        return r;
    }
    internal static string IdOf(string home,string folder) {
        if (!Confined.Plain(folder) || !Confined.Plain(Benchmark.Runs(home))) return null;
        string runs = Confined.Whole(Benchmark.Runs(home)) + "\\";
        string full = Confined.Whole(folder);
        if (!full.StartsWith(runs,StringComparison.OrdinalIgnoreCase)) return null;
        var parts = full.Substring(runs.Length).TrimEnd('\\').Split('\\');
        if (parts.Length == 0 || parts.Length > 2 || !RunWord.IsMatch(parts[0])) return null;
        bool sweep = parts[0].EndsWith("-sweep",StringComparison.Ordinal);
        return (sweep ? "sweep:" : "run:") + parts[0] + (parts.Length == 2 && StepWord.IsMatch(parts[1]) ? "/" + parts[1] : "");
    }
    internal static string Session(string home,string id,out string reason) {
        reason = "bad_id";
        string name = id != null && id.StartsWith("session:",StringComparison.Ordinal) ? id.Substring(8) : id;
        if (name == null || !SessionWord.IsMatch(name) || name.Contains("..")) return null;
        return Confined.Folder(home,Path.Combine(home,MeasuredSession.Folder,name),out reason);
    }

    internal static string Masked(string home,string path) {
        if (String.IsNullOrEmpty(path)) return path;
        string root = (home ?? "").TrimEnd('\\');
        if (root.Length > 0 && path.StartsWith(root,StringComparison.OrdinalIgnoreCase) && (path.Length == root.Length || path[root.Length] == '\\'))
            return "%KELVAROQ%" + path.Substring(root.Length);
        return Product.Shown(path);
    }
    internal static string Bounded(string text) {
        if (text == null) return null;
        var kept = new string(text.Where(c => !Char.IsControl(c) || c == ' ').ToArray());
        return kept.Length > MostText ? kept.Substring(0,MostText) + "…" : kept;
    }

    internal static void Audit(string home,string origin,string command,string args,string consent,int code,double seconds,string job = null) {
        try {
            string file = Path.Combine(Agent(home),AuditFile);
            var size = Confined.Stat(home,file);
            if (size != null && size.Item1 > MostAudit) Confined.Rename(home,file,Path.Combine(Agent(home),"audit.1.jsonl"));
            var line = new Dictionary<string,object> { {"at",DateTime.UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture)}, {"origin",origin},
                {"command",command}, {"args",Bounded(args)}, {"consent",consent}, {"code",code}, {"seconds",Math.Round(seconds,1)}, {"job",job} };
            Confined.AppendLine(home,file,Files.Json.Serialize(line));
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
    }
    internal static List<Dictionary<string,object>> AuditTail(string home,int most) {
        var lines = new List<Dictionary<string,object>>();
        string file = Path.Combine(Agent(home),AuditFile);
        try {
            foreach (string line in Confined.ReadLines(home,file).Reverse().Take(most)) {
                try { var d = Files.Json.Deserialize<Dictionary<string,object>>(line); if (d != null) lines.Add(d); }
                catch (Exception e) { if (!(e is ArgumentException || e is InvalidOperationException)) throw; }
            }
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        return lines;
    }
    static readonly Regex AuditId = new Regex(@"^(run|sweep):[0-9]{8}-[0-9]{6}(-[a-z0-9]{1,32})?(/(step|run|config)-[0-9]{1,3})?$"), AuditGame = new Regex(@"^[0-9]{1,3}$");
    internal static string ArgsOf(Cli.Request r) {
        if (r == null) return null;
        var w = new List<string>();
        Func<string,string> word = x => x == null ? null : x == "-" || AuditId.IsMatch(x) || IsJob(x) || AuditGame.IsMatch(x) || (x.StartsWith("session:",StringComparison.Ordinal) && SessionWord.IsMatch(x.Substring(8))) ? x : "<text>";
        foreach (var x in r.Words) w.Add(word(x));
        if (r.Game != null && !r.Words.Contains(r.Game)) w.Add(AuditGame.IsMatch(r.Game) ? r.Game : "<name>");
        Func<string,string,string> setting = (key,value) => {
            var s = GameMenu.Find(key);
            if (s == null) return "<key>=<text>";
            return s.Key + "=" + String.Join(",",(value ?? "").Split(',').Select(v => s.Choices != null && s.Choices.Contains(v.Trim()) ? v.Trim() : "<text>"));
        };
        if (r.Profile != null) w.Add("--profile <name>");
        foreach (var s in r.Sets) w.Add("--set " + setting(s.Key,s.Value));
        if (r.Matrix != null) w.Add("--matrix " + String.Join(";",r.Matrix.Split(';').Select(part => { int eq = part.IndexOf('='); return eq > 0 ? setting(part.Substring(0,eq).Trim(),part.Substring(eq + 1)) : "<text>"; })));
        if (r.MatrixFile != null) w.Add("--matrix-file -");
        if (r.From != null) w.Add("--from -");
        if (r.Sweep != null) w.Add("--sweep " + (GameMenu.Find(r.Sweep) != null ? r.Sweep : "<text>"));
        if (r.Values != null) w.Add("--values " + setting(r.Sweep ?? "",String.Join(",",r.Values)).Split('=').Last());
        if (r.Zones != null) w.Add("--zones " + String.Join(",",r.Zones));
        if (r.Console != null) w.Add("--console " + r.Console);
        if (r.Resume != null) w.Add("--resume " + word(r.Resume));
        if (r.Backup != null) w.Add("--backup " + (IsBackup(r.Backup) ? r.Backup : "<text>"));
        if (r.Job != null) w.Add("--job " + r.Job);
        if (r.MaxGames.HasValue) w.Add("--max-games " + r.MaxGames.Value);
        if (r.Repeat != 1) w.Add("--repeat " + r.Repeat);
        if (r.Cursor > 0) w.Add("--cursor " + r.Cursor);
        if (r.Wait > 0) w.Add("--wait " + r.Wait);
        if (r.Crop != null) w.Add("--crop " + String.Join(",",r.Crop));
        foreach (var flag in new[]{ r.DryRun ? "--dry-run" : null, r.Inline ? "--inline" : null, r.Warm ? "--warm" : null, r.PrepEssential ? "--prep-essential" : null })
            if (flag != null) w.Add(flag);
        return String.Join(" ",w.Where(x => x != null));
    }

    internal static Dictionary<string,object> CurrentJob(string home) {
        var d = Confined.ReadJson(home,Path.Combine(Sub(home,Jobs),CurrentFile),64 * 1024);
        if (d == null) return null;
        object pid;
        if (!d.TryGetValue("pid",out pid) || !(pid is int) || !Alive((int)pid)) return null;
        return d;
    }
    internal static bool Alive(int pid) {
        try {
            using (var p = Process.GetProcessById(pid))
            using (var self = Process.GetCurrentProcess())
                return !p.HasExited && String.Equals(p.ProcessName,self.ProcessName,StringComparison.OrdinalIgnoreCase);
        } catch (Exception e) { if (e is ArgumentException || e is InvalidOperationException || e is System.ComponentModel.Win32Exception) return false; throw; }
    }
    internal const int MostJobs = 30;
    internal static void BeginJob(string home,string job,Dictionary<string,object> state) {
        if (!IsJob(job) || !Confined.CanCreate) throw new IOException("cannot reserve the job");
        string identity = Confined.RootIdentity(home);
        if (identity == null) throw new IOException("outside_root");
        string folder = Sub(home,Jobs);
        using (var admission = new System.Threading.Mutex(false,@"Global\Kelvaroq-CliJobs-" + CliGate.OwnerMark(identity.ToUpperInvariant()))) {
            bool acquired;
            try { acquired = admission.WaitOne(0); } catch (System.Threading.AbandonedMutexException) { acquired = true; }
            if (!acquired) throw new IOException("job admission is busy");
            try {
                using (var parent = Confined.Make(home,folder)) {
                    var jobs = Confined.Entries(home,parent.Path,"*",true,true).Where(d => IsJob("job:" + Path.GetFileName(d)))
                        .OrderBy(d => Path.GetFileName(d),StringComparer.Ordinal).ToList();
                    if (jobs.Any(d => String.Equals(Path.GetFileName(d),JobStem(job),StringComparison.OrdinalIgnoreCase))) throw new IOException("job id already in use");
                    int count = jobs.Count;
                    foreach (string old in jobs) {
                        if (count < MostJobs) break;
                        var saved = Confined.ReadJson(home,Path.Combine(old,"state.json"),64 * 1024);
                        if (saved == null || !CliInfo.Terminal.Contains(saved.Get("state") as string)) continue;
                        Confined.DeleteTree(home,old);
                        count--;
                    }
                    if (count >= MostJobs) throw new IOException("job capacity reached");
                    using (var fresh = Confined.Reserve(home,parent.Path,JobStem(job),true)) {
                        if (AgentGate.Owner != null) state["owner"] = AgentGate.Owner;
                        Confined.WriteText(home,Path.Combine(fresh.Path,"state.json"),Files.Json.Serialize(state),false);
                    }
                }
            } finally { admission.ReleaseMutex(); }
        }
    }
    internal static void WriteCurrent(string home,Dictionary<string,object> job) {
        if (AgentGate.Owner != null) job["owner"] = AgentGate.Owner;
        Confined.WriteText(home,Path.Combine(Sub(home,Jobs),CurrentFile),Files.Json.Serialize(job));
    }
    internal static void ClearCurrent(string home,string job) {
        try {
            string file = Path.Combine(Sub(home,Jobs),CurrentFile);
            var d = Confined.ReadJson(home,file,64 * 1024);
            if (d != null && d.ContainsKey("job_id") && (string)d["job_id"] == job) Confined.Delete(home,file);
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
    }
    internal static string JobFolder(string home,string job) { return Path.Combine(Sub(home,Jobs),JobStem(job)); }
    internal static void JobEvent(string home,string job,string line) {
        try {
            Confined.AppendLine(home,Path.Combine(JobFolder(home,job),"events.jsonl"),line);
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
    }
    internal static void JobState(string home,string job,Dictionary<string,object> state) {
        if (AgentGate.Owner != null) state["owner"] = AgentGate.Owner;
        try {
            Confined.WriteText(home,Path.Combine(JobFolder(home,job),"state.json"),Files.Json.Serialize(state));
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
    }
    internal static void AskStop(string home,string job) {
        Confined.WriteText(home,Path.Combine(Agent(home),StopFile),job ?? "");
    }
    internal static bool StopAsked(string home,string job) {
        string file = Path.Combine(Agent(home),StopFile);
        try {
            string said = Confined.ReadText(home,file,4096);
            if (said == null) return false;
            said = said.Trim();
            if (said.Length > 0 && job != null && said != job) return false;
            Confined.Delete(home,file);
            return true;
        } catch (Exception e) { if (Diagnostics.Unavailable(e)) return false; throw; }
    }

    internal static Dictionary<string,object> Holder(string home) {
        var d = Confined.ReadJson(home,Path.Combine(Agent(home),HolderFile),64 * 1024);
        if (d == null) return null;
        object pid;
        if (!d.TryGetValue("pid",out pid) || !(pid is int) || !Alive((int)pid)) return null;
        return d;
    }
    internal static void SayHolder(string home,string kind,string state,string game,string page) {
        try {
            int pid; using (var self = Process.GetCurrentProcess()) pid = self.Id;
            Confined.WriteText(home,Path.Combine(Agent(home),HolderFile),Files.Json.Serialize(new Dictionary<string,object> { {"pid",pid}, {"kind",kind}, {"state",state},
                {"game",game}, {"page",page}, {"at",DateTime.UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture)} }));
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
    }
    internal static void ForgetHolder(string home) {
        try {
            var d = Confined.ReadJson(home,Path.Combine(Agent(home),HolderFile),64 * 1024);
            int pid; using (var self = Process.GetCurrentProcess()) pid = self.Id;
            if (d != null && d.ContainsKey("pid") && d["pid"] is int && (int)d["pid"] == pid) Confined.Delete(home,Path.Combine(Agent(home),HolderFile));
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
    }
}
}
