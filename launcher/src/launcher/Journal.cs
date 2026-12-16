// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.RegularExpressions;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed class JournalLine {
    public string Time { get; set; }
    public string LevelLabel { get; set; }
    public string Source { get; set; }
    public string FullSource { get; set; }
    public string Text { get; set; }
    public Brush LevelBrush { get; set; }
    public Brush LevelSoft { get; set; }
    public Brush TextBrush { get; set; }
    public Brush FaintBrush { get; set; }
    internal string Level;
    internal bool Noisy;
    internal bool Important;
    internal bool Traced;
    internal bool Shown { get { return Level == "warn" || Level == "error" || (Important && !Noisy); } }
    internal string Plain() { return Time + "  " + Level.ToUpperInvariant().PadRight(5) + "  " + FullSource + "  " + Text; }
}

internal sealed class JournalSession {
    internal const int Limit = 20000;
    internal const int Head = 2500;
    internal int LeftOut;
    internal List<string> Saved() {
        var text = Lines.Select(l => l.Plain()).ToList();
        if (LeftOut > 0 && text.Count > Head)
            text.Insert(Head,"---  " + LeftOut.ToString("N0",CultureInfo.InvariantCulture) + " lines left out here: the session's first " +
                Head.ToString("N0",CultureInfo.InvariantCulture) + " lines and its last ones are kept  ---");
        return text;
    }
    internal readonly List<JournalLine> Lines = new List<JournalLine>();
    readonly ConcurrentQueue<string> pending = new ConcurrentQueue<string>();
    internal string Phase = "starting";
    internal int Done, Total;
    internal int? EngineCode, ExitCode;
    internal string Detail, Title;
    internal bool ErrorSeen, ErrorShown;
    internal string EndedBy;
    internal bool Afterwards;
    string lastTime;
    internal readonly DateTime Started = DateTime.Now;
    internal string Startup;
    internal int StartDone, StartTotal;
    internal bool InGame { get { return Startup == "world" || WorldAt > 0 || (Startup == null && Phase == "running"); } }
    internal Func<string,object[],string> Say;
    internal CultureInfo Culture = CultureInfo.CurrentCulture;
    string notedStage; int notedDone = -1;
    internal JournalLine StartNote() {
        string stage = InGame ? (Startup != null || WorldAt > 0 ? "world" : null) : Startup;
        if (stage == null) return null;
        bool step = stage == "shaders" && StartTotal > 0 && notedDone >= 0 && (long)(StartDone - notedDone) * 10 >= StartTotal;
        if (stage == notedStage && !step) return null;
        string text;
        if (stage == "shaders") {
            if (StartTotal <= 0) return null;
            text = Words("startupShadersCount","Startup shaders {0} / {1}",StartDone.ToString("N0",Culture),StartTotal.ToString("N0",Culture));
            notedDone = StartDone;
        } else text = stage == "loading" ? Words("phaseLoading","Loading the world") : Words("journalRunning","In game");
        notedStage = stage;
        return new JournalLine { Time = DateTime.Now.ToString("HH:mm:ss",CultureInfo.InvariantCulture), Level = "info", Source = "kelvaroq", FullSource = "kelvaroq",
            Text = text, Important = true, Noisy = false };
    }
    string Words(string key,string english,params object[] args) { return Say != null ? Say(key,args) : String.Format(CultureInfo.InvariantCulture,english,args); }
    internal bool Ended { get { return Phase == "stopped" || Phase == "last"; } }
    internal int Code { get { return EngineCode ?? ExitCode ?? 0; } }

    long worldAt;
    volatile string refusedHost;
    internal long WorldAt { get { return System.Threading.Interlocked.Read(ref worldAt); } }
    internal string RefusedHost { get { return refusedHost; } }
    readonly object said = new object();
    bool mfgAsked; DateTime? sceneAt;
    internal bool MfgAsked { get { lock (said) return mfgAsked; } }
    string routeTaken;
    internal string RouteTaken { get { lock (said) return routeTaken; } }
    internal volatile bool AntiLagActive;
    internal DateTime? SceneAt { get { lock (said) return sceneAt; } }

