// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    Border CardDiagnosticsCost() { return Badge(T("cardDiagnosticsCost"),P("Field"),P("Muted")); }

    internal static void CardDiag46Checks(string home) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("cardDiag46: " + what); };
        var english = new Locale("en");
        foreach (string code in Locale.Codes) {
            var own = new Locale(code);
            need(own.Code == code,code + ": its own file (" + own.Code + ")");
            foreach (string key in new[]{ "cardDiagnosticsCost", "cardDiagnosticsHint" }) {
                string text = own.Strings.ContainsKey(key) ? own.Strings[key] : null;
                need(!String.IsNullOrWhiteSpace(text) && text == text.Trim() && text.IndexOf('{') < 0,code + ": " + key + " in its own file");
                need(code == "en" || text != english.Strings[key],code + ": " + key + " translated");
            }
            need(own.Strings["cardDiagnosticsCost"].Length <= 40,code + ": the cost tag short");
        }

        foreach (string code in Locale.Codes) {
            var p = new Preferences { onboarded = true, language = code };
            var shell = new Shell(home,p,true);
            shell.settingsOpen.Add(TracesFold);
            shell.lastPageFailure = null;
            var panel = new StackPanel();
            shell.BuildSection("diagnostics",panel);
            need(shell.lastPageFailure == null,code + ": Diagnostics built" + (shell.lastPageFailure == null ? "" : ": " + shell.lastPageFailure.Message));
            var texts = LogicalTexts(panel).ToList();
            string label = shell.T("cardDiagnostics"), tag = shell.T("cardDiagnosticsCost").ToUpper(shell.locale.Culture);
            int at = texts.IndexOf(label);
            need(at >= 0 && texts.Contains(shell.T("cardDiagnosticsHint")),code + ": the row, its label and its line");
            var labelBlock = Logical(panel).OfType<TextBlock>().FirstOrDefault(t => t.Text == label);
            var tagBlock = Logical(panel).OfType<TextBlock>().FirstOrDefault(t => t.Text == tag);
            need(labelBlock != null && tagBlock != null && labelBlock.Parent is WrapPanel && tagBlock.Parent is Border
                && ((Border)tagBlock.Parent).Parent == labelBlock.Parent,code + ": the cost tag beside the label");
        }

        var prefs = new Preferences { cardDiagnostics = true };
        bool clean = Product.CleanEngineEnvironment;
        try {
            Product.CleanEngineEnvironment = true;
            need(!Product.SpendCardDiagnostics(prefs) && prefs.cardDiagnostics,"an agent's start spends nothing");
            Product.CleanEngineEnvironment = false;
            var first = new ProcessStartInfo();
            foreach (string name in Product.CardDiagnosticVariables) first.EnvironmentVariables.Remove(name);
            Product.ApplyCardDiagnostics(first,prefs,false);
            need(Product.CardDiagnosticVariables.All(n => first.EnvironmentVariables[n] == "1"),"the game's start given the variables");
            need(Product.SpendCardDiagnostics(prefs) && !prefs.cardDiagnostics,"the switch back to off once given");
            var next = new ProcessStartInfo();
            foreach (string name in Product.CardDiagnosticVariables) next.EnvironmentVariables.Remove(name);
            Product.ApplyCardDiagnostics(next,prefs,false);
            need(Product.CardDiagnosticVariables.All(n => !next.EnvironmentVariables.ContainsKey(n)) && !Product.SpendCardDiagnostics(prefs),"the next start: nothing");
        } finally { Product.CleanEngineEnvironment = clean; }
        Console.WriteLine("cardDiag46: the cost tag and the next-game line in " + Locale.Codes.Length + " languages, the tag beside the label in Diagnostics,"
            + " one game given the variables then the switch off, an agent's start untouched");
    }

    internal static void MarkersLoss46Checks(string home) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("markersLoss46: " + what); };
        string h = Path.Combine(home,"markers46");
        if (Directory.Exists(h)) Directory.Delete(h,true);
        Directory.CreateDirectory(h);
        Func<bool,ProcessStartInfo> launch = lost => {
            var s = new ProcessStartInfo(); s.EnvironmentVariables.Remove(Product.GpuMarkersVariable);
            Product.ApplyMarkersAfterLoss(s,lost);
            return s;
        };
        bool running = false;
        GpuMarkers.EngineProbe = () => running;
        try {
            need(!MarkersAfterLoss(h) && !launch(MarkersAfterLoss(h)).EnvironmentVariables.ContainsKey(Product.GpuMarkersVariable),"K1 no mark: nothing");
            File.WriteAllText(Path.Combine(h,RunningMark),"unix time 1796851200, process 12345, kelvaroq 0.3.1\n");
            need(UnfinishedSession(h) != null,"K1 the unclean end read");
            need(!MarkersAfterLoss(h) && !launch(MarkersAfterLoss(h)).EnvironmentVariables.ContainsKey(Product.GpuMarkersVariable),
                "K1 an unclean end alone turns the markers on");
            File.WriteAllText(Path.Combine(h,LostCardMark),"unix time 1796851931, kelvaroq 0.3.1\n");
            need(LostCardSession(h) == "unix time 1796851931, kelvaroq 0.3.1" && MarkersAfterLoss(h),"K2 the lost card's mark read");
            need(launch(MarkersAfterLoss(h)).EnvironmentVariables[Product.GpuMarkersVariable] == "1","K2 the markers on after a lost card");
            var set = new ProcessStartInfo(); set.EnvironmentVariables[Product.GpuMarkersVariable] = "0";
            Product.ApplyMarkersAfterLoss(set,MarkersAfterLoss(h));
            need(set.EnvironmentVariables[Product.GpuMarkersVariable] == "0","K2 a value set beforehand stays");
            running = true;
            need(!MarkersAfterLoss(h),"K3 an engine running: its own session's mark");
            running = false;
            bool clean = Product.CleanEngineEnvironment;
            try {
                Product.CleanEngineEnvironment = true;
                need(!launch(MarkersAfterLoss(h)).EnvironmentVariables.ContainsKey(Product.GpuMarkersVariable),"K3 never for an agent's measure");
            } finally { Product.CleanEngineEnvironment = clean; }
            File.Delete(Path.Combine(h,LostCardMark));
            need(!MarkersAfterLoss(h) && File.Exists(Path.Combine(h,RunningMark)),"K3 the mark taken by the next session: one session");
        } finally { GpuMarkers.EngineProbe = null; }
        Console.WriteLine("markersLoss46: nothing without a mark nor after an unclean end alone; on after a lost card, a set value kept; one session; never for an agent");
    }
}

