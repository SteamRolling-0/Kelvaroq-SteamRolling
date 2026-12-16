// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static readonly int[] AgentGames = {6,12,18,24}, AgentMinutes = {30,45,60,90};
    bool AgentsOffered { get { return AgentPolicy.Available || (demo && AgentPolicy.McpEnabled); } }
    void AgentsSection(Panel panel) {
        var s = AgentPolicy.Of(prefs);
        var card = Card(panel,T("section_agents"),null);
        Row(card,T("agentsAllow"),T("agentsAllowHint"),Switch(T("agentsAllow"),prefs.agentOn,true,on => { prefs.agentOn = on; Persist(); RefreshSection(); }));
        int games = Array.IndexOf(AgentGames,s.Games), minutes = Array.IndexOf(AgentMinutes,s.Minutes);
        Row(card,T("agentsGames"),null,Segmented(T("agentsGames"),AgentGames.Select(n => n.ToString(CultureInfo.CurrentCulture)).ToArray(),games < 0 ? AgentGames.Length - 1 : games,
            i => { prefs.agentGames = AgentGames[i]; Persist(); },prefs.agentOn));
        Row(card,T("agentsMinutes"),null,Segmented(T("agentsMinutes"),AgentMinutes.Select(n => n.ToString(CultureInfo.CurrentCulture)).ToArray(),minutes < 0 ? AgentMinutes.Length - 1 : minutes,
            i => { prefs.agentMinutes = AgentMinutes[i]; Persist(); },prefs.agentOn));
        Row(card,T("agentsShots"),T("agentsShotsHint"),Switch(T("agentsShots"),prefs.agentShots,prefs.agentOn,on => { prefs.agentShots = on; Persist(); }));

        var connect = Card(panel,T("agentsConnect"),T("agentsConnectHint"));
        string cli = Path.Combine(Product.Base,"kelvaroq-cli.exe");
        var command = Value("kelvaroq-cli.exe mcp");
        connect.Children.Add(command);
        var copy = Actions(connect,10);
        foreach (var kind in new[]{"claude-desktop","claude-code","generic"}) {
            string k = kind;
            Add(copy,Btn(T(k == "claude-desktop" ? "agentsCopyDesktop" : k == "claude-code" ? "agentsCopyCode" : "agentsCopyGeneric"),delegate {
                if (demo) return;
                try { Clipboard.SetText(McpConfig(k,cli)); Toast(T("agentsCopied"),null,"success"); } catch (System.Runtime.InteropServices.COMException) {}
            },"Button",GlyphOf(0xE8C8)));
        }
        string guide = Path.Combine(Product.Base,"docs",locale.Code == "fr" ? "mcp.fr.md" : "mcp.md");
        if (demo || File.Exists(guide)) Add(copy,Btn(T("agentsDocs"),delegate { if (!demo) Open(guide); },"Ghost",GlyphOf(0xE8A5)));

        var log = Card(panel,T("agentsLog"),null);
        var lines = demo ? DemoAudit() : AgentStore.AuditTail(home,8);
        if (lines.Count == 0) log.Children.Add(Text(T("agentsLogEmpty"),13,P("Muted")));
        foreach (var line in lines) {
            DateTime at;
            string when = DateTime.TryParse(line.Get("at") as string,CultureInfo.InvariantCulture,DateTimeStyles.AdjustToUniversal | DateTimeStyles.AssumeUniversal,out at)
                ? at.ToLocalTime().ToString("g",locale.Culture) : "";
            string consent = line.Get("consent") as string;
            string said = T("agentsLogLine",when,line.Get("command") as string ?? "",Convert.ToString(line.Get("code"),CultureInfo.InvariantCulture))
                + (consent != null ? " · " + T(consent == "granted" ? "agentsConsentGranted" : consent == "timeout" ? "agentsConsentTimeout" : "agentsConsentRefused") : "");
            var t = Text(said,12.5,P("Muted")); t.FontFamily = Mono; t.Margin = new Thickness(0,2,0,2);
            log.Children.Add(t);
        }
        Add(Actions(log,8),Btn(T("agentsLogFolder"),delegate { if (!demo) { Directory.CreateDirectory(AgentStore.Agent(home)); Reveal(AgentStore.Agent(home)); } },"Ghost",""));
    }
    static List<Dictionary<string,object>> DemoAudit() {
        return new List<Dictionary<string,object>> {
            new Dictionary<string,object> { {"at","2026-12-10T18:42:00Z"}, {"command","bench"}, {"consent","granted"}, {"code",0} },
            new Dictionary<string,object> { {"at","2026-12-10T18:40:00Z"}, {"command","results frames"}, {"code",0} },
            new Dictionary<string,object> { {"at","2026-12-10T18:12:00Z"}, {"command","bench"}, {"consent","refused"}, {"code",7} } };
    }
    internal static string McpConfig(string kind,string cli) {
        string quoted = Files.Json.Serialize(cli);
        if (kind == "claude-code") return "claude mcp add kelvaroq -- \"" + cli + "\" mcp";
        if (kind == "claude-desktop") return "{\n  \"mcpServers\": {\n    \"kelvaroq\": {\n      \"command\": " + quoted + ",\n      \"args\": [\"mcp\"]\n    }\n  }\n}";
        return "{\n  \"name\": \"kelvaroq\",\n  \"transport\": \"stdio\",\n  \"command\": " + quoted + ",\n  \"args\": [\"mcp\"]\n}";
    }

    DispatcherTimer holderTimer;
    string holderSaid;
    void SayHolderEvery() {
        if (demo || holderTimer != null) return;
        holderTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(2) };
        holderTimer.Tick += delegate { Guard(SayHolder); };
        holderTimer.Start();
        Guard(SayHolder);
        Closed += delegate { holderTimer.Stop(); AgentStore.ForgetHolder(home); };
    }
    void SayHolder() {
        string state = CliRun != null ? (CliRun.Agent ? "job" : CliRun.Command) : playing ? (bench != null ? "benchmark" : "playing") : warmGame != null ? "preparing" : "idle";
        var g = playing ? playGame : warmGame ?? current;
        string where = ReopenTarget(page,section);
        string said = state + "|" + (g != null ? g.Title : "") + "|" + where;
        if (said == holderSaid) return;
        holderSaid = said;
        AgentStore.SayHolder(home,CliRun != null ? "cli" : "window",state,g != null && state != "idle" ? g.Title : null,where);
    }

    void AgentRunRequested() {
        string request = AgentStore.Sub(home,AgentStore.RunRequest);
        if (!Confined.FileExists(home,request) || CliRun != null) return;
        try { Confined.Delete(home,request); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        string answer = playing || bench != null || working ? "window_busy" : warmGame != null ? "prep_running" : "yielded";
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"AI agent: a job asked for the launcher; the window " + (answer == "yielded" ? "steps aside" : "stays (" + answer + ")"));
        SayHolder();
        try { Confined.WriteText(home,AgentStore.Sub(home,AgentStore.RunAnswer),answer); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        if (answer == "yielded") { ExitStatus = 0; Close(); }
    }

    internal string agentStopReason;
    internal bool agentStopped, agentReopen;
    void AgentStop(string reason) {
        if (agentStopped) return;
        agentStopped = true; agentStopReason = reason;
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"AI agent: the job stops (" + (reason ?? "stop asked") + ")");
        stoppedByPlayer = true;
        if (bench != null) bench.Stopped = true;
        StopSession();
    }
    void OpenRequested() {
        string request = Path.Combine(home,AgentStore.OpenRequest);
        if (!File.Exists(request) || CliRun == null || !CliRun.Agent) return;
        try { File.Delete(request); } catch (IOException) {} catch (UnauthorizedAccessException) {}
        agentReopen = true;
        if (AgentBanner.AskOpen(prefs.language,agentStep,agentSteps)) AgentStop("player_wants_to_play");
    }
    int agentStep, agentSteps;
    bool CliSteamRequested() {
        if (CliRun == null) return false;
        string request = Path.Combine(home,Product.SteamRequest);
        if (!File.Exists(request)) return true;
        Cli.Say("warning",new Dictionary<string,object> { {"message","a start from Steam: the player plays first, the command stops"}, {"reason_id","player_wants_to_play"} },
            "warning: a start from Steam: the player plays first, the command stops");
        AgentStop("player_wants_to_play");
        if (!playing && warmGame == null) CliEnd(Cli.Interrupted);
        else if (warmGame != null) { warmSkip = true; UpdateWarm(); }
        return true;
    }

    string GamesKey() {
        var gpu = hardware != null ? hardware.Preferred : null;
        string cache = null;
        try { cache = CacheKeeper.Recorded(prefs.ActiveCache); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        return Product.Version + "|" + EngineVersion + "|" + (gpu != null ? gpu.driver : "") + "|" + cache;
    }
    void CountGame(GameEntry g) {
        if (demo || g == null) return;
        string key = GamesKey();
        if (g.gamesKey != key) { g.gamesKey = key; g.gamesSincePrep = 0; }
        g.gamesSincePrep++;
        Persist();
    }
    internal bool FirstAfterPrep(GameEntry g) { return g != null && (g.gamesSincePrep == 0 || g.gamesKey != GamesKey()); }

}
}
