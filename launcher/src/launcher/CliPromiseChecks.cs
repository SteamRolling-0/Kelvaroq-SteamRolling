// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;

namespace Kelvaroq {
internal static class CliPromiseChecks {
    const string Token = "OUTSIDE-TOKEN", Owner = "0123456789abcdef0123456789abcdef";
    static string suite;
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException(suite + ": " + what); }
    static Cli.Request Req(params string[] words) { string error; var r = Cli.Parse(words,out error); Need(r != null,"parsed: " + String.Join(" ",words) + " (" + error + ")"); return r; }
    static Cli.Request AgentReq(params string[] words) { return Req(words.Concat(new[]{"--json","--origin","agent","--owner",Owner}).ToArray()); }
    static int Quiet(Func<int> run) {
        Cli.Sink = delegate {}; Cli.AsJson = true;
        try { return run(); } finally { Cli.Sink = null; Cli.AsJson = false; }
    }
    static int Run(Cli.Request r,string home) {
        return Quiet(() => {
            int gate = CliGate.Pass(r,home,new string[0]);
            if (gate != Cli.Ok) return gate;
            var route = CliGate.RouteOf(r);
            return route == CliGate.Route.Info ? CliInfo.Run(r,home) : CliInfo.Change(r,home);
        });
    }
    internal static void Run(string name,string root,string home) {
        suite = name;
        AgentPolicy.AvailableProbe = () => true;
        try {
            switch (name) {
                case "cliConsent": Consent(root,home); break;
                case "cliConfine": Confine(root,home); break;
            }
        } finally {
            AgentPolicy.AvailableProbe = null; AgentPolicy.ConsentProbe = null; Confined.InputProbe = null;
            AgentGate.Owner = null; AgentGate.Job = null;
        }
    }

