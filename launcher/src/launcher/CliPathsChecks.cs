// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;

namespace Kelvaroq {
internal static class CliPathsChecks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("cliPaths: " + what); }
    const string Token = "OUTSIDE-TOKEN", OwnerA = "0123456789abcdef0123456789abcdef", OwnerB = "fedcba9876543210fedcba9876543210";
    static Cli.Request Req(params string[] words) { string error; return Cli.Parse(words,out error); }
    static Cli.Request AgentReq(string owner,params string[] words) { return Req(words.Concat(new[]{"--json","--origin","agent","--owner",owner}).ToArray()); }
    static int Said(List<string> lines,Func<int> run) {
        lines.Clear();
        Cli.Sink = lines.Add; Cli.AsJson = true;
        try { return run(); } finally { Cli.Sink = null; Cli.AsJson = false; }
    }
    static int Gated(List<string> lines,Cli.Request r,string home) {
        return Said(lines,() => { int gate = CliGate.Pass(r,home,new string[0]); return gate != Cli.Ok ? gate : CliGate.RouteOf(r) == CliGate.Route.Info ? CliInfo.Run(r,home) : CliInfo.Change(r,home); });
    }
    internal static void Run(string root,string home) {
        AgentPolicy.AvailableProbe = () => true;
        try { Checks(root,home); }
        finally {
            AgentPolicy.AvailableProbe = null; CliShots.AllowedProbe = null; AgentPolicy.ConsentProbe = null; Confined.InputProbe = null;
            AgentGate.Owner = null; AgentGate.Job = null;
        }
    }
    static void Checks(string root,string home) {
        var lines = new List<string>();
        string outside = Path.Combine(root,"outside"); Directory.CreateDirectory(outside);
        File.WriteAllText(Path.Combine(outside,"results.json"),"{\"format\":\"kelvaroq-virage-results\",\"status\":\"complete\",\"note\":\"" + Token + "\"}");
        File.WriteAllText(Path.Combine(outside,BenchCaptures.ManifestFile),"{\"format\":\"kelvaroq-bench-shots\",\"version\":1,\"shots\":[{\"file\":\"zone1-12h-q1.jpg\",\"zone\":1,\"checkpoint\":\"" + Token + "\"}]}");
        File.WriteAllText(Path.Combine(outside,"secret.txt"),Token);
        string runs = Benchmark.Runs(home);
        string run = Path.Combine(runs,"20261209-120000"); Directory.CreateDirectory(run);
        File.WriteAllText(Path.Combine(run,"results.json"),"{\"format\":\"kelvaroq-virage-results\",\"status\":\"complete\"}");
        var prefs = new Preferences { onboarded = true, language = "en", agentOn = false };
        prefs.library.Add(new GameEntry { path = Path.Combine(outside,"title.exe"), title = "Stand-in", console = "series-x", shaders = "ready" });
        prefs.Write(home);

        string agentFolder = AgentStore.Agent(home);
        if (Directory.Exists(agentFolder)) Directory.Delete(agentFolder,true);
        var every = new[]{ new[]{"list"}, new[]{"config"}, new[]{"status"}, new[]{"status","--job","job:20261210-180000-0abc"}, new[]{"results","list"}, new[]{"results","show","run:20261209-120000"},
            new[]{"results","csv","run:20261209-120000"}, new[]{"sessions","list"}, new[]{"shots","list","run:20261209-120000"}, new[]{"shots","get","run:20261209-120000","zone1-12h-q1"},
            new[]{"profile","list"}, new[]{"profile","save","x","--set","upscaler=off"}, new[]{"profile","delete","x"}, new[]{"settings","get","1"}, new[]{"settings","validate","-"},
            new[]{"settings","apply","1","--profile","x"}, new[]{"settings","restore","1"}, new[]{"bench","1"}, new[]{"bench","1","--dry-run"}, new[]{"prepare","1"}, new[]{"warmup","1"},
            new[]{"stop","--job","job:20261210-180000-0abc"}, new[]{"launch","1"} };
        foreach (var words in every) {
            var r = AgentReq(OwnerA,words);
            Need(r != null,"parsed: " + String.Join(" ",words));
            int code = Said(lines,() => CliGate.Pass(r,home,new string[0]));
            Need(code == Cli.Refused && Cli.LastReason == "agent_disabled" && !lines.Any(l => l.Contains("Stand-in") || l.Contains("20261209")),"agents off: " + String.Join(" ",words) + " (" + code + " " + Cli.LastReason + ")");
        }
        foreach (var words in new[]{ new[]{"send","run:20261209-120000","--preview"}, new[]{"send","run:20261209-120000"} }) {
            var r = AgentReq(OwnerA,words);
            Need(r != null,"parsed: " + String.Join(" ",words));
            int code = Said(lines,() => CliGate.Pass(r,home,new string[0]));
            Need(code == Cli.Usage && Cli.LastReason == null && lines.Any(l => l.Contains(Cli.SendRemoved)) && !lines.Any(l => l.Contains("Stand-in") || l.Contains("20261209")),
                "agents off: " + String.Join(" ",words) + " (" + code + " " + Cli.LastReason + ")");
        }
        Need(!Directory.Exists(agentFolder),"agents off: nothing written (no agent folder, no audit line)");
        Need(CliGate.Pass(AgentReq(OwnerA,"schema"),home,new string[0]) == Cli.Ok,"agents off: the schema read");
        AgentPolicy.AvailableProbe = () => false;
        Need(Said(lines,() => CliGate.Pass(AgentReq(OwnerA,"results","list"),home,new string[0])) == Cli.Refused && Cli.LastReason == "agent_unavailable","not offered here: agent_unavailable");
        AgentPolicy.AvailableProbe = () => true;
        Need(Gated(lines,Req("results","list","--json"),home) == Cli.Ok,"the player's own command line reads with agents off");
        prefs.agentOn = true; prefs.Write(home);
        Need(Said(lines,() => CliGate.Pass(Req("results","list","--json","--origin","agent"),home,new string[0])) == Cli.Usage && Cli.LastReason == "bad_id","an agent's command without its session refused");
        Need(Said(lines,() => CliGate.Pass(AgentReq(OwnerA,"launch","1"),home,new string[0])) == Cli.Usage,"launch never an agent's");
        CliShots.AllowedProbe = () => false;
        Need(Said(lines,() => CliGate.Pass(Req("shots","get","run:20261209-120000","zone1-12h-q1","--json"),home,new string[0])) == Cli.Consent,"a script's capture without the permission: code 7");
        Need(Said(lines,() => CliGate.Pass(AgentReq(OwnerA,"shots","pair","run:20261209-120000","run:20261209-120000"),home,new string[0])) == Cli.Consent,"an agent's pairs without the permission: code 7");
        CliShots.AllowedProbe = () => true;
        AgentPolicy.Ask asked = null; string answer = "refused";
        AgentPolicy.ConsentProbe = ask => { asked = ask; return answer; };
        string changesOption = "KELVAROQ_CLI_PROFILE_CHANGES", savedChanges = Environment.GetEnvironmentVariable(changesOption);
        try {
            Environment.SetEnvironmentVariable(changesOption,"0");
            Need(CliGate.Pass(AgentReq(OwnerA,"profile","save","Fast","--set","upscaler=fsr"),home,new string[0]) == Cli.Refused
                && Cli.LastReason == "profile_changes_disabled" && asked == null,"KELVAROQ_CLI_PROFILE_CHANGES=0: profile changes refused before any question");
        } finally { Environment.SetEnvironmentVariable(changesOption,savedChanges); }
        var save = AgentReq(OwnerA,"profile","save","Fast","--set","upscaler=fsr");
        Need(Said(lines,() => CliGate.Pass(save,home,new string[0])) == Cli.Consent && asked != null && asked.Kind == "profile-save" && asked.Profile == "Fast" && asked.Changes.Contains("upscaler=fsr"),
            "an agent's profile save asks first, the settings shown; refused");
        Need(!Directory.Exists(CliProfiles.Folder(home)) || !Directory.EnumerateFiles(CliProfiles.Folder(home)).Any(),"refused: no profile written");
        answer = "granted";
        Need(Said(lines,() => { int gate = CliGate.Pass(save,home,new string[0]); return gate != Cli.Ok ? gate : CliInfo.Change(save,home); }) == Cli.Ok && File.Exists(Path.Combine(CliProfiles.Folder(home),"Fast.json")),"granted: saved");
        var late = AgentReq(OwnerA,"profile","save","Late","--set","upscaler=fsr");
        Need(CliGate.Pass(late,home,new string[0]) == Cli.Ok,"first save approved");
        string lateFile = Path.Combine(CliProfiles.Folder(home),"Late.json");
        string created = Presets.Export(new Presets.Preset { Name = "Late", Settings = new Dictionary<string,object> { {"upscaler","off"} } });
        File.WriteAllText(lateFile,created);
        Need(Said(lines,() => CliInfo.Change(late,home)) == Cli.Consent && File.ReadAllText(lateFile) == created,
            "approval to create does not authorize replacing a concurrent profile");
        asked = null;
        CliGate.Pass(AgentReq(OwnerA,"profile","save","Fast","--set","upscaler=dlss"),home,new string[0]);
        Need(asked != null && asked.Kind == "profile-replace","saving over a profile: the dialog says it replaces it");
        asked = null; answer = "refused";
        Need(CliGate.Pass(AgentReq(OwnerA,"profile","delete","Fast"),home,new string[0]) == Cli.Consent && asked != null && asked.Kind == "profile-delete" && File.Exists(Path.Combine(CliProfiles.Folder(home),"Fast.json")),
            "a profile deleted asks first; refused, kept");
        asked = null;
        Need(CliGate.Pass(Req("profile","delete","Fast"),home,new string[0]) == Cli.Consent && asked != null && asked.Kind == "profile-delete-cli","a script's delete asks too (a command asks)");
        asked = null;
        Need(CliGate.Pass(Req("settings","apply","1","--profile","Fast"),home,new string[0]) == Cli.Consent && asked != null && asked.Kind == "apply-cli" && asked.Profile == "Fast"
            && asked.Changes.Contains("upscaler=fsr"),"a script's apply asks first, the profile's settings shown; refused");
        answer = "granted";
        var apply = Req("settings","apply","1","--profile","Fast");
        Need(CliGate.Pass(apply,home,new string[0]) == Cli.Ok && apply.ApprovedSettings == AgentGate.Seal(CliProfiles.Find(home,"Fast")),"granted: the profile sealed");
        File.WriteAllText(Path.Combine(CliProfiles.Folder(home),"Fast.json"),Presets.Export(new Presets.Preset { Name = "Fast", Settings = new Dictionary<string,object> { {"upscaler","off"} } }));
        Need(apply.ApprovedSettings != AgentGate.Seal(CliProfiles.Find(home,"Fast")),"a profile changed after the consent no longer seals the same (CliApply refuses it)");
        AgentPolicy.ConsentProbe = null;

        string job = "job:20261210-180000-0abc";
        AgentGate.Owner = CliGate.OwnerMark(OwnerA);
        AgentStore.JobState(home,job,new Dictionary<string,object> { {"job_id",job}, {"state","running"} });
        AgentStore.JobEvent(home,job,"{\"event\":\"plan\",\"secret\":\"" + Token + "\"}");
        int pid; using (var self = Process.GetCurrentProcess()) pid = self.Id;
        AgentStore.WriteCurrent(home,new Dictionary<string,object> { {"job_id",job}, {"pid",pid}, {"state","running"} });
        AgentGate.Owner = null;
        Need(Gated(lines,AgentReq(OwnerB,"status","--job",job),home) == Cli.NoGame && !lines.Any(l => l.Contains(Token)),"another session's job: not found, nothing of it said");
        Need(Gated(lines,AgentReq(OwnerA,"status","--job",job,"--cursor","0"),home) == Cli.Ok && lines.Any(l => l.Contains(Token)),"its own session's job: its events");
        Need(Said(lines,() => CliGate.Pass(AgentReq(OwnerB,"stop","--job",job),home,new string[0])) == Cli.NoGame && Cli.LastReason == "no_job","another session cannot stop it");
        Need(Said(lines,() => CliGate.Pass(AgentReq(OwnerA,"stop"),home,new string[0])) == Cli.Usage && Cli.LastReason == "bad_id","an agent's stop names its job");
        var stop = AgentReq(OwnerA,"stop","--job",job);
        Need(Gated(lines,stop,home) == Cli.Ok && File.ReadAllText(Path.Combine(agentFolder,AgentStore.StopFile)).Trim() == job,"its own session stops it: the stop names the job");
        Need(!AgentStore.StopAsked(home,"job:20261210-190000-0bbb") && AgentStore.StopAsked(home,job),"only the job named reads it");
        Need(Gated(lines,Req("stop","--json"),home) == Cli.Ok,"the player's own stop, whoever started the job");
        AgentStore.StopAsked(home,null);
        Need(Gated(lines,AgentReq(OwnerB,"status"),home) == Cli.Ok && lines.Any(l => l.Contains("\"another\"")) && !lines.Any(l => l.Contains(job)),"status: another session's job without its id");
        Need(CliGate.Pass(stop,home,new string[0]) == Cli.Ok,"first job admitted for stop");
        string successor = "job:20261210-190000-0bbb";
        AgentGate.Owner = CliGate.OwnerMark(OwnerB);
        AgentStore.WriteCurrent(home,new Dictionary<string,object> { {"job_id",successor}, {"pid",pid}, {"state","running"} });
        Need(Said(lines,() => CliInfo.Stop(stop,home)) == Cli.Ok && !AgentStore.StopAsked(home,successor) && AgentStore.StopAsked(home,job),
            "a successor ignores a stop admitted for its predecessor");
        AgentStore.ClearCurrent(home,successor);
        AgentGate.Owner = null;

        int most = 1 << 20;
        Need(Confined.ReadText(home,Path.Combine(run,"results.json"),most) != null,"a run's results read");
        Need(Confined.ReadText(home,Path.Combine(run,"..","..","settings"),most) == null,"..\\..\\settings refused");
        Need(Confined.ReadText(home,run + "\\..\\20261209-120000\\results.json",most) == null,"a part .. that comes back inside refused");
        Need(Confined.ReadText(home,run + "\\.\\results.json",most) == null,"a part . refused");
        Need(Confined.ReadText(home,run + "\\results.json:stream",most) == null && Confined.ReadText(home,run + "\\results.json.",most) == null && Confined.ReadText(home,run + "\\results.*",most) == null,
            "a stream, a trailing dot, a wildcard refused");
        Need(Confined.ReadText(home,Path.Combine(outside,"secret.txt"),most) == null,"an absolute path outside refused");
        Need(Confined.ReadText(home,Environment.GetFolderPath(Environment.SpecialFolder.Windows) + "\\win.ini",most) == null,"a system file refused");
        Need(Confined.ReadText(home,"results.json",most) == null && Confined.ReadText(home,"benchmarks\\20261209-120000\\results.json",most) == null,"relative paths refused");
        foreach (var p in new[]{ @"\\localhost\C$\Windows\win.ini", "//localhost/C$/Windows/win.ini", @"\\?\" + Path.Combine(run,"results.json"), @"\\.\" + Path.Combine(run,"results.json"), @"\\?\UNC\localhost\C$\Windows\win.ini" })
            Need(Confined.ReadText(home,p,most) == null,"refused: " + p);
        File.WriteAllText(Path.Combine(home,"hardware-copy.json"),"{}");
        Need(Confined.ReadText(home,Path.Combine(home,"hardware-copy.json"),most) == null,"a file at the root refused");
        bool threw = false;
        try { Confined.WriteText(home,Path.Combine(outside,"written.txt"),"x"); } catch (IOException) { threw = true; }
        Need(threw && !File.Exists(Path.Combine(outside,"written.txt")),"a write outside refused");
        threw = false;
        try { Confined.WriteText(home,Path.Combine(home,"settings"),"x"); } catch (IOException) { threw = true; }
        Need(threw,"a write at the root refused");
        Confined.InputProbe = () => new MemoryStream(new byte[70 * 1024]);
        threw = false;
        try { Confined.ReadInput(Presets.MostBytes); } catch (InvalidDataException) { threw = true; }
        Need(threw,"an input over 64 KB refused");
        Confined.InputProbe = null;
        string audit = Path.Combine(agentFolder,AgentStore.AuditFile), linkTarget = Path.Combine(agentFolder,"other.txt");
        File.WriteAllText(linkTarget,"kept");
        if (File.Exists(audit)) File.Delete(audit);
        if (HardLink(audit,linkTarget)) {
            threw = false;
            try { Confined.AppendLine(home,audit,"{}"); } catch (IOException) { threw = true; }
            Need(threw && File.ReadAllText(linkTarget) == "kept","a hard link never written through");
            File.Delete(audit);
        } else Console.WriteLine("cliPaths: no hard link made here (mklink /H): that case not run");

        string outputOption = "KELVAROQ_CLI_BENCH_OUTPUT", savedOutput = Environment.GetEnvironmentVariable(outputOption);
        try {
            Environment.SetEnvironmentVariable(outputOption,"0");
            foreach (var request in new[]{Req("bench","1"),AgentReq(OwnerA,"bench","1"),Req("launch","1","--profile","Fast")})
                Need(CliGate.Pass(request,home,new string[0]) == Cli.Refused && Cli.LastReason == "output_disabled","KELVAROQ_CLI_BENCH_OUTPUT=0: output refused before admission");
            Need(CliGate.Pass(Req("bench","1","--dry-run"),home,new string[0]) == Cli.Ok,"planning with output disabled");
            Environment.SetEnvironmentVariable(outputOption,null);
            Need(CliGate.Pass(Req("bench","1"),home,new string[0]) == Cli.Ok,"output on by default: a local benchmark admitted");
        } finally { Environment.SetEnvironmentVariable(outputOption,savedOutput); }
        CheckHeldParents(home);
        CheckFinalReadPath(home);
        string reason;
        string linked = Path.Combine(runs,"20261209-130000");
        if (Junction(linked,outside)) {
            Need(Confined.ReadText(home,Path.Combine(linked,"results.json"),most) == null,"a file through a run folder that is a junction refused");
            Need(AgentStore.Resolve(home,"run:20261209-130000",out reason) == null && reason == "outside_root","a run folder that is a junction refused");
            Need(!CliResults.All(home,50).Any(row => (string)row["id"] == "run:20261209-130000"),"results list leaves it out");
            Directory.Delete(linked);
        } else Console.WriteLine("cliPaths: no junction made here (mklink /J): that case not run");
        string shots = Path.Combine(run,BenchCaptures.FolderName);
        if (Junction(shots,outside)) {
            Need(CliShots.Of(home,run) == null,"a run's captures through a junction never read");
            Need(Gated(lines,AgentReq(OwnerA,"shots","list","run:20261209-120000"),home) == Cli.Refused && Cli.LastReason == "outside_root" && !lines.Any(l => l.Contains(Token)),"shots list refused as outside");
            Need(Gated(lines,AgentReq(OwnerA,"results","show","run:20261209-120000"),home) == Cli.Refused && Cli.LastReason == "outside_root","results show refused as outside");
            Directory.Delete(shots);
        }
        string pictures = Path.Combine(root,"pictures"); Directory.CreateDirectory(pictures);
        for (int k = 0; k < 70; k++) File.WriteAllText(Path.Combine(pictures,"photo" + k + ".jpg"),"a picture");
        string run2 = Path.Combine(runs,"20261209-140000"); Directory.CreateDirectory(Path.Combine(run2,BenchCaptures.FolderName));
        File.WriteAllText(Path.Combine(run2,"results.json"),"{\"format\":\"kelvaroq-virage-results\",\"status\":\"complete\"}");
        var jpeg = new System.Windows.Media.Imaging.JpegBitmapEncoder();
        jpeg.Frames.Add(System.Windows.Media.Imaging.BitmapFrame.Create(System.Windows.Media.Imaging.BitmapSource.Create(64,36,96,96,System.Windows.Media.PixelFormats.Bgr32,null,new byte[64 * 36 * 4],64 * 4)));
        using (var f = File.Create(Path.Combine(run2,BenchCaptures.FolderName,"zone1-12h-q1.jpg"))) jpeg.Save(f);
        File.WriteAllText(Path.Combine(run2,BenchCaptures.FolderName,BenchCaptures.ManifestFile),"{\"format\":\"kelvaroq-bench-shots\",\"version\":1,\"shots\":[{\"file\":\"zone1-12h-q1.jpg\",\"zone\":1,\"checkpoint\":\"quarter\",\"hour\":12}]}");
        string view = AgentStore.Sub(home,AgentStore.View);
        if (Directory.Exists(view)) Directory.Delete(view,true);
        Need(Gated(lines,AgentReq(OwnerA,"shots","get","run:20261209-140000","zone1-12h-q1","--inline"),home) == Cli.Ok && lines.Any(l => l.Contains("\"data\":\"/9j/")) && !Directory.Exists(view),
            "a capture inline: its bytes said, nothing written");
        Need(Gated(lines,AgentReq(OwnerA,"shots","get","run:20261209-140000","zone1-12h-q1"),home) == Cli.Ok && Directory.EnumerateFiles(view,"*.jpg").Count() == 1,"a capture copied into agent\\view");
        Directory.Delete(view,true);
        if (Junction(view,pictures)) {
            int code = Gated(lines,AgentReq(OwnerA,"shots","get","run:20261209-140000","zone1-12h-q1"),home);
            Need(code == Cli.Refused && Cli.LastReason == "outside_root","agent\\view a junction: refused (" + code + " " + Cli.LastReason + ")");
            Need(Directory.GetFiles(pictures).Length == 70 && !Directory.GetFiles(pictures).Any(f => Path.GetFileName(f).StartsWith("20261209",StringComparison.Ordinal)),"nothing written or pruned through it");
            Directory.Delete(view);
        }
        string savedAgent = Path.Combine(root,"agent-kept");
        Directory.Move(agentFolder,savedAgent);
        string elsewhereAgent = Path.Combine(root,"elsewhere-agent"); Directory.CreateDirectory(elsewhereAgent);
        Need(Junction(agentFolder,elsewhereAgent),"could not stage the agent junction");
        try {
            threw = false;
            try { using (Confined.Make(home,Path.Combine(agentFolder,"jobs","x"))) { } } catch (IOException) { threw = true; }
            Need(threw && !Directory.EnumerateFileSystemEntries(elsewhereAgent).Any(),"agent a junction: refused, nothing made outside");
        } finally { Directory.Delete(agentFolder); Directory.Move(savedAgent,agentFolder); }
        CheckJobCapacity(root);
        string launch = Path.Combine(home,"cli","launch");
        Need(Junction(launch,elsewhereAgent),"could not stage the profile-launch junction");
        try {
            threw = false;
            try { using (Confined.Reserve(home,launch,"profile")) { } } catch (IOException) { threw = true; }
            Need(threw && !Directory.EnumerateFileSystemEntries(elsewhereAgent).Any(),"profile launch refuses a redirected destination");
        } finally { Directory.Delete(launch); }
        string savedRuns = Path.Combine(root,"benchmarks-kept"), elsewhereRuns = Path.Combine(root,"elsewhere-runs");
        Directory.CreateDirectory(elsewhereRuns);
        Directory.Move(runs,savedRuns);
        Need(Junction(runs,elsewhereRuns),"could not stage the benchmark junction");
        try {
            threw = false;
            try { using (Confined.Reserve(home,runs,"20261210-200000")) { } } catch (IOException) { threw = true; }
            Need(threw && !Directory.EnumerateFileSystemEntries(elsewhereRuns).Any(),"benchmarks a junction: no run reserved there");
        } finally { Directory.Delete(runs); Directory.Move(savedRuns,runs); }
        string titleHome = CliInfo.TitleHome(home,prefs.library[0]), elsewhere = Path.Combine(root,"elsewhere-title");
        Directory.CreateDirectory(elsewhere);
        GraphicsSettings.Defaults().Save(elsewhere,"launcher");
        Directory.CreateDirectory(Path.GetDirectoryName(titleHome));
        if (Junction(titleHome,elsewhere)) {
            int code = Said(lines,() => CliSend.DryRun(AgentReq(OwnerA,"bench","1","--dry-run"),home,new string[0]));
            Need(code == Cli.Refused && Cli.LastReason == "outside_root","a plan from a game's folder that is a junction refused (" + code + " " + Cli.LastReason + ")");
            Need(Gated(lines,AgentReq(OwnerA,"settings","get","1"),home) == Cli.Refused && Cli.LastReason == "outside_root","settings get through a junction refused");
            Directory.Delete(titleHome);
        }

        string error;
        foreach (var words in new[]{ new[]{"profile","save","x","--from",Path.Combine(outside,"p.json")}, new[]{"bench","1","--matrix-file",Path.Combine(outside,"m.json")},
                new[]{"settings","validate",Path.Combine(outside,"v.json")}, new[]{"bench","1","--profile","C:\\x.json"}, new[]{"launch","1","--profile","..\\x"}, new[]{"settings","validate","\\\\localhost\\C$\\x.json"} })
            Need(Cli.Parse(words,out error) == null,"refused as typed: " + String.Join(" ",words));
        Confined.InputProbe = () => new MemoryStream(Encoding.UTF8.GetBytes("{\"upscaler\":\"off\"}"));
        Need(Gated(lines,Req("settings","validate","-","--json"),home) == Cli.Ok,"settings on the standard input validated");
        Confined.InputProbe = null;

        string audited = AgentStore.ArgsOf(Req("bench","1","--matrix","taa=0,2;upscaler=sk-SECRET-1","--set","motion_blur=hunter2","--profile","483920","--json"));
        Need(!audited.Contains("SECRET") && !audited.Contains("hunter2") && !audited.Contains("483920") && audited.Contains("taa=0,2") && audited.Contains("--profile <name>"),"the audit's words: " + audited);

        string sweep = Path.Combine(runs,"20261209-150000-sweep");
        foreach (var step in new[]{"step-1","step-2","step-x"}) {
            Directory.CreateDirectory(Path.Combine(sweep,step));
            File.WriteAllText(Path.Combine(sweep,step,"results.json"),"{\"format\":\"kelvaroq-virage-results\",\"status\":\"complete\",\"started_utc\":\"2026-12-09T15:00:00Z\"}");
        }
        File.WriteAllText(Path.Combine(sweep,CliBench.SweepFile),"{\"format\":\"kelvaroq-cli-sweep\",\"version\":1,\"result\":{\"status\":\"done\"}}");
        Need(CliResults.All(home,1).Count == 1 && CliResults.All(home,50).Count(row => (row["id"] as string ?? "").StartsWith("sweep:20261209-150000-sweep/",StringComparison.Ordinal)) == 2,
            "results list: --limit 1 one row; step-x left out");

        Console.WriteLine("cliPaths: CliGate (AI agents off refuse every agent command, nothing written; the captures' permission for a script and an agent; every profile change, apply and restore asked first, sealed to what was shown), a job seen and stopped by its own session only, Confined (.., ., streams, wildcards, absolute and relative paths, shares and device paths, the root's files, writes outside, input over 64 KB, hard links, junctions on a run, its captures, agent\\view, agent and benchmarks, a game's settings folder), no file named on the command line, the audit from the parsed request, results list's limit");
    }
    static void CheckJobCapacity(string root) {
        string home = Path.Combine(root,"job-capacity");
        Directory.CreateDirectory(home);
        Func<int,string> id = i => "job:20261210-200000-" + i.ToString("x4");
        Action<int> begin = i => AgentStore.BeginJob(home,id(i),new Dictionary<string,object> { {"state","asking"} });
        for (int i = 0; i < AgentStore.MostJobs - 1; i++) begin(i);
        int admitted = 0;
        System.Threading.Tasks.Parallel.For(0,2,i => {
            try { begin(AgentStore.MostJobs + i); System.Threading.Interlocked.Increment(ref admitted); }
            catch (IOException) { }
        });
        string jobs = AgentStore.Sub(home,AgentStore.Jobs);
        Need(admitted == 1 && Directory.GetDirectories(jobs).Length == AgentStore.MostJobs,"one remaining job slot admits one request");
        AgentStore.JobState(home,id(0),new Dictionary<string,object> { {"state","refused"} });
        bool collision = false;
        try { begin(0); } catch (IOException) { collision = true; }
        Need(collision && Confined.ReadJson(home,Path.Combine(AgentStore.JobFolder(home,id(0)),"state.json"),4096).Get("state") as string == "refused",
            "a repeated job id preserves the previous state");
        begin(AgentStore.MostJobs + 2);
        Need(!Directory.Exists(AgentStore.JobFolder(home,id(0))) && Directory.GetDirectories(jobs).Length == AgentStore.MostJobs,"a terminal job frees a slot");
    }

    static void CheckHeldParents(string home) {
        string parent = Path.Combine(home,"cli","held-check"), moved = parent + "-moved";
        string option = "KELVAROQ_CLI_CREATE_DIRS", saved = Environment.GetEnvironmentVariable(option);
        try {
            Environment.SetEnvironmentVariable(option,"0");
            bool refused = false;
            try { using (Confined.Make(home,parent)) { } } catch (IOException) { refused = true; }
            Need(refused && !Directory.Exists(parent),"KELVAROQ_CLI_CREATE_DIRS=0: creation disabled leaves no directory");
            Environment.SetEnvironmentVariable(option,null);
            using (var child = Confined.Make(home,Path.Combine(parent,"child"))) {
                bool blocked = false;
                try { Directory.Move(parent,moved); } catch (IOException) { blocked = true; } catch (UnauthorizedAccessException) { blocked = true; }
                Need(blocked && Directory.Exists(child.Path),"parent remains pinned while the child is in use");
            }
            Directory.Move(parent,moved);
            using (var first = Confined.Reserve(home,moved,"run"))
            using (var next = Confined.Reserve(home,moved,"run"))
                Need(first.Path != next.Path,"each reservation owns a fresh directory");
        } finally { Environment.SetEnvironmentVariable(option,saved); }
    }

    static void CheckFinalReadPath(string home) {
        string parent = Path.Combine(home,"cli","read-check");
        string requested = Path.Combine(parent,"requested"), alternate = Path.Combine(parent,"alternate");
        string staged = Path.Combine(parent,"staged"), parked = Path.Combine(parent,"parked");
        Directory.CreateDirectory(requested);
        Directory.CreateDirectory(alternate);
        string path = Path.Combine(requested,"empty");
        File.WriteAllBytes(path,new byte[0]);
        File.WriteAllBytes(Path.Combine(alternate,"empty"),new byte[0]);
        string reason;
        using (var ordinary = Confined.OpenRead(home,path,out reason))
            Need(ordinary != null && reason == null,"ordinary file opens before the directory changes");

        Need(Junction(staged,alternate),"could not stage the temporary junction");
        try {
            bool switched = false;
            using (var result = Confined.OpenRead(home,path,out reason,delegate {
                Directory.Move(requested,parked);
                Directory.Move(staged,requested);
                switched = true;
            })) {
                Need(switched,"directory changed between the probe and the open");
                Need(result == null && reason == "outside_root","opened handle must match the checked path");
            }
        } finally {
            foreach (string link in new[]{staged,requested})
                if (Directory.Exists(link) && (File.GetAttributes(link) & FileAttributes.ReparsePoint) != 0)
                    Directory.Delete(link);
        }
    }

    static bool Junction(string link,string target) { return Mklink("/J",link,target) && Directory.Exists(link) && (File.GetAttributes(link) & FileAttributes.ReparsePoint) != 0; }
    static bool HardLink(string link,string target) { return Mklink("/H",link,target) && File.Exists(link); }
    static bool Mklink(string kind,string link,string target) {
        try {
            var p = Process.Start(new ProcessStartInfo("cmd.exe","/c mklink " + kind + " \"" + link + "\" \"" + target + "\"") { CreateNoWindow = true, UseShellExecute = false, RedirectStandardOutput = true });
            p.StandardOutput.ReadToEnd(); p.WaitForExit(10000);
            return true;
        } catch (Exception e) { if (e is System.ComponentModel.Win32Exception || e is IOException || e is InvalidOperationException) return false; throw; }
    }
}
}
