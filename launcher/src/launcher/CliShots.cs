// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Kelvaroq {
internal static class CliShots {
    internal const int DefaultWidth = 1280, LeastWidth = 160, MostWidth = 1568, Quality = 85;
    internal static readonly string[] ShotKeys = {"id","name","zone","pass","checkpoint","hour","width","height","bytes"};
    internal static readonly string[] ViewKeys = {"event","schema","command","id","name","view","width","height","crop","bytes","source_width","source_height"};
    internal static readonly string[] PairKeys = {"zone","hour","checkpoint","a","b"};
    internal static Func<bool> AllowedProbe;
    internal static bool Allowed(Preferences prefs) { return AllowedProbe != null ? AllowedProbe() : AgentPolicy.Of(prefs).Shots; }
    internal static int Run(Cli.Request r,string home) {
        switch (r.Sub) {
            case "get": return Get(r,home);
            case "pair": return Pair(r,home);
            default: return List(r,home);
        }
    }
    internal sealed class Shot {
        internal string Name, File, Checkpoint;
        internal int Zone, Pass, Width, Height;
        internal int? Hour;
        internal long Bytes;
    }
    internal static List<Shot> Of(string home,string folder) {
        var doc = Confined.ReadJson(home,Path.Combine(folder,BenchCaptures.FolderName,BenchCaptures.ManifestFile),AgentStore.MostResults);
        var list = doc.Get("shots") as ArrayList;
        if (list == null) return null;
        var shots = new List<Shot>();
        foreach (Dictionary<string,object> s in list.Cast<object>().OfType<Dictionary<string,object>>()) {
            string file = s.Get("file") as string;
            if (file == null || !file.EndsWith(".jpg",StringComparison.OrdinalIgnoreCase)) continue;
            string name = file.Substring(0,file.Length - 4);
            if (!AgentStore.IsShot(name)) continue;
            shots.Add(new Shot { Name = name, File = file, Zone = s.Get("zone") is int ? (int)s["zone"] : 0, Pass = s.Get("pass") is int ? (int)s["pass"] : 0,
                Checkpoint = s.Get("checkpoint") as string, Hour = s.Get("hour") as int?, Width = s.Get("width") is int ? (int)s["width"] : 0,
                Height = s.Get("height") is int ? (int)s["height"] : 0, Bytes = s.Get("bytes") is int ? (int)s["bytes"] : 0 });
        }
        return shots;
    }
    static Dictionary<string,object> Json(string run,Shot s) {
        return new Dictionary<string,object> { {"id","shot:" + run.Substring(run.IndexOf(':') + 1) + "/" + s.Name}, {"name",s.Name}, {"zone",s.Zone}, {"pass",s.Pass},
            {"checkpoint",s.Checkpoint}, {"hour",s.Hour}, {"width",s.Width}, {"height",s.Height}, {"bytes",s.Bytes} };
    }
    static AgentStore.RunRef Run(string home,string id,out int code) {
        code = Cli.Ok;
        string reason;
        var run = AgentStore.Resolve(home,id,out reason);
        if (run != null) return run;
        code = reason == "not_found" ? Cli.Fail(Cli.NoGame,"not_found","no such run: " + id + " (see \"results list\")")
            : Cli.Fail(reason == "outside_root" ? Cli.Refused : Cli.Usage,reason,"not a run's id: " + id);
        return null;
    }
    static int List(Cli.Request r,string home) {
        int code;
        var run = Run(home,r.Words[0],out code); if (run == null) return code;
        var shots = Of(home,run.Folder) ?? new List<Shot>();
        foreach (var s in shots) Cli.Say("shot",Json(run.Id,s),s.Name + "  zone " + s.Zone + ", " + (s.Hour.HasValue ? s.Hour + " h, " : "") + s.Checkpoint + "  " + s.Width + "x" + s.Height);
        Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","shots"}, {"id",run.Id}, {"shots",shots.Count} },shots.Count == 0 ? "No capture in " + run.Id + "." : shots.Count + " capture(s).");
        return Cli.Ok;
    }
    static int Get(Cli.Request r,string home) {
        int code;
        var run = Run(home,r.Words[0],out code); if (run == null) return code;
        string name = r.Words[1].EndsWith(".jpg",StringComparison.OrdinalIgnoreCase) ? r.Words[1].Substring(0,r.Words[1].Length - 4) : r.Words[1];
        if (!AgentStore.IsShot(name)) return Cli.Fail(Cli.Usage,"bad_id","not a capture's name: " + r.Words[1]);
        var shot = (Of(home,run.Folder) ?? new List<Shot>()).FirstOrDefault(s => s.Name == name);
        if (shot == null) return Cli.Fail(Cli.NoGame,"not_found","no capture " + name + " in " + run.Id + " (see \"shots list\")");
        string reason;
        using (var source = Confined.OpenRead(home,Path.Combine(run.Folder,BenchCaptures.FolderName,shot.File),out reason)) {
        if (source == null) return reason == "not_found" ? Cli.Fail(Cli.NoGame,"not_found","the capture's file is missing: " + shot.File)
            : Cli.Fail(Cli.Refused,reason,"the capture is outside the Kelvaroq folder");
        if (source.Length > AgentStore.MostImage) return Cli.Fail(Cli.Refused,"too_large","the capture is larger than " + (AgentStore.MostImage >> 20) + " MB");
        int w, h, sw, sh;
        byte[] jpeg;
        try { jpeg = Encode(source,r.Crop,r.MaxWidth,out w,out h,out sw,out sh); }
        catch (ArgumentOutOfRangeException e) { return Cli.Fail(Cli.Usage,null,"--crop: " + e.ParamName); }
        catch (Exception e) { if (!(e is NotSupportedException || e is FileFormatException || e is IOException || e is InvalidOperationException)) throw; return Cli.Fail(Cli.Failed,null,"the capture could not be read: " + e.Message); }
        var said = new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","shots"}, {"id",Json(run.Id,shot)["id"]}, {"name",name}, {"view",null},
            {"width",w}, {"height",h}, {"crop",r.Crop == null ? null : r.Crop.Cast<object>().ToList()}, {"bytes",jpeg.Length}, {"source_width",sw}, {"source_height",sh} };
        if (r.Inline) {
            said["data"] = Convert.ToBase64String(jpeg); said["mime"] = "image/jpeg";
            Cli.Say("result",said,name + " (" + w + "x" + h + ", " + jpeg.Length + " bytes)");
            return Cli.Ok;
        }
        string stem = run.Id.Substring(run.Id.IndexOf(':') + 1).Replace('/','_') + "_" + name + (r.Crop != null ? "_c" + String.Join("-",r.Crop) : "") + "_w" + r.MaxWidth;
        string view = AgentStore.Sub(home,AgentStore.View), target = Path.Combine(view,stem + ".jpg");
        try {
            Confined.WriteBytes(home,target,jpeg);
            Prune(home,view,64);
        } catch (IOException e) { return Cli.Fail(Cli.Refused,"outside_root","agent\\view is not a plain folder of the Kelvaroq folder: " + e.Message); }
        said["view"] = Path.GetFileName(target);
        Cli.Say("result",said,"agent\\view\\" + Path.GetFileName(target) + " (" + w + "x" + h + ")");
        return Cli.Ok;
        }
    }
    internal static byte[] Encode(Stream source,int[] crop,int width,out int w,out int h,out int sw,out int sh) {
        BitmapSource image;
        var decoder = BitmapDecoder.Create(source,BitmapCreateOptions.PreservePixelFormat,BitmapCacheOption.OnLoad);
        image = decoder.Frames[0];
        sw = image.PixelWidth; sh = image.PixelHeight;
        if (crop != null) {
            if (crop[0] + crop[2] > sw || crop[1] + crop[3] > sh) throw new ArgumentOutOfRangeException("x,y,w,h must lie inside the original's " + sw + "x" + sh);
            image = new CroppedBitmap(image,new Int32Rect(crop[0],crop[1],crop[2],crop[3]));
        }
        if (image.PixelWidth > width) {
            double scale = (double)width / image.PixelWidth;
            image = new TransformedBitmap(image,new ScaleTransform(scale,scale));
        }
        w = image.PixelWidth; h = image.PixelHeight;
        var encoder = new JpegBitmapEncoder { QualityLevel = Quality };
        encoder.Frames.Add(BitmapFrame.Create(image));
        var output = new MemoryStream();
        encoder.Save(output);
        return output.ToArray();
    }
    static void Prune(string home,string folder,int keep) {
        var old = Confined.Entries(home,folder,"*.jpg",false).Select(f => new { f, t = Confined.Stat(home,f) }).Where(x => x.t != null)
            .OrderByDescending(x => x.t.Item2).Skip(keep).Select(x => x.f).ToList();
        foreach (var f in old) Confined.Delete(home,f);
    }
    static int Pair(Cli.Request r,string home) {
        int code;
        var a = Run(home,r.Words[0],out code); if (a == null) return code;
        var b = Run(home,r.Words[1],out code); if (b == null) return code;
        var sa = Of(home,a.Folder) ?? new List<Shot>(); var sb = Of(home,b.Folder) ?? new List<Shot>();
        Func<Shot,string> key = s => s.Zone + "|" + (s.Hour.HasValue ? s.Hour.Value.ToString(CultureInfo.InvariantCulture) : "") + "|" + s.Checkpoint;
        var pairs = new List<object>();
        var left = new List<object>();
        foreach (var s in sa) {
            var other = sb.FirstOrDefault(x => key(x) == key(s));
            if (other != null) pairs.Add(new Dictionary<string,object> { {"zone",s.Zone}, {"hour",s.Hour}, {"checkpoint",s.Checkpoint}, {"a",s.Name}, {"b",other.Name} });
            else left.Add(s.Name);
        }
        var right = sb.Where(x => !sa.Any(s => key(s) == key(x))).Select(x => (object)x.Name).ToList();
        var said = new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","shots"}, {"a",a.Id}, {"b",b.Id}, {"pairs",pairs}, {"only_a",left}, {"only_b",right} };
        Cli.Say("result",said,pairs.Count + " pair(s) of captures" + (left.Count + right.Count > 0 ? ", " + (left.Count + right.Count) + " without a match" : ""));
        return Cli.Ok;
    }
}
}
