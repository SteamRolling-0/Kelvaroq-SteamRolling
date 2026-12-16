// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class CliPlanner {
    internal static Dictionary<string,string> Values(GraphicsSettings g) {
        var d = new Dictionary<string,string>();
        foreach (var s in GameMenu.Settings) {
            try { d[s.Key] = GameMenu.Chosen(g,s); } catch (Exception e) { if (!(e is ArgumentException || e is InvalidOperationException)) throw; d[s.Key] = null; }
        }
        return d;
    }
    internal static GraphicsSettings Base(string home,string titleHome,Presets.Preset p) {
        using (var temp = new Confined.Scratch(home)) {
            string file = Confined.Snapshot(home,GraphicsSettings.PathIn(titleHome),temp.Path) ?? GraphicsSettings.PathIn(temp.Path);
            if (p == null) { var g = GraphicsSettings.LoadFile(file); return g.Exists ? g : GraphicsSettings.Defaults(); }
            return GraphicsSettings.LoadFile(Presets.WriteCopy(file,Path.Combine(temp.Path,"profile"),p,DateTime.UtcNow));
        }
    }
    internal static Func<string,string,string> StaticLock(Hardware hw,string console) {
        var gpu = hw != null ? hw.Preferred : null;
        bool nvidia = gpu == null || gpu.vendor == 0x10de;
        bool dlss = nvidia && Engine.HasDlss(Engine.Folder), fsr = Engine.HasFsr(Engine.Folder), xess = Engine.HasXess(Engine.Folder);
        Func<string,string> generator = v => v == "dlss" && !dlss ? "DLSS is not offered on this PC or package" : v == "fsr" && !fsr ? "FSR is not in this package"
            : v == "xess" && !xess ? "XeSS is not in this package" : null;
        return (key,value) => {
            switch (key) {
                case "upscaler": case "frame_generator": return generator(value);
                case "resolution": { string other = OutputShapes.Untested(console,value); return other != null ? "not tested yet on " + other : null; }
                case "reflex": return nvidia || value == "off" ? null : LowLatency.Refusal(gpu.vendor,value);
                default: return null;
            }
        };
    }
    internal static string MatrixText(Cli.Request r,string home,out string error,out string reason) {
        error = null; reason = null;
        if (r.MatrixFile == null) return r.Matrix;
        try { return Cli.Input(r); }
        catch (InvalidDataException) { error = "the matrix is larger than 64 KB"; reason = "too_large"; return null; }
        catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; error = "cannot read the standard input: " + e.Message; return null; }
    }
    internal static CliMatrix.Spec Spec(Cli.Request r,string home,out string error,out string reason) {
        string text = MatrixText(r,home,out error,out reason);
        if (error != null) return null;
        if (text == null && r.Sweep != null) {
            var s = GameMenu.Find(r.Sweep);
            text = s.Key + "=" + String.Join(",",(r.Values ?? s.Choices).Where(v => v != "default"));
        }
        if (text == null && r.Sets.Count == 0) return new CliMatrix.Spec();
        return CliMatrix.Parse(text,r.Sets,out error,out reason);
    }
    internal static CliMatrix.Plan Plan(Cli.Request r,CliMatrix.Spec spec,Dictionary<string,string> reference,Func<string,string,string> lockOf,bool throwaway,
            AgentPolicy.Settings bounds,out int code,out string reason,out string error) {
        code = Cli.Ok; reason = null; error = null;
        var plan = CliMatrix.Make(spec,reference,r.Strategy,r.Order,r.Seed,r.Repeat,throwaway,lockOf);
        if (plan.Skipped.Any(s => s.Key.Count == 0)) { code = Cli.Refused; reason = "value_not_offered"; error = plan.Skipped.First(s => s.Key.Count == 0).Value; return plan; }
        if (spec.Factors.Count > 0 && plan.Combos.Count == 0) {
            code = Cli.Refused; reason = "value_not_offered";
            error = "nothing to measure here: " + String.Join("; ",plan.Skipped.Select(s => String.Join(",",s.Key.Select(x => x.Key + "=" + x.Value)) + ": " + s.Value));
            return plan;
        }
        int games = Math.Min(r.MaxGames ?? bounds.Games,bounds.Games);
        string over = AgentPolicy.OverBounds(new AgentPolicy.Settings { Games = games, Minutes = bounds.Minutes },plan.Games.Count,plan.Seconds);
        if (over != null) { code = Cli.Refused; reason = "budget_exceeded"; error = "the plan is " + over + ": fewer values, --strategy oat, or a lower --repeat"; }
        return plan;
    }
    internal static List<string> Changes(CliMatrix.Spec spec) {
        var list = spec.Fixed.Select(f => f.Key + "=" + f.Value).ToList();
        list.AddRange(spec.Factors.Select(f => f.Key + "=" + String.Join(", ",f.Value)));
        return list;
    }
    internal static List<string> Shown(Dictionary<string,object> settings) {
        var list = new List<string>();
        foreach (var pair in settings ?? new Dictionary<string,object>()) {
            var inner = pair.Value as Dictionary<string,object>;
            if (inner != null) foreach (var x in inner) list.Add(pair.Key + "." + x.Key + "=" + AgentStore.Bounded(Convert.ToString(x.Value,CultureInfo.InvariantCulture)));
            else list.Add(pair.Key + "=" + AgentStore.Bounded(Convert.ToString(pair.Value,CultureInfo.InvariantCulture)));
        }
        return list;
    }
}

