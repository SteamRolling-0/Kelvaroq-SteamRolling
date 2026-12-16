// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;

namespace Kelvaroq {
internal static class CliGate {
    internal enum Access { Public, Read, Captures, Change, Job, Stop }
    internal static Access Of(Cli.Request r) {
        switch (r.Command) {
            case "help": case "schema": return Access.Public;
            case "settings": return r.Sub == "catalogue" ? Access.Public : r.Sub == "apply" || r.Sub == "restore" ? Access.Change : Access.Read;
            case "profile": return r.Sub == "save" || r.Sub == "delete" ? Access.Change : Access.Read;
            case "shots": return r.Sub == "list" ? Access.Read : Access.Captures;
            case "list": case "config": case "status": case "results": case "sessions": case "changelog": return Access.Read;
            case "stop": return Access.Stop;
            case "bench": return r.DryRun ? Access.Read : Access.Job;
            case "prepare": case "warmup": case "launch": return Access.Job;
        }
        return Access.Change;
    }
    internal enum Route { Info, Profile, Stop, Plan, Window }
    internal static Route RouteOf(Cli.Request r) {
        switch (Of(r)) {
            case Access.Public: case Access.Read: case Access.Captures:
                if (r.Command == "bench") return Route.Plan;
                return Route.Info;
            case Access.Stop: return Route.Stop;
            case Access.Change:
                if (r.Command == "profile") return Route.Profile;
                return Route.Window;
            default: return Route.Window;
        }
    }
    internal static string ChangeSeal(Cli.Request r,Presets.Preset existing) {
        string given = r.Sub == "save" ? (r.From != null ? r.Input ?? "" : String.Join("\n",r.Sets.Select(s => s.Key + "=" + s.Value))) : "";
        return AgentGate.Seal(r.Sub ?? "",(r.Words.FirstOrDefault() ?? "") + "\n" + (existing != null ? AgentGate.Seal(existing) : "none") + "\n" + given);
    }
    internal static string OwnerMark(string owner) {
        if (owner == null) return null;
        using (var sha = System.Security.Cryptography.SHA256.Create())
            return BitConverter.ToString(sha.ComputeHash(Encoding.ASCII.GetBytes(owner))).Replace("-","").Substring(0,16).ToLowerInvariant();
    }
    internal static bool Owns(Cli.Request r,string home,string job) {
        if (r.Owner == null || !AgentStore.IsJob(job)) return false;
        var state = Confined.ReadJson(home,Path.Combine(AgentStore.JobFolder(home,job),"state.json"),64 * 1024);
        return state != null && state.Get("owner") as string == OwnerMark(r.Owner);
    }
    internal static Func<Preferences> PreferencesProbe;
    internal static int Pass(Cli.Request r,string home,string[] args) {
        r.ApprovedSettings = null;
        r.ApprovedChange = null;
        if (r.Command == "send") return Cli.Sending();
        var access = Of(r);
        if (access == Access.Public) return Cli.Ok;
        Preferences prefs;
        try { prefs = PreferencesProbe != null ? PreferencesProbe() : Preferences.LoadForReport(home); } catch (Exception e) { if (!(e is Problem || Diagnostics.Unavailable(e))) throw; prefs = new Preferences(); }
        if (r.Agent) {
            int closed = AgentPolicy.Closed(prefs);
            if (closed != Cli.Ok) return closed;
            if (r.Owner == null) return Refused(r,home,Cli.Fail(Cli.Usage,"bad_id","an agent's command names its session (--owner)"));
            AgentGate.Owner = OwnerMark(r.Owner);
            if (r.Command == "launch") return Refused(r,home,Cli.Fail(Cli.Usage,null,"launch is not offered to agents: bench measures a game"));
        }
        if (access == Access.Change && (r.Command == "profile" || r.Command == "settings") && !Product.Enabled("KELVAROQ_CLI_PROFILE_CHANGES"))
            return Cli.Fail(Cli.Refused,"profile_changes_disabled","command-line profile changes are disabled");
        if (access == Access.Job && (r.Command == "bench" || (r.Command == "launch" && r.Profile != null)) && !Product.Enabled("KELVAROQ_CLI_BENCH_OUTPUT"))
            return Cli.Fail(Cli.Refused,"output_disabled","command-line benchmark and profile-launch output is disabled");
        switch (access) {
            case Access.Read:
                if (r.Command == "status" && r.Job != null && !Owns(r,home,r.Job)) return Refused(r,home,Cli.Fail(Cli.NoGame,"not_found","no job " + r.Job + " of this session"));
                return Cli.Ok;
            case Access.Captures:
                if (!CliShots.Allowed(prefs)) return Refused(r,home,Cli.Fail(Cli.Consent,"consent_refused","the player has not allowed the captures to be seen (Kelvaroq, Settings › AI agents)"));
                return Cli.Ok;
            case Access.Stop:
                if (!r.Agent) return Cli.Ok;
                if (r.Job == null) return Refused(r,home,Cli.Fail(Cli.Usage,"bad_id","stop --job <id>: an agent stops its own job"));
                var current = AgentStore.CurrentJob(home);
                if (current == null || current.Get("job_id") as string != r.Job || current.Get("owner") as string != OwnerMark(r.Owner))
                    return Refused(r,home,Cli.Fail(Cli.NoGame,"no_job","no job " + r.Job + " of this session under way"));
                return Cli.Ok;
            case Access.Job:
                if (!r.Agent) return Cli.Ok;
                return AgentGate.Before(r,home,args);
            default:
                if (r.Command == "settings") return r.Agent ? AgentGate.Before(r,home,args) : AgentGate.AskPlayer(r,home);
                return AskProfile(r,home,prefs);
        }
    }
    static int Refused(Cli.Request r,string home,int code) {
        if (r.Agent) AgentStore.Audit(home,"agent",r.Command + (r.Sub != null ? " " + r.Sub : ""),AgentStore.ArgsOf(r),null,code,0);
        return code;
    }
    static int AskProfile(Cli.Request r,string home,Preferences prefs) {
        string name = r.Words.FirstOrDefault();
        if (r.Sub == "save" && (Presets.Clean(name) == null || name.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0))
            return Refused(r,home,Cli.Fail(Cli.Usage,"bad_id","a profile's name: letters, digits, spaces, - and _, 40 at most"));
        var existing = Presets.Find(CliProfiles.List(home),name);
        var ask = new AgentPolicy.Ask { Language = prefs.language == "system" ? null : prefs.language, Profile = name, WindowCloses = false };
        if (r.Sub == "delete") {
            if (existing == null) return Refused(r,home,Cli.Fail(Cli.NoGame,"not_found","no such agent profile: " + name));
            ask.Kind = "profile-delete"; ask.Changes = CliPlanner.Shown(existing.Settings);
        } else {
            ask.Kind = existing != null ? "profile-replace" : "profile-save";
            if (r.From != null) {
                string text;
                try { text = Cli.Input(r); }
                catch (InvalidDataException) { return Refused(r,home,Cli.Fail(Cli.Refused,"too_large","the input is larger than 64 KB")); }
                Dictionary<string,object> doc = null;
                try { doc = Files.Json.Deserialize<Dictionary<string,object>>(text); } catch (Exception e) { if (!(e is ArgumentException || e is InvalidOperationException)) throw; }
                if (doc == null) return Refused(r,home,Cli.Fail(Cli.Refused,null,"not a JSON object"));
                ask.Changes = CliPlanner.Shown(doc.Get("settings") as Dictionary<string,object> ?? doc);
            } else ask.Changes = r.Sets.Select(s => s.Key + "=" + AgentStore.Bounded(s.Value)).ToList();
            if (r.Sets.Any(s => s.Key == "frame_generation" && s.Value != "off") && !r.Sets.Any(s => s.Key == "reflex")) ask.Changes.Add("reflex=on");
        }
        if (!r.Agent) ask.Kind += "-cli";
        string answer = AgentPolicy.Consent(ask);
        if (r.Agent) AgentStore.Audit(home,"agent","profile " + r.Sub,AgentStore.ArgsOf(r),answer,answer == "granted" ? Cli.Ok : Cli.Consent,0);
        if (answer == "granted") { r.ApprovedChange = ChangeSeal(r,existing); return Cli.Ok; }
        return Cli.Fail(Cli.Consent,answer == "timeout" ? "consent_timeout" : "consent_refused",
            answer == "timeout" ? "the player did not answer within " + AgentPolicy.ConsentSeconds + " s: refused" : "the player refused");
    }
}
}
