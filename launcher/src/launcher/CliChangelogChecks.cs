// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Text;

namespace Kelvaroq {
internal static class CliChangelogChecks {
    const string KeyId = "notes-test", First = "9.0.0-test.2", Second = "9.0.0-test.1";
    const string Source = "http://127.0.0.1:9/updates/";
    internal const string ArgsVariable = "KELVAROQ_TEST_CLI_ARGS";
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("cliChangelog: " + what); }

    static string Signed(ChangelogChecks.ThrowawayKey key,string channel,string second,bool corrupt = false) {
        var releases = new[] {
            new ChangelogRelease { version = First, date = "2026-01-02", channel = channel,
                notes = new Dictionary<string,ChangelogNotes> {
                    {"en",new ChangelogNotes { @new = new List<string> { "First release" } }} } },
            new ChangelogRelease { version = second, date = "2026-01-01", channel = channel,
                highlights = new Dictionary<string,ChangelogHighlights> {
                    {"fr",new ChangelogHighlights { title = "Hidden title", image = Source + "image.png" }} },
                notes = new Dictionary<string,ChangelogNotes> {
                    {"fr",new ChangelogNotes { @new = new List<string> { "Nouvelle option" }, improved = new List<string> { "Menu plus rapide" },
                        @fixed = new List<string> { "Affichage stable" }, known = new List<string> { "Limite connue" } }},
                    {"en",new ChangelogNotes { @new = new List<string> { "Second release" } }},
                    {"de",new ChangelogNotes { @new = new List<string> { "Test\r\n" + Source, @"C:\private\file", "/private/file" },
                        improved = Enumerable.Repeat(new string('x',600),50).ToList() }} } }
        };
        return Envelope(key,channel,corrupt,releases);
    }

    static string Envelope(ChangelogChecks.ThrowawayKey key,string channel,bool corrupt,params ChangelogRelease[] releases) {
        var payload = Encoding.UTF8.GetBytes(Files.Json.Serialize(new {
            format = "kelvaroq-changelog", version = 1, product = "kelvaroq", channel = channel, releases = releases
        }));
        var signature = key.Sign(payload);
        if (corrupt) signature[0] ^= 1;
        return ChangelogChecks.Envelope(payload,KeyId,signature);
    }

    static Dictionary<string,object> Read(string home,int expected,string reason,params string[] words) {
        var args = new[]{"changelog","--json"}.Concat(words).ToArray();
        string error;
        var r = Cli.Parse(args,out error);
        Need(r != null && r.Json && r.Game == null && CliGate.Of(r) == CliGate.Access.Read && Cli.ReadOnly(r),"read without a game or lock");
        var lines = new List<string>();
        var sink = Cli.Sink; bool json = Cli.AsJson;
        try {
            Cli.Sink = lines.Add; Cli.AsJson = true;
            int code = CliGate.Pass(r,home,args);
            if (code == Cli.Ok) code = App.CliRead(r,home,CliGate.RouteOf(r));
            Need(code == expected,"exit " + code + ", expected " + expected);
        } finally { Cli.Sink = sink; Cli.AsJson = json; }
        Need(lines.Count == (expected == Cli.Ok ? 2 : 1),"JSON line count");
        var doc = Files.Json.Deserialize<Dictionary<string,object>>(lines[0]);
        if (expected != Cli.Ok) {
            Need((string)doc["event"] == "error" && doc.Get("reason_id") as string == reason
                && !doc.ContainsKey("groups") && !doc.ContainsKey("version"),"error without notes: " + reason);
            return null;
        }
        var result = Files.Json.Deserialize<Dictionary<string,object>>(lines[1]);
        Need(doc.Keys.SequenceEqual(CliChangelog.Keys) && (string)doc["event"] == "changelog" && (int)doc["schema"] == Cli.Schema
            && (string)doc["command"] == "changelog" && Groups(doc).Keys.SequenceEqual(Changelog.Groups),"release JSON");
        Need(result.Keys.SequenceEqual(CliChangelog.ResultKeys) && (string)result["event"] == "result"
            && (int)result["schema"] == Cli.Schema && (string)result["command"] == "changelog"
            && (string)result["version"] == (string)doc["version"],"result names the returned version");
        return doc;
    }
    static Dictionary<string,object> Groups(Dictionary<string,object> doc) { return (Dictionary<string,object>)doc["groups"]; }

