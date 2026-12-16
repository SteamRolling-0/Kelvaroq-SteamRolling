// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using Microsoft.Win32;

namespace Kelvaroq {
internal static class Steam {
    internal const string Tag = "Kelvaroq";

    internal static string Root() {
        foreach (var path in new[]{
            Read(Registry.CurrentUser,@"Software\Valve\Steam","SteamPath"),
            Read(Registry.LocalMachine,@"SOFTWARE\WOW6432Node\Valve\Steam","InstallPath"),
            Read(Registry.LocalMachine,@"SOFTWARE\Valve\Steam","InstallPath") }) {
            if (String.IsNullOrEmpty(path)) continue;
            string root = path.Replace('/','\\').TrimEnd('\\');
            if (File.Exists(Path.Combine(root,"steam.exe"))) return root;
        }
        return null;
    }
    static string Read(RegistryKey hive,string key,string name) {
        try { using (var k = hive.OpenSubKey(key)) return k == null ? null : k.GetValue(name) as string; }
        catch (Exception e) { if (e is System.Security.SecurityException || e is UnauthorizedAccessException || e is IOException) return null; throw; }
    }
    internal static List<string> Users(string root) {
        string data = Path.Combine(root,"userdata");
        if (!Directory.Exists(data)) return new List<string>();
        return Directory.GetDirectories(data).Where(d => { string n = Path.GetFileName(d); ulong id; return n != "0" && UInt64.TryParse(n,out id); }).ToList();
    }
    internal static bool Running() { return Process.GetProcessesByName("steam").Length > 0; }
    internal static bool Shutdown(string root) {
        if (!Running()) return true;
        try { using (Process.Start(new ProcessStartInfo(Path.Combine(root,"steam.exe"),"-shutdown") { UseShellExecute = false })) {} }
        catch (System.ComponentModel.Win32Exception) { return false; }
        for (int i = 0; i < 80 && Running(); i++) System.Threading.Thread.Sleep(500);
        return !Running();
    }

    internal static uint AppId(string exe,string name) { return Crc32(Encoding.UTF8.GetBytes(exe + name)) | 0x80000000u; }
    static string Quote(string path) { return "\"" + path + "\""; }
    internal static string Options(string game) { return "--play " + Quote(game); }
    static bool Ours(Node entry,string program,string game) {
        string exe = entry.Text("Exe"), options = entry.Text("LaunchOptions");
        return exe != null && options != null && String.Equals(exe.Trim('"'),program,StringComparison.OrdinalIgnoreCase) &&
            options.IndexOf(game,StringComparison.OrdinalIgnoreCase) >= 0;
    }
    internal static int Count(string root,string program,string game) {
        int n = 0;
        foreach (var user in Users(root)) {
            var shortcuts = Load(Path.Combine(user,"config","shortcuts.vdf"));
            if (shortcuts != null && shortcuts.Children.Any(e => e.Children != null && Ours(e,program,game))) n++;
        }
        return n;
    }
    internal static int Add(string root,string program,string game,string name,GamePackage package) {
        int done = 0;
        string exe = Quote(program);
        uint id = AppId(exe,name);
        foreach (var user in Users(root)) {
            string config = Path.Combine(user,"config"), file = Path.Combine(config,"shortcuts.vdf");
            Directory.CreateDirectory(config);
            var top = File.Exists(file) ? Load(file) : NewFile();
            if (top == null) continue;
            top.Children.RemoveAll(e => e.Children != null && Ours(e,program,game));
            var entry = new Node { Type = 0, Key = "0", Children = new List<Node>() };
            entry.Children.Add(Int("appid",unchecked((int)id)));
            entry.Children.Add(Str("AppName",name));
            entry.Children.Add(Str("Exe",exe));
            entry.Children.Add(Str("StartDir",Quote(Path.GetDirectoryName(program))));
            entry.Children.Add(Str("icon",program));
            entry.Children.Add(Str("ShortcutPath",""));
            entry.Children.Add(Str("LaunchOptions",Options(game)));
            entry.Children.Add(Int("IsHidden",0));
            entry.Children.Add(Int("AllowDesktopConfig",1));
            entry.Children.Add(Int("AllowOverlay",1));
            entry.Children.Add(Int("OpenVR",0));
            entry.Children.Add(Int("Devkit",0));
            entry.Children.Add(Str("DevkitGameID",""));
            entry.Children.Add(Int("DevkitOverrideAppID",0));
            entry.Children.Add(Int("LastPlayTime",0));
            entry.Children.Add(Str("FlatpakAppID",""));
            entry.Children.Add(new Node { Type = 0, Key = "tags", Children = new List<Node> { Str("0",Tag) } });
            top.Children.Add(entry);
            Renumber(top);
            Save(file,top);
            Artwork(Path.Combine(config,"grid"),id,package);
            done++;
        }
        return done;
    }
    internal static int Remove(string root,string program,string game,string name) {
        int done = 0;
        uint id = AppId(Quote(program),name);
        foreach (var user in Users(root)) {
            string config = Path.Combine(user,"config"), file = Path.Combine(config,"shortcuts.vdf");
            var top = Load(file);
            if (top == null || top.Children.RemoveAll(e => e.Children != null && Ours(e,program,game)) == 0) continue;
            Renumber(top);
            Save(file,top);
            string grid = Path.Combine(config,"grid");
            foreach (string suffix in new[]{ "p.png", ".png", "_hero.png", "_logo.png" }) {
                string art = Path.Combine(grid,id.ToString(System.Globalization.CultureInfo.InvariantCulture) + suffix);
                try { if (File.Exists(art)) File.Delete(art); } catch (IOException) {} catch (UnauthorizedAccessException) {}
            }
            done++;
        }
        return done;
    }
    static void Renumber(Node top) { for (int i = 0; i < top.Children.Count; i++) top.Children[i].Key = i.ToString(System.Globalization.CultureInfo.InvariantCulture); }

