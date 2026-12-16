// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;

namespace Kelvaroq {
internal static class AgentsLocal46Checks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("cliAgentsLocal46: " + what); }
    internal static void Run() {
        var probe = AgentPolicy.AvailableProbe;
        string mcp = Environment.GetEnvironmentVariable("KELVAROQ_MCP");
        var lines = new List<string>();
        Cli.Sink = lines.Add; Cli.AsJson = true;
        try {
            AgentPolicy.AvailableProbe = null;
            string build = Product.Tester ? "a tester's build" : "a build without TESTER";
            foreach (string value in new[]{null,"1","0"}) {
                Environment.SetEnvironmentVariable("KELVAROQ_MCP",value);
                Need(AgentPolicy.Available == AgentPolicy.McpEnabled && AgentPolicy.Available == (value != "0"),
                    build + ", KELVAROQ_MCP=" + (value ?? "unset") + ": Available " + AgentPolicy.Available + ", McpEnabled " + AgentPolicy.McpEnabled);
            }
            Environment.SetEnvironmentVariable("KELVAROQ_MCP",null);
            Need(AgentPolicy.Of(new Preferences()).Available && !AgentPolicy.Of(new Preferences()).Enabled,build + ": offered, off for a new player");
            Need(AgentPolicy.Closed(new Preferences()) == Cli.Refused && Cli.LastReason == "agent_disabled",build + ": off, agent_disabled (" + Cli.LastReason + ")");
            Need(AgentPolicy.Closed(new Preferences { agentOn = true }) == Cli.Ok,build + ": turned on, open");
            Environment.SetEnvironmentVariable("KELVAROQ_MCP","0");
            lines.Clear();
            Need(AgentPolicy.Closed(new Preferences { agentOn = true }) == Cli.Refused && Cli.LastReason == "agent_unavailable",build + ": KELVAROQ_MCP=0 closes them");
            var refusal = AgentPolicy.Refusal(AgentPolicy.Of(new Preferences { agentOn = true }),new Hashtable());
            Need(refusal != null && refusal.Item2 == "agent_unavailable" && refusal.Item3 == AgentPolicy.UnavailableMessage,"a job refused with KELVAROQ_MCP=0");
            var said = lines.Count == 1 ? Files.Json.Deserialize<Dictionary<string,object>>(lines[0]) : null;
            Need(said != null && said.Get("reason_id") as string == "agent_unavailable" && said.Get("message") as string == AgentPolicy.UnavailableMessage
                && AgentPolicy.UnavailableMessage.IndexOf("tester",StringComparison.OrdinalIgnoreCase) < 0,"agent_unavailable's message: " + String.Join(" | ",lines));
        } finally {
            Cli.Sink = null; Cli.AsJson = false;
            AgentPolicy.AvailableProbe = probe;
            Environment.SetEnvironmentVariable("KELVAROQ_MCP",mcp);
        }
        Console.WriteLine("cliAgentsLocal46: AI agents offered " + (Product.Tester ? "in a tester's build" : "without TESTER") + " exactly when KELVAROQ_MCP is on (unset, 1, 0), off until the player turns them on, KELVAROQ_MCP=0 closes them without a testers' channel");
    }
}
}