internal static class AgentSwitches46Checks {
    internal static void Run(string root) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("agentSwitches46: " + what); };
        string dir = Path.Combine(root,"agent-switches46");
        if (Directory.Exists(dir)) Directory.Delete(dir,true);
        Directory.CreateDirectory(dir);
        File.WriteAllText(EngineSwitches.PathIn(dir),"KELVAROQ_SMALL_CARD_STREAM=0\nKELVAROQ_SEND_EARLY=0\n");
        bool clean = Product.CleanEngineEnvironment;
        try {
            Product.CleanEngineEnvironment = true;
            var agent = new ProcessStartInfo();
            agent.EnvironmentVariables["KELVAROQ_SEND_EARLY"] = "1";
            agent.EnvironmentVariables["KELVAROQ_GPU_MARKERS"] = "1";
            agent.EnvironmentVariables["KELVAROQ_PROFILE_DIR"] = dir;
            AgentPolicy.CleanStart(agent);
            if (Product.EngineSwitchesForGames) EngineSwitches.ForGame(agent,dir);
            need(agent.EnvironmentVariables["KELVAROQ_SMALL_CARD_STREAM"] == "0" && agent.EnvironmentVariables["KELVAROQ_SEND_EARLY"] == "0",
                "A1 the file's switches on an agent's start");
            need(!agent.EnvironmentVariables.ContainsKey("KELVAROQ_GPU_MARKERS") && agent.EnvironmentVariables["KELVAROQ_PROFILE_DIR"] == dir,
                "A1 the PC's other variables cleaned, the kept ones kept");
            var preparation = new ProcessStartInfo();
            preparation.EnvironmentVariables.Remove("KELVAROQ_SMALL_CARD_STREAM"); preparation.EnvironmentVariables.Remove("KELVAROQ_SEND_EARLY");
            Precompile.PreparationSwitches(preparation,dir);
            need(preparation.EnvironmentVariables["KELVAROQ_SMALL_CARD_STREAM"] == "0" && preparation.EnvironmentVariables["KELVAROQ_SEND_EARLY"] == "0",
                "A2 an agent's preparation as its game");
            Product.CleanEngineEnvironment = false;
            var player = new ProcessStartInfo();
            player.EnvironmentVariables["KELVAROQ_SEND_EARLY"] = "1";
            player.EnvironmentVariables.Remove("KELVAROQ_SMALL_CARD_STREAM");
            EngineSwitches.ForGame(player,dir);
            need(player.EnvironmentVariables["KELVAROQ_SEND_EARLY"] == "1" && player.EnvironmentVariables["KELVAROQ_SMALL_CARD_STREAM"] == "0","A3 a player's game, the player first");
        } finally {
            Product.CleanEngineEnvironment = clean;
            try { Directory.Delete(dir,true); } catch (IOException) { } catch (UnauthorizedAccessException) { }
        }
        Console.WriteLine("agentSwitches46: an agent's game and preparation take engine-switches.txt after the PC's KELVAROQ_ variables are cleaned; a player's as before");
    }
}

