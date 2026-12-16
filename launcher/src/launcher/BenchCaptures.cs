// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using System.Windows.Media.Imaging;

namespace Kelvaroq {
internal static class BenchCaptures {
    internal const string FolderName = "shots", ManifestFile = "shots.json", Format = "kelvaroq-bench-shots";
    internal const int Version = 1;
    internal const int MostWidth = 1920;
    internal static readonly string[] Checkpoints = { "quarter", "half", "three_quarters" };
    static readonly Regex Named = new Regex(@"^zone([1-9]|1[0-6])-([01][0-9]|2[0-3])h-q([123])\.jpg$",RegexOptions.CultureInvariant);
    const long MostFile = 16L << 20;

    internal sealed class Shot {
        internal string FilePath, Name;
        internal int Zone, Hour, Point, Width, Height;
        internal long Bytes;
        internal int[] Source;
        internal double[] Position;
        internal double? LateMs;
        internal string Checkpoint { get { return Checkpoints[Point - 1]; } }
        internal int Key { get { return Zone * 10 + Point; } }
    }

    internal static string FolderOf(string run) {
        if (String.IsNullOrEmpty(run)) return null;
        try {
            string own = Path.Combine(run,FolderName);
            if (Directory.Exists(own)) return Plain(own) ? own : null;
            int round;
            string session = Benchmark.SessionOf(run,out round);
            if (session != null && round == 1) {
                string first = Path.Combine(session,FolderName);
                if (Directory.Exists(first)) return Plain(first) ? first : null;
            }
        } catch (Exception e) { if (!(e is ArgumentException || e is NotSupportedException || e is IOException || e is UnauthorizedAccessException)) throw; }
        return null;
    }
    static bool Plain(string folder) { return (File.GetAttributes(folder) & FileAttributes.ReparsePoint) == 0; }

