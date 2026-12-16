// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;

namespace Kelvaroq {
internal static class OverlayKey {
    internal const string FileName = "overlay.toml";
    internal const int Insert = 0x2D;
    static KeyValuePair<string,int> Key(string name,int vk) { return new KeyValuePair<string,int>(name,vk); }
    internal static readonly KeyValuePair<string,int>[] Named =
        new[]{Key("Insert",0x2D)}
        .Concat(Enumerable.Range(1,6).Select(i => Key("F" + i,0x6F + i)))
        .Concat(Enumerable.Range(12,13).Select(i => Key("F" + i,0x6F + i)))
        .Concat(new[]{Key("Semicolon",0xBA),Key("Equals",0xBB),Key("Comma",0xBC),Key("Minus",0xBD),Key("Period",0xBE),Key("Slash",0xBF),
            Key("Backquote",0xC0),Key("LeftBracket",0xDB),Key("Backslash",0xDC),Key("RightBracket",0xDD),Key("Quote",0xDE)}).ToArray();

    internal static string PathIn(string home) { return Path.Combine(home,FileName); }
    internal const string SimpleCloseSwitch = "KELVAROQ_F9_SIMPLE_CLOSE";
    internal static bool SimpleCloseEnabled {
        get { return Product.Enabled(SimpleCloseSwitch); }
    }
    internal static bool SimpleClose(string home) {
        return SimpleCloseEnabled && Field(home,"simple_close",true) == "true";
    }
    internal const int F9 = 0x78;
    internal static bool CycleAllowed(int vk) { return vk == F9 || Allowed(vk); }
    internal static string CycleName(int vk) { return vk == F9 ? "F9" : Name(vk); }
    internal static int LoadCycle(string home) {
        string said = Field(home,"cycle_key");
        if (said != null && String.Equals(said.Trim(),"F9",StringComparison.OrdinalIgnoreCase)) return F9;
        int? vk = Parse(said);
        return vk.HasValue && CycleAllowed(vk.Value) ? vk.Value : F9;
    }
    internal static void SaveCycle(string home,int vk) {
        if (!CycleAllowed(vk)) throw new Problem("overlayKeyRefused");
        SetField(home,"cycle_key","\"" + CycleName(vk) + "\"");
    }
    internal static bool Allowed(int vk) { return Named.Any(k => k.Value == vk); }
    internal static bool Offered(int vk) { return Allowed(vk); }
    internal static string Name(int vk) {
        foreach (var k in Named) if (k.Value == vk) return k.Key;
        return "0x" + vk.ToString("X2",CultureInfo.InvariantCulture);
    }
    internal static bool Held(string home,int vk) {
        string text;
        try { text = File.ReadAllText(PathIn(home),Encoding.UTF8); }
        catch (Exception e) { if (e is FileNotFoundException || e is DirectoryNotFoundException || Diagnostics.Unavailable(e)) return false; throw; }
        string section = "", name = Name(vk);
        foreach (string raw in text.Split('\n')) {
            string line = raw.Split('#')[0].Trim();
            if (line.StartsWith("[") && line.EndsWith("]")) { section = line.Substring(1,line.Length - 2).Trim().ToLowerInvariant(); continue; }
            int eq = line.IndexOf('=');
            if (eq < 0 || GameMenu.ContextOfSection(section) < 0) continue;
            foreach (string word in line.Substring(eq + 1).Split(new[]{',','+',' ','"','[',']'},StringSplitOptions.RemoveEmptyEntries))
                if (String.Equals(word.Trim(),name,StringComparison.OrdinalIgnoreCase)) return true;
        }
        return false;
    }
    internal static int? Parse(string text) {
        if (text == null) return null;
        text = text.Trim();
        int vk = -1;
        foreach (var k in Named) if (String.Equals(k.Key,text,StringComparison.OrdinalIgnoreCase)) vk = k.Value;
        if (vk < 0 && (text.StartsWith("0x") || text.StartsWith("0X"))) {
            int n;
            if (Int32.TryParse(text.Substring(2),NumberStyles.AllowHexSpecifier,CultureInfo.InvariantCulture,out n) && n <= 0xFF) vk = n;
        }
        return vk >= 0 && Allowed(vk) ? (int?)vk : null;
    }

