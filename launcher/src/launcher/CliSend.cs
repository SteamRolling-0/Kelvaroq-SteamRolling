// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;

namespace Kelvaroq {
internal static class CliSend {
    internal static int DryRun(Cli.Request r,string home,string[] args) {
        var prefs = Preferences.LoadForReport(home);
        if (r.Agent) AgentGate.Bounds = AgentPolicy.Of(prefs);
        GameEntry g = r.Resume != null ? AgentGate.Resumed(r,home,prefs) : CliInfo.Game(prefs,r.Game);
        if (g == null) return Cli.Fail(Cli.NoGame,"not_found","no such game in the library: " + (r.Game ?? r.Resume) + " (see \"list\")");
        int code; string reason, error;
        var plan = AgentGate.Preplan(r,home,prefs,g,r.Agent,out code,out reason,out error);
        if (plan == null) return Cli.Fail(code,reason,error);
        var bounds = r.Agent ? AgentGate.Bounds : new AgentPolicy.Settings();
        var head = CliBench.Head("bench","matrix",g.Title,r.Console ?? g.console ?? prefs.console ?? "series-x",r.Profile);
        head["origin"] = r.Origin;
        var said = CliMatrix.PlanJson(head,plan,bounds,true);
        Cli.Say("plan",said,CliMatrix.PlanText(plan));
        if (code != Cli.Ok) return Cli.Fail(code,reason,error);
        Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","bench"}, {"mode","matrix"}, {"dry_run",true}, {"games",plan.Games.Count}, {"estimated_s",plan.Seconds} },null);
        if (r.Agent) AgentStore.Audit(home,"agent","bench --dry-run",AgentStore.ArgsOf(r),null,Cli.Ok,0);
        return Cli.Ok;
    }
}
}
