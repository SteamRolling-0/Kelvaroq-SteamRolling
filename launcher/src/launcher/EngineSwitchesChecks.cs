// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class EngineSwitchesChecks {
    static void Need(bool condition,string detail) {
        if (!condition) throw new InvalidOperationException("engineSwitches: " + detail);
    }
    static ProcessStartInfo Start() {
        var start = new ProcessStartInfo("cmd.exe") { UseShellExecute = false };
        foreach (string key in start.EnvironmentVariables.Keys.Cast<string>().ToList())
            if (key.StartsWith("KELVAROQ_",StringComparison.OrdinalIgnoreCase)) start.EnvironmentVariables.Remove(key);
        return start;
    }
    internal static void Run(string root) {
        var refused = new List<string>();
        var names = EngineSwitches.Parse("KELVAROQ_TERRAIN_EXECZ=0\r\nKELVAROQ_LONGSESSION_FIX=0\n\nKELVAROQ_TERRAIN_EXECZ=0\n" +
            "KELVAROQ_DLSS_MOTION_LIGHTING=1\nKELVAROQ_VRAM_AUTO_HEADROOM = 0\n\"KELVAROQ_DLSS_CONTINUOUS_HISTORY=0\"\nkelvaroq_shader_gate=0\n" +
            "OTHER_SWITCH=0\nKELVAROQ_SHADER_GATE=0 # off\n KELVAROQ_SMALL_PROFILE=0\nKELVAROQ_X=",refused);
        Need(names.SequenceEqual(new[]{"KELVAROQ_TERRAIN_EXECZ","KELVAROQ_LONGSESSION_FIX"}),"accepted " + String.Join(",",names));
        Need(refused.Count == 8,"set aside " + refused.Count);
        Need(EngineSwitches.Parse("",null).Count == 0 && EngineSwitches.Parse(null,null).Count == 0,"empty");

        string dir = Path.Combine(root,"engine-switches");
        Directory.CreateDirectory(dir);
        try {
            var start = Start();
            Need(EngineSwitches.Apply(start,dir,new List<string>()).Count == 0,"absent file");
            File.WriteAllText(EngineSwitches.PathIn(dir),"KELVAROQ_TERRAIN_EXECZ=0\nKELVAROQ_LONGSESSION_FIX=0\nKELVAROQ_DLSS_MOTION_LIGHTING=1\n");
            start = Start();
            start.EnvironmentVariables["KELVAROQ_LONGSESSION_FIX"] = "1";
            var set = EngineSwitches.Apply(start,dir,new List<string>());
            Need(set.SequenceEqual(new[]{"KELVAROQ_TERRAIN_EXECZ"}),"set " + String.Join(",",set));
            Need(start.EnvironmentVariables["KELVAROQ_TERRAIN_EXECZ"] == "0","off");
            Need(start.EnvironmentVariables["KELVAROQ_LONGSESSION_FIX"] == "1","player first");
            Need(String.IsNullOrEmpty(start.EnvironmentVariables["KELVAROQ_DLSS_MOTION_LIGHTING"]),"never on");
            File.WriteAllText(EngineSwitches.PathIn(dir),"KELVAROQ_DIRECT_BINDINGS=0\nKELVAROQ_SEND_EARLY=0\n");
            var game = Start();
            EngineSwitches.ForGame(game,dir);
            var preparation = Start();
            Precompile.PreparationSwitches(preparation,dir);
            Need(preparation.EnvironmentVariables["KELVAROQ_DIRECT_BINDINGS"] == "0" && preparation.EnvironmentVariables["KELVAROQ_SEND_EARLY"] == "0",
                "the preparation takes the file");
            Need(new[]{"KELVAROQ_DIRECT_BINDINGS","KELVAROQ_SEND_EARLY"}.All(k => preparation.EnvironmentVariables[k] == game.EnvironmentVariables[k]),
                "the preparation as the game");
            string saved = Environment.GetEnvironmentVariable("KELVAROQ_LAUNCHER_MINIMIZE");
            try {
                File.WriteAllText(EngineSwitches.PathIn(dir),"KELVAROQ_LAUNCHER_MINIMIZE=0\n");
                Environment.SetEnvironmentVariable("KELVAROQ_LAUNCHER_MINIMIZE",null);
                Need(EngineSwitches.OffForLauncher("KELVAROQ_LAUNCHER_MINIMIZE",dir),"launcher switch off from the file");
                Environment.SetEnvironmentVariable("KELVAROQ_LAUNCHER_MINIMIZE","1");
                Need(!EngineSwitches.OffForLauncher("KELVAROQ_LAUNCHER_MINIMIZE",dir),"launcher switch: the environment first");
                Environment.SetEnvironmentVariable("KELVAROQ_LAUNCHER_MINIMIZE",null);
                Need(!EngineSwitches.OffForLauncher("KELVAROQ_SHADER_GATE",dir),"launcher switch: only the names the file holds");
            } finally { Environment.SetEnvironmentVariable("KELVAROQ_LAUNCHER_MINIMIZE",saved); }
            File.Delete(EngineSwitches.PathIn(dir));
            Directory.CreateDirectory(EngineSwitches.PathIn(dir));
            start = Start();
            Need(EngineSwitches.Apply(start,dir,new List<string>()).Count == 0,"unreadable file");
        } finally {
            try { Directory.Delete(dir,true); } catch (IOException) { } catch (UnauthorizedAccessException) { }
        }
        Need(Product.EngineSwitchesForGames,"wired into the games' start");
        Console.WriteLine("engineSwitches: off only, player first, absent or unreadable ignored, games and preparation, launcher minimize");
    }
}
}
