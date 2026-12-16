// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Kelvaroq {
internal static partial class Demo {
    internal static readonly DateTime Clock = new DateTime(2026,11,26,18,0,0,DateTimeKind.Utc);
    internal static string Folder(string title) { return @"D:\Games\" + title + @"\Content"; }
    internal static JournalSession Journal(bool failed) {
        var s = new JournalSession { Title = "Glass Meridian", Afterwards = true };
        string e = ((char)27).ToString();
        var at = Clock.AddMinutes(-3);
        Func<double,string,string,string,string> traced = (seconds,level,target,text) => {
            string colour = level == "ERROR" ? "31" : level == "WARN" ? "33" : "32";
            return e + "[2m" + at.AddSeconds(seconds).ToString("yyyy-MM-ddTHH:mm:ss.ffffffZ",System.Globalization.CultureInfo.InvariantCulture) + e + "[0m " +
                e + "[" + colour + "m" + level.PadLeft(5) + e + "[0m " + e + "[2m" + target + e + "[0m" + e + "[2m:" + e + "[0m " + text;
        };
        foreach (string line in new[]{
            "kelvaroq-state preparing 3900 3900", "kelvaroq-state starting",
            traced(0.0,"INFO","kelvaroq_engine::run","engine kv4 a8639551, console Xbox Series X, language fr"),
            "build          a8639551",
            "title          4F1A22C0, storage D:\\Kelvaroq\\data\\4F1A22C0\\storage (2048 MB)",
            "console        Xbox Series X",
            traced(0.4,"INFO","kelvaroq_gpu::device","device: D3D12 device made on NVIDIA GeForce RTX 4070 (12 GB), driver 32.0.16.2114"),
            traced(0.6,"INFO","kelvaroq_gpu::shader_replace","shader replacements: folder read files=1204"),
            traced(0.7,"INFO","kelvaroq_gpu::shader_replace","shader replaced hash=\"b8f3f7979d6bbc50\" stage=\"compute\""),
            traced(0.7,"INFO","kelvaroq_gpu::shader_replace","shader replaced hash=\"191ecaed66eea3b1\" stage=\"compute\""),
            traced(1.1,"INFO","kelvaroq_gpu::pipeline::make","pipelines: 3900 of 3900 ready from the cache, none to make"),
            traced(1.3,"INFO","kelvaroq_hle::modules::mods","mod loaded: Better Lanterns 1.2 (3 files)"),
            traced(1.3,"INFO","kelvaroq_hle::modules::kernel","host dll: loaded D:\\Kelvaroq\\hooks\\frame-counter.dll"),
            traced(1.5,"INFO","kelvaroq_hle::settings::graphics","graphics: settings applied: upscaler=dlss, dlss_mode=performance, frame_rate_cap=60, reflex=on"),
            "settings       6 of 97 options set: frame_rate=60, upscaler=dlss, upscaler_mode=performance, reflex=on",
            traced(1.5,"WARN","kelvaroq_hle::settings::graphics","graphics: ray_tracing=\"console\" not applied"),
            traced(1.9,"INFO","kelvaroq_gpu::splash","launch window: open width=720 height=440"),
            traced(4.2,"INFO","kelvaroq_gpu::dxgi","display: borderless on \\\\.\\DISPLAY1, 3440x1440 at 144 Hz, wider view 21:9"),
            traced(4.3,"INFO","kelvaroq_gpu::frame","frame interval: asked by the title interval=16.667ms"),
            traced(5.3,"INFO","kelvaroq_gpu::host","61.2 fps, 16.3 ms/frame (2.1 ms preparing), 18204 draws/frame"),
            traced(6.3,"INFO","kelvaroq_gpu::host","60.8 fps, 16.4 ms/frame (2.0 ms preparing), 18377 draws/frame"),
            traced(7.0,"WARN","kelvaroq_gpu::descriptor::host","host view heap: 91% of the title's slots in use"),
            traced(7.3,"INFO","kelvaroq_gpu::host","60.1 fps, 16.6 ms/frame (2.2 ms preparing), 18120 draws/frame"),
        }) s.Push(line);
        if (failed) {
            s.Push(traced(9.8,"ERROR","kelvaroq_gpu::device","device removed: the graphics card stopped answering (DXGI_ERROR_DEVICE_HUNG, 0x887A0006)"));
            s.Push(traced(9.8,"ERROR","kelvaroq_engine::run","the engine stops: the graphics device is lost"));
            s.Push("kelvaroq-state stopped -2005270522");
        }
        s.Take();
        if (failed) { s.Phase = "stopped"; s.ExitCode = 1; }
        return s;
    }
    internal static readonly string[] LogTail = {
        "INFO  gpu · host: 60.8 fps, 16.4 ms/frame (2.0 ms preparing), 18377 draws/frame",
        "INFO  gpu · host: 60.1 fps, 16.6 ms/frame (2.2 ms preparing), 18120 draws/frame",
        "WARN  gpu · host: host view heap: 91% of the title's slots in use",
        "ERROR gpu · device: device removed: the graphics card stopped answering (DXGI_ERROR_DEVICE_HUNG, 0x887A0006)",
        "ERROR engine · run: the engine stops: the graphics device is lost",
        "INFO  engine · run: crash report: %APPDATA%\\Kelvaroq\\crash-20261128-101500.txt"
    };
    internal static readonly string[] UnsupportedTail = {
        "INFO  engine · start-up: Windows 10 build 19042.746, NVIDIA GeForce RTX 3070 (8 GB), Agility SDK 620 requested",
        "ERROR engine · start-up: unsupported: Windows 10 build 19042.746 is below 19042.789, the first update the engine runs on",
        "INFO  engine · run: crash report: %APPDATA%\\Kelvaroq\\crash-20261206-160500.txt"
    };
    static GameEntry Game(string title,double hoursAgo,long minutes,string shaders,int pipelines,string console,string profile,string used) {
        return new GameEntry { title = title, path = Folder(title) + @"\" + title.Replace(" ","") + ".exe",
            added = Clock.AddDays(-30).Ticks, lastPlayed = hoursAgo < 0 ? 0 : Clock.AddHours(-hoursAgo).Ticks, playSeconds = minutes * 60,
            shaders = shaders, pipelines = pipelines, console = console, profile = profile, lastProfile = used, preload = true, monitor = title == "Neon Harbor" };
    }
    internal static void Fill(Preferences p) {
        p.library = new List<GameEntry> {
            Game("Neon Harbor",2,12 * 60 + 40,"ready",4210,"series-x","default","automatic"),
            Game("Aster Drift",75,5 * 60 + 5,"needed",3900,"series-s","custom","custom"),
            Game("Signal Fields",196,38 * 60 + 15,"ready",2875,"series-x","default","automatic"),
            Game("Paper Comets",27,72,"needed",1260,"series-x","automatic","automatic"),
            Game("Glass Meridian",-1,0,"never",0,"series-x","default",null),
        };
        p.library[1].profileValues["KELVAROQ_WIDE_THREADS"] = 6;
        p.library[1].profileValues["KELVAROQ_CARD_BUFFERS_MB"] = 512;
        p.executable = p.library[0].path;
        p.mods = new List<string> { "loose-files.dll", "free-camera.dll" };
        p.scriptHooks = new List<string> { @"C:\Tools\scripthook\scripthook.dll", @"D:\Kelvaroq\hooks\frame-counter.dll" };
    }
    internal const string RouteMost = "4x";
    internal static string RouteCapabilities(string tier,string state,string reasonId) {
        bool on = state == "on", failed = state == "failed";
        bool loaded = on || (failed && (reasonId == "sr_failed" || reasonId == "streamline_refused"));
        string why = !failed ? null : reasonId == "sr_failed" ? "DLSS Super Resolution made no feature with it: NGX answered an error"
            : reasonId == "streamline_refused" ? "Streamline: the start was refused" : "MFG Unlocker not loaded: the engine's words for " + reasonId;
        string dlssRefused = failed ? "DLSS frame generation on an RTX 20 or 30 was let go for this run: " + why : "DLSS frame generation is not offered on this card";
        string fsrRefused = "FSR frame generation does not run while DLSS frame generation on an RTX 20 or 30 is on (Streamline presents the pictures): turn that off for the next start";
        Func<string,bool,string,Dictionary<string,object>> generator = (name,available,refused) => {
            var multipliers = new Dictionary<string,object>();
            string most = name == "dlss" ? RouteMost : "2x";
            foreach (var c in FrameGen.Choices.Where(x => x != "off")) {
                bool accepted = available && FrameGen.Multiplier(c) >= 2 && FrameGen.Multiplier(c) <= FrameGen.Multiplier(most);
                multipliers[c] = new Dictionary<string,object> { {"accepted",accepted}, {"reason",accepted ? null : available ? name.ToUpperInvariant() + " offers at most " + most + " on this card" : refused},
                    {"warning",false}, {"warnings",new object[0]} };
            }
            return new Dictionary<string,object> { {"available",available}, {"reason",available ? null : refused}, {"reason_id",null}, {"most",available ? most : null},
                {"multipliers",multipliers} };
        };
        var caps = new Dictionary<string,object> {
            {"format","kelvaroq-capabilities"}, {"version",1}, {"card",new Dictionary<string,object> { {"tier",tier}, {"video_memory_mb",8192} }},
            {"frame_generation",new Dictionary<string,object> { {"engine_choice",on ? "dlss" : "fsr"}, {"running",null}, {"reflex_forced",true},
                {"generators",new Dictionary<string,object> { {"dlss",generator("dlss",on,dlssRefused)}, {"fsr",generator("fsr",!on,fsrRefused)} }} }},
            {"mfg_unlocker",new Dictionary<string,object> { {"setting",true}, {"loaded",loaded}, {"version",loaded ? "1.7.3" : null},
                {"reason_id",loaded ? "rtx2030_route" : tier + "_no_streamline"}, {"reason","the engine's words"}, {"tier",tier}, {"most",null} }},
            {"dlss_fg_rtx2030",new Dictionary<string,object> { {"setting",state != "off"}, {"state",state},
                {"reason_id",on ? "on" : failed ? reasonId : "off_by_player"},
                {"reason",on ? "MFG Unlocker 1.7.3 loaded before the host device; Streamline starts with it" : failed ? why : "turned off by the player (graphics.json dlss_fg_rtx2030 false; on by default since test.42)"},
                {"tier",state == "off" ? "not_checked" : tier}, {"most",on ? RouteMost : null}, {"experimental",true} }} };
        return Files.Json.Serialize(caps);
    }
    internal static List<ModFile> ModFiles() {
        return new[]{"free-camera.dll","loose-files.dll","photo-filters.dll"}.Select(n => new ModFile { Name = n, Path = @"%LOCALAPPDATA%\Kelvaroq\mods\" + n, Legacy = false }).ToList();
    }

    static readonly Dictionary<string,Art> painted = new Dictionary<string,Art>();
    internal static Art ArtFor(string title) {
        Art art;
        if (painted.TryGetValue(title,out art)) return art;
        Action<DrawingContext,double,double> paint = null;
        if (title == "Neon Harbor") paint = Harbor;
        else if (title == "Aster Drift") paint = Drift;
        else if (title == "Signal Fields") paint = Fields;
        else if (title == "Paper Comets") paint = Comets;
        art = paint == null ? Art.None : new Art { Ready = true, Wide = Render(paint) };
        if (paint != null) art.Tint = Covers.TintOf(art);
        painted[title] = art;
        return art;
    }
    static ImageSource Render(Action<DrawingContext,double,double> paint) {
        const int w = 1280, h = 720;
        var visual = new DrawingVisual();
        using (var dc = visual.RenderOpen()) paint(dc,w,h);
        var bitmap = new RenderTargetBitmap(w,h,96,96,PixelFormats.Pbgra32);
        bitmap.Render(visual); bitmap.Freeze();
        return bitmap;
    }
    static Color C(string hex,double alpha = 1) {
        var c = (Color)ColorConverter.ConvertFromString(hex); c.A = (byte)(255 * alpha); return c;
    }
    static Brush Vertical(params object[] stops) {
        var b = new LinearGradientBrush { StartPoint = new Point(0.5,0), EndPoint = new Point(0.5,1) };
        for (int i = 0; i < stops.Length; i += 2) b.GradientStops.Add(new GradientStop((Color)stops[i],(double)stops[i + 1]));
        return b;
    }
    static Brush Glow(Color c,double alpha) {
        var b = new RadialGradientBrush();
        b.GradientStops.Add(new GradientStop(Color.FromArgb((byte)(255 * alpha),c.R,c.G,c.B),0));
        b.GradientStops.Add(new GradientStop(Color.FromArgb(0,c.R,c.G,c.B),1));
        return b;
    }
    static void Stars(DrawingContext dc,Random r,double w,double h,int count,double maxY) {
        for (int i = 0; i < count; i++) {
            double size = r.NextDouble() < 0.9 ? 0.8 + r.NextDouble() * 1.2 : 2 + r.NextDouble() * 1.5;
            dc.DrawEllipse(new SolidColorBrush(Color.FromArgb((byte)(60 + r.Next(170)),255,255,255)),null,
                new Point(r.NextDouble() * w,r.NextDouble() * h * maxY),size,size);
        }
    }

    static void Harbor(DrawingContext dc,double w,double h) {
        var r = new Random(7);
        double horizon = h * 0.64;
        dc.DrawRectangle(Vertical(C("#12082E"),0.0,C("#3A1260"),0.45,C("#B0306F"),0.82,C("#FF7A7A"),1.0),null,new Rect(0,0,w,horizon));
        Stars(dc,r,w,h,120,0.45);
        var sun = new Point(w * 0.66,horizon - h * 0.02);
        double radius = h * 0.26;
        dc.DrawEllipse(Glow(C("#FF5FA2"),0.55),null,sun,radius * 2.1,radius * 2.1);
        var disc = new EllipseGeometry(sun,radius,radius);
        dc.PushClip(disc);
        dc.DrawRectangle(Vertical(C("#FFE27A"),0.0,C("#FF8E6E"),0.55,C("#FF3D8B"),1.0),null,new Rect(sun.X - radius,sun.Y - radius,radius * 2,radius * 2));
        for (int i = 0; i < 7; i++) {
            double y = sun.Y - radius * 0.05 + i * radius * 0.16;
            dc.DrawRectangle(new SolidColorBrush(C("#9A2A6C")),null,new Rect(sun.X - radius,y,radius * 2,2 + i * 2.2));
        }
        dc.Pop();
        var dark = new SolidColorBrush(C("#140726"));
        double x = 0;
        while (x < w * 0.5) {
            double bw = 30 + r.Next(60), bh = 40 + r.Next(150);
            dc.DrawRectangle(dark,null,new Rect(x,horizon - bh,bw,bh + 2));
            for (int k = 0; k < 6; k++)
                if (r.NextDouble() < 0.6) dc.DrawRectangle(new SolidColorBrush(r.NextDouble() < 0.5 ? C("#3EE6FF",0.8) : C("#FF6FB5",0.8)),null,
                    new Rect(x + 6 + r.Next((int)bw - 12),horizon - bh + 10 + r.Next((int)bh - 20),3,3));
            x += bw + 4;
        }
        var crane = new Pen(dark,6);
        foreach (double cx in new[]{w * 0.08,w * 0.3}) {
            dc.DrawLine(crane,new Point(cx,horizon),new Point(cx,horizon - 250));
            dc.DrawLine(crane,new Point(cx - 40,horizon - 240),new Point(cx + 210,horizon - 240));
            dc.DrawLine(new Pen(dark,2),new Point(cx + 150,horizon - 240),new Point(cx + 150,horizon - 120));
        }
        dc.DrawRectangle(Vertical(C("#1A0838"),0.0,C("#07030F"),1.0),null,new Rect(0,horizon,w,h - horizon));
        for (int i = 0; i < 14; i++) {
            double y = horizon + 6 + i * i * 2.4;
            dc.DrawRectangle(new SolidColorBrush(C("#FF7AB0",0.55 - i * 0.035)),null,new Rect(sun.X - radius * (0.9 - i * 0.04),y,radius * 2 * (0.9 - i * 0.04),2));
        }
        var grid = new Pen(new SolidColorBrush(C("#33E3FF",0.35)),1.4);
        for (int i = -12; i <= 12; i++) dc.DrawLine(grid,new Point(sun.X,horizon),new Point(sun.X + i * w * 0.12,h + 40));
        for (int i = 1; i < 10; i++) { double y = horizon + Math.Pow(i,2.1) * 3.2; dc.DrawLine(grid,new Point(0,y),new Point(w,y)); }
        dc.DrawRectangle(new SolidColorBrush(C("#FF9AC8",0.9)),null,new Rect(0,horizon - 1,w,2));
    }

    static void Drift(DrawingContext dc,double w,double h) {
        var r = new Random(11);
        var back = new RadialGradientBrush { Center = new Point(0.45,0.4), GradientOrigin = new Point(0.45,0.4), RadiusX = 0.9, RadiusY = 0.9 };
        back.GradientStops.Add(new GradientStop(C("#101C46"),0)); back.GradientStops.Add(new GradientStop(C("#03050E"),1));
        dc.DrawRectangle(back,null,new Rect(0,0,w,h));
        dc.DrawEllipse(Glow(C("#19C2C9"),0.38),null,new Point(w * 0.22,h * 0.38),w * 0.32,h * 0.42);
        dc.DrawEllipse(Glow(C("#7B4DFF"),0.42),null,new Point(w * 0.62,h * 0.2),w * 0.34,h * 0.36);
        dc.DrawEllipse(Glow(C("#FF7A3D"),0.22),null,new Point(w * 0.92,h * 0.92),w * 0.3,h * 0.34);
        Stars(dc,r,w,h,260,1.0);
        var center = new Point(w * 0.7,h * 0.58);
        double radius = h * 0.3;
        var ringBrush = new LinearGradientBrush(C("#FBE3B8",0.15),C("#FBE3B8",0.85),0);
        dc.PushTransform(new RotateTransform(-16,center.X,center.Y));
        dc.DrawEllipse(null,new Pen(ringBrush,10),center,radius * 1.85,radius * 0.42);
        dc.DrawEllipse(null,new Pen(new SolidColorBrush(C("#FBE3B8",0.35)),3),center,radius * 2.05,radius * 0.5);
        dc.Pop();
        var planet = new RadialGradientBrush { GradientOrigin = new Point(0.3,0.25), Center = new Point(0.35,0.3), RadiusX = 0.85, RadiusY = 0.85 };
        planet.GradientStops.Add(new GradientStop(C("#FFC98A"),0)); planet.GradientStops.Add(new GradientStop(C("#D4613A"),0.45));
        planet.GradientStops.Add(new GradientStop(C("#5A1A2E"),0.85)); planet.GradientStops.Add(new GradientStop(C("#1C0812"),1));
        dc.DrawEllipse(Glow(C("#FF9A5C"),0.25),null,center,radius * 1.35,radius * 1.35);
        dc.DrawEllipse(planet,null,center,radius,radius);
        dc.PushClip(new EllipseGeometry(center,radius,radius));
        for (int i = 0; i < 5; i++)
            dc.DrawRectangle(new SolidColorBrush(C("#FFFFFF",0.05 + 0.02 * (i % 2))),null,new Rect(center.X - radius,center.Y - radius * 0.6 + i * radius * 0.28,radius * 2,radius * 0.08));
        dc.Pop();
        dc.PushTransform(new RotateTransform(-16,center.X,center.Y));
        dc.PushClip(new RectangleGeometry(new Rect(center.X - radius * 3,center.Y,radius * 6,radius * 2)));
        dc.DrawEllipse(null,new Pen(ringBrush,10),center,radius * 1.85,radius * 0.42);
        dc.DrawEllipse(null,new Pen(new SolidColorBrush(C("#FBE3B8",0.35)),3),center,radius * 2.05,radius * 0.5);
        dc.Pop(); dc.Pop();
        var moon = new RadialGradientBrush { GradientOrigin = new Point(0.3,0.3) };
        moon.GradientStops.Add(new GradientStop(C("#CFE3FF"),0)); moon.GradientStops.Add(new GradientStop(C("#3A4C7A"),1));
        dc.DrawEllipse(moon,null,new Point(w * 0.3,h * 0.26),h * 0.045,h * 0.045);
    }

    static void Fields(DrawingContext dc,double w,double h) {
        dc.DrawRectangle(Vertical(C("#20425A"),0.0,C("#6C7A8A"),0.35,C("#F2B65A"),0.68,C("#F58A57"),0.85),null,new Rect(0,0,w,h));
        var sun = new Point(w * 0.28,h * 0.5);
        dc.DrawEllipse(Glow(C("#FFE9A8"),0.65),null,sun,h * 0.42,h * 0.42);
        dc.DrawEllipse(new SolidColorBrush(C("#FFF4CF")),null,sun,h * 0.1,h * 0.1);
        var hills = new[]{ Tuple.Create("#7E9C7A",0.56,0.6), Tuple.Create("#4E8460",0.63,0.85), Tuple.Create("#2F6B4C",0.72,1.0), Tuple.Create("#1A4A35",0.83,1.0) };
        int n = 0;
        foreach (var hill in hills) {
            double top = h * hill.Item2;
            var g = new StreamGeometry();
            using (var c = g.Open()) {
                c.BeginFigure(new Point(0,top + 30),true,true);
                c.BezierTo(new Point(w * 0.25,top - 60 + n * 20),new Point(w * 0.45,top + 50),new Point(w * 0.65,top - 10),true,true);
                c.BezierTo(new Point(w * 0.8,top - 50 - n * 10),new Point(w * 0.92,top + 20),new Point(w,top - 20),true,true);
                c.LineTo(new Point(w,h),true,true); c.LineTo(new Point(0,h),true,true);
            }
            g.Freeze();
            var colour = C(hill.Item1);
            dc.DrawGeometry(Vertical(colour,0.0,Color.FromRgb((byte)(colour.R * 0.7),(byte)(colour.G * 0.7),(byte)(colour.B * 0.7)),1.0),null,g);
            n++;
        }
        var rows = new Pen(new SolidColorBrush(C("#8FD18B",0.18)),2);
        for (int i = 0; i < 9; i++) {
            var g = new StreamGeometry();
            using (var c = g.Open()) {
                c.BeginFigure(new Point(-20,h * 0.9 + i * 14),false,false);
                c.BezierTo(new Point(w * 0.3,h * 0.84 + i * 10),new Point(w * 0.6,h * 0.98 + i * 6),new Point(w + 20,h * 0.88 + i * 12),true,true);
            }
            g.Freeze(); dc.DrawGeometry(null,rows,g);
        }
        var mast = new Point(w * 0.74,h * 0.24);
        double baseY = h * 0.66;
        var steel = new Pen(new SolidColorBrush(C("#1B2B33")),3);
        dc.DrawLine(steel,new Point(mast.X - 34,baseY),mast); dc.DrawLine(steel,new Point(mast.X + 34,baseY),mast);
        for (int i = 1; i < 9; i++) {
            double t = i / 9.0, y = baseY - (baseY - mast.Y) * t, half = 34 * (1 - t);
            dc.DrawLine(new Pen(steel.Brush,1.6),new Point(mast.X - half,y),new Point(mast.X + half,y));
            double ny = baseY - (baseY - mast.Y) * (i + 1) / 9.0, nhalf = 34 * (1 - (i + 1) / 9.0);
            dc.DrawLine(new Pen(steel.Brush,1.2),new Point(mast.X - half,y),new Point(mast.X + nhalf,ny));
        }
        dc.DrawEllipse(Glow(C("#FF5A4A"),0.9),null,mast,16,16);
        dc.DrawEllipse(new SolidColorBrush(C("#FF6B5B")),null,mast,4,4);
        for (int i = 1; i <= 4; i++) {
            var arc = new Pen(new SolidColorBrush(C("#FFF4CF",0.5 - i * 0.1)),2.2);
            dc.PushClip(new RectangleGeometry(new Rect(mast.X - 400,mast.Y - 400,800,400 + 10)));
            dc.DrawEllipse(null,arc,mast,40 * i,40 * i);
            dc.Pop();
        }
    }

    static void Comets(DrawingContext dc,double w,double h) {
        var r = new Random(5);
        dc.DrawRectangle(Vertical(C("#0E3B40"),0.0,C("#145B5B"),0.6,C("#1C6E66"),1.0),null,new Rect(0,0,w,h));
        dc.DrawEllipse(Glow(C("#F7E7CE"),0.18),null,new Point(w * 0.5,h * 0.45),w * 0.5,h * 0.6);
        for (int i = 0; i < 26; i++) {
            var p = new Point(r.NextDouble() * w,r.NextDouble() * h);
            double s = 3 + r.NextDouble() * 6;
            var star = Geometry.Parse(String.Format(System.Globalization.CultureInfo.InvariantCulture,
                "M{0},{1} L{2},{3} L{4},{5} L{6},{7} Z M{8},{9} L{10},{11} L{12},{13} L{14},{15} Z",
                p.X,p.Y - s,p.X + s * 0.3,p.Y,p.X,p.Y + s,p.X - s * 0.3,p.Y,p.X - s,p.Y,p.X,p.Y + s * 0.3,p.X + s,p.Y,p.X,p.Y - s * 0.3));
            dc.DrawGeometry(new SolidColorBrush(C("#F7E7CE",0.6)),null,star);
        }
        var comets = new[]{ Tuple.Create(new Point(w * 0.72,h * 0.34),90.0,"#FF7B5C",0.95), Tuple.Create(new Point(w * 0.42,h * 0.62),62.0,"#F6B94D",0.85),
                            Tuple.Create(new Point(w * 0.86,h * 0.74),44.0,"#F7E7CE",0.8), Tuple.Create(new Point(w * 0.2,h * 0.28),34.0,"#7FD1C1",0.8) };
        foreach (var comet in comets) {
            var head = comet.Item1; double size = comet.Item2;
            var tail = new StreamGeometry();
            using (var c = tail.Open()) {
                c.BeginFigure(new Point(head.X,head.Y - size),true,true);
                c.BezierTo(new Point(head.X - size * 2,head.Y - size * 1.1),new Point(head.X - size * 4,head.Y - size * 2.2),new Point(head.X - size * 6.5,head.Y - size * 3.4),true,true);
                c.BezierTo(new Point(head.X - size * 4.2,head.Y - size * 1.2),new Point(head.X - size * 2.2,head.Y + size * 0.4),new Point(head.X,head.Y + size),true,true);
            }
            tail.Freeze();
            for (int layer = 0; layer < 2; layer++) {
                dc.PushTransform(new TranslateTransform(layer == 0 ? 6 : 0,layer == 0 ? 9 : 0));
                var colour = layer == 0 ? C("#06201F",0.45) : C(comet.Item3,comet.Item4);
                dc.DrawGeometry(new SolidColorBrush(colour),null,tail);
                dc.DrawEllipse(new SolidColorBrush(layer == 0 ? colour : C(comet.Item3)),null,head,size,size);
                dc.Pop();
            }
            dc.DrawEllipse(new SolidColorBrush(C("#FFFFFF",0.35)),null,new Point(head.X - size * 0.3,head.Y - size * 0.35),size * 0.32,size * 0.32);
        }
    }
}

internal sealed partial class Shell {
    const string SegmentShot = "segment-edge", SegmentSetting = "motion_blur";
    bool segmentShot;

    Dictionary<string,Dictionary<string,string>> DemoConsoleValues() {
        var values = new Dictionary<string,Dictionary<string,string>> {
            {"series-x",new Dictionary<string,string> { {"resolution","3840x2160"}, {"frame_rate","30"}, {"directional_shadow_quality","high"},
                {"local_shadow_quality","high"}, {"volumetrics_quality","high"}, {"manual_mip_bias","0"}, {"reflection_quality","high"}, {"taa","1"} }},
            {"series-s",new Dictionary<string,string> { {"resolution","1920x1080"}, {"frame_rate","30"}, {"directional_shadow_quality","medium"},
                {"local_shadow_quality","low"}, {"volumetrics_quality","medium"}, {"manual_mip_bias","0"}, {"reflection_quality","medium"}, {"taa","1"} }},
        };
        if (segmentShot) foreach (var profile in values.Values) profile[SegmentSetting] = "on";
        return values;
    }
    void ShowSegmentShot() {
        string label = GameMenu.Label(Setting(SegmentSetting),locale.Code,false);
        var track = LogicalAll<SegmentTrack>(root).Single(t => AutomationProperties.GetName(t) == label);
        ScrollToShow(track);
        var last = LogicalAll<RadioButton>(track).Last();
        Rect bounds = track.TransformToAncestor(root).TransformBounds(new Rect(track.RenderSize));
        if (!new Rect(view).Contains(bounds) || bounds.Height <= 0 || last.IsChecked != true || !last.IsEnabled
            || !LogicalTexts(last).SequenceEqual(new[]{GameMenu.Choice("on",locale.Code),"S·X"}))
            throw new InvalidOperationException("The selected and marked segment is outside the capture or missing.");
    }
    internal const string PrepQuietShot = "settings-storage-quiet";
    static readonly string[] WideShots = {"warmup-wide"};
    internal static readonly Size WideSize = new Size(1920,1032);
    void WarmWideDemo() {
        if (hardware == null) hardware = Hardware.Sample();
        hardware.physical = 6; hardware.logical = 12; hardware.Cpu = "Intel Core i5-12400F";
        warmGame = prefs.library[0]; warmGame.shaders = "needed"; warmFull = true; warmScoped = false;
        warmGame.manifestTotal = 22345; warmGame.manifestBuildable = 15841; warmGame.manifestWaiting = 6504;
        warmValue = new WarmupProgress { Done = 9321, Total = 22345 }; warmStart = Demo.Clock.AddSeconds(-780);
        warmClock.Add(720,8650); warmClock.Add(780,9321); prefs.warmRate = 4.6;
    }
    internal void Capture(string directory) {
        string requested = Environment.GetEnvironmentVariable("KELVAROQ_CAPTURE_SHOTS");
        bool suggestions = requested == "bench-suggestions";
        segmentShot = requested == SegmentShot;
        if (!suggestions) {
            try { CaptureScreens(directory,false); }
            finally { segmentShot = false; }
            return;
        }
        var switches = new[] { "KELVAROQ_BENCH_ZONE_PICKER","KELVAROQ_BENCH_ROUTES","KELVAROQ_MODS_GUIDE_INTRO","KELVAROQ_BENCH_WINDOWS_TIME" };
        var previous = switches.ToDictionary(key => key,key => Environment.GetEnvironmentVariable(key));
        try {
            foreach (string key in switches) Environment.SetEnvironmentVariable(key,"1");
            CaptureScreens(directory,suggestions);
        } finally {
            foreach (var item in previous) Environment.SetEnvironmentVariable(item.Key,item.Value);
        }
    }
    void CaptureScreens(string directory,bool suggestions) {
        string previous = Environment.GetEnvironmentVariable(WarmRetry.Switch);
        try { CapturePages(directory,suggestions,previous); }
        finally { Environment.SetEnvironmentVariable(WarmRetry.Switch,previous); }
    }

    internal const string KeptShot = "settings-updates-kept", KeptAskShot = "settings-updates-kept-ask";
    internal static string DemoPrevious(string version) {
        var number = ReleaseNumber.Parse(version);
        if (number != null && number.Pre != null && number.PreNumber > 0)
            return number.Core.ToString(3) + "-" + number.Pre + "." + (number.PreNumber - 1).ToString(System.Globalization.CultureInfo.InvariantCulture);
        return "0.3.0";
    }
    void CapturePages(string directory,bool suggestions,string recoverySetting) {
        Motion.Still = true;
        string selectedLevel = prefs.prepLevel, selectedMode = prefs.warmMode;
        var shots = new[]{"details-settings-mouse","library","library-hover","library-prepare","search","details","details-custom","warmup","warmup-wide","warmup-partial","warmup-recovery","warmup-tail","warmup-finalizing","settings-general","warmup-reading","warmup-compiling","warmup-one","details-settings-0","details-settings-1","details-settings-2","details-settings-3","details-settings-4","details-settings-5","details-settings-6","details-settings-7","details-settings-8","details-settings-keys-custom","details-settings-render","details-settings-lod","details-settings-goal","details-settings-goal-custom","details-settings-goal-ps5pro","details-settings-fg8g","settings-hardware",
            "settings-hardware-custom","settings-hardware-unsupported","settings-search","settings-search-none","settings-search-hdr","settings-hardware-norebar","settings-hardware-aslr","settings-hardware-hybrid","details-settings-rtx30","details-settings-rtx40","details-settings-nodxr","details-settings-rtx30-dlssfg","details-settings-rtx30-dlssfg-failed","settings-storage","settings-mods","settings-updates","settings-diagnostics","settings-agents","about",
            "bench-start","bench-results","bench-stop","bench-history","bench-compare","bench-compare-cards","bench-detail","news","whats-new","session","session-settings","journal","journal-error","session-console","drop","empty-library","play-gate","bench-prep-gate","crash-report","crash-freeze","crash-unsupported","report-saved","setup-game","setup-game-error","setup-game-added","setup-pc","setup-goal","setup-goal-perf","setup-shaders","ask-remove","error-toast","driver-toast","report-problem"};
        shots = shots.Concat(UxShots).Concat(new[]{"details-then-play"}).Concat(BenchShots).Concat(SeriesShots).Concat(ConfigsShots).Concat(HeavyShots)
            .Concat(GameSettingsShots).Concat(SavesShots).Concat(PcDefaultsShots).Concat(SmallCardShots).ToArray();
        shots = shots.Concat(CaptureShots).Concat(BlindShots).Concat(new[]{"crash-antilag","warmup-stalled","warmup-complete","agent-consent","agent-banner"}).ToArray();
        shots = shots.Concat(new[]{"details-settings-rr","details-settings-rr-off"}).ToArray();
        if (GraphicsSettings.TearingOffered) shots = shots.Concat(new[]{"details-settings-tearing-on","details-settings-tearing-off"}).ToArray();
        if (PanelBackground.Enabled)
            shots = shots.Concat(new[]{"details-settings-panel-zero","details-settings-panel-hidden"}).ToArray();
        if (AdapterSettings.Enabled)
            shots = shots.Concat(new[]{"details-settings-amd","details-settings-intel","details-settings-budget"}).ToArray();
        shots = shots.Concat(new[]{"settings-hardware-nvheap"}).ToArray();
        shots = shots.Concat(new[]{"settings-hardware-repair","settings-storage-defender","settings-storage-scrolled","settings-storage-disk"}).ToArray();
        shots = shots.Concat(new[]{PrepQuietShot}).ToArray();
        if (Product.Enabled(Requirements.MfgDriverSwitch)) shots = shots.Concat(new[]{MfgDriverShot}).ToArray();
        shots = shots.Concat(new[]{"crash-start-diagnosis"}).ToArray();
        shots = shots.Where(name => name != "settings-mods").ToArray();
        if (VideoBudget.Wide)
            shots = shots.Concat(new[]{"settings-general-vram","details-settings-vram","details-settings-vram-error"}).ToArray();
        if (Product.Enabled(CommitAdvice.Switch)) {
            shots = shots.Concat(new[]{"ask-commit"}).ToArray();
            if (!CommitAdvice.HeadroomOnly) shots = shots.Concat(new[]{"ask-commit-large"}).ToArray();
        }
        if (PageFileRestore.Enabled) shots = shots.Concat(new[]{"library-pagefile","library-pagefile-restart","details-pagefile",
            "library-pagefile-room","details-pagefile-room"}).ToArray();
        shots = shots.Concat(ReasonShots).Concat(new[]{TextureBudgetShot,ScreenEffectsShot}).ToArray();
        if (KeptVersion.Enabled) shots = shots.Concat(new[]{KeptShot,KeptAskShot}).ToArray();
        shots = shots.Concat(new[]{DualSenseShot}).ToArray();
        shots = shots.Concat(new[]{PerformanceShot}).ToArray();
        shots = shots.Concat(new[]{FrameWarpShot}).ToArray();
        shots = shots.Concat(new[]{AnisotropyShot}).ToArray();
        shots = shots.Concat(new[]{DlssSharpenerShot}).ToArray();
        const string directShot = "details-settings-panel-direct";
        if (OverlayKey.SimpleCloseEnabled) shots = shots.Concat(new[]{directShot}).ToArray();
        if (NvidiaFiles.Enabled) shots = shots.Concat(new[]{FrameWarpRepairShot}).ToArray();
        var only = (Environment.GetEnvironmentVariable("KELVAROQ_CAPTURE_SHOTS") ?? "").Split(new[]{','},StringSplitOptions.RemoveEmptyEntries);
        if (only.Length > 0 && OutputShapes.ChosenSize)
            shots = shots.Concat(new[]{"game-settings-08-native","game-settings-09-wide"}).ToArray();
        if (FolderPath.Enabled && only.Contains("folder-refusal")) shots = shots.Concat(new[]{"folder-refusal"}).ToArray();
        if (FolderConflict.Enabled && only.Contains("folder-conflict")) shots = shots.Concat(new[]{"folder-conflict"}).ToArray();
        var lagShots = new[]{"details-lag-on","details-lag-paused","details-lag-failed","details-lag-bypassed"};
        shots = shots.Concat(lagShots).ToArray();
        if (GameMenu.ContextsOn) shots = shots.Concat(new[]{KeyContextShot}).ToArray();
        if (GameMenu.NativeOn) shots = shots.Concat(new[]{NativeKeysShot,NativeOffShot}).ToArray();
        if (suggestions) only = new[] { "mods-empty","bench-start","bench-history-series","bench-history-point" };
        const string prepBadge = "details-settings-prep-badge", prepFull = "details-settings-prep-full";
        shots = shots.Concat(new[]{prepBadge,prepFull}.Where(name => only.Contains(name))).ToArray();
        const string bandShot = "details-settings-panel-band";
        if (GameMenu.BandEnabled && only.Contains(bandShot)) shots = shots.Concat(new[]{bandShot}).ToArray();
        if (only.Length > 0) shots = shots.Where(s => only.Contains(s)).ToArray();
        if (segmentShot) shots = new[]{SegmentShot};
        bool quick = Environment.GetEnvironmentVariable("KELVAROQ_CAPTURE_QUICK") == "1";
        var langs = (Environment.GetEnvironmentVariable("KELVAROQ_CAPTURE_LANGS") ?? "").Split(new[]{','},StringSplitOptions.RemoveEmptyEntries).Where(l => Locale.Codes.Contains(l)).ToArray();
        if (langs.Length == 0) langs = new[]{"en","fr"};
        var sizes = quick ? new[]{new Size(1280,800)} : new[]{new Size(1280,800),new Size(1600,1000)};
        var asked = (Environment.GetEnvironmentVariable("KELVAROQ_CAPTURE_SIZE") ?? "").Split('x');
        int askedWidth, askedHeight;
        if (asked.Length == 2 && Int32.TryParse(asked[0],out askedWidth) && Int32.TryParse(asked[1],out askedHeight) && askedWidth >= 800 && askedHeight >= 600)
            sizes = new[]{new Size(askedWidth,askedHeight)};
        double scale;
        if (!Double.TryParse(Environment.GetEnvironmentVariable("KELVAROQ_CAPTURE_SCALE") ?? "",System.Globalization.NumberStyles.Float,
                System.Globalization.CultureInfo.InvariantCulture,out scale) || scale < 1 || scale > 3) scale = 1;
        string scaled = scale == 1 ? "" : "@" + Math.Round(scale * 100).ToString(System.Globalization.CultureInfo.InvariantCulture);
        string themes = Environment.GetEnvironmentVariable("KELVAROQ_CAPTURE_THEMES") ?? "";
        var nights = quick || themes == "dark" ? new[]{true} : themes == "light" ? new[]{false} : new[]{true,false};
        foreach (var lang in quick ? new[]{"en"} : langs) foreach (var night in nights)
        foreach (var size in sizes) {
            locale = new Locale(lang); prefs.language = lang; dark = night; prefs.theme = night ? "dark" : "light";
            string dest = Path.Combine(directory,lang,night ? "dark" : "light",size.Width + "x" + size.Height + scaled);
            Directory.CreateDirectory(dest);
            foreach (var shot in shots) {
                if (shot == "folder-refusal") {
                    var issue = new FolderIssue("cache",@"D:\Kelvaroq\cache","folderLink",@"%LOCALAPPDATA%\Kelvaroq\cache");
                    var frame = new Border { Background = new Palette(night).Brush("Base"), Child = RefusalPanel(issue,locale,night,delegate {}) };
                    RenderElement(frame,Path.Combine(dest,shot + ".png"),size);
                    continue;
                }
                if (shot == "folder-conflict") {
                    var sample = new Preferences { data = Path.Combine(home,"data"), cache = Path.Combine(home,"data","cache") };
                    var issue = FolderConflict.Diagnose(sample,Path.Combine(home,"settings"),Files.Json.Serialize(sample),false);
                    var frame = new Border { Background = new Palette(night).Brush("Base"), Child = ConflictPanel(issue,locale,night,delegate {}) };
                    RenderElement(frame,Path.Combine(dest,shot + ".png"),size);
                    continue;
                }
                Environment.SetEnvironmentVariable(WarmRetry.Switch,shot == "warmup-recovery" ? "1" : recoverySetting);
                var at = size; string into = dest;
                if (WideShots.Contains(shot)) {
                    if (size != sizes[0]) continue;
                    at = WideSize; into = Path.Combine(directory,lang,night ? "dark" : "light",at.Width + "x" + at.Height);
                    Directory.CreateDirectory(into);
                }
                Demo.Fill(prefs);
                demoPageFile = DemoPageFileNotice(shot);
                if (shot == "agent-consent" || shot == "agent-banner") {
                    AgentShot(shot,Path.Combine(into,shot + ".png"),at);
                    continue;
                }
                prefs.prepLevel = selectedLevel;
                prefs.warmMode = shot == PrepQuietShot ? "gentle" : selectedMode;
                if (suggestions && shot == "mods-empty") prefs.modsGuideSeen = false;
                demoAslrOff = shot == "settings-hardware-aslr";
                prefs.customProfile = shot == "settings-hardware-custom"; prefs.sort = "recent";
                if (shot == "settings-hardware-custom") { prefs.profileValues["KELVAROQ_WIDE_THREADS"] = 6; prefs.profileValues["KELVAROQ_CARD_BUFFERS_MB"] = 512; }
                hardware = Hardware.Sample();
                if (shot == TextureBudgetShot) hardware.gpus[0].vram = 8L << 30;
                if (shot == "settings-hardware-norebar") { hardware.gpus[0].upload_heap = false; hardware.gpus[0].cpu_visible = 256L << 20; }
                mfgDriverPreview = shot == MfgDriverShot;
                if (mfgDriverPreview) SetMfgLaptop(hardware.Preferred);
                if (shot == "settings-hardware-hybrid") {
                    hardware.gpus[0].name = "NVIDIA GeForce RTX 4070 Laptop GPU"; hardware.gpus[0].vram = 8L << 30;
                    hardware.gpus = new[]{ new Gpu { name = "Intel Iris Xe Graphics", vendor = 0x8086, vram = 128L << 20, fl12 = true, uma = true,
                        sm66 = true, mesh = true, bindless = true, root11 = true }, hardware.gpus[0] };
                }
                if (shot.StartsWith("details-settings-rtx30")) { hardware.gpus[0].name = "NVIDIA GeForce RTX 3070"; hardware.gpus[0].vram = 8L << 30; }
                if (HeavyShots.Contains(shot) || shot == "details-settings-rtx40") { hardware.gpus[0].name = "NVIDIA GeForce RTX 4070"; hardware.gpus[0].vram = 12L << 30; }
                if (shot == "details-optimize-8g") { hardware.gpus[0].name = "NVIDIA GeForce RTX 3060"; hardware.gpus[0].vram = 8L << 30; hardware.gpus[0].cpu_visible = 8L << 30; hardware.ram = 16L << 30; }
                if (SmallCardShots.Contains(shot)) { hardware.gpus[0].name = "NVIDIA GeForce RTX 4060"; hardware.gpus[0].vram = 8L << 30; hardware.gpus[0].cpu_visible = 8L << 30; hardware.ram = 16L << 30; }
                if (shot == "details-optimize-rx9000") {
                    hardware.gpus[0].name = "AMD Radeon RX 9070 XT"; hardware.gpus[0].vendor = 0x1002; hardware.gpus[0].driver = "32.0.32029.2010";
                    hardware.ram = 32L << 30;
                }
                if (shot == "details-settings-nodxr") {
                    hardware.gpus[0].name = "AMD Radeon RX 5700 XT"; hardware.gpus[0].vendor = 0x1002; hardware.gpus[0].vram = 8L << 30; hardware.gpus[0].dxr = 0;
                }
                if (shot == "settings-hardware-unsupported") {
                    hardware.gpus[0].name = "Intel UHD Graphics"; hardware.gpus[0].vendor = 0x8086;
                    hardware.gpus[0].vram = 128L << 20; hardware.gpus[0].mesh = false;
                    hardware.gpus[0].uma = true; hardware.gpus[0].driver = null; hardware.gpus[0].dxr = 0;
                    hardware.Cpu = "Intel Core i5"; hardware.physical = 4; hardware.logical = 8; hardware.ram = 8L << 30;
                }
                query = shot == "search" ? "er" : ""; forceHover = shot == "library-hover" ? "hero" : null;
                settingsQuery = shot == "settings-search" ? "shader" : shot == "settings-search-none" ? "zzzz" : ""; searchGroups = null; gameRows = null;
                demoKept = shot == KeptShot || shot == KeptAskShot ? new Kept { Version = DemoPrevious(Product.Version), Folder = "" } : null;
                warmGame = null; warmQueue.Clear(); warmSkip = false; warmChecking = false; warmValue = new WarmupProgress();
                warmClock = new WarmClock(); warmThenPlay = null; prefs.warmRate = 0; bgWarm = null; warmFull = false; warmScoped = false;
                warmReading = false; warmHadRead = false; warmRead = 0; warmDetails = false; warmBegan = default(DateTime);
                foreach (var g in prefs.library) g.staleBy = null;
                if (shot == "library-prepare") {
                    warmGame = bgWarm = prefs.library[0]; warmGame.autoPrepare = true; warmGame.shaders = "needed";
                    warmValue = new WarmupProgress { Done = 42870, Total = 102000 }; warmStart = Demo.Clock.AddSeconds(-1260);
                    warmClock.Add(1200,40800); warmClock.Add(1260,42870);
                }
                if (shot == "warmup") {
                    hardware.physical = 6; hardware.logical = 12; hardware.Cpu = "Intel Core i5-12400F";
                    warmGame = prefs.library[1]; warmGame.essentialTotal = 5792; warmScoped = true; warmFull = false; warmGame.staleBy = "engine";
                    warmValue = new WarmupProgress { Done = 1950, Total = 5792 }; warmStart = Demo.Clock.AddSeconds(-480);
                    warmClock.Add(360,1500); warmClock.Add(480,1950); warmThenPlay = warmGame;
                    prefs.prepLevel = null;
                    warmGame.fullWanted = CompleteChosen;
                    prefs.library[0].essentialTotal = 5792; prefs.library[0].fullLeft = 96602;
                    prefs.library[2].essentialTotal = 5792; prefs.library[2].fullLeft = 41230; prefs.library[2].fullWanted = true;
                    prefs.library[3].essentialTotal = 5792;
                    warmQueue.Add(prefs.library[4]);
                }
                if (shot == "warmup-wide") WarmWideDemo();
                if (shot == "warmup-reading" || shot == "warmup-compiling") {
                    warmGame = prefs.library[0]; warmGame.shaders = "never"; warmHadRead = true; warmChecking = false;
                    if (shot == "warmup-reading") { warmReading = true; warmRead = 26431; warmStart = warmBegan = Demo.Clock.AddSeconds(-12); }
                    else {
                        warmBegan = Demo.Clock.AddSeconds(-75); warmStart = Demo.Clock.AddSeconds(-58); warmScoped = true; warmDetails = true;
                        warmGame.manifestTotal = 89089; warmGame.manifestShared = 21480; warmGame.manifestWaiting = 24972; warmGame.essentialTotal = 6977;
                        warmValue = new WarmupProgress { Done = 2236, Total = 6977, ThreadsAllowed = 15, ThreadsStarted = 15 };
                        warmClock.Add(40,1500); warmClock.Add(58,2236); prefs.warmRate = 38;
                    }
                }
                if (shot == "warmup-tail" || shot == "warmup-finalizing" || shot == "warmup-stalled") {
                    prefs.library.RemoveRange(1,prefs.library.Count - 1);
                    prefs.prepLevel = "complete";
                    warmGame = bgWarm = prefs.library[0]; warmGame.shaders = "ready";
                    warmGame.prepPartial = true; warmGame.fullWanted = true;
                    warmFull = true; warmStart = warmBegan = Demo.Clock.AddMinutes(-7);
                    warmValue = new WarmupProgress { Done = 104996, Total = 105053, EtaMs = 1000 };
                    if (shot == "warmup-stalled") warmValue.Done = 34000;
                    warmClock.Add(330,warmValue.Done);
                    if (shot == "warmup-finalizing") { warmValue.Done = warmValue.Total; warmValue.Finishing = true; }
                }
                if (shot == "warmup-complete") {
                    prefs.library.RemoveRange(1,prefs.library.Count - 1);
                    prefs.prepLevel = null;
                    warmGame = prefs.library[0]; warmGame.shaders = "ready"; warmGame.essentialTotal = 5792;
                    warmGame.fullWanted = true; warmGame.fullLeft = 96602; warmGame.fullChecked = true; warmGame.staleBy = "driver";
                    warmFull = true; warmThenPlay = warmGame; warmStart = warmBegan = Demo.Clock.AddMinutes(-9);
                    warmValue = new WarmupProgress { Done = 31240, Total = 96602, EtaMs = 1260000, ThreadsAllowed = 15, ThreadsStarted = 15 };
                    warmClock.Add(480,27900); warmClock.Add(540,31240);
                }
                if (shot == "warmup-recovery") {
                    prefs.library.RemoveRange(2,prefs.library.Count - 2);
                    var ready = prefs.library[0];
                    ready.shaders = "ready"; ready.pipelines = 9532; ready.prepared = 9488;
                    ready.prepMissing = ready.waiting = 44; ready.fullChecked = true;
                    var held = prefs.library[1];
                    held.shaders = "needed"; held.autoPrepare = true;
                    held.prepRetries = new Dictionary<string,WarmRetry> { {Product.Version,new WarmRetry { essentialPending = true, retried = true }} };
                }
                if (shot == "warmup-one") prefs.library.RemoveRange(1,prefs.library.Count - 1);
                if (shot == "warmup-partial") {
                    var waiting = prefs.library[0];
                    waiting.shaders = "ready"; waiting.pipelines = 6978; waiting.prepared = 3734; waiting.prepMissing = 3244; waiting.prepFailed = 0;
                    waiting.prepAt = 1765224000; waiting.worldAt = 1765227600;
                    var refused = prefs.library[2];
                    refused.shaders = "ready"; refused.pipelines = 5792; refused.prepared = 5742; refused.prepMissing = 0; refused.prepFailed = 50;
                    refused.prepAt = 1765224000; refused.worldAt = 0;
                }
                if (shot == "setup-shaders") { hardware.physical = 6; hardware.logical = 12; hardware.Cpu = "Intel Core i5-12400F"; }
                prefs.goal = null;
                if (shot == "setup-goal-perf") {
                    hardware.gpus[0].name = "NVIDIA GeForce RTX 4060"; hardware.gpus[0].vram = 8L << 30; hardware.gpus[0].cpu_visible = 8L << 30;
                    hardware.physical = 6; hardware.logical = 12; hardware.Cpu = "Intel Core i5-12400F"; hardware.ram = 16L << 30;
                    prefs.goal = GraphicsGoal.Performance;
                }
                if (shot == "details-settings-fg8g") { hardware.gpus[0].name = "NVIDIA GeForce RTX 4060"; hardware.gpus[0].vram = 8L << 30; hardware.gpus[0].cpu_visible = 8L << 30; }
                if (shot == "warmup" || shot == "play-gate") { prefs.warmRate = 4.6; prefs.library[3].prepared = 420; }
                if (shot == "bench-prep-gate") { prefs.library[0].shaders = "ready"; prefs.library[0].essentialTotal = 5792; prefs.library[0].fullLeft = 96602; prefs.library[0].fullChecked = true; prefs.library[0].fullWanted = true; }
                if (shot == "empty-library" || shot.StartsWith("tour-empty-")) prefs.library.Clear();
                setupStep = 0; setupError = null; setupPicked = null; setupGame = null; demoGraphics = null; demoCapabilities = null;
                bool rrShot = shot == "details-settings-rr" || shot == "details-settings-rr-off";
                if (rrShot) {
                    hardware.gpus[0].name = "NVIDIA GeForce RTX 4070"; hardware.gpus[0].vendor = 0x10de;
                    demoGraphics = GraphicsSettings.Defaults(); demoGraphics.Upscaler = "dlss"; demoGraphics.DlssMode = "quality";
                    demoGraphics.RayTracingMode = shot == "details-settings-rr" ? "dxr" : "off";
                    demoGraphics.RayReconstruction = shot == "details-settings-rr";
                }
                if (shot == "details-settings-rtx30") { demoGraphics = GraphicsSettings.Defaults(); demoGraphics.Upscaler = "dlss"; demoGraphics.FrameGeneration = "6x"; }
                bool dlssFgShot = shot.StartsWith("details-settings-rtx30-dlssfg");
                advancedOpen.Clear();
                if (dlssFgShot) {
                    demoGraphics = GraphicsSettings.Defaults(); demoGraphics.Upscaler = "dlss"; demoGraphics.FrameGeneration = "2x"; DlssFgRtx2030.Set(demoGraphics,true);
                    bool failed = shot.EndsWith("-failed");
                    demoCapabilities = Files.Json.Deserialize<Dictionary<string,object>>(Demo.RouteCapabilities("rtx30",failed ? "failed" : "on",failed ? "sr_failed" : null));
                }
                if (HeavyShots.Contains(shot)) { demoGraphics = GraphicsSettings.Defaults(); demoGraphics.Upscaler = "off"; demoGraphics.Resolution = "3840x2160"; demoGraphics.RayTracingMode = "dxr"; }
                if (PcDefaultsShots.Contains(shot)) {
                    demoGraphics = GraphicsSettings.Defaults(); demoGraphics.Upscaler = shot == "details-optimize-8g" ? "dlss" : "fsr"; demoGraphics.DlssMode = "dlaa";
                    demoGraphics.Resolution = "3840x2160"; demoGraphics.FrameGeneration = "2x"; demoGraphics.TextureDetail = 0; demoGraphics.RayTracingMode = "dxr";
                    prefs.library[0].console = "series-x";
                }
                if (SmallCardShots.Contains(shot)) {
                    demoGraphics = GraphicsSettings.Defaults();
                    var small = Tuned;
                    if (small != null) {
                        prefs.library[0].console = small.Console;
                        Optimizer.Apply(Optimizer.Diff(small,demoGraphics,prefs.library[0],prefs,WideDisplay).Where(c => c.Key != "streamBudget" && c.Key != "cardBudget"),
                            small,demoGraphics,prefs.library[0],prefs,WideDisplay);
                    }
                    if (shot == "details-optimize-small") demoGraphics.DlssMode = "dlaa";
                }
                if (shot == "details-settings-rtx40") { demoGraphics = GraphicsSettings.Defaults(); demoGraphics.Upscaler = "dlss"; demoGraphics.FrameGeneration = "4x"; }
                if (shot == "details-settings-nodxr") { demoGraphics = GraphicsSettings.Defaults(); demoGraphics.Upscaler = "fsr"; demoGraphics.RayTracingMode = "off"; }
                foreach (var entry in prefs.library) { entry.mfgFallback = null; entry.routeFallback = null; entry.goal = null; }
                if (shot == "details-settings-fg8g") { demoGraphics = GraphicsSettings.Defaults(); demoGraphics.Upscaler = "dlss"; demoGraphics.FrameGeneration = "2x"; }
                if (shot == ScreenEffectsShot) { demoGraphics = GraphicsSettings.Defaults(); ScreenEffects.Set(demoGraphics,"aim_vignette",false); }
                if (shot.StartsWith("setup")) {
                    prefs.library.RemoveRange(1,prefs.library.Count - 1);
                    if (shot == "setup-game" || shot == "setup-game-error") prefs.library.Clear();
                    if (shot == "setup-game-error") { setupError = T("pcVersion"); setupPicked = @"D:\Games\Glass Meridian PC"; }
                    if (shot == "setup-game-added") setupGame = prefs.library[0];
                    setupStep = shot == "setup-pc" ? 1 : shot == "setup-shaders" ? SetupIndex("shaders") : shot.StartsWith("setup-goal") ? Math.Max(0,SetupIndex("goal")) : 0;
                }
                playing = false; playGame = null; sessionConsole = shot == "session-console" ? "series-s" : null;
                current = prefs.library.Count > 0 ? prefs.library[shot == "details-custom" ? 1 : shot == "play-gate" ? 3 : 0] : null;
                if (shot == "session-console" && current != null) { current.console = "series-s"; demoGraphics = GraphicsSettings.Defaults(); demoGraphics.ConsoleRequest = "series-x"; }
                page = shot.StartsWith("setup") ? "setup" : shot.StartsWith("details") || shot.StartsWith("session") || shot == "play-gate" || shot == "bench-prep-gate" ? "details" : shot.StartsWith("warmup") ? "warmup" :
                    shot.StartsWith("settings") || shot == "about" ? "settings" : shot == "news" ? "news" : "library";
                section = shot == "about" ? "about" : shot.StartsWith("settings-") ? shot.Substring(9).Split('-')[0] : "general";
                detailsTab = shot.StartsWith("details-settings") || shot == "session-settings" ? "settings" : "overview";
                bool adapterShot = shot == "details-settings-amd" || shot == "details-settings-intel";
                bool budgetShot = shot == "details-settings-budget";
                if (adapterShot || budgetShot) {
                    bool intel = shot == "details-settings-intel";
                    var sample = hardware.gpus[0];
                    sample.vendor = intel ? 0x8086 : 0x1002;
                    sample.name = intel ? "Intel Arc B580" : "AMD Radeon RX 9070 XT";
                    sample.device = null;
                    sample.vram = (intel ? 12L : 16L) << 30;
                    demoGraphics = GraphicsSettings.Defaults();
                    demoGraphics.Upscaler = intel ? "xess" : "fsr";
                    demoGraphics.FrameGenerator = "xess";
                    demoGraphics.FrameGeneration = "2x";
                    demoGraphics.Reflex = "on";
                    demoGraphics.VramLimit = 12288;
                    if (budgetShot) {
                        prefs.cardBudget = 8192;
                        advancedOpen.Add(0);
                        demoCapabilities = new Dictionary<string,object> {
                            {"card",new Dictionary<string,object> { {"tier","amd"}, {"limit_mib",8192}, {"budget_mib",7300} }}
                        };
                    }
                }
                bool globalVideo = shot == "settings-general-vram";
                settingsOpen.Clear();
                if (globalVideo) settingsOpen.Add(MemoryFold);
                bool titleVideo = shot == "details-settings-vram" || shot == "details-settings-vram-error";
                if (globalVideo || titleVideo) {
                    hardware.gpus[0].vram = 24L << 30;
                    hardware.gpus[0].budget = 23L << 30;
                    hardware.gpus[0].name = "AMD Radeon RX 7900 XTX";
                    hardware.gpus[0].vendor = 0x1002;
                    prefs.cardBudget = globalVideo ? 20480 : 0;
                    demoGraphics = GraphicsSettings.Defaults();
                    demoGraphics.VramLimit = 21017;
                    if (titleVideo) advancedOpen.Add(0);
                }
                if (shot == "session-settings") gamePage = 0;
                NvidiaFiles.Imposed.Clear();
                if (shot == FrameWarpRepairShot) { demoGraphics = GraphicsSettings.Defaults(); demoGraphics.FrameWarp = true; NvidiaFiles.Imposed[NvidiaFiles.FrameWarp] = NvidiaFiles.State.Modified; }
                demoPrepOverlay = shot == prepFull ? 1 : 0;
                bool prepShot = shot == prepBadge || shot == prepFull;
                demoSimpleClose = shot == directShot;
                demoCycle = demoSimpleClose ? 0x71 : OverlayKey.F9;
                if (segmentShot) {
                    page = "details"; detailsTab = "settings"; gamePage = Setting(SegmentSetting).Page;
                    demoGraphics = GraphicsSettings.Defaults(); demoGraphics.SetTitleChoice(SegmentSetting,"on");
                }
                bool tearingShot = shot == "details-settings-tearing-on" || shot == "details-settings-tearing-off";
                bool panelShot = shot == "details-settings-panel-zero" || shot == "details-settings-panel-hidden";
                demoSimpleBackground = shot != "details-settings-panel-hidden";
                demoOpacity = shot == "details-settings-panel-zero" ? 0 : 88;
                if (prepShot) gamePage = 4;
                else if (panelShot) {
                    gamePage = 4;
                    advancedOpen.Add(gamePage);
                }
                else if (titleVideo) gamePage = 0;
                else if (shot == FrameWarpRepairShot) gamePage = 1;
                else if (tearingShot) {
                    gamePage = 0;
                    advancedOpen.Add(gamePage);
                    demoGraphics = GraphicsSettings.Defaults();
                    demoGraphics.AllowTearing(shot == "details-settings-tearing-on");
                }
                else if (shot.StartsWith("details-settings-") && !ReasonShots.Contains(shot)) gamePage = budgetShot ? 0 : adapterShot || rrShot || shot.StartsWith("details-settings-rtx30") || shot == "details-settings-rtx40" || shot == "details-settings-render" || shot == "details-settings-fg8g" || shot == FrameWarpShot || shot == DlssSharpenerShot ? 1 : shot == "details-settings-lod" ? 3 : shot == "details-settings-keys-custom" || shot == "details-settings-mouse" || shot == DualSenseShot || shot == KeyContextShot || shot == NativeKeysShot || shot == NativeOffShot ? 5
                    : shot == TextureBudgetShot || shot == AnisotropyShot || shot == ScreenEffectsShot || shot.StartsWith("details-settings-goal") || SmallCardShots.Contains(shot) ? 0
                    : shot == PerformanceShot ? 3
                    : shot == directShot || shot == bandShot ? 4 : shot == "details-settings-nodxr" ? 2 : Int32.Parse(shot.Substring(17));
                demoSimpleTopCenter = shot == bandShot;
                if (shot == "details-settings-lod") advancedOpen.Add(3);
                if (shot == "details-settings-mouse" || shot == DualSenseShot) advancedOpen.Add(5);
                if (shot == KeyContextShot || shot == NativeKeysShot || shot == NativeOffShot) advancedOpen.Add(5);
                if (shot == "details-settings-render") { demoGraphics = GraphicsSettings.Defaults(); demoGraphics.Upscaler = "off"; demoGraphics.Resolution = "2560x1440"; demoGraphics.SetTitleChoice("scaling_mode","5/6"); }
                if (shot == FrameWarpShot) { demoGraphics = GraphicsSettings.Defaults(); demoGraphics.FrameWarp = true; demoGraphics.FrameWarpReach = 25; }
                if (shot == AnisotropyShot) { demoGraphics = GraphicsSettings.Defaults(); demoGraphics.Anisotropy = "16"; }
                if (shot == DlssSharpenerShot) {
                    demoGraphics = GraphicsSettings.Defaults(); demoGraphics.Upscaler = "dlss";
                    demoGraphics.Sharpen = GraphicsSettings.Sharpens[5]; demoGraphics.DlssSharpener = "cas";
                }
                if (lagShots.Contains(shot)) {
                    detailsTab = "settings"; gamePage = 1;
                    hardware.gpus[0].name = "AMD Radeon RX 6800 XT";
                    hardware.gpus[0].vendor = 0x1002;
                    demoGraphics = GraphicsSettings.Defaults();
                    demoGraphics.Upscaler = "fsr";
                    string sample = shot.Substring("details-lag-".Length);
                    var block = new Dictionary<string,object> { {"state",sample}, {"available",true} };
                    if (sample == "bypassed") { block["available"] = null; block["reason_id"] = "not_asked"; }
                    demoCapabilities = new Dictionary<string,object> { {"anti_lag",block} };
                    bool bypassed = sample == "bypassed";
                    demoCapabilities["low_latency"] = new Dictionary<string,object> { {"one_row",true}, {"row","anti_lag"}, {"armed",!bypassed},
                        {"unarmed",bypassed ? "KELVAROQ_ANTILAG2=1" : null}, {"on_request",bypassed ? (object)true : null}, {"reason",null} };
                }
                demoKeys = null;
                if (shot == "details-settings-keys-custom") { demoKeys = GameMenu.DefaultKeys(); demoKeys[2] = new[]{0x47,0}; }
                keyContext = shot == KeyContextShot || shot == NativeKeysShot ? 1 : 0; demoContextKeys = null;
                demoPressure = GameMenu.PressureDefault;
                demoNativeEnabled = shot == NativeKeysShot || (shot != NativeOffShot && GameMenu.NativeKbmDefault);
                if (shot.StartsWith("details-settings-goal") && current != null) {
                    bool custom = shot.EndsWith("-custom");
                    var applied = GraphicsSettings.Defaults();
                    current.goal = custom ? GraphicsGoal.Performance : null;
                    GraphicsGoal.Apply(Tuned,GoalOf(current),applied,current,prefs);
                    if (custom) { applied.CrowdDensity = 100; applied.TextureDetail = Math.Max(0,applied.TextureDetail - 1); }
                    if (shot.EndsWith("-ps5pro")) BuiltInPresets.ApplyPs5Pro(applied,Tuned,current,prefs);
                    demoGraphics = applied;
                }
                view = scale == 1 ? at : new Size(Math.Floor(at.Width / scale),Math.Floor(at.Height / scale));
                lastCrash = shot == "details" && current != null ? new Crash { Game = current, Code = 1, EngineCode = 4, Cause = "device-removed",
                    Summary = "device removed: the graphics card stopped answering (DXGI_ERROR_DEVICE_HUNG)", Duration = TimeSpan.FromMinutes(42) } : null;
                if (shot == "details-then-play") { warmGame = current; warmThenPlay = current; warmValue = new WarmupProgress { Done = 1794, Total = 3900 }; }
                if (shot == "settings-search-hdr") DrawHdrToneShot();
                else Draw();
                if (panelShot) {
                    var rows = LogicalAll<OptRow>(root).ToList();
                    var toggle = rows.Single(r => NameOf(r) == M("panel.simple_background"));
                    var opacity = rows.Single(r => NameOf(r) == M("panel.opacity"));
                    ScrollToShow(opacity);
                    foreach (var row in new[]{toggle,opacity}) {
                        var bounds = row.TransformToAncestor(root).TransformBounds(new Rect(row.RenderSize));
                        if (bounds.Width <= 0 || bounds.Height <= 0 || !new Rect(view).Contains(bounds))
                            throw new InvalidOperationException("Panel background control outside capture");
                    }
                    var slider = Logical(opacity).OfType<Slider>().Single();
                    if (slider.Minimum != 0 || slider.Maximum != 100 || slider.Value != demoOpacity
                        || Logical(toggle).OfType<CheckBox>().Single().IsChecked != demoSimpleBackground)
                        throw new InvalidOperationException("Unexpected panel background");
                }
                if (prepShot) {
                    var row = LogicalAll<OptRow>(root).Single(r => NameOf(r) == M("panel.prep_overlay"));
                    ScrollToShow(row);
                    var choices = LogicalAll<RadioButton>(row).ToArray();
                    if (choices.Length != 2 || choices[demoPrepOverlay].IsChecked != true)
                        throw new InvalidOperationException("Unexpected startup preparation choice");
                    foreach (var choice in choices) {
                        var bounds = choice.TransformToAncestor(root).TransformBounds(new Rect(choice.RenderSize));
                        if (bounds.Width <= 0 || bounds.Height <= 0 || !new Rect(view).Contains(bounds))
                            throw new InvalidOperationException("Startup preparation choice outside capture");
                    }
                }
                if (tearingShot) {
                    var row = LogicalAll<OptRow>(root).Single(r => NameOf(r) == T("displayTearing"));
                    ScrollToShow(row);
                    var bounds = row.TransformToAncestor(root).TransformBounds(new Rect(row.RenderSize));
                    if (bounds.Width <= 0 || bounds.Height <= 0 || !new Rect(view).Contains(bounds))
                        throw new InvalidOperationException("Tearing row outside the capture");
                    if (Logical(row).OfType<CheckBox>().Single().IsChecked != (shot == "details-settings-tearing-on"))
                        throw new InvalidOperationException("Unexpected tearing choice");
                }
                if (budgetShot) {
                    ScrollToShow(LogicalAll<OptRow>(root).Single(r => NameOf(r).StartsWith(M("panel.limit"),StringComparison.Ordinal)));
                    prefs.cardBudget = 0;
                }
                if (adapterShot) {
                    var options = LogicalAll<OptRow>(root).ToList();
                    var blocked = new[]{T("mfgOption"),M("menu.dlss_rr"),M("panel.dlss_preset")};
                    if (options.Any(r => blocked.Any(label => NameOf(r).StartsWith(label,StringComparison.Ordinal))))
                        throw new InvalidOperationException("NVIDIA option on " + shot);
                    if (LowLatency.OneRow) {
                        string maker = M(LowLatency.NameKey(shot == "details-settings-intel" ? LowLatency.Xell : LowLatency.AntiLag));
                        ScrollToShow(options.Single(r => NameOf(r) == maker));
                    } else {
                        string reflexName = GameMenu.Label(Setting("reflex"),locale.Code,false);
                        if (options.Where(r => NameOf(r).StartsWith(reflexName,StringComparison.Ordinal))
                                .Any(r => LogicalAll<Border>(r).Any(b => NameOf(b) == reflexName && b.IsEnabled)))
                            throw new InvalidOperationException("Reflex offered on " + shot);
                        ScrollToShow(options.Single(r => NameOf(r).StartsWith(GameMenu.Label(Setting("frame_generator"),locale.Code,false),StringComparison.Ordinal)));
                    }
                }
                if (rrShot) ScrollToShow(LogicalAll<OptRow>(root).Single(r => NameOf(r) == M("menu.dlss_rr")));
                if (segmentShot) ShowSegmentShot();
                if (GameMenu.BandEnabled && (shot == bandShot || shot == "details-settings-4")) {
                    string caption = M("panel.simple_top_center");
                    var bandRow = LogicalAll<OptRow>(root).Single(r => NameOf(r) == caption);
                    ScrollToShow(bandRow);
                    var bounds = bandRow.TransformToAncestor(root).TransformBounds(new Rect(bandRow.RenderSize));
                    var toggle = LogicalAll<CheckBox>(bandRow).Single(c => NameOf(c) == caption);
                    if (bounds.Height <= 0 || !new Rect(view).Contains(bounds) || toggle.IsChecked != demoSimpleTopCenter)
                        throw new InvalidOperationException("The top bar choice is outside the capture or has the wrong state.");
                }
                if (dlssFgShot) ScrollToShow(dlssFgRow);
                if (lagShots.Contains(shot)) ScrollToShow(LogicalAll<OptRow>(root).Single(r => NameOf(r) == M("menu.antilag")));
                if (shot == directShot || (shot == "details-settings-4" && OverlayKey.SimpleCloseEnabled)) ScrollToGameSettings();
                if (shot == TextureBudgetShot) ScrollToShow(LogicalAll<OptRow>(root).Single(r => NameOf(r) == M("panel.texture_budget")));
                if (shot == ScreenEffectsShot) ScrollToShow(effectRows["speed_vignette"]);
                if (shot.StartsWith("details-settings-goal")) ScrollToGameSettings();
                if (shot == "details-settings-mouse") ScrollToShow(LogicalAll<OptRow>(root).Single(r => NameOf(r) == M("menu.mouse.wheel_zoom")));
                if (shot == "details-settings-fg8g") ScrollToShow(fgWarnNote);
                if (shot == DualSenseShot) ScrollToShow(LogicalAll<OptRow>(root).Single(r => NameOf(r) == M("menu.dualsense.vibration")));
                if (shot == FrameWarpRepairShot) {
                    var repairRow = LogicalAll<OptRow>(root).Single(r => NameOf(r) == M(FrameWarpLabels["frame_warp"]));
                    ScrollToShow(repairRow);
                    if (Logical(repairRow).OfType<CheckBox>().Single().IsEnabled || !Logical(repairRow).OfType<Button>().Any(b => NameOf(b) == T("repair")))
                        throw new InvalidOperationException("Frame Warp is not locked with Repair.");
                }
                if (shot == FrameWarpShot) {
                    ScrollToShow(LogicalAll<OptRow>(root).Single(r => NameOf(r) == M(FrameWarpLabels["frame_warp_edges"])));
                    var warp = LogicalAll<OptRow>(root).Single(r => NameOf(r) == M(FrameWarpLabels["frame_warp"]));
                    var warpBounds = warp.TransformToAncestor(root).TransformBounds(new Rect(warp.RenderSize));
                    if (warpBounds.Height <= 0 || !new Rect(view).Contains(warpBounds) || Logical(warp).OfType<CheckBox>().Single().IsChecked != true)
                        throw new InvalidOperationException("The Frame Warp switch is outside the capture or off.");
                }
                if (shot == PerformanceShot) ScrollToShow(LogicalAll<OptRow>(root).Single(r => NameOf(r) == M(PerformanceLabels["keep_awake"])));
                if (shot == AnisotropyShot) {
                    var aniso = LogicalAll<OptRow>(root).Single(r => NameOf(r) == M("menu.anisotropy"));
                    ScrollToShow(aniso);
                    var anisoBounds = aniso.TransformToAncestor(root).TransformBounds(new Rect(aniso.RenderSize));
                    if (anisoBounds.Height <= 0 || !new Rect(view).Contains(anisoBounds) || LogicalAll<RadioButton>(aniso).Last().IsChecked != true)
                        throw new InvalidOperationException("The anisotropic filtering row is outside the capture or not at 16x.");
                }
                if (shot == DlssSharpenerShot) {
                    var filter = LogicalAll<OptRow>(root).Single(r => NameOf(r) == M("menu.dlss_sharpener"));
                    ScrollToShow(filter);
                    var filterBounds = filter.TransformToAncestor(root).TransformBounds(new Rect(filter.RenderSize));
                    var picks = LogicalAll<RadioButton>(filter).ToList();
                    if (filterBounds.Height <= 0 || !new Rect(view).Contains(filterBounds) || picks.Count != 2 || picks[1].IsChecked != true || !picks[1].IsEnabled)
                        throw new InvalidOperationException("The DLSS sharpening row is outside the capture or not at FidelityFX CAS.");
                }
                if (globalVideo || titleVideo) {
                    string caption = globalVideo ? T("cardBudget") : M("panel.limit");
                    var row = LogicalAll<OptRow>(root).Single(r => NameOf(r).StartsWith(caption,StringComparison.Ordinal));
                    var field = LogicalAll<TextBox>(row).Single();
                    var picker = LogicalAll<ComboBox>(row).Single();
                    if (field.Text != (globalVideo ? "20480" : "21017") || !picker.Items.Contains(BudgetText(24576)))
                        throw new InvalidOperationException("Unexpected video budget");
                    if (shot == "details-settings-vram-error") {
                        field.Text = "24577";
                        LogicalAll<Button>(row).Single().RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                        if (demoGraphics.VramLimit != 21017 || !LogicalAll<TextBlock>(row).Any(t => t.Text == T("cardBudgetRange","24576") && t.Visibility == Visibility.Visible))
                            throw new InvalidOperationException("Video budget refusal missing");
                    }
                    ScrollToShow(row);
                    var bounds = row.TransformToAncestor(root).TransformBounds(new Rect(row.RenderSize));
                    if (bounds.Height <= 0 || !new Rect(view).Contains(bounds))
                        throw new InvalidOperationException("Video budget outside capture");
                    prefs.cardBudget = 0;
                }
                if (shot == "details-settings-lod") {
                    var setting = GameMenu.Find("tex_lod_scale_objects");
                    string label = GameMenu.Label(setting,locale.Code,false);
                    var slider = LogicalAll<Slider>(root).Single(s => AutomationProperties.GetName(s) == label);
                    ScrollToShow(slider);
                    var bounds = slider.TransformToAncestor(root).TransformBounds(new Rect(slider.RenderSize));
                    if (bounds.Height <= 0 || !new Rect(view).Contains(bounds))
                        throw new InvalidOperationException("The object LOD slider is outside the capture.");
                }
                ReasonShot(shot);
                if (shot == KeyContextShot) ShowKeyContextShot();
                if (shot == NativeKeysShot) ShowNativeKeysShot();
                if (shot == NativeOffShot) ShowNativeOffShot();
                if (shot == "settings-hardware-repair") ScrollToShow(nvRepairButton);
                if (shot == "settings-hardware-nvheap") ScrollToShow(nvRepairButton);
                if (shot == MfgDriverShot) CheckMfgCapture();
                if (shot == "settings-storage-defender") ScrollToShow(defenderRowShown);
                if (shot == "settings-storage-scrolled") ScrollToShow(sectionHost);
                if (shot == "settings-storage-disk" && diskClean != null) ScrollToShow(diskClean);
                if (shot.StartsWith("session")) ShowSession(current,DateTime.UtcNow.AddMinutes(-42).AddSeconds(-17));
                if (shot == KeptAskShot) AskRollback(demoKept);
                prefs.benchRuns = shot == "bench-series-start" ? 3 : 0;
                if (BenchPrepDetail.Enabled && (shot == "bench-start" || shot == "bench-series-start")) {
                    current.shaders = "ready";
                    current.pipelines = shot == "bench-start" ? 95621 : 63;
                    current.prepared = shot == "bench-start" ? 62302 : 63;
                    current.prepMissing = current.waiting = current.pipelines - current.prepared;
                    current.prepFailed = 0; current.worldAt = 0;
                }
                if (shot == "bench-start" || shot == "bench-series-start") ShowBenchStart(current,suggestions ? 6 : 0);
                if (shot == "bench-series") ShowBenchSeries(current,@"%APPDATA%\Kelvaroq\benchmarks\20261207-190000",DemoSeries());
                if (shot == "bench-series-stop") ShowBenchSeries(current,@"%APPDATA%\Kelvaroq\benchmarks\20261207-190000",DemoSeries(true));
                if (shot == "bench-configs-start") { configsDraft = null; ShowBenchConfigsStart(current); }
                if (shot == "bench-configs") ShowBenchConfigs(current,DemoConfigs().Folder,DemoConfigs(),DemoConfigsResults());
                if (shot == "whats-new") WhatsNewCard(News.releases[0]);
                if (shot == "bench-results") ShowBenchResults(current,@"%APPDATA%\Kelvaroq\benchmarks\20261206-201500",DemoResult());
                if (shot == "bench-stop") ShowBenchResults(current,@"%APPDATA%\Kelvaroq\benchmarks\20261207-161000",DemoStop());
                if (shot == "bench-history") ShowBenchHistory(current);
                if (BenchShots.Contains(shot)) CaptureHistory(shot);
                if (shot == "details-heavy-optimize" || PcDefaultsShots.Contains(shot) || shot == "details-optimize-small") { var tuned = Tuned; if (tuned != null) ShowOptimize(tuned); }
                if (shot == "bench-compare") { var runs = DemoBenchHistory(); ShowBenchCompare(current,runs[6],runs[1]); }
                if (shot == "bench-compare-cards") { var runs = DemoBenchHistoryCards(); ShowBenchCompare(current,runs[6],runs[1]); }
                if (CaptureShots.Contains(shot)) CapturesShot(shot);
                if (BlindShots.Contains(shot)) BlindShot(shot);
                if (shot == "bench-detail") {
                    var record = DemoBenchHistory()[1];
                    if (BenchPrepDetail.Enabled) {
                        record.Settings["shaders"] = "ready";
                        record.Settings["pipelines_total"] = 63;
                        record.Settings["pipelines_prepared"] = 7;
                        record.Settings["pipelines_waiting"] = 56;
                    }
                    ShowBenchDetail(current,record);
                }
                if (shot == "drop") DropOverlay(true);
                if (shot == "play-gate") ShowGate(prefs.library[3]);
                if (shot == "ask-commit") AskCommit(CommitAdvice.Check(16L << 30,20L << 30,12L << 30,new[]{@"C:\pagefile.sys 4096 4096"},locale),delegate {});
                if (shot == "ask-commit-large") AskCommit(CommitAdvice.Check(64L << 30,88L << 30,80L << 30,new[]{@"C:\pagefile.sys 24576 24576"},locale),delegate {});
                if (shot == "bench-prep-gate") ShowBenchPrepGate(prefs.library[0]);
                if (shot == "crash-report" || shot == "crash-antilag") {
                    var lost = new Crash { Game = prefs.library[0], Code = 1, EngineCode = 4, Cause = "device-removed",
                        Summary = "device removed: the graphics card stopped answering (DXGI_ERROR_DEVICE_HUNG)", Engine = "kelvaroq 0.1.0 f962b38e",
                        ReportPath = @"%APPDATA%\Kelvaroq\crash-20261128-101500.txt", Duration = TimeSpan.FromMinutes(42), Detail = Demo.LogTail.Last() };
                    if (shot == "crash-antilag") lost.NoteAntiLag(new JournalSession { AntiLagActive = true });
                    else lost.Hints.Add("nvidia-capture");
                    ShowReport(lost);
                }
                if (shot == "crash-freeze") ShowReport(new Crash { Game = prefs.library[0], Code = 1, EngineCode = 3, Cause = "crash",
                    Summary = "The game crashed: an access violation in the game's code. Third-party modules in the game: shvi_core.dll, benchmark_flyover.asi and nvspcap64.dll.",
                    Engine = "kelvaroq 0.3.1", ReportPath = @"%APPDATA%\Kelvaroq\crash-20261209-085701.txt", Duration = TimeSpan.FromMinutes(16).Add(TimeSpan.FromSeconds(20)),
                    Detail = "", Frozen = true, BenchTeleport = true });
                if (shot == "crash-report-mfg") ShowReport(new Crash { Game = prefs.library[0], Code = 1, EngineCode = 3, Cause = "crash",
                    Summary = "access violation in a frame generation call", Engine = "kelvaroq 0.3.0",
                    ReportPath = @"%APPDATA%\Kelvaroq\crash-20261207-101500.txt", Duration = TimeSpan.FromSeconds(48), Detail = "", MfgFallback = "before_world" });
                if (shot == "crash-unsupported") ShowReport(new Crash { Game = prefs.library[0], Code = 1, EngineCode = 2, Cause = "unsupported",
                    Summary = "Windows 10 build 19042.746 is below 19042.789, the first update the engine runs on: install the latest Windows updates.", Engine = "kelvaroq 0.3.0",
                    ReportPath = @"%APPDATA%\Kelvaroq\crash-20261206-160500.txt", Duration = TimeSpan.FromSeconds(2), Detail = "" });
                if (shot == "crash-start-diagnosis") {
                    ShowReport(new Crash { Game = prefs.library[0], Code = 1, EngineCode = 1, Engine = "kelvaroq 0.3.1",
                        Summary = "the shader cache could not be written: there is not enough space on the disk (os error 112)",
                        ReportPath = @"%APPDATA%\Kelvaroq\crash-20261210-091200.txt", Duration = TimeSpan.FromSeconds(4), Detail = "" });
                    if (reportDiagnose != null) reportDiagnose.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
                }
                if (shot == "report-saved") { ShowReport(null); ReportSaved(reportResult,@"D:\Reports\kelvaroq-diagnostics-20261128-101500.zip"); }
                if (shot == "report-problem") ShowReport(null,true);
                if (shot == "ask-remove") Ask(T("removeGame"),T("confirmRemove",prefs.library[0].Title),T("removeGame"),delegate {},true);
                if (shot == "driver-toast" && prefs.library.Count > 1)
                    ReportOutdated(new List<GameEntry>{ prefs.library[1] },true,new List<GameEntry>{ prefs.library[0] });
                if (shot == "error-toast") Toast(T("failedTitle"),locale.Error(new Problem("cacheUnwritable",@"D:\Kelvaroq\cache","Access is denied")),"error");
                if (shot.StartsWith("journal")) {
                    journalSession = Demo.Journal(shot == "journal-error"); jPaused = false; jDetails = false; jQuery = "";
                    var content = JournalContent();
                    content.Resources.MergedDictionaries.Add(Resources);
                    RenderElement(content,Path.Combine(dest,shot + ".png"),new Size(1080,size.Height >= 900 ? 760 : 680));
                    journalList = null; journalSession = null;
                    continue;
                }
                UxShot(shot);
                SavesShot(shot);
                Render(Path.Combine(into,shot + ".png"),view,scale);
                ShotLanguageBack();
                sessionTimer.Stop(); dropLayer = null;
            }
        }
    }
    void AgentShot(string shot,string file,Size size) {
        AgentBanner.Banner banner = null;
        Window view;
        if (shot == "agent-consent") {
            var ask = new AgentPolicy.Ask { Language = locale.Code, Game = prefs.library[0].Title,
                Games = 3, Allowed = 5, Minutes = 12, WindowCloses = true };
            view = new AgentBanner.ConsentDialog(ask,AgentPolicy.ConsentSeconds).View;
        } else {
            banner = new AgentBanner.Banner(locale.Code,delegate {},true);
            banner.Show(2,3,8,true);
            view = banner.View;
        }
        try {
            var content = (Border)view.Content;
            view.Content = null;
            var frame = new Border { Background = view.Background, Width = view.Width, Child = content,
                HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = banner == null ? VerticalAlignment.Center : VerticalAlignment.Top };
            if (banner != null) frame.Margin = new Thickness(0,8,0,0);
            RenderElement(new Border { Background = new Palette(dark).Brush("Base"), Child = frame },file,size);
        } finally {
            if (banner != null) banner.Close(); else view.Close();
        }
    }

    void RenderElement(FrameworkElement element,string file,Size size) {
        for (int pass = 0; pass < 3; pass++) {
            element.Measure(size); element.Arrange(new Rect(size)); element.UpdateLayout();
            if (pass == 0) JournalEnd();
        }
        var bmp = new RenderTargetBitmap((int)size.Width,(int)size.Height,96,96,PixelFormats.Pbgra32);
        bmp.Render(element);
        var png = new PngBitmapEncoder(); png.Frames.Add(BitmapFrame.Create(bmp));
        using (var stream = File.Create(file)) png.Save(stream);
        CopyCount.Write(element,file,size);
    }
    void Render(string file,Size size,double scale = 1) {
        if (scale != 1) try { VisualTreeHelper.SetRootDpi(root,new DpiScale(scale,scale)); } catch (InvalidOperationException) {} catch (ArgumentException) {}
        root.Measure(size); root.Arrange(new Rect(size)); root.UpdateLayout();
        root.Measure(size); root.Arrange(new Rect(size)); root.UpdateLayout();
        var bmp = new RenderTargetBitmap((int)Math.Round(size.Width * scale),(int)Math.Round(size.Height * scale),96 * scale,96 * scale,PixelFormats.Pbgra32);
        bmp.Render(root);
        var png = new PngBitmapEncoder(); png.Frames.Add(BitmapFrame.Create(bmp));
        using (var stream = File.Create(file)) png.Save(stream);
        CopyCount.Write(root,file,size);
    }
}
}