    internal static int Load(string home) {
        string text;
        try { text = File.ReadAllText(PathIn(home),Encoding.UTF8); }
        catch (Exception e) { if (e is FileNotFoundException || e is DirectoryNotFoundException || Diagnostics.Unavailable(e)) return Insert; throw; }
        return Read(text);
    }
    internal static int Read(string text) {
        string section = "";
        int vk = Insert;
        foreach (string raw in text.Split('\n')) {
            string line = raw.Split('#')[0].Trim();
            if (line.StartsWith("[") && line.EndsWith("]")) { section = line.Substring(1,line.Length - 2).Trim().ToLowerInvariant(); continue; }
            int eq = line.IndexOf('=');
            if (eq < 0 || section != "overlay" || line.Substring(0,eq).Trim().ToLowerInvariant() != "key") continue;
            var parsed = Parse(line.Substring(eq + 1).Trim().Trim('"').Trim());
            if (parsed.HasValue) vk = parsed.Value;
        }
        return vk;
    }
    internal static string Merge(string before,int vk) { return MergeField(before,"key","\"" + Name(vk) + "\""); }
    internal static string Field(string home,string name,bool rawValue = false) {
        string text;
        try { text = File.ReadAllText(PathIn(home),Encoding.UTF8); }
        catch (Exception e) { if (e is FileNotFoundException || e is DirectoryNotFoundException || Diagnostics.Unavailable(e)) return null; throw; }
        string section = "", found = null;
        foreach (string raw in text.Split('\n')) {
            string line = raw.Split('#')[0].Trim();
            if (line.StartsWith("[") && line.EndsWith("]")) { section = line.Substring(1,line.Length - 2).Trim().ToLowerInvariant(); continue; }
            int eq = line.IndexOf('=');
            if (eq > 0 && section == "overlay" && String.Equals(line.Substring(0,eq).Trim(),name,StringComparison.OrdinalIgnoreCase))
                found = line.Substring(eq + 1).Trim();
        }
        return rawValue || found == null ? found : found.Trim('"');
    }
    internal static void SetField(string home,string name,string value) {
        Change(home,before => MergeField(before,name,value));
    }
    internal static void Change(string home,Func<string,string> change) {
        string path = PathIn(home);
        using (SettingsWriteLock.Hold(FileName)) {
            string before = null;
            try { before = File.ReadAllText(path,Encoding.UTF8); }
            catch (Exception e) { if (!(e is FileNotFoundException || e is DirectoryNotFoundException)) throw; }
            Files.WriteAtomic(path,change(before));
        }
    }
    internal static string MergeField(string before,string name,string value) {
        string entry = name + " = " + value;
        var lines = (before ?? "").Replace("\r\n","\n").Split('\n').ToList();
        if (lines.Count > 0 && lines[lines.Count - 1] == "") lines.RemoveAt(lines.Count - 1);
        string section = "";
        int header = -1, keyLine = -1;
        for (int i = 0; i < lines.Count; i++) {
            string line = lines[i].Split('#')[0].Trim();
            if (line.StartsWith("[") && line.EndsWith("]")) {
                section = line.Substring(1,line.Length - 2).Trim().ToLowerInvariant();
                if (section == "overlay" && header < 0) header = i;
                continue;
            }
            int eq = line.IndexOf('=');
            if (eq > 0 && section == "overlay" && String.Equals(line.Substring(0,eq).Trim(),name,StringComparison.OrdinalIgnoreCase)) keyLine = i;
        }
        if (keyLine >= 0) lines[keyLine] = entry;
        else if (header >= 0) lines.Insert(header + 1,entry);
        else {
            if (lines.Count > 0 && lines[lines.Count - 1].Trim() != "") lines.Add("");
            lines.Add("[overlay]"); lines.Add(entry);
        }
        return String.Join("\n",lines) + "\n";
    }
    internal static bool ImportFallback(string home,string data) {
        if (String.IsNullOrEmpty(data)) return false;
        string from = Path.Combine(data,FileName), to = PathIn(home), text;
        try {
            if (!File.Exists(from) || String.Equals(Path.GetFullPath(from),Path.GetFullPath(to),StringComparison.OrdinalIgnoreCase)) return false;
            if (File.Exists(to) && File.GetLastWriteTimeUtc(from) <= File.GetLastWriteTimeUtc(to)) return false;
            text = File.ReadAllText(from,Encoding.UTF8);
            using (SettingsWriteLock.Hold(FileName)) Files.WriteAtomic(to,text);
        } catch (Exception e) {
            if (e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is NotSupportedException || e is System.Security.SecurityException) return false;
            throw;
        }
        return true;
    }
    internal static void Save(string home,int vk) {
        if (!Allowed(vk)) throw new Problem("overlayKeyRefused");
        Change(home,before => MergeField(before,"key","\"" + Name(vk) + "\""));
    }
}
}