    static void Artwork(string grid,uint id,GamePackage package) {
        if (package == null) return;
        Directory.CreateDirectory(grid);
        string name = id.ToString(System.Globalization.CultureInfo.InvariantCulture);
        string splash = package.Splash ?? package.Square ?? package.Store;
        if (splash != null && File.Exists(splash)) {
            Cover(splash,Path.Combine(grid,name + "p.png"),600,900);
            Cover(splash,Path.Combine(grid,name + ".png"),920,430);
            Cover(splash,Path.Combine(grid,name + "_hero.png"),1920,620);
        }
        string logo = package.Square ?? package.Store;
        if (logo != null && File.Exists(logo)) try { File.Copy(logo,Path.Combine(grid,name + "_logo.png"),true); } catch (IOException) {}
    }
    static void Cover(string source,string target,int width,int height) {
        try {
            var image = new BitmapImage();
            image.BeginInit(); image.CacheOption = BitmapCacheOption.OnLoad; image.UriSource = new Uri(source); image.EndInit();
            double want = (double)width / height, have = (double)image.PixelWidth / image.PixelHeight;
            int w = image.PixelWidth, h = image.PixelHeight;
            if (have > want) w = Math.Max(1,(int)Math.Round(h * want)); else h = Math.Max(1,(int)Math.Round(w / want));
            var crop = new CroppedBitmap(image,new Int32Rect((image.PixelWidth - w) / 2,(image.PixelHeight - h) / 2,w,h));
            var scaled = new TransformedBitmap(crop,new ScaleTransform((double)width / w,(double)height / h));
            var encoder = new PngBitmapEncoder();
            encoder.Frames.Add(BitmapFrame.Create(scaled));
            using (var file = File.Create(target)) encoder.Save(file);
        } catch (Exception e) { if (!(e is IOException || e is NotSupportedException || e is UnauthorizedAccessException || e is ArgumentException)) throw; }
    }

