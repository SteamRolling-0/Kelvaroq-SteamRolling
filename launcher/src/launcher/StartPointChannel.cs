// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class StartPointChannel {
    internal const string Format = "kelvaroq-start-points";
    internal const int Version = 1, MaxBytes = 512 * 1024, MaxPoints = 200, MaxText = 400;
    internal const long MaxArchive = 64L << 20;
    internal const string CacheName = "start-points.json";
    static readonly Regex IdShape = new Regex(@"\A[a-z0-9][a-z0-9-]{0,39}\z"), Hex64 = new Regex(@"\A[0-9a-f]{64}\z"),
        Title = new Regex(@"\A[0-9A-Fa-f]{8}\z"), Language = new Regex(@"\A[a-z]{2}(?:-[A-Z]{2})?\z"),
        ServicePath = new Regex(@"\A[A-Za-z0-9][A-Za-z0-9._-]*(/[A-Za-z0-9][A-Za-z0-9._-]*)*\.zip\z");

    internal sealed class Entry {
        internal string Id, Title, Added, Path, Sha256;
        internal long Size;
        internal Dictionary<string,string> Name, Situation;
    }
    internal sealed class Catalog {
        internal string Channel, Generated;
        internal readonly List<Entry> Points = new List<Entry>();
        internal readonly List<string> SetAside = new List<string>();
    }

    static void Log(string home,string line) { if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,line); }
    internal static Catalog Cached(string home,bool preview) {
        try {
            string path = Path.Combine(home,CacheName);
            return File.Exists(path) ? Open(File.ReadAllText(path),Changelog.Channel(preview)) : null;
        } catch (Exception e) { if (Diagnostics.Unavailable(e)) return null; throw; }
    }

    internal static Catalog Open(string text,string channel) {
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
    internal static Catalog Parse(byte[] payload,string channel) {
        Dictionary<string,object> top;
        try { top = Files.Json.DeserializeObject(new UTF8Encoding(false,true).GetString(payload)) as Dictionary<string,object>; }
        catch (Exception e) { if (e is ArgumentException || e is InvalidOperationException || e is DecoderFallbackException) return null; throw; }
        if (top == null) return null;
        object version = Field(top,"version");
        var list = Field(top,"points") as IList;
        if (Field(top,"format") as string != Format || !(version is int) || (int)version != Version || Field(top,"product") as string != "kelvaroq" ||
            Field(top,"channel") as string != channel || list == null) return null;
        var catalog = new Catalog { Channel = channel, Generated = Field(top,"generated") as string };
        var ids = new HashSet<string>(StringComparer.Ordinal);
        for (int i = 0; i < list.Count; i++) {
            if (catalog.Points.Count == MaxPoints) { catalog.SetAside.Add((list.Count - i) + " past the first " + MaxPoints); break; }
            string why;
            var entry = Read(list[i] as Dictionary<string,object>,out why);
            if (entry != null && !ids.Add(entry.Id)) { entry = null; why = "id given twice"; }
            if (entry == null) { catalog.SetAside.Add("entry " + (i + 1) + ": " + why); continue; }
            catalog.Points.Add(entry);
        }
        return catalog;
    }
    static object Field(Dictionary<string,object> d,string key) { object v; return d != null && d.TryGetValue(key,out v) ? v : null; }
    static Entry Read(Dictionary<string,object> item,out string why) {
        why = null;
        if (item == null) { why = "not an object"; return null; }
        var id = Field(item,"id") as string; var title = Field(item,"title") as string; var added = Field(item,"added") as string;
        var archive = Field(item,"archive") as Dictionary<string,object>;
        if (id == null || !IdShape.IsMatch(id)) { why = "id"; return null; }
        if (title == null || !Title.IsMatch(title)) { why = "title"; return null; }
        if (added != null && added.Length > 32) { why = "added"; return null; }
        var name = Texts(Field(item,"name"));
        if (name == null || name.Count == 0) { why = "name"; return null; }
        object situationField = Field(item,"situation");
        var situation = situationField == null ? new Dictionary<string,string>() : Texts(situationField);
        if (situation == null) { why = "situation"; return null; }
        if (archive == null) { why = "archive"; return null; }
        var path = Field(archive,"path") as string; var sha = Field(archive,"sha256") as string; object size = Field(archive,"size");
        long bytes = size is int ? (int)size : size is long ? (long)size : -1;
        if (path == null || path.Length > 200 || !ServicePath.IsMatch(path)) { why = "archive.path"; return null; }
        if (sha == null || !Hex64.IsMatch(sha)) { why = "archive.sha256"; return null; }
        if (bytes <= 0 || bytes > MaxArchive) { why = "archive.size"; return null; }
        return new Entry { Id = id, Title = title.ToUpperInvariant(), Added = added, Path = path, Sha256 = sha, Size = bytes, Name = name, Situation = situation };
    }
    static Dictionary<string,string> Texts(object value) {
        var d = value as Dictionary<string,object>;
        if (d == null || d.Count > 16) return null;
        var texts = new Dictionary<string,string>(StringComparer.Ordinal);
        foreach (var pair in d) {
            var s = pair.Value as string;
            if (!Language.IsMatch(pair.Key) || s == null || s.Trim().Length == 0 || s.Length > MaxText || s.Any(Char.IsControl)) return null;
            texts[pair.Key] = s.Trim();
        }
        return texts;
    }
    internal static string Localized(Dictionary<string,string> texts,string language) {
        if (texts == null || texts.Count == 0) return null;
        string s;
        if (language != null && texts.TryGetValue(language,out s)) return s;
        if (texts.TryGetValue("en",out s)) return s;
        return texts.OrderBy(t => t.Key,StringComparer.Ordinal).First().Value;
    }

    internal static string Kept(string home,Entry e) { return Path.Combine(StartPoints.Folder(home),"team",e.Sha256 + ".zip"); }
    internal static bool Matches(string file,Entry e) {
        var info = new FileInfo(file);
        if (!info.Exists || info.Length != e.Size) return false;
        using (var input = File.OpenRead(file)) return Files.Hash(input) == e.Sha256;
    }
    internal static string Fetch(string home,Entry e) {
        string file = Kept(home,e);
        if (File.Exists(file) && Matches(file,e)) return file;
        throw new Problem("startDownload");
    }
}
}