    static string Redirected(string profile,string options) {
        var start = new ProcessStartInfo(Assembly.GetExecutingAssembly().Location,"--self-test cliChangelogCli") {
            UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true,
            StandardOutputEncoding = Encoding.UTF8, StandardErrorEncoding = Encoding.UTF8
        };
        start.EnvironmentVariables["KELVAROQ_PROFILE_DIR"] = profile;
        start.EnvironmentVariables["KELVAROQ_TEST_HEADLESS"] = "1";
        start.EnvironmentVariables[ArgsVariable] = "changelog " + Second + " " + options;
        using (var child = Process.Start(start)) {
            var output = child.StandardOutput.ReadToEndAsync();
            var error = child.StandardError.ReadToEndAsync();
            if (!child.WaitForExit(30000)) { child.Kill(); throw new TimeoutException("cliChangelog"); }
            Need(child.ExitCode == Cli.Ok && error.Result == "","redirected CLI exit and stderr");
            return output.Result.Replace("\r\n","\n");
        }
    }

    internal static void Child() {
        string words = Environment.GetEnvironmentVariable(ArgsVariable);
        Need(!String.IsNullOrWhiteSpace(words),ArgsVariable + " names the command line");
        UpdateKeys.TestKeysForTests = true;
        int code = App.Main(new[]{"--cli"}.Concat(words.Split(new[]{' '},StringSplitOptions.RemoveEmptyEntries)).ToArray());
        Console.Out.Flush();
        if (code != Cli.Ok) Environment.Exit(code);
    }

    static void Surface() {
        string error;
        var schema = CliInfo.SchemaDoc();
        var events = (Dictionary<string,object>)schema["events"];
        Need(CliChangelog.Enabled && Cli.Commands.Contains("changelog") && ((List<string>)schema["commands"]).Contains("changelog")
            && ((List<string>)events["changelog"]).SequenceEqual(CliChangelog.Keys)
            && ((List<string>)events["changelog.groups"]).SequenceEqual(Changelog.Groups)
            && ((List<string>)events["changelog.result"]).SequenceEqual(CliChangelog.ResultKeys),"default schema");
        Need(Cli.Words.Contains("changelog") && ((List<string>)schema["commands"]).SequenceEqual(Cli.Commands.Where(c => c != "help")),
            "schema matches the command list");
        foreach (string lang in Locale.Codes) {
            var locale = new Locale(lang);
            var help = Cli.Help(lang);
            Need(Cli.Parse(new[]{"changelog","--lang",lang},out error) != null && help.Contains(CliChangelog.Usage),"language " + lang);
            Need(Changelog.Groups.All(group => !String.IsNullOrWhiteSpace(locale.T("newsGroup_" + group))),"headings " + lang);
            Need(lang == "fr" || lang == "en" || (help.Contains(locale.T("releaseNotes")) && help.Contains(locale.T("offline"))),"help " + lang);
        }
        Need(Cli.Parse(new[]{"changelog","1.2.3"},out error) != null,"stable release");
        foreach (var args in new[]{ new[]{"changelog","--lang","xx"}, new[]{"changelog","--lang"}, new[]{"changelog","--console","series-x"},
            new[]{"changelog","--timeout","1"}, new[]{"changelog","--owner","bad"}, new[]{"changelog","--origin","other"},
            new[]{"changelog","--matrix","x=y"}, new[]{"changelog",First,Second}, new[]{"changelog",".."}, new[]{"changelog","v1.2.3"},
            new[]{"changelog","1.2.3-test.1000000"}, new[]{"list","--lang","de"} })
            Need(Cli.Parse(args,out error) == null,"invalid arguments");
        var others = Cli.Commands.Where(c => c != "changelog").ToArray();
        try {
            Environment.SetEnvironmentVariable(CliChangelog.Variable,"0");
            Need(Cli.Commands.SequenceEqual(others) && !Cli.Words.Contains("changelog") && !Cli.Help("fr").Contains("changelog")
                && !Cli.Help("en").Contains("changelog") && !Files.Json.Serialize(CliInfo.SchemaDoc()).Contains("changelog"),"disabled surface");
            Need(Cli.Parse(new[]{"changelog","--help"},out error) == null && error == "unknown command: changelog","disabled command");
            foreach (string command in others) Need(Cli.Parse(new[]{command,"--help"},out error) != null,"existing command " + command);
            Environment.SetEnvironmentVariable(CliChangelog.Variable,"1");
            Need(Cli.Parse(new[]{"changelog"},out error) != null && Cli.Commands.Count(c => c == "changelog") == 1,"explicit enable");
        } finally { Environment.SetEnvironmentVariable(CliChangelog.Variable,null); }
    }