    internal sealed class Node {
        internal byte Type;
        internal string Key;
        internal byte[] Raw;
        internal List<Node> Children;
        internal string Text(string key) {
            var n = Children == null ? null : Children.FirstOrDefault(c => c.Type == 1 && String.Equals(c.Key,key,StringComparison.OrdinalIgnoreCase));
            return n == null ? null : Encoding.UTF8.GetString(n.Raw);
        }
    }
    static Node Str(string key,string value) { return new Node { Type = 1, Key = key, Raw = Encoding.UTF8.GetBytes(value) }; }
    static Node Int(string key,int value) { return new Node { Type = 2, Key = key, Raw = BitConverter.GetBytes(value) }; }
    static Node NewFile() { return new Node { Type = 0, Key = "shortcuts", Children = new List<Node>() }; }
    internal static Node Load(string file) {
        if (!File.Exists(file)) return null;
        byte[] data = File.ReadAllBytes(file);
        try {
            int at = 0;
            var top = ReadMap(data,ref at,"");
            if (at != data.Length || top.Children.Count != 1 || top.Children[0].Type != 0 || !String.Equals(top.Children[0].Key,"shortcuts",StringComparison.OrdinalIgnoreCase)) return null;
            if (!Write(top).SequenceEqual(data)) return null;
            return top.Children[0];
        } catch (IndexOutOfRangeException) { return null; } catch (ArgumentException) { return null; } catch (InvalidDataException) { return null; }
    }
    static Node ReadMap(byte[] data,ref int at,string key) {
        var map = new Node { Type = 0, Key = key, Children = new List<Node>() };
        while (true) {
            byte type = data[at++];
            if (type == 8) return map;
            string name = ReadText(data,ref at);
            switch (type) {
                case 0: map.Children.Add(ReadMap(data,ref at,name)); break;
                case 1: { int start = at; while (data[at] != 0) at++; var raw = new byte[at - start]; Array.Copy(data,start,raw,0,raw.Length); at++;
                          map.Children.Add(new Node { Type = 1, Key = name, Raw = raw }); break; }
                case 2: case 3: case 4: case 6: map.Children.Add(Fixed(data,ref at,type,name,4)); break;
                case 7: case 10: map.Children.Add(Fixed(data,ref at,type,name,8)); break;
                default: throw new InvalidDataException();
            }
        }
    }
    static Node Fixed(byte[] data,ref int at,byte type,string name,int size) {
        if (at + size > data.Length) throw new InvalidDataException();
        var raw = new byte[size]; Array.Copy(data,at,raw,0,size); at += size;
        return new Node { Type = type, Key = name, Raw = raw };
    }
    static string ReadText(byte[] data,ref int at) {
        int start = at;
        while (data[at] != 0) at++;
        string text = Encoding.UTF8.GetString(data,start,at - start);
        at++;
        return text;
    }
    static byte[] Write(Node root) {
        using (var s = new MemoryStream()) {
            foreach (var n in root.Children) WriteNode(s,n);
            s.WriteByte(8);
            return s.ToArray();
        }
    }
    static void WriteNode(Stream s,Node n) {
        s.WriteByte(n.Type);
        var key = Encoding.UTF8.GetBytes(n.Key); s.Write(key,0,key.Length); s.WriteByte(0);
        if (n.Type == 0) { foreach (var c in n.Children) WriteNode(s,c); s.WriteByte(8); }
        else { s.Write(n.Raw,0,n.Raw.Length); if (n.Type == 1) s.WriteByte(0); }
    }
    static void Save(string file,Node shortcuts) {
        var top = new Node { Type = 0, Key = "", Children = new List<Node> { shortcuts } };
        byte[] bytes = Write(top);
        if (File.Exists(file)) {
            string backup = file + ".kelvaroq-" + DateTime.Now.ToString("yyyyMMdd",System.Globalization.CultureInfo.InvariantCulture) + ".bak";
            if (!File.Exists(backup)) File.Copy(file,backup);
        }
        string temp = file + ".kelvaroq-new";
        File.WriteAllBytes(temp,bytes);
        if (File.Exists(file)) File.Replace(temp,file,null); else File.Move(temp,file);
    }

    static readonly uint[] Table = Enumerable.Range(0,256).Select(i => {
        uint c = (uint)i;
        for (int k = 0; k < 8; k++) c = (c & 1) != 0 ? 0xEDB88320u ^ (c >> 1) : c >> 1;
        return c;
    }).ToArray();
    static uint Crc32(byte[] data) {
        uint crc = 0xFFFFFFFFu;
        foreach (byte b in data) crc = Table[(crc ^ b) & 0xFF] ^ (crc >> 8);
        return crc ^ 0xFFFFFFFFu;
    }
}
}
