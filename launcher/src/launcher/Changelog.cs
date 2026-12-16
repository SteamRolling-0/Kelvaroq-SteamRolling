// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;

namespace Kelvaroq {
internal sealed class ChangelogFile {
    public string format { get; set; }
    public int version { get; set; }
    public string product { get; set; }
    public string channel { get; set; }
    public string generated { get; set; }
    public List<ChangelogRelease> releases { get; set; }
    internal readonly List<string> SetAside = new List<string>();
}
internal sealed class ChangelogRelease {
    public string version { get; set; }
    public string date { get; set; }
    public string channel { get; set; }
    public Dictionary<string,ChangelogHighlights> highlights { get; set; }
    public Dictionary<string,ChangelogNotes> notes { get; set; }
}
internal sealed class ChangelogHighlights {
    public string title { get; set; }
    public List<string> items { get; set; }
    public string image { get; set; }
}
internal sealed class ChangelogNotes {
    public List<string> @new { get; set; }
    public List<string> improved { get; set; }
    public List<string> @fixed { get; set; }
    public List<string> known { get; set; }
    internal List<string> Group(string name) {
        return name == "new" ? @new : name == "improved" ? improved : name == "fixed" ? @fixed : name == "known" ? known : null;
    }
}

internal static class Changelog {
    internal static readonly string[] Groups = {"new","improved","fixed","known"};
    internal const int MaxBytes = 2 * 1024 * 1024;
    internal const int MaxReleases = 200, MaxEntries = 40, MaxChars = 400;
    internal const string Ellipsis = "\u2026";
    internal const string CacheName = "changelog.json";

#if TESTER
    internal const string Fixed = "testers";
#else
    internal const string Fixed = null;
#endif
    internal static string ChannelForTests;
    internal static string Channel(bool preview) { return ChannelForTests ?? Fixed ?? (preview ? "beta" : "stable"); }
    static void Log(string home,string line) { if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,line); }
    internal static ChangelogFile Cached(string home,bool preview) {
        try {
            string path = Path.Combine(home,CacheName);
            return File.Exists(path) ? Open(File.ReadAllText(path),Channel(preview)) : null;
        } catch (Exception e) { if (Diagnostics.Unavailable(e)) return null; throw; }
    }
    internal static ChangelogFile Cached(string home,bool preview,out string reason) {
        reason = null;
        try { return Open(Confined.ReadChangelog(home,out reason),Channel(preview)); }
        catch (Exception e) { if (Diagnostics.Unavailable(e) || e is OverflowException || e is InvalidCastException) return null; throw; }
    }