    static void SparseNotes(ChangelogChecks.ThrowawayKey key,string home,string path,string channel) {
        File.WriteAllText(path,Envelope(key,channel,false));
        Read(home,Cli.NoGame,"not_found");
        var release = new ChangelogRelease { version = "bad", channel = channel, date = "2026-02-30" };
        File.WriteAllText(path,Envelope(key,channel,false,release));
        Read(home,Cli.Refused,"bad_id");
        release.version = First;
        File.WriteAllText(path,Envelope(key,channel,false,release));
        Read(home,Cli.NoGame,"not_found",First);
        var notes = new ChangelogNotes { @new = new List<string> { "/private/file" } };
        release.notes = new Dictionary<string,ChangelogNotes> { {"it",notes} };
        File.WriteAllText(path,Envelope(key,channel,false,release));
        Read(home,Cli.NoGame,"not_found",First);
        notes.@new.Add("Voce");
        File.WriteAllText(path,Envelope(key,channel,false,release));
        var doc = Read(home,Cli.Ok,null,First,"--lang","fr");
        Need((string)doc["language"] == "it" && doc["date"] == null && ((IList)Groups(doc)["new"]).Count == 1,"first available translation");
        release.notes = new Dictionary<string,ChangelogNotes> { {"xx",notes} };
        File.WriteAllText(path,Envelope(key,channel,false,release));
        Need((string)Read(home,Cli.Ok,null,First)["language"] == "und","unknown translation tag");
    }

