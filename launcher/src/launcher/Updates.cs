// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal sealed class ReleaseNumber : IComparable<ReleaseNumber> {
    internal readonly Version Core;
    internal readonly string Pre;
    internal readonly int PreNumber;
    ReleaseNumber(Version core,string pre,int preNumber) { Core = core; Pre = pre; PreNumber = preNumber; }

    internal static ReleaseNumber Parse(string text) {
        if (text == null || text.Length > 33) return null;
        var m = Regex.Match(text,@"\A(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})(?:-([a-z]{1,10})\.(0|[1-9][0-9]{0,5}))?\z");
        if (!m.Success) return null;
        var core = new Version(Int32.Parse(m.Groups[1].Value,CultureInfo.InvariantCulture),Int32.Parse(m.Groups[2].Value,CultureInfo.InvariantCulture),
            Int32.Parse(m.Groups[3].Value,CultureInfo.InvariantCulture));
        return m.Groups[4].Success ? new ReleaseNumber(core,m.Groups[4].Value,Int32.Parse(m.Groups[5].Value,CultureInfo.InvariantCulture))
                                   : new ReleaseNumber(core,null,0);
    }
    internal static ReleaseNumber Current { get { return Parse(Product.Version); } }

    public int CompareTo(ReleaseNumber other) {
        if (other == null) return 1;
        int c = Core.CompareTo(other.Core);
        if (c != 0) return c;
        if (Pre == null || other.Pre == null) return Pre == null ? (other.Pre == null ? 0 : 1) : -1;
        c = String.CompareOrdinal(Pre,other.Pre);
        return c != 0 ? c : PreNumber.CompareTo(other.PreNumber);
    }
    static int Compare(ReleaseNumber a,ReleaseNumber b) { return a == null ? (b == null ? 0 : -1) : a.CompareTo(b); }
    public static bool operator <(ReleaseNumber a,ReleaseNumber b) { return Compare(a,b) < 0; }
    public static bool operator >(ReleaseNumber a,ReleaseNumber b) { return Compare(a,b) > 0; }
    public static bool operator <=(ReleaseNumber a,ReleaseNumber b) { return Compare(a,b) <= 0; }
    public static bool operator >=(ReleaseNumber a,ReleaseNumber b) { return Compare(a,b) >= 0; }
    public static bool operator <(ReleaseNumber a,Version b) { return Compare(a,b == null ? null : new ReleaseNumber(b,null,0)) < 0; }
    public static bool operator >(ReleaseNumber a,Version b) { return Compare(a,b == null ? null : new ReleaseNumber(b,null,0)) > 0; }
    public override string ToString() { return Core.ToString(3) + (Pre == null ? "" : "-" + Pre + "." + PreNumber.ToString(CultureInfo.InvariantCulture)); }
}

internal static class Release {
    internal static ReleaseNumber Number(string tag) {
        if (tag == null || tag.Length > 34 || !tag.StartsWith("v")) return null;
        return ReleaseNumber.Parse(tag.Substring(1));
    }
}

internal sealed class SignedChannel {
    public string tester { get; set; }
    public string payload { get; set; }
    public List<ChannelSignature> signatures { get; set; }
}
internal sealed class ChannelSignature {
    public string key { get; set; }
    public string sig { get; set; }
}
internal sealed class UpdateFile {
    public string path { get; set; }
    public long size { get; set; }
    public string sha256 { get; set; }
    public long blob_size { get; set; }
}
internal sealed class UpdateDownload {
    public string path { get; set; }
    public long size { get; set; }
    public string sha256 { get; set; }
}

internal sealed class UpdateManifest {
    public int format { get; set; }
    public string product { get; set; }
    public string channel { get; set; }
    public string version { get; set; }
    public long sequence { get; set; }
    public string published { get; set; }
    public string expires { get; set; }
    public string minimum_launcher { get; set; }
    public int rollout { get; set; }
    public Dictionary<string,string> notes { get; set; }
    public List<string> mirrors { get; set; }
    public List<UpdateFile> files { get; set; }
    public UpdateDownload installer { get; set; }
    public UpdateDownload package { get; set; }

    internal const string FileList = "kelvaroq-files.json";
    internal string Tag { get { return "v" + version; } }
    static readonly Regex Hex = new Regex(@"\A[0-9a-f]{64}\z");
    static readonly Regex ServicePath = new Regex(@"\A[A-Za-z0-9][A-Za-z0-9._-]*(/[A-Za-z0-9][A-Za-z0-9._-]*)*\z");

