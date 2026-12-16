// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class EngineSwitches {
    internal const string FileName = "engine-switches.txt";
    static readonly Regex Off = new Regex(@"^KELVAROQ_[A-Z0-9_]+=0$", RegexOptions.CultureInvariant);

    internal static string PathIn(string engineFolder) { return Path.Combine(engineFolder,FileName); }

    internal static List<string> Parse(string text,List<string> refused) {
        var names = new List<string>();
        if (String.IsNullOrEmpty(text)) return names;
        foreach (string raw in text.Split('\n')) {
            string line = raw.EndsWith("\r") ? raw.Substring(0,raw.Length - 1) : raw;
            if (line.Length == 0) continue;
            if (Off.IsMatch(line)) {
                string name = line.Substring(0,line.Length - 2);
                if (!names.Contains(name)) names.Add(name);
            } else if (refused != null) refused.Add(line);
        }
        return names;
    }

    internal static string Read(string path) {
        try { return File.Exists(path) ? File.ReadAllText(path) : null; }
        catch (Exception e) {
            if (e is IOException || e is UnauthorizedAccessException || e is NotSupportedException || e is ArgumentException) return null;
            throw;
        }
    }

    internal static List<string> Apply(ProcessStartInfo start,string engineFolder,List<string> refused) {
        var set = new List<string>();
        foreach (string name in Parse(Read(PathIn(engineFolder)),refused)) {
            if (!String.IsNullOrEmpty(start.EnvironmentVariables[name])) continue;
            start.EnvironmentVariables[name] = "0";
            set.Add(name);
        }
        return set;
    }

    internal static bool OffForLauncher(string name,string engineFolder) {
        if (!String.IsNullOrEmpty(Environment.GetEnvironmentVariable(name))) return false;
        return Parse(Read(PathIn(engineFolder)),null).Contains(name);
    }

    internal static void ForGame(ProcessStartInfo start,string engineFolder) {
        var refused = new List<string>();
        var set = Apply(start,engineFolder,refused);
        if (!Diagnostics.Enabled) return;
        foreach (string line in refused)
            Diagnostics.LauncherLog(LogFiles.Folder,"Engine switches: line set aside: " + (line.Length > 80 ? line.Substring(0,80) + "…" : line));
        if (set.Count > 0) Diagnostics.LauncherLog(LogFiles.Folder,"Engine switches: off " + String.Join(", ",set));
    }
}
}
