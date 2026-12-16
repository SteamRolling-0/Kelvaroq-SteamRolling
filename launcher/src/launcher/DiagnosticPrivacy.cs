// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal sealed class DiagnosticPrivacy {
    readonly Regex profile, identities;
    static readonly RegexOptions Ignore = RegexOptions.IgnoreCase | RegexOptions.CultureInvariant;
    internal DiagnosticPrivacy(string folder,string username,string machine) {
        var patterns = new List<string> { "%USERPROFILE%" };
        if (!String.IsNullOrEmpty(folder)) {
            profile = new Regex(String.Join(@"[\\/]+",folder.TrimEnd('\\','/').Split('\\','/').Select(Regex.Escape)),Ignore);
            patterns.Add(profile.ToString());
        }
        if (IsName(machine)) patterns.Add("(?<host>" + WordPattern(machine.Trim()) + ")");
        if (IsName(username)) patterns.Add(WordPattern(username.Trim()));
        identities = new Regex(String.Join("|",patterns),Ignore);
    }
    internal static readonly string[] Common = {"game","games","content","app","apps","application","main","launcher","client","data","default","title",
        "xbox","xboxgames","windowsapps","microsoft","program","files","user","users","admin","administrator","public","kelvaroq"};
    internal static bool IsName(string name) {
        if (name == null) return false;
        string n = name.Trim();
        return n.Length >= 3 && !Common.Contains(n,StringComparer.OrdinalIgnoreCase);
    }
    internal static string WordPattern(string name) {
        return @"(?<![A-Za-z0-9\u0080-\uFFFF])" + Regex.Escape(name) + @"(?![A-Za-z0-9\u0080-\uFFFF])";
    }
    internal static bool IsPath(string value) {
        if (String.IsNullOrEmpty(value)) return false;
        foreach (string part in value.Split(';')) {
            string p = part.Trim();
            if (p.Length >= 3 && p[1] == ':' && (p[2] == '\\' || p[2] == '/') && ((p[0] >= 'A' && p[0] <= 'Z') || (p[0] >= 'a' && p[0] <= 'z'))) return true;
            if (p.StartsWith("\\",StringComparison.Ordinal) || p.StartsWith("/",StringComparison.Ordinal)) return true;
        }
        return false;
    }
    internal string Identities(string s) {
        return identities.Replace(s,m => m.Groups["host"].Success ? "[private]" : "%USERPROFILE%");
    }
    internal string Folder(string s) {
        if (s == null) return null;
        return profile != null && profile.IsMatch(s) ? "%USERPROFILE%/[folder]" : "[folder]";
    }
    static readonly string[] PrepLevels = {"essential","complete"};
    internal string Settings(Preferences p) {
        var values = new Dictionary<string,int>();
        foreach (var rule in ProfileRule.Rules) {
            int v;
            if (p.profileValues != null && p.profileValues.TryGetValue(rule.Key,out v) && rule.Choices.Contains(v))
                values[rule.Key] = v;
        }
        Func<string[],string,string> known = (set,value) => set.Contains(value) ? value : "[other]";
        var games = (p.library ?? new List<GameEntry>()).Where(g => g != null).Take(Library.Limit).Select(g => new {
            console = known(GameEntry.Consoles,g.console), profile = known(GameEntry.Profiles,g.profile),
            shaders = known(GameEntry.ShaderStates,g.shaders), g.monitor, g.preload,
            g.prepared, g.pipelines, g.fullChecked, g.fullLeft }).ToList();
        return Files.Json.Serialize(new { p.schema_version, language = Locale.Codes.Contains(p.language) ? p.language : "system",
            executable = Folder(p.executable), cache = Folder(p.cache), data = Folder(p.data), p.monitor,
            p.preload, prepLevel = p.prepLevel == null ? null : known(PrepLevels,p.prepLevel), p.customProfile, profileValues = values, p.recent, p.days,
            theme = known(Preferences.Themes,p.theme), console = known(GameEntry.Consoles,p.console),
            channel = known(Preferences.Channels,p.channel), p.sessionLog, games });
    }
    static readonly Regex Ansi = new Regex(@"\x1b\[[0-?]*[ -/]*[@-~]",RegexOptions.Compiled);
    static readonly Regex Armored = new Regex(@"-----BEGIN|\b(?:gh[pousr]_|github_pat_)\w{8,}|\bsk-\w{16,}|\beyJ[\w-]{8,}\.[\w-]{8,}\.[\w-]{8,}",Ignore | RegexOptions.Compiled);
    static readonly Regex Header = new Regex(@"((?:proxy-)?authorization|(?:set-)?cookie)([""']?\s*[:=]\s*)(\S.*)$",Ignore | RegexOptions.Compiled);
    static readonly Regex Secret = new Regex(@"(token|password|passwd|secret|credential|authorization|bearer|cookie|api[-_ ]?key|private[-_ ]?key|ssid|hostname|gateway|dns)" +
        @"([""']?(?:\s*[:=]\s*|\s+))((?:(?:bearer|basic|digest|negotiate|ntlm|oauth|token)\s+)?(?:""[^""]*""|'[^']*'|\S+))",Ignore | RegexOptions.Compiled);
    static readonly Regex Email = new Regex(@"[\w.+-]+@[\w-]+(?:\.[\w-]+)+",Ignore | RegexOptions.Compiled);
    static readonly Regex Url = new Regex(@"\b([a-z][a-z0-9+.-]{1,15})://([^\s/""'<>]+)[^\s""'<>]*",Ignore | RegexOptions.Compiled);
    static readonly Regex Unc = new Regex(@"\\\\[^\\\s""'<>]+\\[^\s""'<>]*",RegexOptions.Compiled);
    static readonly Regex Drive = new Regex(@"(?<![\w%])[A-Za-z]:[\\/](?:[^\\/:*?""<>|\r\n]+[\\/])*[^\\/:*?""<>|\s]*",RegexOptions.Compiled);
    static readonly Regex Guid = new Regex(@"\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b",Ignore | RegexOptions.Compiled);
    static readonly Regex Mac = new Regex(@"\b(?:[0-9a-f]{2}[:-]){5}[0-9a-f]{2}\b",Ignore | RegexOptions.Compiled);
    static readonly Regex Ipv4 = new Regex(@"\b(?:\d{1,3}\.){3}\d{1,3}\b",RegexOptions.Compiled);
    static readonly Regex Ipv6 = new Regex(@"\b(?:[0-9a-f]{1,4}:){3,7}[0-9a-f]{1,4}\b|\b[0-9a-f]{1,4}::(?:[0-9a-f]{1,4}:?){1,6}\b",Ignore | RegexOptions.Compiled);
    internal const int LongestLine = 16384;
    internal const string Truncated = " [truncated]";
    internal string Line(string line) {
        line = Masked(line);
        if (line.Length <= LongestLine) return line;
        int keep = LongestLine;
        if (Char.IsHighSurrogate(line[keep - 1])) keep--;
        return line.Substring(0,keep) + Truncated;
    }
    const string PrivateLine = "[private line]";
    internal static string MaskAddresses(string text) {
        if (String.IsNullOrEmpty(text)) return text;
        text = Ipv4.Replace(text,m => m.Value.Split('.').All(part => part.Length <= 3 && Int32.Parse(part,System.Globalization.CultureInfo.InvariantCulture) <= 255) ? "[ip]" : m.Value);
        return Ipv6.Replace(text,"[ip]");
    }
    string Masked(string line) {
        line = Identities(Ansi.Replace(line,""));
        if (Armored.IsMatch(line)) return PrivateLine;
        line = Url.Replace(line,m => m.Groups[1].Value + "://" + m.Groups[2].Value + "/[…]");
        line = Unc.Replace(line,"[network path]");
        line = Drive.Replace(line,LastName);
        line = Header.Replace(line,m => m.Groups[1].Value + m.Groups[2].Value + "[private]");
        line = Secret.Replace(line,m => m.Groups[1].Value + m.Groups[2].Value + "[private]");
        line = Email.Replace(line,"[e-mail]");
        line = Guid.Replace(line,"[id]");
        line = Mac.Replace(line,"[mac]");
        line = Ipv4.Replace(line,"[ip]");
        line = Ipv6.Replace(line,"[ip]");
        return line;
    }
    static string LastName(Match m) {
        string path = m.Value.TrimEnd('\\','/','.',',',';',':',')',']');
        string last = path.Split('\\','/').LastOrDefault(x => x.Length > 0) ?? "";
        return "[folder]" + (last.Length > 0 && !last.EndsWith(":") ? "\\" + last : "") + m.Value.Substring(path.Length);
    }
    static readonly Regex Share = new Regex(@"\\\\(?![.?]\\)[^\\\s""'<>]+\\[^\s""'<>]*",RegexOptions.Compiled);
    internal static string Folders(string s) {
        if (String.IsNullOrEmpty(s)) return s;
        return Drive.Replace(Share.Replace(s,"[network path]"),LastName);
    }
    internal byte[] Log(byte[] input,int limit,bool rotatedSession) {
        int skip = 0;
        Encoding encoding = rotatedSession ? new UTF8Encoding(false,false) : Diagnostics.Utf8;
        if (input.Length >= 2 && input[0] == 0xff && input[1] == 0xfe) { encoding = new UnicodeEncoding(false,false,true); skip = 2; }
        else if (input.Length >= 2 && input[0] == 0xfe && input[1] == 0xff) { encoding = new UnicodeEncoding(true,false,true); skip = 2; }
        else if (input.Length >= 3 && input[0] == 0xef && input[1] == 0xbb && input[2] == 0xbf) skip = 3;
        using (var source = new MemoryStream(input,skip,input.Length-skip))
        using (var reader = new StreamReader(source,encoding,false))
        using (var clean = new MemoryStream()) {
            string line;
            while ((line = reader.ReadLine()) != null) {
                if (line.Any(c => Char.IsControl(c) && c != '\t' && c != '\x1b')) throw new InvalidDataException();
                byte[] bytes = Diagnostics.Utf8.GetBytes(Line(line) + "\n");
                if (bytes.Length > limit - clean.Length) return null;
                clean.Write(bytes,0,bytes.Length);
            }
            return clean.ToArray();
        }
    }
}
}
