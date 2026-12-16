// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class CliSessionsLimit46Checks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("cliSessionsLimit46: " + what); }
    static Cli.Request Parse(params string[] args) {
        string error;
        var r = Cli.Parse(args,out error);
        Need(r != null,"parse " + String.Join(" ",args) + ": " + error);
        return r;
    }
    static bool Refused(params string[] args) { string error; return Cli.Parse(args,out error) == null; }
    static List<string> Listed(string home,out int code,params string[] args) {
        var lines = new List<string>();
        Cli.Sink = lines.Add; Cli.AsJson = true;
        try { code = CliInfo.Run(Parse(args),home); } finally { Cli.Sink = null; Cli.AsJson = false; }
        return lines.Select(l => Files.Json.Deserialize<Dictionary<string,object>>(l)).Where(d => d.Get("event") as string == "session").Select(d => d.Get("id") as string).ToList();
    }
    internal static void Run(string home) {
        var r = Parse("sessions","list","--limit","3","--json");
        Need(r.Command == "sessions" && r.Sub == "list" && r.Limit == 3 && Cli.ReadOnly(r),"sessions list --limit 3 taken as a read");
        Need(Parse("results","list","--limit","3").Limit == 3 && Parse("results","frames","run:20261209-120000","--offset","5","--limit","10").Offset == 5,"results keeps --limit and --offset");
        Need(Refused("sessions","show","session:a","--limit","3") && Refused("sessions","list","--offset","2") && Refused("list","--limit","3") && Refused("config","--limit","3")
            && Refused("profile","list","--limit","3") && Refused("shots","list","run:20261209-120000","--limit","3") && Refused("status","--limit","3"),
            "--limit refused outside results and sessions list, --offset outside results");
        new Preferences { onboarded = true, language = "en" }.Write(home);
        string root = Path.Combine(home,MeasuredSession.Folder);
        var names = new[]{"20261201-100000-a","20261202-100000-b","20261203-100000-c","20261204-100000-d","20261205-100000-e"};
        foreach (string name in names) {
            string folder = Directory.CreateDirectory(Path.Combine(root,name)).FullName;
            File.WriteAllText(Path.Combine(folder,MeasuredSession.ResultsFile),"{\"game\":\"Stand-in\",\"measured_minutes\":10,\"overall\":{\"fps\":60,\"low1\":45,\"over100\":0}}");
        }
        int code;
        var three = Listed(home,out code,"sessions","list","--limit","3","--json");
        Need(code == Cli.Ok && three.SequenceEqual(names.Reverse().Take(3).Select(n => "session:" + n)),"sessions list --limit 3: " + String.Join(", ",three));
        var all = Listed(home,out code,"sessions","list","--json");
        Need(code == Cli.Ok && all.Count == names.Length,"sessions list without --limit: " + all.Count + " session(s)");
        Console.WriteLine("cliSessionsLimit46: sessions list --limit 3 taken and limited to the newest three of five; --limit refused by sessions show, list, config, profile, shots and status, --offset outside results");
    }
}
}