    internal void Push(string raw) {
        if (raw == null) return;
        if (raw == "kelvaroq-state anti-lag on") AntiLagActive = true;
        else if (raw == "kelvaroq-state anti-lag off") AntiLagActive = false;
        if (worldAt == 0 && raw.IndexOf("world curtain: ",StringComparison.Ordinal) >= 0 &&
            (raw.IndexOf("first frame came",StringComparison.Ordinal) >= 0 || raw.IndexOf("world curtain: down",StringComparison.Ordinal) >= 0))
            System.Threading.Interlocked.CompareExchange(ref worldAt,DateTime.UtcNow.Ticks,0);
        if (refusedHost == null && raw.IndexOf("host dll",StringComparison.Ordinal) >= 0 && raw.IndexOf(" refused: ",StringComparison.Ordinal) > 0)
            refusedHost = Journal.Clean(raw).Trim();
        string word = MfgUnlocker.Said(raw);
        if (word != null) lock (said) {
            if (word == "loading" || word == "loaded") mfgAsked = true;
            else if (word == "scene" && !sceneAt.HasValue) sceneAt = DateTime.UtcNow;
        }
        string route = DlssFgRtx2030.Said(raw);
        if (route != null) lock (said) { if (routeTaken == null) routeTaken = route; }
        pending.Enqueue(raw);
    }
    internal bool Waiting { get { return !pending.IsEmpty; } }
    internal List<JournalLine> Take() {
        var added = new List<JournalLine>();
        string raw;
        while (pending.TryDequeue(out raw)) {
            JournalLine note;
            if (Journal.State(raw,this)) {
                note = StartNote();
                if (note != null) { Lines.Add(note); added.Add(note); }
                continue;
            }
            var line = Journal.Parse(raw,DateTime.Now,Afterwards ? lastTime : null);
            if (line == null) continue;
            if (line.Traced) lastTime = line.Time;
            if (line.Level == "error") ErrorSeen = true;
            if (Phase == "starting" && Journal.Running(line)) Phase = "running";
            Lines.Add(line); added.Add(line);
            note = StartNote();
            if (note != null) { Lines.Add(note); added.Add(note); }
        }
        if (Lines.Count > Limit) { int cut = Lines.Count - Limit; Lines.RemoveRange(Head,cut); LeftOut += cut; }
        return added;
    }
}

internal static class Journal {
    static readonly Regex Ansi = new Regex(@"\e\[[0-9;?]*[ -/]*[@-~]|\e\][^\a\e]*(\a|\e\\)",RegexOptions.Compiled);
    static readonly Regex Traced = new Regex(@"^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z?)\s+(TRACE|DEBUG|INFO|WARN|ERROR)\s+(\S+?):\s(.*)$",RegexOptions.Compiled);
    static readonly Regex Noise = new Regex(@"^\d+(\.\d+)? fps,|^frame interval:|^shader replaced\b|ignored by the engine",RegexOptions.Compiled | RegexOptions.IgnoreCase);
    static readonly Regex Wanted = new Regex(@"precompil|pipelines?\b|shaders?\b|\bmods?\b|host dll|script hook|load_dlls|settings?\b|graphics|title:|launch|window|display|device made|dlss|fsr|xess|console",
        RegexOptions.Compiled | RegexOptions.IgnoreCase);
    static readonly Regex Failure = new Regex(@"\b(error|erreur|panicked|panic|fatal|failed|échec)\b",RegexOptions.Compiled | RegexOptions.IgnoreCase);
    static readonly Regex Warning = new Regex(@"\bwarn(ing)?\b|\bavertissement\b",RegexOptions.Compiled | RegexOptions.IgnoreCase);
    static readonly string[] Table = {"settings","resolution","console","dlss","fsr","xess","mod","mods","hook","hooks","language"};

    internal static string Clean(string raw) { return Ansi.Replace(raw ?? "","").TrimEnd(); }

    internal static bool State(string raw,JournalSession s) {
        if (!raw.StartsWith("kelvaroq-state ",StringComparison.Ordinal)) return false;
        var words = raw.Substring(15).Trim().Split(' ');
        int a, b;
        switch (words[0]) {
            case "preparing":
                s.Phase = "preparing";
                if (words.Length >= 3 && Int32.TryParse(words[1],out a) && Int32.TryParse(words[2],out b)) { s.Done = a; s.Total = b; }
                break;
            case "starting": s.Phase = "starting"; break;
            case "startup":
                if (words.Length >= 2 && (words[1] == "shaders" || words[1] == "loading" || words[1] == "world")) {
                    int rank = words[1] == "shaders" ? 1 : words[1] == "loading" ? 2 : 3;
                    int now = s.Startup == "shaders" ? 1 : s.Startup == "loading" ? 2 : s.Startup == "world" ? 3 : 0;
                    if (rank >= now) s.Startup = words[1];
                    if (words[1] == "shaders" && words.Length >= 4 && Int32.TryParse(words[2],NumberStyles.None,CultureInfo.InvariantCulture,out a)
                        && Int32.TryParse(words[3],NumberStyles.None,CultureInfo.InvariantCulture,out b) && a <= b) { s.StartDone = a; s.StartTotal = b; }
                }
                break;
            case "stopped":
                if (words.Length >= 2 && Int32.TryParse(words[1],NumberStyles.Integer,CultureInfo.InvariantCulture,out a)) s.EngineCode = a;
                break;
        }
        return true;
    }

