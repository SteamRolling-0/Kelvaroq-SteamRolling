// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;

namespace Kelvaroq {
internal static class StartObstacle {
    internal enum Act { None, Reveal, WindowsUpdate, PerformanceOptions, Report }

    internal sealed class Finding {
        internal HardwareCheck Check;
        internal Act Action;
        internal string Target, Drive;
        internal DateTime? EngineAt;
        internal readonly List<HardwareCheck> Unmeasured = new List<HardwareCheck>();
    }

    static readonly string[] Refusals = { "preflight", "windows", "gpu", "disk" };
    static readonly string[] Blocking = { "preflight", "commit", "disk", "systemDisk" };
    static readonly string[] Measured = { "windows", "gpu", "disk", "commit", "systemDisk" };

    internal static Finding Find(IEnumerable<HardwareCheck> checks,string cacheFolder,string systemDrive,DateTime? engineAt) {
        var rows = (checks ?? Enumerable.Empty<HardwareCheck>()).Where(c => c != null).ToList();
        var found = new Finding { EngineAt = engineAt };
        int best = Int32.MaxValue;
        foreach (var c in rows) {
            int rank = Rank(c);
            if (rank < best) { best = rank; found.Check = c; }
        }
        found.Unmeasured.AddRange(rows.Where(c => c.State == CheckState.Unknown && Measured.Contains(c.Key)));
        var check = found.Check;
        if (check == null) { found.Action = Act.Report; return found; }
        switch (check.Key) {
            case "disk":
                found.Action = Act.Reveal; found.Target = cacheFolder; found.Drive = StaleSpace.Root(cacheFolder);
                if (found.Target == null) found.Action = Act.None;
                break;
            case "systemDisk":
                string drive = String.IsNullOrEmpty(systemDrive) ? "C:" : systemDrive.TrimEnd('\\');
                found.Action = Act.Reveal; found.Target = drive + "\\"; found.Drive = drive;
                break;
            case "windows":
                found.Action = Act.WindowsUpdate;
                break;
            case "preflight":
                found.Action = check.State == CheckState.Fail ? Act.None : Act.WindowsUpdate;
                break;
            case "commit":
                found.Action = Act.PerformanceOptions;
                break;
            default:
                found.Action = Act.None;
                break;
        }
        return found;
    }
    static int Rank(HardwareCheck c) {
        if (c.State == CheckState.Fail) {
            int at = Array.IndexOf(Refusals,c.Key);
            return at >= 0 ? at : Refusals.Length;
        }
        if (c.State == CheckState.Warn) {
            int at = Array.IndexOf(Blocking,c.Key);
            return at >= 0 ? Refusals.Length + 1 + at : Int32.MaxValue;
        }
        return Int32.MaxValue;
    }

    internal sealed class Said {
        internal string Title, Measure, Advice, Action, Engine, Unmeasured;
    }
    internal static Said Words(Finding f,Locale l,Func<DateTime,string> ago) {
        var said = new Said();
        var c = f.Check;
        if (c == null) said.Title = l.T("diagNone");
        else if (c.Key == "preflight") said.Title = c.State == CheckState.Fail ? l.T("diagEngineRefused") : c.Value;
        else {
            string key = TitleKey(c);
            said.Title = key != null ? l.T(key) : c.Label;
            said.Measure = String.IsNullOrEmpty(c.Value) ? null : c.Value;
        }
        if (c != null && !String.IsNullOrEmpty(c.Advice)) said.Advice = c.Advice;
        string action = ActionKey(f.Action);
        if (action != null) said.Action = l.T(action);
        said.Engine = f.EngineAt.HasValue ? l.T("diagEngineAt",ago(f.EngineAt.Value)) : l.T("diagEngineNever");
        if (f.Unmeasured.Count > 0) said.Unmeasured = l.T("diagUnmeasured",String.Join(", ",f.Unmeasured.Select(u => u.Label)));
        return said;
    }
    static string TitleKey(HardwareCheck c) {
        switch (c.Key) {
            case "windows": return "diagWindowsOld";
            case "gpu": return "diagGpuMissing";
            case "disk": return c.State == CheckState.Fail ? "diagCacheFull" : "diagCacheLow";
            case "systemDisk": return "diagSystemLow";
            case "commit": return "diagCommitShort";
            default: return null;
        }
    }
    internal static string ActionKey(Act action) {
        switch (action) {
            case Act.Reveal: return "diagOpenLocation";
            case Act.WindowsUpdate: return "diagWindowsUpdate";
            case Act.PerformanceOptions: return "diagPerformanceOptions";
            case Act.Report: return "diagReport";
            default: return null;
        }
    }
    internal static string Spoken(Said said) {
        var parts = new[]{ said.Title, said.Measure, said.Advice, said.Action, said.Engine, said.Unmeasured }
            .Where(p => !String.IsNullOrEmpty(p)).Select(p => p.Trim().TrimEnd('.'));
        return String.Join(". ",parts) + ".";
    }
}
}