    static void Consent(string root,string home) {
        var prefs = new Preferences { onboarded = true, language = "en", agentOn = true };
        prefs.library.Add(new GameEntry { path = Path.Combine(root,"title.exe"), title = "Stand-in", console = "series-x", shaders = "ready" });
        prefs.Write(home);
        string profiles = CliProfiles.Folder(home);
        Func<string,string> fileOf = n => Path.Combine(profiles,n + ".json");
        Action<string,string> profile = (n,upscaler) => {
            Directory.CreateDirectory(profiles);
            File.WriteAllText(fileOf(n),Presets.Export(new Presets.Preset { Name = n, Settings = new Dictionary<string,object> { {"upscaler",upscaler} } }));
        };

        var table = new[] {
            Tuple.Create(new[]{"list"},CliGate.Access.Read,CliGate.Route.Info), Tuple.Create(new[]{"config"},CliGate.Access.Read,CliGate.Route.Info),
            Tuple.Create(new[]{"status"},CliGate.Access.Read,CliGate.Route.Info), Tuple.Create(new[]{"schema"},CliGate.Access.Public,CliGate.Route.Info),
            Tuple.Create(new[]{"settings"},CliGate.Access.Public,CliGate.Route.Info), Tuple.Create(new[]{"settings","get","1"},CliGate.Access.Read,CliGate.Route.Info),
            Tuple.Create(new[]{"settings","validate","-"},CliGate.Access.Read,CliGate.Route.Info),
            Tuple.Create(new[]{"settings","apply","1","--profile","Fast"},CliGate.Access.Change,CliGate.Route.Window),
            Tuple.Create(new[]{"settings","restore","1"},CliGate.Access.Change,CliGate.Route.Window),
            Tuple.Create(new[]{"profile","list"},CliGate.Access.Read,CliGate.Route.Info), Tuple.Create(new[]{"profile","show","Fast"},CliGate.Access.Read,CliGate.Route.Info),
            Tuple.Create(new[]{"profile","save","Fast","--set","upscaler=fsr"},CliGate.Access.Change,CliGate.Route.Profile),
            Tuple.Create(new[]{"profile","delete","Fast"},CliGate.Access.Change,CliGate.Route.Profile),
            Tuple.Create(new[]{"results","list"},CliGate.Access.Read,CliGate.Route.Info), Tuple.Create(new[]{"sessions","list"},CliGate.Access.Read,CliGate.Route.Info),
            Tuple.Create(new[]{"shots","list","run:20261209-120000"},CliGate.Access.Read,CliGate.Route.Info),
            Tuple.Create(new[]{"shots","get","run:20261209-120000","zone1-12h-q1"},CliGate.Access.Captures,CliGate.Route.Info),
            Tuple.Create(new[]{"stop"},CliGate.Access.Stop,CliGate.Route.Stop),
            Tuple.Create(new[]{"bench","1","--dry-run"},CliGate.Access.Read,CliGate.Route.Plan), Tuple.Create(new[]{"bench","1"},CliGate.Access.Job,CliGate.Route.Window),
            Tuple.Create(new[]{"prepare","1"},CliGate.Access.Job,CliGate.Route.Window), Tuple.Create(new[]{"warmup","1"},CliGate.Access.Job,CliGate.Route.Window),
            Tuple.Create(new[]{"launch","1"},CliGate.Access.Job,CliGate.Route.Window) };
        foreach (var row in table) {
            var r = Req(row.Item1);
            Need(CliGate.Of(r) == row.Item2 && CliGate.RouteOf(r) == row.Item3,String.Join(" ",row.Item1) + ": " + CliGate.Of(r) + "/" + CliGate.RouteOf(r) + ", not " + row.Item2 + "/" + row.Item3);
            bool change = row.Item2 == CliGate.Access.Change || row.Item2 == CliGate.Access.Job || row.Item2 == CliGate.Access.Stop;
            Need(!change || !Cli.ReadOnly(r),String.Join(" ",row.Item1) + " is never a read");
        }

        Need(Quiet(() => CliInfo.Run(Req("profile","save","Fast","--set","upscaler=fsr","--json"),home)) == Cli.Usage && !File.Exists(fileOf("Fast")),"a save sent to the reads refused");
        Need(Quiet(() => CliInfo.Run(Req("stop","--json"),home)) == Cli.Usage && !File.Exists(Path.Combine(AgentStore.Agent(home),AgentStore.StopFile)),"a stop sent to the reads refused");

        AgentPolicy.Ask asked = null; string answer = "refused";
        AgentPolicy.ConsentProbe = ask => { asked = ask; return answer; };
        foreach (var save in new[]{ Req("profile","save","Fast","--set","upscaler=fsr","--json"), AgentReq("profile","save","Fast","--set","upscaler=fsr") })
            Need(Quiet(() => CliInfo.Change(save,home)) == Cli.Consent && !File.Exists(fileOf("Fast")),"a save never asked: refused, nothing written (" + save.Origin + ")");
        profile("Kept","fsr");
        foreach (var delete in new[]{ Req("profile","delete","Kept","--json"), AgentReq("profile","delete","Kept") })
            Need(Quiet(() => CliInfo.Change(delete,home)) == Cli.Consent && File.Exists(fileOf("Kept")),"a delete never asked: refused, kept (" + delete.Origin + ")");
        foreach (string a in new[]{"refused","timeout"}) {
            answer = a;
            Need(Run(AgentReq("profile","save","Fast","--set","upscaler=fsr"),home) == Cli.Consent && !File.Exists(fileOf("Fast")),"a save " + a + ": nothing written");
            Need(Run(AgentReq("profile","delete","Kept"),home) == Cli.Consent && File.Exists(fileOf("Kept")),"a delete " + a + ": kept");
        }

        answer = "granted";
        var granted = AgentReq("profile","save","Fast","--set","upscaler=fsr");
        Need(Quiet(() => CliGate.Pass(granted,home,new string[0])) == Cli.Ok && asked.Kind == "profile-save" && asked.Changes.Contains("upscaler=fsr"),"the save asked with its settings");
        granted.Sets = new List<KeyValuePair<string,string>> { new KeyValuePair<string,string>("upscaler","dlss") };
        Need(Quiet(() => CliInfo.Change(granted,home)) == Cli.Consent && !File.Exists(fileOf("Fast")),"other settings than the ones shown: refused");
        Need(Run(AgentReq("profile","save","Fast","--set","upscaler=fsr"),home) == Cli.Ok && File.ReadAllText(fileOf("Fast")).Contains("\"fsr\""),"granted: saved as shown");
        var replace = AgentReq("profile","save","Fast","--set","upscaler=dlss");
        Need(Quiet(() => CliGate.Pass(replace,home,new string[0])) == Cli.Ok && asked.Kind == "profile-replace","replacing says so");
        profile("Fast","xess");
        Need(Quiet(() => CliInfo.Change(replace,home)) == Cli.Consent && File.ReadAllText(fileOf("Fast")).Contains("\"xess\""),"the profile replaced changed after the question: refused, kept");
        var delete2 = AgentReq("profile","delete","Kept");
        Need(Quiet(() => CliGate.Pass(delete2,home,new string[0])) == Cli.Ok && asked.Kind == "profile-delete" && asked.Changes.Contains("upscaler=fsr"),"the delete asked with the profile's settings");
        profile("Kept","off");
        Need(Quiet(() => CliInfo.Change(delete2,home)) == Cli.Consent && File.ReadAllText(fileOf("Kept")).Contains("\"off\""),"the profile changed after the delete was allowed: refused, kept");
        Need(Run(AgentReq("profile","delete","Kept"),home) == Cli.Ok && !File.Exists(fileOf("Kept")),"granted: deleted");
        asked = null;
        string parseError;
        var badName = Cli.Parse(new[]{"profile","save","Bad/Name","--set","upscaler=fsr","--json"},out parseError);
        Need(badName == null || (Run(badName,home) == Cli.Usage && asked == null),"a name that is not one refused before the question");

        asked = null;
        string saved = Environment.GetEnvironmentVariable("KELVAROQ_CLI_PROFILE_CHANGES");
        try {
            Environment.SetEnvironmentVariable("KELVAROQ_CLI_PROFILE_CHANGES","0");
            Need(Run(AgentReq("profile","delete","Fast"),home) == Cli.Refused && asked == null && File.Exists(fileOf("Fast")),"KELVAROQ_CLI_PROFILE_CHANGES=0: refused before the question");
        } finally { Environment.SetEnvironmentVariable("KELVAROQ_CLI_PROFILE_CHANGES",saved); }
        string mcp = Environment.GetEnvironmentVariable("KELVAROQ_MCP");
        try {
            Environment.SetEnvironmentVariable("KELVAROQ_MCP",null);
            Need(!AgentPolicy.Of(new Preferences()).Enabled,"the agents off for a new player");
            prefs.agentOn = false; prefs.Write(home);
            Need(Run(AgentReq("profile","delete","Fast"),home) == Cli.Refused && Cli.LastReason == "agent_disabled" && asked == null,"agents off: an agent's change refused before the question");
            prefs.agentOn = true; prefs.Write(home);
            Environment.SetEnvironmentVariable("KELVAROQ_MCP","0");
            Need(!AgentPolicy.Available && Run(AgentReq("profile","delete","Fast"),home) == Cli.Refused && Cli.LastReason == "agent_unavailable" && asked == null,
                "KELVAROQ_MCP=0: closed, the player's saved choice included");
        } finally { Environment.SetEnvironmentVariable("KELVAROQ_MCP",mcp); }
        Need(File.Exists(fileOf("Fast")),"nothing deleted by the refused requests");

        var many = new AgentPolicy.Ask();
        for (int i = 0; i < 20; i++) many.Changes.Add("key_" + i + "=v" + i);
        string text = AgentBanner.ChangesText(new Locale("en"),many);
        Need(many.Changes.All(x => text.Contains(x)),"the dialog's list holds every change (" + text + ")");
        string fg = GameMenu.Find("frame_generation").Choices.First(v => v != "off" && v != "default");
        Need(Run(AgentReq("profile","save","Gen","--set","frame_generation=" + fg),home) == Cli.Ok && asked != null && asked.Changes.Contains("reflex=on"),
            "a profile with frame generation: the reflex it brings said in the dialog");
        string auditFile = Path.Combine(AgentStore.Agent(home),AgentStore.AuditFile);
        Func<int> auditLines = () => File.Exists(auditFile) ? File.ReadAllLines(auditFile).Length : 0;
        foreach (bool on in new[]{ true,false }) {
            prefs.agentOn = on; prefs.Write(home);
            int before = auditLines();
            foreach (var words in new[]{ new[]{"schema"}, new[]{"settings"} }) {
                var r = AgentReq(words);
                Need(Quiet(() => { int gate = CliGate.Pass(r,home,new string[0]); return gate != Cli.Ok ? gate : App.CliRead(r,home,CliGate.RouteOf(r)); }) == Cli.Ok,String.Join(" ",words) + " answered");
            }
            Need(auditLines() == before,"the schema and the catalogue leave no audit line (agents " + (on ? "on" : "off") + ")");
        }
        Console.WriteLine(suite + ": every operation classed once (a change never read, never routed as a read), no save nor delete without the player's answer (refused, timed out, never asked), what happens is what was shown (settings, the profile replaced or deleted, every change listed, the reflex frame generation brings), the switches and the agents' page before any question, no audit line for the schema");
    }