    internal static void Run(string profile) {
        Surface();
        string home = Path.Combine(profile,"Roaming","Kelvaroq"), path = Path.Combine(home,Changelog.CacheName);
        var prefs = new Preferences { language = "fr", channel = "preview" };
        prefs.Write(home);
        var key = new ChangelogChecks.ThrowawayKey();
        string before = Environment.GetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY");
        bool testKeys = UpdateKeys.TestKeysForTests;
        var available = AgentPolicy.AvailableProbe; string owner = AgentGate.Owner;
        try {
            UpdateKeys.TestKeysForTests = true;
            Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY",KeyId + ":" + Convert.ToBase64String(key.Public));
            string channel = Changelog.Channel(true);
            Read(home,Cli.NoGame,"not_found");
            Need(!File.Exists(path),"missing cache stays missing");
            string signed = Signed(key,channel,Second);
            File.WriteAllText(path,signed);
            var stamp = File.GetLastWriteTimeUtc(path);
            var doc = Read(home,Cli.Ok,null,Second);
            Need((string)doc["version"] == Second,"explicit second release");
            Need((string)doc["language"] == "fr" && (string)doc["date"] == "2026-01-01"
                && (string)((IList)Groups(doc)["new"])[0] == "Nouvelle option","saved language and date");
            Need((string)Read(home,Cli.Ok,null)["version"] == First,"latest when installed version is absent");
            Need((string)Read(home,Cli.Ok,null,First,"--lang","fr")["language"] == "en","English fallback");
            var bounded = Read(home,Cli.Ok,null,Second,"--lang","de");
            var items = (IList)Groups(bounded)["improved"];
            string safe = Files.Json.Serialize(bounded);
            Need(items.Count == Changelog.MaxEntries && items.Cast<string>().All(s => s.Length <= Changelog.MaxChars)
                && !safe.Contains("private") && !safe.Contains("http") && !safe.Contains("127.0.0.1")
                && !safe.Contains("\\r") && !safe.Contains("\\n"),"bounded plain notes");
            Read(home,Cli.NoGame,"not_found","9.0.0-test.3");

            var agent = new[]{"--origin","agent","--owner",new string('a',32)};
            AgentPolicy.AvailableProbe = () => false;
            Read(home,Cli.Refused,"agent_unavailable",agent);
            AgentPolicy.AvailableProbe = () => true;
            Read(home,Cli.Refused,"agent_disabled",agent);
            Need(!File.Exists(Path.Combine(AgentStore.Agent(home),AgentStore.AuditFile)),"closed agent leaves no audit");
            prefs.agentOn = true; prefs.Write(home);
            Read(home,Cli.Usage,"bad_id","--origin","agent");
            Read(home,Cli.Ok,null,agent);
            var audit = AgentStore.AuditTail(home,2);
            Need(audit.Count == 2 && audit.All(a => (string)a["command"] == "changelog" && (string)a["origin"] == "agent")
                && (int)audit[0]["code"] == Cli.Ok && (int)audit[1]["code"] == Cli.Usage,"agent read and refusal audited");

            string text = Redirected(profile,"--lang es");
            Need(text == Second + "  2026-01-01  en\n" + new Locale("es").T("newsGroup_new") + "\n- Second release\n","redirected text and fallback");
            string json = Redirected(profile,"--lang fr --json");
            Need(json.Split('\n').Length == 3 && !json.Contains("Hidden") && !json.Contains("http") && !json.Contains("payload"),"redirected JSON");
            Console.WriteLine("CLI-TEXT " + Files.Json.Serialize(text));
            Console.Write("CLI-JSON " + json);
            Need(File.ReadAllText(path) == signed && File.GetLastWriteTimeUtc(path) == stamp,"cache unchanged");
            string alias = Path.Combine(profile,"other.json");
            Need(CliPromiseChecks.HardLink(alias,path),"hard link fixture");
            try { Read(home,Cli.Refused,"outside_root"); }
            finally { File.Delete(alias); }
            File.WriteAllText(path,Signed(key,channel,Product.Version));
            Need((string)Read(home,Cli.Ok,null)["version"] == Product.Version,"installed version even when second");
            File.WriteAllText(path,Signed(key,channel,Second,true));
            Read(home,Cli.Refused,null);
            File.WriteAllText(path,Signed(key,channel == "stable" ? "beta" : "stable",Second));
            Read(home,Cli.Refused,null);
            File.WriteAllText(path,"{");
            Read(home,Cli.Refused,null);
            File.WriteAllText(path,new string(' ',2 * Changelog.MaxBytes + 1));
            Read(home,Cli.Refused,"too_large");
            SparseNotes(key,home,path,channel);
            Console.WriteLine("cliChangelog: verified offline reads, selection, languages, bounds, agent policy and rollback");
        } finally {
            AgentPolicy.AvailableProbe = available; AgentGate.Owner = owner;
            Environment.SetEnvironmentVariable("KELVAROQ_UPDATE_TEST_KEY",before);
            UpdateKeys.TestKeysForTests = testKeys;
        }
    }
}
}