    internal static List<Shot> Read(string run) {
        string folder = FolderOf(run);
        if (folder == null) return new List<Shot>();
        try { return FromManifest(folder) ?? FromNames(folder); }
        catch (Exception e) { if (e is IOException || e is UnauthorizedAccessException) return new List<Shot>(); throw; }
    }
    static List<Shot> FromManifest(string folder) {
        string path = Path.Combine(folder,ManifestFile);
        if (!File.Exists(path) || new FileInfo(path).Length > 1 << 20) return null;
        Dictionary<string,object> doc;
        try { doc = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path,Encoding.UTF8)); }
        catch (ArgumentException) { return null; } catch (InvalidOperationException) { return null; }
        var list = doc.Get("shots") as ArrayList;
        if (doc == null || doc.Get("format") as string != Format || !(doc.Get("version") is int) || (int)doc["version"] != Version || list == null) return null;
        var shots = new List<Shot>();
        foreach (var item in list.Cast<object>().Take(64)) {
            var d = item as Dictionary<string,object>;
            var shot = Of(folder,d.Get("file") as string);
            if (shot == null) continue;
            shot.Width = Count(d.Get("width")); shot.Height = Count(d.Get("height"));
            var source = d.Get("source") as ArrayList;
            if (source != null && source.Count == 2 && Count(source[0]) > 0 && Count(source[1]) > 0) shot.Source = new[]{ Count(source[0]), Count(source[1]) };
            var position = d.Get("position") as ArrayList;
            if (position != null && position.Count == 3 && position.Cast<object>().All(v => Real(v).HasValue)) shot.Position = position.Cast<object>().Select(v => Real(v).Value).ToArray();
            var late = Real(d.Get("late_ms"));
            if (late.HasValue && late.Value >= 0) shot.LateMs = late;
            shots.Add(shot);
        }
        return Ordered(shots);
    }
    static List<Shot> FromNames(string folder) {
        return Ordered(Directory.GetFiles(folder,"*.jpg").Select(f => Of(folder,Path.GetFileName(f))).Where(s => s != null).ToList());
    }
    static Shot Of(string folder,string name) {
        if (name == null) return null;
        var m = Named.Match(name);
        if (!m.Success) return null;
        var file = new FileInfo(Path.Combine(folder,name));
        if (!file.Exists || file.Length == 0 || (file.Attributes & FileAttributes.ReparsePoint) != 0) return null;
        return new Shot { FilePath = file.FullName, Name = name.Substring(0,name.Length - 4), Bytes = file.Length,
            Zone = Int32.Parse(m.Groups[1].Value,CultureInfo.InvariantCulture), Hour = Int32.Parse(m.Groups[2].Value,CultureInfo.InvariantCulture),
            Point = Int32.Parse(m.Groups[3].Value,CultureInfo.InvariantCulture) };
    }
    static List<Shot> Ordered(List<Shot> shots) {
        return shots.GroupBy(s => s.Key).Select(g => g.First()).OrderBy(s => s.Zone).ThenBy(s => s.Point).ToList();
    }
    static int Count(object v) {
        if (!(v is int)) return 0;
        int n = (int)v;
        return n > 0 && n <= 16384 ? n : 0;
    }
    static double? Real(object v) {
        if (v == null || v is bool || v is string) return null;
        try { double d = Convert.ToDouble(v,CultureInfo.InvariantCulture); return Double.IsNaN(d) || Double.IsInfinity(d) ? null : (double?)d; }
        catch (Exception e) { if (e is FormatException || e is InvalidCastException || e is OverflowException) return null; throw; }
    }

    internal sealed class Pair { internal int Zone, Point; internal Shot A, B; }
    internal static List<Pair> Pairs(List<Shot> a,List<Shot> b) {
        return a.Concat(b).Select(s => s.Key).Distinct().OrderBy(k => k)
            .Select(k => new Pair { Zone = k / 10, Point = k % 10, A = a.FirstOrDefault(s => s.Key == k), B = b.FirstOrDefault(s => s.Key == k) }).ToList();
    }

    internal static byte[] Load(string path) {
        try {
            using (var s = new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete)) {
                if (s.Length == 0 || s.Length > MostFile) return null;
                var bytes = new byte[s.Length];
                int at = 0, n;
                while (at < bytes.Length && (n = s.Read(bytes,at,bytes.Length - at)) > 0) at += n;
                return at == bytes.Length ? bytes : null;
            }
        } catch (Exception e) { if (e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is NotSupportedException) return null; throw; }
    }
    internal static BitmapSource Picture(byte[] bytes,int width) {
        if (bytes == null || bytes.Length == 0) return null;
        try {
            int pixels, high;
            if (!Size(bytes,out pixels,out high)) return null;
            var image = new BitmapImage();
            using (var stream = new MemoryStream(bytes)) {
                image.BeginInit();
                image.CacheOption = BitmapCacheOption.OnLoad;
                image.CreateOptions = BitmapCreateOptions.IgnoreColorProfile;
                image.DecodePixelWidth = Math.Max(1,Math.Min(width,pixels));
                image.StreamSource = stream;
                image.EndInit();
            }
            image.Freeze();
            return image;
        } catch (Exception e) {
            if (e is OutOfMemoryException) throw;
            return null;
        }
    }
    internal static BitmapSource Picture(string path,int width) { return Picture(Load(path),width); }
    internal static bool Size(byte[] bytes,out int width,out int height) {
        width = height = 0;
        try {
            using (var probe = new MemoryStream(bytes)) {
                var decoder = BitmapDecoder.Create(probe,BitmapCreateOptions.DelayCreation | BitmapCreateOptions.IgnoreColorProfile,BitmapCacheOption.None);
                if (!(decoder is JpegBitmapDecoder) || decoder.Frames.Count == 0) return false;
                width = decoder.Frames[0].PixelWidth; height = decoder.Frames[0].PixelHeight;
                return width > 0 && height > 0 && width <= 16384 && height <= 16384;
            }
        } catch (Exception e) {
            if (e is OutOfMemoryException) throw;
            return false;
        }
    }

}
}