    internal static JournalLine Parse(string raw,DateTime arrival,string untimed = null) {
        string text = Clean(raw);
        if (text.Trim().Length == 0) return null;
        var m = Traced.Match(text);
        var line = new JournalLine();
        if (m.Success) {
            line.Traced = true;
            DateTime at;
            line.Time = DateTime.TryParse(m.Groups[1].Value,CultureInfo.InvariantCulture,DateTimeStyles.AssumeUniversal | DateTimeStyles.AdjustToUniversal,out at)
                ? at.ToLocalTime().ToString("HH:mm:ss",CultureInfo.InvariantCulture) : arrival.ToString("HH:mm:ss",CultureInfo.InvariantCulture);
            string level = m.Groups[2].Value;
            line.Level = level == "ERROR" ? "error" : level == "WARN" ? "warn" : level == "INFO" ? "info" : "debug";
            line.FullSource = m.Groups[3].Value;
            line.Source = Short(line.FullSource);
            line.Text = m.Groups[4].Value.Trim();
            line.Noisy = line.Level == "debug" || Noise.IsMatch(line.Text);
            line.Important = Wanted.IsMatch(line.FullSource + " " + line.Text);
        } else {
            line.Time = untimed ?? arrival.ToString("HH:mm:ss",CultureInfo.InvariantCulture);
            line.Level = Failure.IsMatch(text) ? "error" : Warning.IsMatch(text) ? "warn" : "info";
            line.FullSource = line.Source = "engine";
            line.Text = Regex.Replace(text.Trim(),@"^(\S+(?: dll)?)\s{2,}","$1  ");
            string first = text.TrimStart().Split(' ')[0].ToLowerInvariant();
            line.Important = Table.Contains(first) || line.Level != "info";
            line.Noisy = !line.Important;
        }
        return line;
    }
    internal static string Short(string target) {
        var parts = target.Split(new[]{"::"},StringSplitOptions.RemoveEmptyEntries);
        if (parts.Length == 0) return target;
        string crate = parts[0].StartsWith("kelvaroq_",StringComparison.Ordinal) ? parts[0].Substring(9) : parts[0];
        string last = parts[parts.Length - 1];
        return (parts.Length == 1 ? crate : crate + " · " + last).Replace('_',' ');
    }
    internal static bool Running(JournalLine line) {
        return line.Text.StartsWith("frame interval:",StringComparison.OrdinalIgnoreCase) || Regex.IsMatch(line.Text,@"^\d+(\.\d+)? fps,");
    }
    internal static string Reason(int code) {
        switch ((uint)code) {
            case 0: return "reasonNormal";
            case 1: return "reasonStart";
            case 2: return "reasonUnsupported";
            case 3: return "reasonCrash";
            case 4: return "reasonDeviceRemoved";
            case 5: return "reasonHang";
            case 6: return "reasonOom";
            case 0xC0000005: case 0xC0000374: case 0xC00000FD: return "reasonMemory";
            case 0xC0000135: case 0xC0000142: case 0xC000007B: return "reasonDll";
            case 0xC000013A: case 0x40010004: return "reasonClosed";
            case 0x887A0005: case 0x887A0006: case 0x887A0007: case 0x887A0020: return "reasonGpu";
            case 101: return "reasonInternal";
            default: return "reasonOther";
        }
    }
    internal static string ReasonFor(int? engine,int command) {
        if (engine.HasValue) return Reason(engine.Value);
        return command == 0 ? "reasonNormal" : "reasonError";
    }
    internal static string ReasonOf(string cause) {
        switch (cause) {
            case "crash": return "reasonCrash";
            case "device-removed": return "reasonDeviceRemoved";
            case "hang": return "reasonHang";
            case "out-of-memory": return "reasonOom";
            case "unsupported": return "reasonUnsupported";
            default: return null;
        }
    }
    internal static string Hex(int code) { return code >= 0 && code < 0x10000 ? code.ToString(CultureInfo.InvariantCulture) : "0x" + ((uint)code).ToString("X8",CultureInfo.InvariantCulture); }
}
}
