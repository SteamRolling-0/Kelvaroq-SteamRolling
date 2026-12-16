// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Kelvaroq {
internal static class CliChangelog {
    internal const string Variable = "KELVAROQ_CLI_CHANGELOG";
    internal static bool Enabled { get { return Product.Enabled(Variable); } }
    internal static readonly string Usage = "kelvaroq-cli changelog [version] [--lang " + String.Join("|",Locale.Codes) + "] [--json]";
    internal static readonly string[] Options = {"--lang","--json","--help","-h","--origin","--owner"};
    internal static readonly string[] Keys = {"event","schema","command","version","date","language","groups"};
    internal static readonly string[] ResultKeys = {"event","schema","command","version"};

    internal static string Help(string lang) {
        if (!Enabled) return "";
        string description = lang == "fr"
            ? "Notes hors ligne de la version indiquée ou installée. Si la version installée manque, affiche la dernière en cache."
            : "Offline notes for the specified or installed version. If the installed version is missing, show the latest cached release.";
        if (lang != "en" && lang != "fr" && Locale.Codes.Contains(lang)) {
            var locale = new Locale(lang);
            description = locale.T("releaseNotes") + " (" + locale.T("offline") + ")";
        }
        return "  " + Usage + Environment.NewLine + "      " + description + Environment.NewLine;
    }

    static ChangelogRelease Select(ChangelogFile file,string requested) {
        string version = requested ?? Product.Version;
        var exact = file.releases.FirstOrDefault(r => r.version == version);
        return exact ?? (requested == null ? file.releases.FirstOrDefault() : null);
    }

    static string Line(string value) {
        string text = ProblemNotes.Mask(value);
        if (text.Contains("\\") || text.Contains("/")) return null;
        return Changelog.Fit(new string(text.Select(c => Char.IsControl(c) || Char.GetUnicodeCategory(c) == UnicodeCategory.Format
            || c == '\u2028' || c == '\u2029' ? ' ' : c).ToArray()).Trim());
    }

    internal static int Run(Cli.Request request,string home,Preferences prefs) {
        string reason;
        var file = Changelog.Cached(home,Preferences.PreviewChannel(prefs.channel),out reason);
        if (file == null) {
            if (reason == "not_found") return Cli.Fail(Cli.NoGame,reason,"no cached release notes");
            return Cli.Fail(Cli.Refused,reason,"cannot verify cached release notes for this channel");
        }
        var release = Select(file,request.Words.FirstOrDefault());
        if (release == null) return Cli.Fail(Cli.NoGame,"not_found","release not in the cache");
        if (ReleaseNumber.Parse(release.version) == null) return Cli.Fail(Cli.Refused,"bad_id","invalid cached release number");

        var locale = new Locale(request.Lang ?? prefs.language);
        var notes = Changelog.In(release.notes,request.Lang ?? locale.Code);
        if (notes == null) return Cli.Fail(Cli.NoGame,"not_found","no notes for this release");
        string language = release.notes.First(p => p.Value == notes).Key;
        if (!Locale.Codes.Contains(language)) language = "und";
        DateTime parsed;
        string date = DateTime.TryParseExact(release.date,"yyyy-MM-dd",CultureInfo.InvariantCulture,DateTimeStyles.None,out parsed)
            ? release.date : null;
        var groups = new Dictionary<string,List<string>>();
        var lines = new List<string> { release.version + "  " + (date ?? "-") + "  " + language };
        foreach (string group in Changelog.Groups) {
            var items = notes.Group(group) ?? new List<string>();
            var kept = items.Select(Line).Where(s => !String.IsNullOrEmpty(s)).ToList();
            groups[group] = kept;
            if (kept.Count == 0) continue;
            lines.Add(locale.T("newsGroup_" + group));
            lines.AddRange(kept.Select(s => "- " + s));
        }
        if (lines.Count == 1) return Cli.Fail(Cli.NoGame,"not_found","no notes for this release");
        Cli.Say("changelog",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","changelog"},
            {"version",release.version}, {"date",date}, {"language",language}, {"groups",groups} },String.Join(Environment.NewLine,lines));
        Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","changelog"}, {"version",release.version} },null);
        return Cli.Ok;
    }
}
}
