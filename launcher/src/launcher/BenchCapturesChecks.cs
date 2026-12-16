// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Threading;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Kelvaroq {
internal static class BenchCapturesChecks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("benchShots: " + what); }

    internal static byte[] Jpeg(int width,int height,int seed = 1,bool meta = false,int quality = 85) {
        var pixels = new byte[width * height * 3];
        for (int y = 0; y < height; y++)
            for (int x = 0; x < width; x++) {
                int at = (y * width + x) * 3;
                pixels[at] = (byte)(x * 255 / Math.Max(1,width - 1)); pixels[at + 1] = (byte)(y * 255 / Math.Max(1,height - 1)); pixels[at + 2] = (byte)(seed * 37);
            }
        var source = BitmapSource.Create(width,height,96,96,PixelFormats.Bgr24,null,pixels,width * 3);
        BitmapMetadata metadata = null;
        if (meta) { metadata = new BitmapMetadata("jpg"); metadata.ApplicationName = "stand-in"; metadata.Comment = "stand-in"; }
        var encoder = new JpegBitmapEncoder { QualityLevel = quality };
        encoder.Frames.Add(BitmapFrame.Create(source,null,metadata,null));
        using (var s = new MemoryStream()) { encoder.Save(s); return s.ToArray(); }
    }
    static void Write(string folder,string name,byte[] bytes) { Directory.CreateDirectory(folder); File.WriteAllBytes(Path.Combine(folder,name),bytes); }

    internal static void Run(string root,string home) {
        string runs = Path.Combine(root,"bench-shots"); Directory.CreateDirectory(runs);
        string a = Path.Combine(runs,"20261209-120000"), aShots = Path.Combine(a,BenchCaptures.FolderName);
        Write(aShots,"zone1-12h-q1.jpg",Jpeg(1280,720,1)); Write(aShots,"zone1-22h-q3.jpg",Jpeg(1280,720,2)); Write(aShots,"zone2-12h-q1.jpg",Jpeg(1280,720,3));
        Write(aShots,"zone4-12h-q1.jpg",Jpeg(1280,720,4));
        Write(Path.Combine(a,"x"),"evil.jpg",Jpeg(640,360,5));
        File.WriteAllText(Path.Combine(aShots,BenchCaptures.ManifestFile),"{\"format\":\"kelvaroq-bench-shots\",\"version\":1,\"shots\":["
            + "{\"file\":\"zone1-22h-q3.jpg\",\"zone\":1,\"pass\":1,\"checkpoint\":\"three_quarters\",\"hour\":22,\"position\":[-6248.99,-6916.17,18.69],\"width\":1280,\"height\":720,\"source\":[2560,1440],\"bytes\":1,\"late_ms\":9.8},"
            + "{\"file\":\"zone1-12h-q1.jpg\",\"zone\":1,\"pass\":1,\"checkpoint\":\"quarter\",\"hour\":12,\"position\":[1,2,3],\"width\":1280,\"height\":720,\"source\":[2560,1440],\"bytes\":1,\"late_ms\":4},"
            + "{\"file\":\"zone2-12h-q1.jpg\",\"zone\":2,\"checkpoint\":\"quarter\",\"hour\":12},"
            + "{\"file\":\"zone3-12h-q1.jpg\",\"zone\":3,\"checkpoint\":\"quarter\",\"hour\":12},"
            + "{\"file\":\"..\\\\x\\\\evil.jpg\",\"zone\":3,\"checkpoint\":\"quarter\",\"hour\":12},"
            + "{\"file\":\"zone1-12h-q1.jpg\",\"zone\":1,\"checkpoint\":\"quarter\",\"hour\":12}]}");
        var read = BenchCaptures.Read(a);
        Need(read.Count == 3 && read.Select(s => s.Name).SequenceEqual(new[]{ "zone1-12h-q1", "zone1-22h-q3", "zone2-12h-q1" }),"shots.json read, in order (" + String.Join(", ",read.Select(s => s.Name)) + ")");
        var q3 = read[1];
        Need(q3.Zone == 1 && q3.Point == 3 && q3.Hour == 22 && q3.Checkpoint == "three_quarters" && q3.Width == 1280 && q3.Height == 720 && q3.Source[0] == 2560
            && Math.Abs(q3.Position[0] + 6248.99) < 1e-6 && q3.LateMs == 9.8 && q3.Bytes == new FileInfo(Path.Combine(aShots,"zone1-22h-q3.jpg")).Length,"shots.json's facts");
        Need(read[2].Width == 0 && read[2].Source == null && read[2].Position == null && read[2].LateMs == null,"a capture shots.json says little of");
        string b = Path.Combine(runs,"20261209-130000"), bShots = Path.Combine(b,BenchCaptures.FolderName);
        foreach (var name in new[]{ "zone1-12h-q1.jpg", "zone2-23h-q3.jpg", "zone17-12h-q1.jpg", "zone1-24h-q1.jpg", "zone1-12h-q4.jpg", "zone01-12h-q1.jpg", "zone1-2h-q1.jpg", "zone1-12h-q1.jpeg", "shot.jpg" })
            Write(bShots,name,Jpeg(1280,720,7));
        File.WriteAllText(Path.Combine(bShots,"notes.txt"),"not a capture");
        Write(bShots,"zone3-12h-q1.jpg",new byte[0]);
        var named = BenchCaptures.Read(b);
        Need(named.Count == 2 && named[0].Name == "zone1-12h-q1" && named[1].Name == "zone2-23h-q3" && named[1].Hour == 23 && named[1].Point == 3 && named[1].Width == 0,
            "the names' fallback (" + String.Join(", ",named.Select(s => s.Name)) + ")");
        File.WriteAllText(Path.Combine(bShots,BenchCaptures.ManifestFile),"{\"format\":\"kelvaroq-bench-shots\",\"version\":1,\"shots\":[");
        Need(BenchCaptures.Read(b).Count == 2,"an unreadable shots.json: the names");
        File.WriteAllText(Path.Combine(bShots,BenchCaptures.ManifestFile),"{\"format\":\"other\",\"version\":1,\"shots\":[]}");
        Need(BenchCaptures.Read(b).Count == 2,"a shots.json of another format: the names");
        File.WriteAllText(Path.Combine(bShots,BenchCaptures.ManifestFile),"{\"format\":\"kelvaroq-bench-shots\",\"version\":2,\"shots\":[]}");
        Need(BenchCaptures.Read(b).Count == 2,"a shots.json of another version: the names");
        File.Delete(Path.Combine(bShots,BenchCaptures.ManifestFile));
        string none = Path.Combine(runs,"20261209-140000"); Directory.CreateDirectory(none);
        Need(BenchCaptures.Read(none).Count == 0 && BenchCaptures.FolderOf(none) == null && BenchCaptures.Read(null).Count == 0,"no captures");
        string series = Path.Combine(runs,"20261209-150000");
        Benchmark.SavePlan(series,Benchmark.Plan(false,3,Benchmark.Builtin),0,0,Benchmark.Builtin);
        Write(Path.Combine(series,BenchCaptures.FolderName),"zone1-12h-q1.jpg",Jpeg(1280,720,8));
        Directory.CreateDirectory(Benchmark.RoundFolder(series,1)); Directory.CreateDirectory(Benchmark.RoundFolder(series,2));
        Need(BenchCaptures.Read(Benchmark.RoundFolder(series,1)).Count == 1 && BenchCaptures.Read(Benchmark.RoundFolder(series,2)).Count == 0 && BenchCaptures.Read(series).Count == 1,
            "a series: its first run's captures");
        string compare = Path.Combine(runs,"20261209-160000");
        var session = new BenchConfigs.Session { Folder = compare, Started = new DateTime(2026,12,9,16,0,0,DateTimeKind.Utc) };
        session.Configs.Add(new BenchConfig { Current = true }); session.Configs.Add(new BenchConfig { Mode = "performance" }); session.Configs.Add(new BenchConfig { Mode = "quality" });
        BenchConfigs.Save(session);
        Write(Path.Combine(BenchConfigs.ConfigFolder(compare,1),BenchCaptures.FolderName),"zone1-12h-q1.jpg",Jpeg(1280,720,9));
        Write(Path.Combine(BenchConfigs.ConfigFolder(compare,1),BenchCaptures.FolderName),"zone2-12h-q1.jpg",Jpeg(1280,720,10));
        Directory.CreateDirectory(BenchConfigs.ConfigFolder(compare,2));
        Write(Path.Combine(BenchConfigs.ConfigFolder(compare,3),BenchCaptures.FolderName),"zone1-12h-q1.jpg",Jpeg(1280,720,11));
        Need(BenchCaptures.Read(BenchConfigs.ConfigFolder(compare,3)).Count == 1,"a comparison: each configuration's own");

        var pairs = BenchCaptures.Pairs(read,named);
        Need(pairs.Count == 4 && pairs[0].Zone == 1 && pairs[0].Point == 1 && pairs[0].A == read[0] && pairs[0].B == named[0]
            && pairs[1].Zone == 1 && pairs[1].Point == 3 && pairs[1].B == null && pairs[2].Zone == 2 && pairs[2].Point == 1 && pairs[2].B == null
            && pairs[3].Zone == 2 && pairs[3].Point == 3 && pairs[3].A == null && pairs[3].B == named[1],"pairs by zone and point");
        Need(BenchCaptures.Pairs(read,new List<BenchCaptures.Shot>()).All(p => p.B == null) && BenchCaptures.Pairs(new List<BenchCaptures.Shot>(),new List<BenchCaptures.Shot>()).Count == 0,
            "pairs with one side empty");

        var english = new Locale("en","en");
        string[] keys = { "benchShots", "benchShotNone", "benchShotAt_1", "benchShotAt_2", "benchShotAt_3", "benchShotOpen" };
        foreach (string code in Locale.Codes) {
            var l = new Locale(code,code);
            foreach (string key in keys)
                Need(l.Strings.ContainsKey(key) && l.Strings[key].Trim().Length > 0 && (code == "en" || (key == "benchShots" && code != "de" && code != "ru")
                    || l.Strings[key] != english.Strings[key]),key + " in " + code);
        }

        var at = new DateTime(2026,12,9,12,0,0,DateTimeKind.Utc);
        var recordA = new BenchRecord { Folder = a, At = at, Launcher = "0.3.1-test.30", Status = "complete", Fps = 61.2, Low1 = 44.0 };
        var recordB = new BenchRecord { Folder = b, At = at.AddDays(1), Launcher = "0.3.1-test.31", Status = "complete", Fps = 63.5, Low1 = 45.1 };
        Shell.BenchShotsWindow(home,a,none,recordA,recordB);
        Console.WriteLine("benchShots: shots.json and the names, a series' and a comparison's, pairs, the words, the window");
    }
}
}