    [DllImport("kernel32.dll",CharSet = CharSet.Unicode,SetLastError = true)]
    [return: MarshalAs(UnmanagedType.I1)]
    static extern bool CreateSymbolicLinkW(string link,string target,uint flags);
    static bool Junction(string link,string target) { return Mklink("/J",link,target) && Directory.Exists(link) && (File.GetAttributes(link) & FileAttributes.ReparsePoint) != 0; }
    internal static bool HardLink(string link,string target) { return Mklink("/H",link,target) && File.Exists(link); }
    static bool Mklink(string kind,string link,string target) {
        try {
            using (var p = Process.Start(new ProcessStartInfo("cmd.exe","/c mklink " + kind + " \"" + link + "\" \"" + target + "\"") { CreateNoWindow = true, UseShellExecute = false, RedirectStandardOutput = true })) {
                p.StandardOutput.ReadToEnd(); p.WaitForExit(10000);
            }
            return true;
        } catch (Exception e) { if (e is System.ComponentModel.Win32Exception || e is IOException || e is InvalidOperationException) return false; throw; }
    }
    static bool FileLink(string link,string target) {
        bool made = CreateSymbolicLinkW(link,target,0x2) || CreateSymbolicLinkW(link,target,0x0);
        try { return made && (File.GetAttributes(link) & FileAttributes.ReparsePoint) != 0; } catch (IOException) { return false; }
    }
    static string Listing(string folder) {
        if (!Directory.Exists(folder)) return "(none)";
        return String.Join("|",Directory.EnumerateFileSystemEntries(folder,"*",SearchOption.AllDirectories).OrderBy(x => x,StringComparer.Ordinal)
            .Select(x => x.Substring(folder.Length) + (File.Exists(x) ? "=" + File.ReadAllText(x) : "")));
    }
    static bool Throws(Action write) {
        try { write(); return false; } catch (IOException) { return true; } catch (UnauthorizedAccessException) { return true; }
    }
    static void Confine(string root,string home) {
        var prefs = new Preferences { onboarded = true, language = "en", agentOn = true };
        prefs.Write(home);
        AgentPolicy.ConsentProbe = ask => "granted";
        int most = 1 << 20;
        foreach (string name in Confined.Permitted) {
            string outside = Path.Combine(root,"outside-" + name), link = Path.Combine(home,name);
            Directory.CreateDirectory(outside);
            File.WriteAllText(Path.Combine(outside,"kept.txt"),Token);
            if (Directory.Exists(link)) Directory.Delete(link,true);
            Need(Junction(link,outside),"could not stage the junction " + name);
            string before = Listing(outside);
            try {
                Need(Throws(() => Confined.WriteText(home,Path.Combine(link,"w.json"),"w")),name + ": a write refused");
                Need(Throws(() => Confined.AppendLine(home,Path.Combine(link,"w.jsonl"),"w")),name + ": a line added refused");
                Need(Throws(() => { using (Confined.Make(home,Path.Combine(link,"made"))) {} }),name + ": a folder made refused");
                Need(Throws(() => { using (Confined.Reserve(home,link,"20261211-100000")) {} }),name + ": a folder reserved refused");
                Need(Throws(() => Confined.Delete(home,Path.Combine(link,"kept.txt"))),name + ": a delete refused");
                Need(Throws(() => Confined.Rename(home,Path.Combine(link,"kept.txt"),Path.Combine(link,"moved.txt"))),name + ": a rename refused");
                Need(Throws(() => Confined.DeleteTree(home,link)),name + ": the folder removed refused");
                Need(Confined.ReadText(home,Path.Combine(link,"kept.txt"),most) == null && Confined.Entries(home,link,"*",false).Count == 0,name + ": nothing read through it");
                Need(Listing(outside) == before,name + ": the folder outside unchanged (" + Listing(outside) + ")");
            } finally { Directory.Delete(link); }
        }
        string far = Path.Combine(root,"outside-deep"); Directory.CreateDirectory(far);
        File.WriteAllText(Path.Combine(far,"kept.txt"),Token);
        string farBefore = Listing(far);
        Directory.CreateDirectory(AgentStore.Agent(home)); Directory.CreateDirectory(Path.Combine(home,"cli"));
        foreach (string deep in new[]{ CliProfiles.Folder(home), AgentStore.Sub(home,AgentStore.Jobs), AgentStore.Sub(home,AgentStore.Backups), Path.Combine(home,Confined.Work),
                AgentStore.Sub(home,AgentStore.View), Path.Combine(home,"cli","launch") }) {
            if (Directory.Exists(deep)) Directory.Delete(deep,true);
            Need(Junction(deep,far),"could not stage the junction " + deep);
            try {
                Need(Throws(() => Confined.WriteText(home,Path.Combine(deep,"w.json"),"w")) && Throws(() => { using (Confined.Reserve(home,deep,"x")) {} }),
                    Path.GetFileName(deep) + ": refused");
                if (deep == CliProfiles.Folder(home))
                    Need(Run(AgentReq("profile","save","Fast","--set","upscaler=fsr"),home) == Cli.Refused,"a profile saved through agent\\profiles a junction: refused");
                if (deep == AgentStore.Sub(home,AgentStore.Jobs))
                    Need(Throws(() => AgentStore.BeginJob(home,"job:20261211-100000-0abc",new Dictionary<string,object> { {"state","asking"} })),"a job reserved through agent\\jobs a junction: refused");
                if (deep == Path.Combine(home,Confined.Work))
                    Need(Throws(() => { using (new Confined.Scratch(home)) {} }),"a work folder through cli\\work a junction: refused");
                AgentStore.Audit(home,"agent","results list","",null,0,0);
                Need(Listing(far) == farBefore,Path.GetFileName(deep) + ": the folder outside unchanged (" + Listing(far) + ")");
            } finally { Directory.Delete(deep); }
        }
        string realHome = Path.Combine(root,"real-home"), linkedHome = Path.Combine(root,"linked-home");
        Directory.CreateDirectory(realHome);
        Need(Junction(linkedHome,realHome),"could not stage the junction on the Kelvaroq folder");
        try {
            Need(Confined.Root(linkedHome) == null,"a Kelvaroq folder that is a link has no root");
            Need(Throws(() => Confined.WriteText(linkedHome,Path.Combine(linkedHome,"agent","w.json"),"w")) && Listing(realHome) == "","its writes refused, nothing behind it");
        } finally { Directory.Delete(linkedHome); }
        string other = home.Replace('\\','/').ToUpperInvariant();
        Confined.WriteText(other,other + "/agent/same.json","{}");
        Need(File.Exists(Path.Combine(AgentStore.Agent(home),"same.json")),"the same folder said otherwise is the same root");
        string data = Path.Combine(root,"outside-data.json");
        File.WriteAllText(data,"{\"secret\":\"" + Token + "\"}");
        string named = Path.Combine(AgentStore.Agent(home),"named.json");
        if (HardLink(named,data)) {
            Need(Confined.ReadText(home,named,most) == null && Confined.ReadJson(home,named,most) == null,"a hard link to data outside never read");
            Need(Throws(() => Confined.AppendLine(home,named,"x")),"never added to");
            Confined.WriteText(home,named,"{}");
            Need(File.ReadAllText(data).Contains(Token) && File.ReadAllText(named) == "{}","a write replaces the name inside, the data outside unchanged");
        } else Console.WriteLine(suite + ": no hard link made here (mklink /H): that case not run");
        string dangling = Path.Combine(AgentStore.Agent(home),AgentStore.AuditFile), made = Path.Combine(root,"made-through-link.txt");
        if (File.Exists(dangling)) File.Delete(dangling);
        if (FileLink(dangling,made)) {
            Need(Throws(() => Confined.AppendLine(home,dangling,"x")) && !File.Exists(made),"a link to a missing file: refused, nothing made where it points");
            AgentStore.Audit(home,"agent","results list","",null,0,0);
            Need(!File.Exists(made),"the audit's line never made through it");
            File.Delete(dangling);
            string read = Path.Combine(AgentStore.Agent(home),"linked.json");
            Need(FileLink(read,data),"could not stage the second link");
            Need(Confined.ReadText(home,read,most) == null && Throws(() => Confined.AppendLine(home,read,"x")) && File.ReadAllText(data).Contains(Token) && !File.ReadAllText(data).Contains("x\n"),
                "a link to a file outside: never read, never written");
            File.Delete(read);
        } else Console.WriteLine(suite + ": no symbolic link allowed here (developer mode or the right to make them): that case not run");
        string run = Path.Combine(home,"benchmarks","20261211-110000"), title = Path.Combine(home,"games","stand-in");
        Directory.CreateDirectory(run); Directory.CreateDirectory(title);
        string capabilities = Path.Combine(title,"capabilities.json"), outsideCaps = Path.Combine(root,"outside-capabilities.json");
        File.WriteAllText(outsideCaps,"{\"kept\":\"" + Token + "\"}");
        File.WriteAllText(Path.Combine(run,"capabilities.json"),"{\"engine\":1}");
        File.SetLastWriteTimeUtc(Path.Combine(run,"capabilities.json"),DateTime.UtcNow.AddMinutes(5));
        if (HardLink(capabilities,outsideCaps)) {
            Confined.KeepEngineFiles(home,run,title);
            Need(File.ReadAllText(outsideCaps).Contains(Token) && File.ReadAllText(capabilities) == "{\"engine\":1}","a hard link beside the game's settings: replaced, the data outside unchanged");
            File.Delete(capabilities);
        } else Console.WriteLine(suite + ": no hard link made here (mklink /H): the engine files' case not run");
        if (FileLink(capabilities,outsideCaps)) {
            try { Confined.KeepEngineFiles(home,run,title); } catch (IOException) { }
            Need(File.ReadAllText(outsideCaps).Contains(Token),"a symbolic link beside the game's settings: never written through");
            File.Delete(capabilities);
        }
        string tree = Path.Combine(home,Confined.Work,"tree-check"), inner = Path.Combine(tree,"inner");
        Directory.CreateDirectory(tree);
        Need(Junction(inner,far),"could not stage the inner junction");
        Need(Throws(() => Confined.DeleteTree(home,tree)) && Listing(far) == farBefore,"a folder with a link inside never removed through it");
        Directory.Delete(inner); Directory.Delete(tree);
        Console.WriteLine(suite + ": every permitted folder and the command line's own sub-folders (profiles, jobs, backups, work, views, launch copies) a junction: no write, folder, delete, rename or read through them; the Kelvaroq folder a junction has no root; the same folder said otherwise is one root; hard links and symbolic links never read nor written through, a missing target never made, the engine's files put back without writing through one; no tree removed through a link");
    }
}
}
