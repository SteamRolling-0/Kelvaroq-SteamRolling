// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;
using System.Reflection;

namespace Kelvaroq {
internal static class GuidesLocal46Checks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("guidesLocal46: " + what); }
    static readonly string[] Linked = {"benchmark","script-hooks","nvidia-profile","recommendations","troubleshooting","crash-reports"};
    internal static void Run() {
        var topics = Guides.Topics.ToList();
        foreach (string topic in Linked.Concat(Guides.MenuPages))
            Need(topics.Contains(topic),"a guide button with no guide: " + topic);
        foreach (string topic in topics)
            foreach (string code in InterfaceLanguages.Bundled) {
                string name = Guides.Name(topic,code), expected = @"docs\" + topic + (code == "fr" ? ".fr.md" : ".md");
                Need(name == expected && GuidesChecks.LocalFile(name),topic + " in " + code + ": " + name + ", the package has " + expected);
            }
        Need(!topics.Contains("mods") && !topics.Contains("release-notes"),"the mods guide and the release notes are files of their own");
        Need(Type.GetType("Kelvaroq.SiteDocs") == null,"no table of the site's pages left");
        var addresses = typeof(Guides).Assembly.GetTypes().Where(t => !t.Name.EndsWith("Checks",StringComparison.Ordinal))
            .SelectMany(t => t.GetFields(BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.DeclaredOnly))
            .Where(f => f.IsLiteral && f.FieldType == typeof(string)).Select(f => new { f, value = (string)f.GetRawConstantValue() })
            .Where(x => x.value != null && x.value.IndexOf("://",StringComparison.Ordinal) >= 0 && !x.value.StartsWith("http://schemas.",StringComparison.Ordinal))
            .Select(x => x.f.DeclaringType.Name + "." + x.f.Name).OrderBy(n => n,StringComparer.Ordinal).ToList();
        Need(addresses.SequenceEqual(new[]{ "Brand.Fluxer", "Brand.Site" }),"the program's web addresses: " + String.Join(", ",addresses));
        Console.WriteLine("guidesLocal46: every guide button a file of the package (" + topics.Count + " topics, French for fr and English for "
            + (InterfaceLanguages.Bundled.Length - 1) + " other languages), the mods guide and the release notes their own files; "
            + "the program's only web addresses kelvaroq.eu's and Fluxer's, for About");
    }
}
}
