// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal enum DefenderState { Unknown, Active, Inactive }
internal enum DefenderOutcome { Done, Refused, Failed, Invalid }

internal static class DefenderExclusion {
    internal static readonly string[] Names = { "series-x", "series-s", "shared", "shaders" };
    internal static readonly string[] Consoles = { "series-x", "series-s" };
    static readonly string[] Programs = { ".exe", ".dll", ".sys", ".com", ".scr", ".msi", ".bat", ".cmd", ".ps1", ".vbs", ".js", ".lnk" };
    const int Declined = 1223;

    internal static bool Dangerous(string path) {
        return path.Any(c => c < 32 || c == 127 || "\"'`$;&|<>%^*?[]".IndexOf(c) >= 0 || (c >= '‘' && c <= '‟'));
    }
    static string Canonical(string path) {
        string full = Path.GetFullPath(path);
        return full.Length > 3 ? full.TrimEnd('\\') : full;
    }
    internal static string Shape(string root,string path) {
        if (String.IsNullOrWhiteSpace(root) || String.IsNullOrWhiteSpace(path)) return "empty";
        if (Dangerous(root) || Dangerous(path)) return "characters";
        string r, p;
        try { r = Canonical(root); p = Canonical(path); }
        catch (Exception e) {
            if (e is ArgumentException || e is NotSupportedException || e is PathTooLongException || e is System.Security.SecurityException) return "invalid";
            throw;
        }
        if (Dangerous(r) || Dangerous(p)) return "characters";
        string extension = Path.GetExtension(p);
        if (Programs.Any(x => String.Equals(x,extension,StringComparison.OrdinalIgnoreCase))) return "executable";
        if (r.StartsWith(@"\\",StringComparison.Ordinal) || p.StartsWith(@"\\",StringComparison.Ordinal) || r.Length < 3 || r[1] != ':') return "network";
        string parent = Path.GetDirectoryName(p);
        if (parent == null || !String.Equals(Canonical(parent),r,StringComparison.OrdinalIgnoreCase)) return "outside";
        if (!Names.Any(n => String.Equals(n,Path.GetFileName(p),StringComparison.OrdinalIgnoreCase))) return "outside";
        return null;
    }
    internal static string Refusal(string root,string path) {
        string shape = Shape(root,path);
        if (shape != null) return shape;
        try {
            if (!Directory.Exists(path)) return "missing";
            if ((File.GetAttributes(Canonical(path)) & FileAttributes.ReparsePoint) != 0) return "link";
            if ((File.GetAttributes(Canonical(root)) & FileAttributes.ReparsePoint) != 0) return "link";
        } catch (Exception e) {
            if (e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is NotSupportedException) return "invalid";
            throw;
        }
        return null;
    }
    internal static List<string> Folders(string root,bool create) {
        var found = new List<string>();
        if (String.IsNullOrWhiteSpace(root)) return found;
        try {
            if (create && Directory.Exists(root))
                foreach (string name in Consoles) {
                    string folder = Path.Combine(root,name);
                    if (Shape(root,folder) == null && !Directory.Exists(folder) && !File.Exists(folder)) Directory.CreateDirectory(folder);
                }
            foreach (string name in Names) {
                string folder = Path.Combine(root,name);
                if (Refusal(root,folder) == null) found.Add(Canonical(folder));
            }
        } catch (Exception e) {
            if (!(e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is NotSupportedException)) throw;
        }
        return found;
    }
    internal static List<string> Recorded(string root,List<string> folders) {
        if (folders == null || String.IsNullOrWhiteSpace(root)) return null;
        var kept = folders.Where(f => f != null && Shape(root,f) == null).Select(Canonical).Distinct(StringComparer.OrdinalIgnoreCase).ToList();
        return kept.Count == 0 ? null : kept;
    }

    internal static string Script(bool add,IEnumerable<string> folders) {
        var list = folders.ToList();
        if (list.Count == 0) throw new ArgumentException("no folder");
        var text = new StringBuilder("$ErrorActionPreference='Stop';try{");
        foreach (string folder in list) {
            if (Dangerous(folder)) throw new ArgumentException("dangerous path");
            text.Append(add ? "Add-MpPreference" : "Remove-MpPreference").Append(" -ExclusionPath '").Append(folder).Append("';");
        }
        return text.Append("}catch{exit 1};exit 0").ToString();
    }
    internal static DefenderOutcome Change(bool add,string root,IEnumerable<string> wanted,Func<string,string,int> elevate,out List<string> done) {
        done = null;
        var list = (wanted ?? new string[0]).ToList();
        if (list.Count == 0) return DefenderOutcome.Invalid;
        foreach (string folder in list)
            if ((add ? Refusal(root,folder) : Shape(root,folder)) != null) return DefenderOutcome.Invalid;
        list = list.Select(Canonical).Distinct(StringComparer.OrdinalIgnoreCase).ToList();
        int code;
        try { code = elevate(WindowsPowerShell.Executable,WindowsPowerShell.Arguments(Script(add,list))); }
        catch (Win32Exception e) { return e.NativeErrorCode == Declined ? DefenderOutcome.Refused : DefenderOutcome.Failed; }
        if (code != 0) return DefenderOutcome.Failed;
        done = list;
        return DefenderOutcome.Done;
    }
    internal static DefenderState Parse(string output) {
        if (String.IsNullOrWhiteSpace(output)) return DefenderState.Unknown;
        var service = Regex.Match(output,"\"AMServiceEnabled\"\\s*:\\s*(true|false)",RegexOptions.IgnoreCase);
        var realTime = Regex.Match(output,"\"RealTimeProtectionEnabled\"\\s*:\\s*(true|false)",RegexOptions.IgnoreCase);
        if (!service.Success || !realTime.Success) return DefenderState.Unknown;
        bool a = service.Groups[1].Value.ToLowerInvariant() == "true", b = realTime.Groups[1].Value.ToLowerInvariant() == "true";
        return a && b ? DefenderState.Active : DefenderState.Inactive;
    }
    internal static DefenderState Read() {
        if (Product.TestHeadless) return DefenderState.Unknown;
        try {
            var start = new ProcessStartInfo(WindowsPowerShell.Executable,"-NoProfile -NonInteractive -Command \"Get-MpComputerStatus | Select-Object AMServiceEnabled,RealTimeProtectionEnabled | ConvertTo-Json -Compress\"") {
                UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true,
                StandardOutputEncoding = Encoding.UTF8, WorkingDirectory = Environment.SystemDirectory };
            using (var p = Process.Start(start)) {
                var output = p.StandardOutput.ReadToEndAsync();
                p.StandardError.ReadToEndAsync();
                if (!p.WaitForExit(15000)) {
                    try { p.Kill(); } catch (InvalidOperationException) {} catch (Win32Exception) {}
                    return DefenderState.Unknown;
                }
                return p.ExitCode == 0 ? Parse(output.Result) : DefenderState.Unknown;
            }
        } catch (Exception e) {
            if (e is Win32Exception || e is InvalidOperationException || e is IOException) return DefenderState.Unknown;
            throw;
        }
    }
}
}
