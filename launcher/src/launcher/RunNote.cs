// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;

namespace Kelvaroq {
internal static class RunNote {
    internal const string FileName = "bench-note.json", Format = "kelvaroq-bench-note";
    internal const int Most = 500, Lines = 4;

    internal static string Home(string folder) {
        if (String.IsNullOrEmpty(folder)) return folder;
        int k;
        return Benchmark.SessionOf(folder,out k) ?? BenchConfigs.SessionOf(folder,out k) ?? folder;
    }
    internal static string Bound(string text) {
        if (String.IsNullOrEmpty(text)) return "";
        string s = text.Replace("\r\n","\n").Replace('\r','\n');
        s = new string(s.Select(c => c == '\n' ? c : Char.IsControl(c) || CharUnicodeInfo.GetUnicodeCategory(c) == UnicodeCategory.Format ? ' ' : c).ToArray());
        var lines = s.Split('\n').Select(l => l.Trim()).Where(l => l.Length > 0).Take(Lines).ToList();
        s = String.Join("\n",lines);
        if (s.Length > Most) s = s.Substring(0,Char.IsHighSurrogate(s[Most - 1]) ? Most - 1 : Most).TrimEnd();
        return s;
    }
    internal static string Read(string folder) {
        if (String.IsNullOrEmpty(folder)) return null;
        var doc = Benchmark.ReadJson(Path.Combine(folder,FileName));
        if (doc == null || doc.Get("format") as string != Format) return null;
        string text = Bound(doc.Get("text") as string);
        return text.Length > 0 ? text : null;
    }
    internal static void Write(string folder,string text) {
        if (String.IsNullOrEmpty(folder)) return;
        string path = Path.Combine(folder,FileName), kept = Bound(text);
        if (kept.Length == 0) { if (File.Exists(path)) File.Delete(path); return; }
        Files.WriteAtomic(path,Files.Json.Serialize(new Dictionary<string,object> { {"format",Format}, {"version",1}, {"text",kept},
            {"updated_utc",DateTime.UtcNow.ToString("o",CultureInfo.InvariantCulture)} }));
    }
    internal static string OneLine(string note) { return String.Join(" · ",Bound(note).Split('\n').Where(l => l.Length > 0)); }

    internal static DiagnosticPrivacy Privacy() {
        string profile = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        if (String.IsNullOrEmpty(profile)) profile = Environment.GetEnvironmentVariable("USERPROFILE");
        return new DiagnosticPrivacy(profile,Environment.UserName,Environment.MachineName);
    }
}
}