    internal static ChangelogFile Open(string text,string channel) {
        if (text == null || Encoding.UTF8.GetByteCount(text) > MaxBytes * 2) return null;
        byte[] payload;
        try {
            var signed = Files.Json.Deserialize<SignedChannel>(text);
            if (signed == null || signed.payload == null || signed.signatures == null || signed.signatures.Count == 0 || signed.signatures.Count > 4) return null;
            payload = Convert.FromBase64String(signed.payload);
            if (payload.Length > MaxBytes) return null;
            var keys = UpdateKeys.Trusted();
            bool trusted = false;
            foreach (var s in signed.signatures) {
                byte[] key;
                if (s == null || s.key == null || s.sig == null || !keys.TryGetValue(s.key,out key)) continue;
                if (Ed25519.Verify(key,payload,Convert.FromBase64String(s.sig))) { trusted = true; break; }
            }
            if (!trusted) return null;
        } catch (Exception e) { if (e is FormatException || e is ArgumentException || e is InvalidOperationException) return null; throw; }
        return Parse(payload,channel);
    }
    internal static ChangelogFile Parse(byte[] payload,string channel) {
        Dictionary<string,object> top;
        try { top = Files.Json.DeserializeObject(new UTF8Encoding(false,true).GetString(payload)) as Dictionary<string,object>; }
        catch (Exception e) { if (e is ArgumentException || e is InvalidOperationException || e is DecoderFallbackException) return null; throw; }
        if (top == null) return null;
        object level = Field(top,"version");
        var list = Field(top,"releases") as System.Collections.IList;
        var f = new ChangelogFile { format = Field(top,"format") as string, version = level is int ? (int)level : 0,
            product = Field(top,"product") as string, channel = Field(top,"channel") as string, generated = Field(top,"generated") as string };
        if (f.format != "kelvaroq-changelog" || f.version != 1 || f.product != "kelvaroq" || f.channel != channel || list == null) return null;
        f.releases = new List<ChangelogRelease>();
        for (int i = 0; i < list.Count; i++) {
            if (f.releases.Count == MaxReleases) { f.SetAside.Add((list.Count - i) + " release(s) past the newest " + MaxReleases + " set aside"); break; }
            var r = Release(list[i],i + 1,f.SetAside);
            if (r != null) f.releases.Add(r);
        }
        return f.releases.Count == 0 && list.Count > 0 ? null : f;
    }
    static ChangelogRelease Release(object value,int index,List<string> aside) {
        var r = value as Dictionary<string,object>;
        string version = r == null ? null : Field(r,"version") as string;
        if (String.IsNullOrEmpty(version) || version.Length > 64) {
            aside.Add("release #" + index + " set aside: " + (r == null ? "not an object" : "no version of 1 to 64 characters"));
            return null;
        }
        string at = "v" + version;
        var release = new ChangelogRelease { version = version, date = Word(r,"date",at,aside), channel = Word(r,"channel",at,aside) };
        var highlights = Languages(r,"highlights",at,aside);
        if (highlights != null) {
            release.highlights = new Dictionary<string,ChangelogHighlights>();
            foreach (var pair in highlights) {
                string where = at + " highlights." + pair.Key;
                var h = pair.Value as Dictionary<string,object>;
                if (h == null) { if (pair.Value != null) aside.Add(where + " set aside: not an object"); continue; }
                string title = Word(h,"title",where,aside);
                if (title != null && title.Length > MaxChars) aside.Add(where + ".title: cut to " + MaxChars + " characters");
                release.highlights[pair.Key] = new ChangelogHighlights { title = Fit(title), items = Lines(Field(h,"items"),where + ".items",aside), image = Word(h,"image",where,aside) };
            }
        }
        var notes = Languages(r,"notes",at,aside);
        if (notes != null) {
            release.notes = new Dictionary<string,ChangelogNotes>();
            foreach (var pair in notes) {
                string where = at + " notes." + pair.Key;
                var n = pair.Value as Dictionary<string,object>;
                if (n == null) { if (pair.Value != null) aside.Add(where + " set aside: not an object"); continue; }
                release.notes[pair.Key] = new ChangelogNotes { @new = Lines(Field(n,"new"),where + ".new",aside), improved = Lines(Field(n,"improved"),where + ".improved",aside),
                    @fixed = Lines(Field(n,"fixed"),where + ".fixed",aside), known = Lines(Field(n,"known"),where + ".known",aside) };
            }
        }
        return release;
    }
    static object Field(Dictionary<string,object> d,string key) { object v; return d.TryGetValue(key,out v) ? v : null; }
    static string Word(Dictionary<string,object> d,string key,string at,List<string> aside) {
        object v = Field(d,key);
        if (v != null && !(v is string)) aside.Add(at + "." + key + " set aside: not text");
        return v as string;
    }
    static Dictionary<string,object> Languages(Dictionary<string,object> d,string key,string at,List<string> aside) {
        object v = Field(d,key);
        if (v != null && !(v is Dictionary<string,object>)) aside.Add(at + "." + key + " set aside: not an object");
        return v as Dictionary<string,object>;
    }
    static List<string> Lines(object value,string where,List<string> aside) {
        if (value == null) return null;
        var list = value as System.Collections.IList;
        if (list == null) { aside.Add(where + " set aside: not a list"); return null; }
        var kept = new List<string>();
        int wrong = 0, past = 0, cut = 0;
        foreach (object item in list) {
            var line = item as string;
            if (line == null) wrong++;
            else if (kept.Count == MaxEntries) past++;
            else { if (line.Length > MaxChars) cut++; kept.Add(Fit(line)); }
        }
        if (cut > 0) aside.Add(where + ": " + cut + " line(s) cut to " + MaxChars + " characters");
        if (wrong > 0) aside.Add(where + ": " + wrong + " entry(ies) not text set aside");
        if (past > 0) aside.Add(where + ": " + past + " entry(ies) past " + MaxEntries + " set aside");
        return kept;
    }
    internal static string Fit(string line) {
        if (line == null || line.Length <= MaxChars) return line;
        int cut = MaxChars - Ellipsis.Length;
        int space = line.LastIndexOf(' ',cut,80);
        if (space > 0) cut = space;
        if (Char.IsHighSurrogate(line[cut - 1])) cut--;
        return line.Substring(0,cut).TrimEnd() + Ellipsis;
    }

    internal static T In<T>(Dictionary<string,T> byLanguage,string language) where T : class {
        if (byLanguage == null || byLanguage.Count == 0) return null;
        T v;
        if (language != null && byLanguage.TryGetValue(language,out v) && v != null) return v;
        if (byLanguage.TryGetValue("en",out v) && v != null) return v;
        return byLanguage.Values.FirstOrDefault(x => x != null);
    }
}
}
