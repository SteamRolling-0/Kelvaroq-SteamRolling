// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics.Eventing.Reader;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static partial class WindowsEvents {
    internal const string Entry = "logs/windows-events.txt";
    internal const int Most = 50, TextMost = 2048, TokensMost = 8;
    internal static readonly TimeSpan Before = TimeSpan.FromMinutes(10), After = TimeSpan.FromMinutes(2);
    const int ReadMost = 500;
    const int SummaryMost = 12;
    const string Cut = " [cut]";
    static readonly CultureInfo Inv = CultureInfo.InvariantCulture;
    static readonly string[] Drivers = {"nvlddmkm","amdkmdag","amdkmdap","igfx","igfxn","Display","Microsoft-Windows-WHEA-Logger"};
    const string Reporting = "Windows Error Reporting";
    static readonly Regex TokenForm = new Regex(@"^[a-z][a-z0-9-]{0,31}\z",RegexOptions.CultureInvariant);
    static readonly Regex Xid = new Regex(@"\bXid\s*(?:\([^)\r\n]{0,64}\))?\s*:\s*([0-9]{1,4})\b",RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
    static readonly Regex KernelP1 = new Regex(@"(?<![0-9A-Za-z])P1\s*[:=]\s*(?:0x)?([0-9A-Fa-f]{1,8})\b",RegexOptions.CultureInvariant);
    static readonly Regex KernelBucket = new Regex(@"(?:\bLKD_0x|\bKernel_)([0-9A-Fa-f]{1,8})_",RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
    static readonly Regex KernelAfter = new Regex(@"LiveKernelEvent[\s:;,]+(?:0x)?([0-9A-Fa-f]{2,8})\b",RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
    static readonly Regex Hex = new Regex(@"^(?:0x)?([0-9A-Fa-f]{1,8})\z",RegexOptions.CultureInvariant);

    internal sealed class Event {
        internal string Provider, Level, Text;
        internal int Id;
        internal DateTime Time;
    }
    internal sealed class Found {
        internal string Text = "";
        internal int Count;
        internal readonly List<string> Tokens = new List<string>();
        internal string Header { get { return HeaderOf(Tokens); } }
    }

    internal static Found Read(DateTime moment,string why,DiagnosticPrivacy privacy) {
        try {
            moment = Utc(moment);
            string window = "TimeCreated[@SystemTime>='" + Iso(moment - Before) + "' and @SystemTime<='" + Iso(moment + After) + "']";
            string drivers = "*[System[(" + String.Join(" or ",Drivers.Select(d => "Provider[@Name='" + d + "']")) + ") and " + window + "]]";
            string reports = "*[System[Provider[@Name='" + Reporting + "'] and (EventID=1001) and " + window + "]]";
            var events = new List<Event>();
            string system = Collect("System",drivers,events), application = Collect("Application",reports,events);
            if (system != null && application != null)
                return NotRead(system == application ? system : "system log: " + system + "; application log: " + application,moment,why);
            var notes = new List<string>();
            if (system != null) notes.Add("system log: not read (" + system + ")");
            if (application != null) notes.Add("application log: not read (" + application + ")");
            var found = Describe(events,moment,why,privacy,notes);
            if (Environment.GetEnvironmentVariable("KELVAROQ_WINDOWS_141_BURST") == "1")
                found.Text += FirstBurst(window,events,privacy,Collect);
            return found;
        } catch (Exception e) {
            try { return NotRead(Reason(e),moment,why); }
            catch (Exception) { var none = new Found(); none.Text = "windows events: not read (error)\n"; return none; }
        }
    }
    static string Collect(string log,string query,List<Event> into,int limit = ReadMost) {
        try {
            var read = new List<Event>();
            using (var reader = new EventLogReader(new EventLogQuery(log,PathType.LogName,query))) {
                for (int n = 0; n < limit; n++) {
                    EventRecord record = reader.ReadEvent();
                    if (record == null) break;
                    using (record) {
                        var e = Of(record);
                        if (e != null) read.Add(e);
                    }
                }
            }
            into.AddRange(read);
            return null;
        } catch (Exception e) { return Reason(e); }
    }
    static Event Of(EventRecord record) {
        DateTime? created = record.TimeCreated;
        if (!created.HasValue) return null;
        string text = null;
        try { text = record.FormatDescription(); } catch (Exception) { text = null; }
        if (text == null || text.Trim().Length == 0) text = Values(record);
        byte? level = null;
        try { level = record.Level; } catch (Exception) { level = null; }
        var e = new Event();
        e.Provider = record.ProviderName ?? ""; e.Id = record.Id; e.Time = created.Value.ToUniversalTime(); e.Level = LevelName(level); e.Text = text ?? "";
        return e;
    }
    static string Values(EventRecord record) {
        try {
            var values = new List<string>();
            foreach (var property in record.Properties) {
                object value = property.Value;
                if (value is byte[]) continue;
                values.Add(value == null ? "" : (Convert.ToString(value,Inv) ?? "").Trim());
            }
            return String.Join("; ",values);
        } catch (Exception) { return ""; }
    }
    static string LevelName(byte? level) {
        if (!level.HasValue) return "unknown";
        switch (level.Value) {
            case 1: return "critical";
            case 2: return "error";
            case 3: return "warning";
            case 0: case 4: return "information";
            case 5: return "verbose";
            default: return "level " + level.Value.ToString(Inv);
        }
    }
    static string Reason(Exception e) {
        if (e is UnauthorizedAccessException || e is System.Security.SecurityException) return "access denied";
        if (e is EventLogNotFoundException) return "log missing";
        if (e is PlatformNotSupportedException) return "not supported";
        return e.GetType().Name;
    }
    internal static Found NotRead(string reason,DateTime moment,string why) {
        var found = new Found();
        found.Text = "windows events: not read (" + reason + ")\n" + Window(Utc(moment),why) + "\n";
        return found;
    }

    internal static Found Describe(IEnumerable<Event> read,DateTime moment,string why,DiagnosticPrivacy privacy,IEnumerable<string> notes = null) {
        moment = Utc(moment);
        var events = (read ?? new Event[0]).Where(e => e != null && (!Is(e.Provider,Reporting) || (e.Text ?? "").IndexOf("LiveKernelEvent",StringComparison.OrdinalIgnoreCase) >= 0))
            .Select((e,i) => new { Event = e, Time = Utc(e.Time), Order = i }).OrderBy(x => x.Time).ThenBy(x => x.Order).ToList();
        var found = new Found();
        var kinds = new List<string>();
        var first = new Dictionary<string,DateTime>();
        var times = new Dictionary<string,int>();
        foreach (var x in events) {
            string[] kind = Kind(x.Event);
            if (!first.ContainsKey(kind[0])) { kinds.Add(kind[0]); first[kind[0]] = x.Time; times[kind[0]] = 0; }
            times[kind[0]]++;
            if (kind[1] != null && TokenForm.IsMatch(kind[1]) && !found.Tokens.Contains(kind[1]) && found.Tokens.Count < TokensMost) found.Tokens.Add(kind[1]);
        }
        var said = kinds.Take(SummaryMost).Select(k => k + " at " + first[k].ToString("HH:mm:ss'Z'",Inv)
            + (times[k] > 1 ? " (x" + times[k].ToString(Inv) + ")" : "")).ToList();
        if (kinds.Count > SummaryMost) said.Add("and " + (kinds.Count - SummaryMost).ToString(Inv) + " more");
        var kept = events.Count <= Most ? events
            : events.OrderBy(x => Math.Abs((x.Time - moment).Ticks)).ThenBy(x => x.Time).ThenBy(x => x.Order).Take(Most)
                .OrderBy(x => x.Time).ThenBy(x => x.Order).ToList();
        found.Count = kept.Count;
        var text = new StringBuilder();
        text.Append("summary: ").Append(said.Count == 0 ? "none" : String.Join("; ",said)).Append('\n');
        text.Append(Window(moment,why)).Append('\n');
        text.Append("read: System (").Append(String.Join(", ",Drivers)).Append("), Application (").Append(Reporting).Append(" 1001, LiveKernelEvent only)\n");
        text.Append("header: ").Append(found.Header ?? "none").Append('\n');
        foreach (string note in notes ?? new string[0]) text.Append(Plain(note,200)).Append('\n');
        text.Append("events: ").Append(kept.Count.ToString(Inv));
        if (kept.Count < events.Count) text.Append(" of ").Append(events.Count.ToString(Inv)).Append(", the nearest the moment");
        text.Append('\n');
        foreach (var x in kept) AppendEvent(text,x.Event,privacy);
        found.Text = text.ToString();
        return found;
    }
    static void AppendEvent(StringBuilder text,Event e,DiagnosticPrivacy privacy) {
        text.Append('\n').Append(Iso(Utc(e.Time))).Append("  ").Append(Plain(e.Provider,64)).Append("  ").Append(e.Id.ToString(Inv))
            .Append("  ").Append(Plain(e.Level,32)).Append('\n');
        foreach (string line in Text(e.Text,privacy).Split('\n')) text.Append("    ").Append(line).Append('\n');
    }
    static string Window(DateTime moment,string why) {
        return "window: " + Iso(moment - Before) + " to " + Iso(moment + After) + ", around " + Iso(moment) + " (" + Plain(why ?? "unknown",120) + ")";
    }
    static string[] Kind(Event e) {
        string provider = e.Provider ?? "", id = e.Id.ToString(Inv);
        if (Is(provider,"nvlddmkm")) {
            var xid = Xid.Match(e.Text ?? "");
            if (xid.Success) { string n = Int32.Parse(xid.Groups[1].Value,Inv).ToString(Inv); return new[]{ "nvidia xid " + n, "nvidia-xid-" + n }; }
            return new[]{ "nvidia " + id, "nvidia-" + id };
        }
        if (Is(provider,"Display")) return new[]{ "display " + id, "display-" + id };
        if (Is(provider,"Microsoft-Windows-WHEA-Logger")) return new[]{ "whea " + id, "whea" };
        if (Is(provider,"amdkmdag") || Is(provider,"amdkmdap")) return new[]{ "amd " + id, "amd-" + id };
        if (Is(provider,"igfx") || Is(provider,"igfxn")) return new[]{ "intel " + id, "intel-" + id };
        if (Is(provider,Reporting)) {
            string code = KernelCode(e.Text);
            return code != null ? new[]{ "lke " + code, "lke-" + code } : new[]{ "lke", "lke" };
        }
        return new[]{ Plain(provider,64).ToLowerInvariant() + " " + id, null };
    }
    internal static string KernelCode(string text) {
        text = text ?? "";
        var m = KernelP1.Match(text);
        if (m.Success) return Code(m.Groups[1].Value);
        var values = text.Split(';').Select(v => v.Trim()).ToList();
        int at = values.FindIndex(v => v.Equals("LiveKernelEvent",StringComparison.OrdinalIgnoreCase));
        if (at >= 0 && at + 3 < values.Count) {
            var p1 = Hex.Match(values[at + 3]);
            if (p1.Success) return Code(p1.Groups[1].Value);
        }
        m = KernelBucket.Match(text);
        if (m.Success) return Code(m.Groups[1].Value);
        m = KernelAfter.Match(text);
        if (m.Success && m.Groups[1].Value.Any(c => Char.IsDigit(c))) return Code(m.Groups[1].Value);
        return null;
    }
    static string Code(string hex) {
        string code = hex.ToLowerInvariant().TrimStart('0');
        return code.Length == 0 ? "0" : code;
    }
    internal static string Text(string raw,DiagnosticPrivacy privacy) {
        var clean = new StringBuilder();
        foreach (char c in Whole(raw ?? "").Replace("\r\n","\n").Replace('\r','\n'))
            if (c == '\n' || c == '\t' || !Char.IsControl(c)) clean.Append(c);
        var lines = clean.ToString().Split('\n').Select(l => l.TrimEnd()).Where(l => l.Trim().Length > 0)
            .Select(l => privacy != null ? privacy.Line(l) : l).ToList();
        return lines.Count == 0 ? "(no text)" : Fit(String.Join("\n",lines),TextMost);
    }
    internal static string Fit(string text,int most) {
        if (Encoding.UTF8.GetByteCount(text) <= most) return text;
        int budget = most - Encoding.UTF8.GetByteCount(Cut), bytes = 0, end = 0;
        while (end < text.Length) {
            int width = Char.IsHighSurrogate(text[end]) && end + 1 < text.Length && Char.IsLowSurrogate(text[end + 1]) ? 2 : 1;
            int size = Encoding.UTF8.GetByteCount(text.Substring(end,width));
            if (bytes + size > budget) break;
            bytes += size; end += width;
        }
        int at = end > 0 ? text.LastIndexOfAny(new[]{ '\n', ' ' },end - 1) : -1;
        if (at > 0 && at >= end * 3 / 4) end = at;
        return text.Substring(0,end).TrimEnd() + Cut;
    }
    internal static string HeaderOf(IEnumerable<string> tokens) {
        var kept = (tokens ?? new string[0]).Where(t => t != null && TokenForm.IsMatch(t)).Distinct(StringComparer.Ordinal).Take(TokensMost).ToList();
        return kept.Count == 0 ? null : String.Join(",",kept);
    }
    internal static string Header(string value) {
        return value == null ? null : HeaderOf(value.Split(',').Select(t => t.Trim()));
    }

    internal static DateTime Moment(string home,IEnumerable<string> crashReports,out string why) {
        try {
            DateTime? best = null;
            foreach (string path in crashReports ?? new string[0]) {
                DateTime? time = FromFile(path,CrashTime);
                if (time.HasValue && (!best.HasValue || time.Value > best.Value)) best = time;
            }
            if (best.HasValue) { why = "the newest crash report's time"; return best.Value; }
            if (!String.IsNullOrEmpty(home)) {
                DateTime? ended = FromFile(Path.Combine(home,"launcher.log"),SessionEnd);
                if (ended.HasValue) { why = "the end of the last session in launcher.log"; return ended.Value; }
                string engine = Path.Combine(home,"engine.log");
                if (File.Exists(engine)) { Files.NoLinks(engine); why = "engine.log's last write"; return File.GetLastWriteTimeUtc(engine); }
            }
        } catch (Exception) {}
        why = "now: no crash report or session end found";
        return DateTime.UtcNow;
    }
    static DateTime? FromFile(string path,Func<TextReader,DateTime?> read) {
        try {
            if (String.IsNullOrEmpty(path) || !File.Exists(path)) return null;
            Files.NoLinks(path);
            using (var reader = new StreamReader(new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete),Encoding.UTF8))
                return read(reader);
        } catch (Exception) { return null; }
    }
    internal static DateTime? CrashTime(TextReader reader) {
        string line;
        for (int n = 0; n < 60 && (line = reader.ReadLine()) != null; n++) {
            int colon = line.IndexOf(':');
            if (colon <= 0 || !line.Substring(0,colon).Trim().Equals("time",StringComparison.OrdinalIgnoreCase)) continue;
            DateTime time;
            return ParseUtc(line.Substring(colon + 1),out time) ? time : (DateTime?)null;
        }
        return null;
    }
    internal static DateTime? SessionEnd(TextReader reader) {
        DateTime? last = null;
        string line;
        for (int n = 0; n < 200000 && (line = reader.ReadLine()) != null; n++) {
            if (line.IndexOf("Session exit code",StringComparison.Ordinal) < 0) continue;
            int space = line.IndexOf(' ');
            DateTime time;
            if (space > 0 && ParseUtc(line.Substring(0,space),out time)) last = time;
        }
        return last;
    }
    internal static bool ParseUtc(string value,out DateTime time) {
        time = DateTime.MinValue;
        value = (value ?? "").Trim();
        if (value.EndsWith(" UTC",StringComparison.OrdinalIgnoreCase)) value = value.Substring(0,value.Length - 4) + "Z";
        DateTime parsed;
        if (value.Length == 0 || !DateTime.TryParse(value,Inv,DateTimeStyles.AdjustToUniversal | DateTimeStyles.AssumeUniversal,out parsed)) return false;
        if (parsed.Year < 2020 || parsed.Year > 2100) return false;
        time = DateTime.SpecifyKind(parsed,DateTimeKind.Utc);
        return true;
    }

    static bool Is(string provider,string name) { return String.Equals(provider,name,StringComparison.OrdinalIgnoreCase); }
    static DateTime Utc(DateTime t) {
        if (t.Kind == DateTimeKind.Local) t = t.ToUniversalTime();
        else if (t.Kind == DateTimeKind.Unspecified) t = DateTime.SpecifyKind(t,DateTimeKind.Utc);
        return t.Year < 2000 || t.Year > 9000 ? DateTime.UtcNow : t;
    }
    internal static string Iso(DateTime t) { return t.ToString("yyyy-MM-dd'T'HH:mm:ss.fff'Z'",Inv); }
    static string Plain(string s,int most) {
        var clean = new string(Whole(s ?? "").Where(c => !Char.IsControl(c)).ToArray()).Trim();
        return clean.Length > most ? clean.Substring(0,most) : clean;
    }
    static string Whole(string s) {
        var whole = new StringBuilder(s.Length);
        for (int i = 0; i < s.Length; i++) {
            char c = s[i];
            if (Char.IsHighSurrogate(c) && i + 1 < s.Length && Char.IsLowSurrogate(s[i + 1])) { whole.Append(c).Append(s[++i]); continue; }
            whole.Append(Char.IsSurrogate(c) ? '?' : c);
        }
        return whole.ToString();
    }
}
}