internal static class AgentGate {
    internal static string Job;
    internal static DateTime Started;
    internal static AgentPolicy.Settings Bounds;
    internal static int Allowed;
    static System.Diagnostics.Stopwatch watch;
    internal static TimeSpan Elapsed { get { return watch != null ? watch.Elapsed : TimeSpan.Zero; } }
    internal static string WindowPage;
    internal static CliMatrix.Plan Planned;
    internal static string Owner;
    internal static string Seal(Presets.Preset p) { return Hash(p.Name + "\n" + Files.Json.Serialize(p.Settings)); }
    internal static string Seal(string backup,string text) { return Hash(backup + "\n" + text); }
    static string Hash(string text) {
        using (var sha = System.Security.Cryptography.SHA256.Create())
            return BitConverter.ToString(sha.ComputeHash(new System.Text.UTF8Encoding(false).GetBytes(text))).Replace("-","").ToLowerInvariant();
    }
    internal static List<string> ApplyChanges(Cli.Request r,string home,GameEntry g,out string profile,out string seal,out int code) {
        code = Cli.Ok; profile = null; seal = null; r.ApprovedSettings = null;
        if (r.Sub == "apply") {
            var p = CliProfiles.Find(home,r.Profile);
            if (p == null) { code = Cli.Fail(Cli.Usage,"not_found","no such profile: " + r.Profile + " (see \"profile list\")"); return null; }
            profile = p.Name;
            seal = Seal(p);
            return CliPlanner.Shown(p.Settings);
        }
        string backups = Path.Combine(AgentStore.Sub(home,AgentStore.Backups),Shell.TitleKey(g));
        var all = Confined.Entries(home,backups,"*.json",false).Select(Path.GetFileNameWithoutExtension).Where(AgentStore.IsBackup).OrderByDescending(x => x,StringComparer.Ordinal).ToList();
        string pick = r.Backup ?? all.FirstOrDefault();
        if (pick == null || !AgentStore.IsBackup(pick) || !all.Contains(pick)) { code = Cli.Fail(pick != null && !AgentStore.IsBackup(pick) ? Cli.Usage : Cli.NoGame,"not_found","no such backup: " + (pick ?? "none")); return null; }
        string text;
        try { text = Confined.ReadText(home,Path.Combine(backups,pick + ".json"),Confined.MostSettings); }
        catch (InvalidDataException) { text = null; }
        if (text == null) { code = Cli.Fail(Cli.Refused,null,"the backup " + pick + " cannot be read back"); return null; }
        r.Backup = pick;
        seal = Seal(pick,text);
        return new List<string>{ "restore " + pick };
    }
    internal static int Before(Cli.Request r,string home,string[] args) {
        Started = DateTime.UtcNow;
        Allowed = 0; watch = null;
        Job = r.Job;
        var prefs = Preferences.LoadForReport(home);
        Bounds = AgentPolicy.Of(prefs);
        var refusal = AgentPolicy.Refusal(Bounds,Environment.GetEnvironmentVariables());
        if (refusal != null) return Audit(r,home,args,null,Cli.Fail(refusal.Item1,refusal.Item2,refusal.Item3));
        if (AgentStore.CurrentJob(home) != null) return Audit(r,home,args,null,Cli.Fail(Cli.Busy,"engine_running","another agent's job is under way: one at a time"));
        if (Product.EnginePids().Any()) return Audit(r,home,args,null,Cli.Fail(Cli.Busy,"engine_running","an engine runs: never two on the card"));
        var holder = AgentStore.Holder(home);
        string state = holder != null ? holder.Get("state") as string : null;
        if (holder != null && (string)holder.Get("kind") == "window" && (state == "playing" || state == "benchmark"))
            return Audit(r,home,args,null,Cli.Fail(Cli.Busy,"window_busy","the launcher's window is busy with a game: it does not step aside"));
        if (holder != null && state == "preparing")
            return Audit(r,home,args,null,Cli.Fail(Cli.Busy,"prep_running","a preparation is under way: wait for it with \"status <game> --wait-prep\""));
        if (holder != null && (string)holder.Get("kind") == "cli") return Audit(r,home,args,null,Cli.Fail(Cli.Busy,"engine_running","another command holds the launcher"));
        var g = CliInfo.Game(prefs,r.Game);
        if (g == null && r.Resume == null) return Audit(r,home,args,null,Cli.Fail(Cli.NoGame,"not_found","no such game in the library: " + r.Game + " (see \"list\")"));
        string seal = null;
        var ask = new AgentPolicy.Ask { Language = prefs.language == "system" ? null : prefs.language, WindowCloses = holder != null };
        if (r.Command == "bench") {
            if (r.Resume != null) { var resumed = Resumed(r,home,prefs); if (resumed == null) return Audit(r,home,args,null,Cli.Fail(Cli.NoGame,"not_found","no matrix to resume: " + r.Resume)); g = resumed; }
            if (Shell.PrepIncomplete(g,null,r.PrepEssential || Shell.AllowEssential))
                return Audit(r,home,args,null,Cli.Fail(Cli.Refused,"prep_incomplete","the game's preparation is not complete: prepare it first (warmup, or status --wait-prep), or --prep-essential to measure it on its Essential"));
            int code; string reason, error;
            var plan = Preplan(r,home,prefs,g,true,out code,out reason,out error);
            if (code != Cli.Ok) return Audit(r,home,args,null,Cli.Fail(code,reason,error));
            Planned = plan;
            ask.Kind = "bench"; ask.Games = plan.Games.Count; ask.Minutes = (plan.Seconds + 59) / 60;
            ask.Allowed = AgentPolicy.AllowedGames(Math.Min(r.MaxGames ?? Bounds.Games,Bounds.Games),ask.Games);
            string e2, r2;
            ask.Changes = r.Resume != null ? new List<string>{ "resume " + r.Resume } : CliPlanner.Changes(CliPlanner.Spec(r,home,out e2,out r2) ?? new CliMatrix.Spec());
        } else if (r.Command == "prepare" || r.Command == "warmup") {
            ask.Kind = "prep"; ask.Changes = new List<string>{ r.Command == "warmup" ? "complete" : r.Level };
        } else {
            int code; string profile;
            ask.Kind = "apply"; ask.WindowCloses = holder != null;
            ask.Changes = ApplyChanges(r,home,g,out profile,out seal,out code);
            if (ask.Changes == null) return Audit(r,home,args,null,code);
            ask.Profile = profile;
        }
        ask.Game = g.Title;
        if (Job == null) Job = AgentStore.NewJob(DateTime.UtcNow);
        try {
            AgentStore.BeginJob(home,Job,new Dictionary<string,object> { {"job_id",Job}, {"state","asking"}, {"command",r.Command}, {"game",r.Game},
                {"code",null}, {"reason",null}, {"started_utc",Started.ToString("o",CultureInfo.InvariantCulture)} });
        } catch (Exception e) {
            if (!Diagnostics.Unavailable(e)) throw;
            return Audit(r,home,args,null,Cli.Fail(Cli.Refused,"job_store_unavailable","cannot reserve the job"));
        }
        string answer = AgentPolicy.Consent(ask);
        if (answer != "granted") return Audit(r,home,args,answer,Cli.Fail(Cli.Consent,answer == "timeout" ? "consent_timeout" : "consent_refused",
            answer == "timeout" ? "the player did not answer within " + AgentPolicy.ConsentSeconds + " s: refused" : "the player refused"));
        r.ApprovedSettings = seal;
        Allowed = ask.Allowed; watch = System.Diagnostics.Stopwatch.StartNew();
        Cli.Say("job",new Dictionary<string,object> { {"job_id",Job}, {"origin","agent"} },"job " + Job);
        AgentStore.Audit(home,"agent",r.Command + (r.Sub != null ? " " + r.Sub : ""),AgentStore.ArgsOf(r),"granted",Cli.Ok,(DateTime.UtcNow - Started).TotalSeconds,Job);
        if (holder != null && (string)holder.Get("kind") == "window") WindowPage = holder.Get("page") as string ?? "library";
        return Cli.Ok;
    }
    internal static int AskPlayer(Cli.Request r,string home) {
        var prefs = Preferences.LoadForReport(home);
        var g = CliInfo.Game(prefs,r.Game);
        if (g == null) return Cli.Fail(Cli.NoGame,"not_found","no such game in the library: " + r.Game + " (see \"list\")");
        var holder = AgentStore.Holder(home);
        int code; string profile, seal;
        var changes = ApplyChanges(r,home,g,out profile,out seal,out code);
        if (changes == null) return code;
        var ask = new AgentPolicy.Ask { Kind = "apply-cli", Language = prefs.language == "system" ? null : prefs.language, WindowCloses = holder != null, Game = g.Title,
            Changes = changes, Profile = profile };
        string answer = AgentPolicy.Consent(ask);
        if (answer == "granted") { r.ApprovedSettings = seal; return Cli.Ok; }
        return Cli.Fail(Cli.Consent,answer == "timeout" ? "consent_timeout" : "consent_refused",
            answer == "timeout" ? "the player did not answer within " + AgentPolicy.ConsentSeconds + " s: refused" : "the player refused");
    }
    static int Audit(Cli.Request r,string home,string[] args,string consent,int code) {
        AgentStore.Audit(home,"agent",r.Command + (r.Sub != null ? " " + r.Sub : ""),AgentStore.ArgsOf(r),consent,code,(DateTime.UtcNow - Started).TotalSeconds,Job);
        if (Job != null && consent != null) AgentStore.JobState(home,Job,new Dictionary<string,object> { {"job_id",Job}, {"state","refused"}, {"command",r.Command}, {"game",r.Game}, {"code",code},
            {"reason",LastReason}, {"started_utc",Started.ToString("o",CultureInfo.InvariantCulture)}, {"ended_utc",DateTime.UtcNow.ToString("o",CultureInfo.InvariantCulture)} });
        return code;
    }
    internal static string LastReason { get { return Cli.LastReason; } }
    internal static GameEntry Resumed(Cli.Request r,string home,Preferences prefs) {
        string reason;
        var run = AgentStore.Resolve(home,r.Resume,out reason);
        if (run == null || run.Kind != "sweep") return null;
        var doc = Confined.ReadJson(home,Path.Combine(run.Folder,CliResults.MatrixFile),AgentStore.MostResults);
        string title = doc.Get("game") as string;
        var g = title != null ? prefs.library.FirstOrDefault(x => x.Title == title) : null;
        if (g != null) r.Game = title;
        return g;
    }
    internal static CliMatrix.Plan Preplan(Cli.Request r,string home,Preferences prefs,GameEntry g,bool agent,out int code,out string reason,out string error) {
        code = Cli.Ok; reason = null; error = null;
        if (r.Resume != null) {
            var run = AgentStore.Resolve(home,r.Resume,out reason);
            var doc = run != null ? Confined.ReadJson(home,Path.Combine(run.Folder,CliResults.MatrixFile),AgentStore.MostResults) : null;
            var plan = doc != null ? CliMatrix.FromJson(doc) : null;
            if (plan == null) { code = Cli.NoGame; reason = "not_found"; error = "no matrix to resume: " + r.Resume; return null; }
            var done = Done(doc);
            plan.Games = plan.Games.Where(x => !done.Contains(x.Index)).ToList();
            var b = agent ? Bounds : new AgentPolicy.Settings();
            string over = AgentPolicy.OverBounds(new AgentPolicy.Settings { Games = Math.Min(r.MaxGames ?? b.Games,b.Games), Minutes = b.Minutes },plan.Games.Count,plan.Seconds);
            if (over != null) { code = Cli.Refused; reason = "budget_exceeded"; error = "the games left are " + over; }
            return plan;
        }
        Presets.Preset p = null;
        if (r.Profile != null) {
            p = CliProfiles.Find(home,r.Profile);
            if (p == null) { code = Cli.Usage; reason = "not_found"; error = "no such profile: " + r.Profile; return null; }
        }
        var spec = CliPlanner.Spec(r,home,out error,out reason);
        if (spec == null) { code = reason == "forbidden_variable" || reason == "outside_root" || reason == "too_large" ? Cli.Refused : Cli.Usage; return null; }
        Dictionary<string,string> reference;
        try { reference = CliPlanner.Values(CliPlanner.Base(home,CliInfo.TitleHome(home,g),p)); }
        catch (IOException e) {
            code = Cli.Refused; reason = e.Message.StartsWith("too_large",StringComparison.Ordinal) ? "too_large" : "outside_root";
            error = "the game's settings are not a plain file of the Kelvaroq folder"; return null;
        }
        string console = r.Console ?? g.console ?? prefs.console ?? "series-x";
        bool throwaway = agent || r.Throwaway == "on" || (r.Throwaway == "auto" && g.gamesSincePrep == 0);
        return CliPlanner.Plan(r,spec,reference,CliPlanner.StaticLock(Hardware.Cached(home),console),throwaway,agent ? Bounds : new AgentPolicy.Settings { Games = AgentPolicy.MostGames, Minutes = AgentPolicy.MostMinutes },
            out code,out reason,out error);
    }
    internal static HashSet<int> Done(Dictionary<string,object> doc) {
        var done = new HashSet<int>();
        var list = doc.Get("measures") as System.Collections.ArrayList;
        if (list != null) foreach (Dictionary<string,object> m in list.Cast<object>().OfType<Dictionary<string,object>>())
            if (m.Get("index") is int && m.Get("status") as string == "complete") done.Add((int)m["index"]);
        return done;
    }
    internal static FileStream Yield(string home,Func<FileStream> lockOf,out int code) {
        code = Cli.Ok;
        string answer = AgentStore.Sub(home,AgentStore.RunAnswer), request = AgentStore.Sub(home,AgentStore.RunRequest);
        try { Confined.Delete(home,answer); Confined.WriteText(home,request,Job ?? ""); }
        catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        FileStream session = null;
        for (int i = 0; i < AgentPolicy.YieldSeconds * 2 && session == null; i++) {
            System.Threading.Thread.Sleep(500);
            session = lockOf();
            string said = null;
            try { said = (Confined.ReadText(home,answer,256) ?? "").Trim(); } catch (Exception e) { if (!(e is InvalidDataException || Diagnostics.Unavailable(e))) throw; }
            if (session == null && (said == "window_busy" || said == "prep_running")) {
                code = Cli.Fail(Cli.Busy,said,said == "window_busy" ? "the launcher's window is busy with a game: it does not step aside" : "a preparation is under way: wait for it with \"status <game> --wait-prep\"");
                break;
            }
        }
        try { Confined.Delete(home,request); Confined.Delete(home,answer); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        if (session == null && code == Cli.Ok) code = Cli.Fail(Cli.Busy,"window_busy","the launcher's window did not step aside within " + AgentPolicy.YieldSeconds + " s");
        return session;
    }
}
}