internal static class DiagDred46Checks {
    internal static void Run(string root) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("diagDred46: " + what); };
        string dir = Path.Combine(root,"diag-dred46");
        if (Directory.Exists(dir)) Directory.Delete(dir,true);
        Directory.CreateDirectory(dir);
        File.WriteAllText(EngineSwitches.PathIn(dir),Product.DredVariable + "=0\n" + Product.GpuMarkersVariable + "=0\n");
        Func<ProcessStartInfo> fresh = () => {
            var start = new ProcessStartInfo("cmd.exe") { UseShellExecute = false };
            foreach (string key in start.EnvironmentVariables.Keys.Cast<string>().ToList())
                if (key.StartsWith("KELVAROQ_",StringComparison.OrdinalIgnoreCase)) start.EnvironmentVariables.Remove(key);
            return start;
        };
        Func<ProcessStartInfo,string,string> value = (start,name) => start.EnvironmentVariables[name] ?? "unset";
        bool clean = Product.CleanEngineEnvironment;
        try {
            Product.CleanEngineEnvironment = false;
            var asked = fresh();
            Product.CardDiagnosticsThenSwitches(asked,new Preferences { cardDiagnostics = true },dir);
            need(value(asked,Product.DredVariable) == "1" && value(asked,Product.GpuMarkersVariable) == "1",
                "D1 diagnostics asked, the file turning DRED off: DRED=" + value(asked,Product.DredVariable) + ", markers=" + value(asked,Product.GpuMarkersVariable));
            var plain = fresh();
            Product.CardDiagnosticsThenSwitches(plain,new Preferences { cardDiagnostics = false },dir);
            need(value(plain,Product.DredVariable) == "0" && value(plain,Product.GpuMarkersVariable) == "0",
                "D2 not asked: DRED=" + value(plain,Product.DredVariable) + ", markers=" + value(plain,Product.GpuMarkersVariable));
            Product.CleanEngineEnvironment = true;
            var agent = fresh();
            Product.CardDiagnosticsThenSwitches(agent,new Preferences { cardDiagnostics = true },dir);
            need(value(agent,Product.DredVariable) == "0" && value(agent,Product.GpuMarkersVariable) == "0",
                "D3 an agent's start: DRED=" + value(agent,Product.DredVariable) + ", markers=" + value(agent,Product.GpuMarkersVariable));
        } finally {
            Product.CleanEngineEnvironment = clean;
            try { Directory.Delete(dir,true); } catch (IOException) { } catch (UnauthorizedAccessException) { }
        }
        Console.WriteLine("diagDred46: the player's detailed card diagnostics before the package's switches: DRED=1 when asked, the file's 0 otherwise and for an agent");
    }
}
}