    internal static UpdateManifest OpenKept(string text,string version) {
        if (ReleaseNumber.Parse(version) == null) throw Untrusted();
        return Read(text,version);
    }
    static UpdateManifest Read(string text,string kept) {
        if (text == null || text.Length > 4 * 1024 * 1024) throw Untrusted();
        byte[] payload;
        SignedChannel signed;
        bool hybrid = false;
        try {
            signed = Files.Json.Deserialize<SignedChannel>(text);
            if (signed == null || signed.payload == null || signed.signatures == null || signed.signatures.Count == 0 || signed.signatures.Count > 4) throw Untrusted();
            payload = Convert.FromBase64String(signed.payload);
            var keys = UpdateKeys.Trusted();
            byte[] pq1 = UpdateKeys.Hybrid();
            bool trusted = false, pqSeen = false;
            foreach (var s in signed.signatures) {
                if (s == null || s.key == null || s.sig == null) continue;
                if (s.key == UpdateKeys.HybridId) {
                    if (pq1 == null) continue;
                    if (pqSeen || !UpdateKeys.VerifyHybrid(pq1,payload,Convert.FromBase64String(s.sig))) throw Untrusted();
                    pqSeen = hybrid = true;
                    continue;
                }
                byte[] key;
                if (trusted || !keys.TryGetValue(s.key,out key)) continue;
                if (Ed25519.Verify(key,payload,Convert.FromBase64String(s.sig))) trusted = true;
            }
            if (!trusted && !hybrid) throw Untrusted();
        } catch (FormatException) { throw Untrusted(); }
        catch (ArgumentException) { throw Untrusted(); }
        catch (InvalidOperationException) { throw Untrusted(); }
        UpdateManifest m;
        try { m = Files.Json.Deserialize<UpdateManifest>(new UTF8Encoding(false,true).GetString(payload)); }
        catch (Exception e) { if (e is ArgumentException || e is InvalidOperationException || e is DecoderFallbackException) throw Untrusted(); throw; }
        if (m == null || !m.Valid()) throw Untrusted();
#if KELVAROQ_PC_BIND
        if (!hybrid || m.channel != "testers" || (m.mirrors != null && m.mirrors.Count > 0)) throw Untrusted();
#endif
        if (!hybrid && HybridChannels.Holds(Updater.Root,m.channel)) throw Untrusted();
        if (m.version != kept) throw Untrusted();
        return m;
    }
    static Problem Untrusted() { return new Problem("updateUntrusted"); }

    bool Valid() {
        if (format != 1 || product != "kelvaroq" || (channel != "stable" && channel != "beta" && channel != "testers")) return false;
        if (Release.Number("v" + version) != null && Release.Number("v" + version).Pre != null && channel != "testers") return false;
        if (Release.Number("v" + version) == null || sequence <= 0 || rollout < 1 || rollout > 100) return false;
        if (minimum_launcher != null && Release.Number("v" + minimum_launcher) == null) return false;
        if (mirrors != null && (mirrors.Count > 4 || mirrors.Any(u => !HttpsFolder(u)))) return false;
        if (files == null || files.Count == 0 || files.Count > 20000) return false;
        var seen = new HashSet<string>(Files.Names);
        long total = 0;
        foreach (var f in files) {
            if (f == null || !SafePath(f.path) || !seen.Add(f.path) || f.sha256 == null || !Hex.IsMatch(f.sha256)) return false;
            if (f.size < 0 || f.size > (8L << 30) || f.blob_size <= 0 || f.blob_size > f.size + (1L << 20)) return false;
            total += f.size;
        }
        if (total > (32L << 30)) return false;
        foreach (var required in new[]{"Kelvaroq.exe","kelvaroq-desktop.exe",FileList}) if (!seen.Contains(required)) return false;
        foreach (var d in new[]{installer,package})
            if (d != null && (d.path == null || d.path.Length > 200 || !ServicePath.IsMatch(d.path) || d.path.Contains("..") ||
                d.size <= 0 || d.size > (8L << 30) || d.sha256 == null || !Hex.IsMatch(d.sha256))) return false;
        return true;
    }
    internal static bool SafePath(string path) {
        if (String.IsNullOrEmpty(path) || path.Length > 240 || path.Contains("\\") || path.Contains(":") || path.StartsWith("/")) return false;
        var parts = path.Split('/');
        if (parts[0].StartsWith(".kelvaroq-",StringComparison.OrdinalIgnoreCase)) return false;
        try { foreach (var part in parts) { if (part == "." || part == "..") return false; Files.ValidPart(part); } }
        catch (Problem) { return false; }
        return true;
    }
    internal static string Local(string path) { return path.Replace('/','\\'); }
    static bool HttpsFolder(string source) {
        Uri url;
        return source != null && source.EndsWith("/") && source.Length <= 200 && Uri.TryCreate(source,UriKind.Absolute,out url) &&
            url.Query.Length == 0 && url.Fragment.Length == 0 && url.UserInfo.Length == 0 && url.Scheme == Uri.UriSchemeHttps && url.IsDefaultPort;
    }
}

internal static class HybridChannels {
    internal const string FileName = "channels-hybrid.json";
    static readonly object gate = new object();
    static List<string> Read(string root,out bool unreadable) {
        unreadable = false;
        string path = Path.Combine(root,FileName);
        try {
            if (!File.Exists(path)) return new List<string>();
            var names = Files.Json.Deserialize<List<string>>(File.ReadAllText(path));
            if (names != null) return names;
        } catch (Exception e) {
            if (!(Diagnostics.Unavailable(e) || e is ArgumentException || e is InvalidOperationException)) throw;
        }
        unreadable = true;
        return new List<string>();
    }
    internal static bool Holds(string root,string channel) {
        lock (gate) {
            bool unreadable;
            var names = Read(root,out unreadable);
            return unreadable || names.Contains(channel);
        }
    }
}
}
