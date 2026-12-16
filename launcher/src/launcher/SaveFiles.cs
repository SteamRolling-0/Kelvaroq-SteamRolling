// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Text;

namespace Kelvaroq {
internal sealed class SaveSlot {
    internal string Folder, Version;
    internal string Name, Display;
    internal string Caption;
    internal string Title, TitleFolder, Config;
    internal readonly List<KeyValuePair<string,string>> Blobs = new List<KeyValuePair<string,string>>();
    internal long Size;
    internal DateTime Time;
    internal bool Damaged;
    internal string Label { get { return !String.IsNullOrEmpty(Caption) ? Caption : !String.IsNullOrEmpty(Display) ? Display : Name; } }
}

internal sealed class SaveImport {
    internal readonly List<KeyValuePair<SaveSlot,string>> Slots = new List<KeyValuePair<SaveSlot,string>>();
    internal readonly List<KeyValuePair<string,string>> Storage = new List<KeyValuePair<string,string>>();
    internal readonly List<string> Replaced = new List<string>();
    internal int Same;
    internal string Stage;
    internal int Count { get { return Slots.Count + Storage.Count; } }
    internal void Discard() {
        string stage = Stage; Stage = null;
        if (stage == null) return;
        try { if (Directory.Exists(stage)) Directory.Delete(stage,true); }
        catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; }
    }
}

internal static class SaveFiles {
    internal const string User = "0009000000000001";
    internal const string DataBlob = "Save Game Data", HeaderBlob = "Save Game Header";
    const string ManifestFile = "manifest", DisplayFile = ".display";
    static readonly byte[] Signature = { (byte)'A', (byte)'S', (byte)'A', (byte)'V' };
    const int NameAt = 0x128, NameRoom = 0x30, CaptionAt = 0x24, HeaderRead = 4096;
    internal const long BlobLimit = 16L << 20, SlotLimit = 256L << 20, ImportLimit = 1L << 30;
    const int EntryLimit = 20000, DepthLimit = 12, BlobCount = 64;

    internal static string FileName(string name) {
        var text = new StringBuilder();
        foreach (byte b in Encoding.UTF8.GetBytes(name)) {
            if ((b >= 'A' && b <= 'Z') || (b >= 'a' && b <= 'z') || (b >= '0' && b <= '9') || b == '-' || b == '_') text.Append((char)b);
            else text.Append('%').Append(b.ToString("X2",CultureInfo.InvariantCulture));
        }
        return text.ToString();
    }
    internal static string Decode(string file) {
        if (String.IsNullOrEmpty(file) || file.IndexOf('.') >= 0) return null;
        var bytes = new List<byte>();
        for (int i = 0; i < file.Length; i++) {
            char c = file[i];
            if (c > 0x7E || c < 0x20) return null;
            if (c != '%') { bytes.Add((byte)c); continue; }
            if (i + 2 >= file.Length || !Uri.IsHexDigit(file[i + 1]) || !Uri.IsHexDigit(file[i + 2])) return null;
            bytes.Add(Byte.Parse(file.Substring(i + 1,2),NumberStyles.HexNumber,CultureInfo.InvariantCulture)); i += 2;
        }
        try { return new UTF8Encoding(false,true).GetString(bytes.ToArray()); } catch (ArgumentException) { return null; }
    }
    internal static string Folder(string name) {
        ulong hash = 0xcbf29ce484222325UL;
        foreach (byte b in Encoding.UTF8.GetBytes(name)) { hash ^= b; hash = unchecked(hash * 0x100000001b3UL); }
        string readable = FileName(name);
        if (readable.Length > 100) readable = readable.Substring(0,100);
        return readable + "~" + hash.ToString("x16",CultureInfo.InvariantCulture);
    }
    internal static bool ValidName(string name) {
        if (String.IsNullOrEmpty(name) || Encoding.UTF8.GetByteCount(name) > 256) return false;
        int cut = name.LastIndexOf('/');
        string path = cut < 0 ? "" : name.Substring(0,cut), file = cut < 0 ? name : name.Substring(cut + 1);
        Func<char,bool> plain = c => (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '_';
        return path.All(c => plain(c) || c == '/') && file.Length > 0 && !file.EndsWith(".") && !file.Contains("..") &&
            file.All(c => plain(c) || c == '.' || c == '-');
    }
    internal static byte[] Manifest(string name,string display,IEnumerable<string> blobs) {
        using (var output = new MemoryStream()) {
            foreach (var text in new[]{name,display ?? ""}.Concat(blobs)) {
                var bytes = Encoding.UTF8.GetBytes(text);
                output.Write(BitConverter.GetBytes((uint)bytes.Length),0,4); output.Write(bytes,0,bytes.Length);
            }
            return output.ToArray();
        }
    }
    internal static List<string> ParseManifest(byte[] bytes) {
        var list = new List<string>(); var utf8 = new UTF8Encoding(false,true);
        for (int at = 0; at < bytes.Length;) {
            if (bytes.Length - at < 4) return null;
            uint length = BitConverter.ToUInt32(bytes,at); at += 4;
            if (length > (uint)(bytes.Length - at) || length > 4096) return null;
            try { list.Add(utf8.GetString(bytes,at,(int)length)); } catch (ArgumentException) { return null; }
            at += (int)length;
        }
        return list.Count >= 2 ? list : null;
    }
    static bool Hex(string name,int length) { return name != null && name.Length == length && name.All(Uri.IsHexDigit); }
    static bool VersionName(string name,out long number) {
        number = 0;
        return name.Length > 1 && name.Length <= 19 && name[0] == 'v' && name.Skip(1).All(c => c >= '0' && c <= '9') &&
            Int64.TryParse(name.Substring(1),NumberStyles.None,CultureInfo.InvariantCulture,out number);
    }
    internal static string Shown(string name) {
        var text = new string((name ?? "").Where(c => !Char.IsControl(c) && CharUnicodeInfo.GetUnicodeCategory(c) != UnicodeCategory.Format).Take(64).ToArray());
        return text.Length == 0 ? "?" : text;
    }

    static byte[] Head(string file,int count) {
        using (var input = new FileStream(file,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete)) {
            var bytes = new byte[(int)Math.Min(count,input.Length)];
            for (int at = 0; at < bytes.Length;) {
                int n = input.Read(bytes,at,bytes.Length - at);
                if (n == 0) break;
                at += n;
            }
            return bytes;
        }
    }
    static bool Signed(byte[] head) { return head.Length >= Signature.Length && Signature.SequenceEqual(head.Take(Signature.Length)); }
    static string InnerName(byte[] head) {
        if (head.Length < NameAt + 1) return null;
        int end = NameAt;
        while (end < head.Length && end < NameAt + NameRoom && head[end] != 0) end++;
        if (end == NameAt || end == NameAt + NameRoom) return null;
        for (int i = NameAt; i < end; i++) if (head[i] < 0x20 || head[i] > 0x7E) return null;
        return Encoding.ASCII.GetString(head,NameAt,end - NameAt);
    }
    static string Caption(byte[] header) {
        if (header.Length <= CaptionAt + 1) return null;
        var text = new StringBuilder();
        for (int at = CaptionAt; at + 1 < header.Length && text.Length < 128; at += 2) {
            char c = (char)(header[at] | header[at + 1] << 8);
            if (c == 0) break;
            if (Char.IsControl(c) || Char.IsSurrogate(c) || CharUnicodeInfo.GetUnicodeCategory(c) == UnicodeCategory.Format) continue;
            text.Append(c);
        }
        string caption = text.ToString().Trim();
        return caption.Length == 0 ? null : caption;
    }
    static SaveSlot ReadVersion(string container,string version) {
        string manifest = Path.Combine(version,ManifestFile);
        var info = new FileInfo(manifest);
        if (!info.Exists) throw new Problem("saveMissing",Shown(Path.GetFileName(container)));
        if (info.Length > 65536) throw new Problem("saveManifest",Shown(Path.GetFileName(container)));
        var names = ParseManifest(File.ReadAllBytes(manifest));
        if (names == null) throw new Problem("saveManifest",Shown(Path.GetFileName(container)));
        var slot = new SaveSlot { Folder = container, Version = version, Name = names[0], Display = names[1], Time = info.LastWriteTimeUtc };
        for (int i = 2; i < names.Count; i++)
            slot.Blobs.Add(new KeyValuePair<string,string>(names[i],Path.Combine(version,(i - 2).ToString(CultureInfo.InvariantCulture))));
        return slot;
    }
    static SaveSlot ReadOlder(string folder) {
        string name = Decode(Path.GetFileName(folder));
        if (name == null) throw new Problem("saveName",Shown(Path.GetFileName(folder)));
        var slot = new SaveSlot { Folder = folder, Name = name, Display = "" };
        string display = Path.Combine(folder,DisplayFile);
        if (File.Exists(display)) {
            if (new FileInfo(display).Length > 4096) throw new Problem("saveManifest",Shown(name));
            try { slot.Display = new UTF8Encoding(false,true).GetString(File.ReadAllBytes(display)); }
            catch (ArgumentException) { throw new Problem("saveManifest",Shown(name)); }
        }
        foreach (var file in Directory.GetFiles(folder).OrderBy(f => Decode(Path.GetFileName(f)) ?? "",StringComparer.Ordinal)) {
            string blob = Decode(Path.GetFileName(file));
            if (blob == null) continue;
            slot.Blobs.Add(new KeyValuePair<string,string>(blob,file));
            var time = File.GetLastWriteTimeUtc(file);
            if (time > slot.Time) slot.Time = time;
        }
        return slot;
    }
    static SaveSlot ReadPair(string data,string header) {
        string name = InnerName(Head(data,NameAt + NameRoom));
        if (name == null) throw new Problem("saveName",Shown(Path.GetFileName(data)));
        var slot = new SaveSlot { Folder = Path.GetDirectoryName(data), Name = name, Display = name,
            Time = new[]{File.GetLastWriteTimeUtc(data),File.GetLastWriteTimeUtc(header)}.Max() };
        slot.Blobs.Add(new KeyValuePair<string,string>(DataBlob,data));
        slot.Blobs.Add(new KeyValuePair<string,string>(HeaderBlob,header));
        return slot;
    }
    static void Check(SaveSlot slot) {
        string label = Shown(slot.Name);
        if (!ValidName(slot.Name)) throw new Problem("saveName",label);
        if (slot.Display != null && Encoding.UTF8.GetByteCount(slot.Display) > 1024) throw new Problem("saveManifest",label);
        if (slot.Blobs.Count == 0 || slot.Blobs.Count > BlobCount) throw new Problem("saveMissing",label);
        var seen = new HashSet<string>(StringComparer.Ordinal);
        long total = 0, dataLength = -1;
        string data = null, header = null;
        foreach (var blob in slot.Blobs) {
            if (blob.Key.Length == 0 || blob.Key.Length > 256 || !seen.Add(blob.Key)) throw new Problem("saveManifest",label);
            var file = new FileInfo(blob.Value);
            if (!file.Exists) throw new Problem("saveMissing",label);
            if ((file.Attributes & FileAttributes.ReparsePoint) != 0) throw new Problem("saveLinked");
            if (file.Length > BlobLimit || (total += file.Length) > SlotLimit) throw new Problem("saveTooLarge",label);
            if (blob.Key == DataBlob) { data = blob.Value; dataLength = file.Length; }
            if (blob.Key == HeaderBlob) header = blob.Value;
        }
        if (data == null || !Signed(Head(data,Signature.Length))) throw new Problem("saveSignature",label);
        if (header == null) throw new Problem("saveHeader",label);
        var head = Head(header,HeaderRead);
        if (head.Length < 8 || BitConverter.ToUInt32(head,4) != dataLength) throw new Problem("saveHeader",label);
        slot.Caption = Caption(head);
        slot.Size = total;
    }
    static void Place(SaveSlot slot) {
        try {
            var config = new DirectoryInfo(slot.Folder).Parent;
            var user = config == null ? null : config.Parent;
            var saves = user == null ? null : user.Parent;
            var title = saves == null ? null : saves.Parent;
            if (title == null || !Files.Names.Equals(saves.Name,"saves") || !Hex(user.Name,16) || !Hex(title.Name,8) || Decode(config.Name) == null) return;
            slot.Title = title.Name.ToUpperInvariant(); slot.TitleFolder = title.FullName; slot.Config = config.Name;
        } catch (Exception e) { if (!(e is ArgumentException || e is PathTooLongException || e is System.Security.SecurityException)) throw; }
    }

    internal static List<SaveSlot> Scan(string root,bool strict,bool loose) {
        var versions = new Dictionary<string,KeyValuePair<long,string>>(Files.Names);
        var bare = new List<string>(); var older = new List<string>(); var pairs = new List<KeyValuePair<string,string>>();
        var pending = new Stack<KeyValuePair<string,int>>();
        pending.Push(new KeyValuePair<string,int>(root,0));
        int entries = 0;
        while (pending.Count > 0) {
            var top = pending.Pop(); string dir = top.Key;
            string[] files = Directory.GetFiles(dir), dirs = Directory.GetDirectories(dir);
            if ((entries += files.Length + dirs.Length) > EntryLimit) { if (strict) throw new Problem("saveTooMany"); break; }
            bool linked = false;
            foreach (var path in files.Concat(dirs)) if ((File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0) linked = true;
            if (linked) { if (strict) throw new Problem("saveLinked"); continue; }
            string name = Path.GetFileName(dir);
            long number;
            if (files.Any(f => Files.Names.Equals(Path.GetFileName(f),ManifestFile))) {
                KeyValuePair<long,string> known;
                string container = Path.GetDirectoryName(dir);
                if (VersionName(name,out number) && container != null) {
                    if (!versions.TryGetValue(container,out known) || known.Key < number) versions[container] = new KeyValuePair<long,string>(number,dir);
                } else bare.Add(dir);
                continue;
            }
            if (Decode(name) != null && files.Any(f => Decode(Path.GetFileName(f)) == DataBlob)) { older.Add(dir); continue; }
            if (loose) {
                var signed = new List<KeyValuePair<string,long>>(); var headers = new List<KeyValuePair<string,uint>>();
                foreach (var file in files) {
                    var info = new FileInfo(file);
                    if (info.Length < 8 || info.Length > BlobLimit) continue;
                    var head = Head(file,8);
                    if (Signed(head)) signed.Add(new KeyValuePair<string,long>(file,info.Length));
                    else if (info.Length <= HeaderRead) headers.Add(new KeyValuePair<string,uint>(file,BitConverter.ToUInt32(head,4)));
                }
                foreach (var d in signed) {
                    var h = headers.FirstOrDefault(x => x.Value == d.Value);
                    if (h.Key != null) { pairs.Add(new KeyValuePair<string,string>(d.Key,h.Key)); headers.Remove(h); }
                    else if (strict) throw new Problem("saveHeader",Shown(Path.GetFileName(d.Key)));
                }
            }
            if (top.Value >= DepthLimit) continue;
            foreach (var sub in dirs) {
                string leaf = Path.GetFileName(sub);
                if (leaf.EndsWith(".new",StringComparison.OrdinalIgnoreCase) || leaf.EndsWith(".gone",StringComparison.OrdinalIgnoreCase)) continue;
                pending.Push(new KeyValuePair<string,int>(sub,top.Value + 1));
            }
        }
        var slots = new List<SaveSlot>();
        Action<Func<SaveSlot>,string,bool> take = (read,folder,place) => {
            try {
                var slot = read();
                if (place) Place(slot);
                Check(slot);
                slots.Add(slot);
            } catch (Exception e) {
                if (strict || !(e is Problem || e is IOException || e is UnauthorizedAccessException)) throw;
                var broken = new SaveSlot { Folder = folder, Name = Decode(Path.GetFileName(folder).Split('~')[0]) ?? Path.GetFileName(folder), Damaged = true };
                try { broken.Time = Directory.GetLastWriteTimeUtc(folder); broken.Size = Files.Size(folder); }
                catch (Exception f) { if (!(f is Problem || f is IOException || f is UnauthorizedAccessException)) throw; }
                Place(broken);
                slots.Add(broken);
            }
        };
        foreach (var pair in versions) { var p = pair; take(() => ReadVersion(p.Key,p.Value.Value),p.Key,true); }
        foreach (var dir in bare) { var d = dir; take(() => ReadVersion(d,d),d,false); }
        foreach (var dir in older) { var d = dir; take(() => ReadOlder(d),d,true); }
        foreach (var pair in pairs) { var p = pair; take(() => ReadPair(p.Key,p.Value),Path.GetDirectoryName(p.Key),false); }
        return slots;
    }
    internal static List<SaveSlot> List(string data) {
        var list = new List<SaveSlot>();
        if (!Directory.Exists(data)) return list;
        foreach (var title in Directory.GetDirectories(data)) {
            string saves = Path.Combine(title,"saves");
            if (!Hex(Path.GetFileName(title),8) || !Directory.Exists(saves)) continue;
            if ((File.GetAttributes(saves) & FileAttributes.ReparsePoint) != 0) continue;
            list.AddRange(Scan(saves,false,false));
        }
        return list.OrderByDescending(s => s.Time).ThenBy(s => s.Name,StringComparer.Ordinal).ToList();
    }
    internal static bool IsSnapshot(string file) {
        try {
            using (var disk = File.OpenRead(file))
            using (var zip = new ZipArchive(disk,ZipArchiveMode.Read)) return zip.GetEntry("manifest.json") != null;
        } catch (Exception e) { if (e is InvalidDataException || e is IOException || e is UnauthorizedAccessException || e is ArgumentException) return false; throw; }
    }
    static bool IsZip(string file) {
        var head = Head(file,4);
        return head.Length == 4 && head[0] == 'P' && head[1] == 'K' && (head[2] == 3 && head[3] == 4 || head[2] == 5 && head[3] == 6);
    }

    internal static SaveImport Plan(string[] picked,bool folder,string data) {
        var plan = new SaveImport();
        try {
            string root;
            if (folder) {
                root = Files.Full(picked[0]);
                if (!Directory.Exists(root)) throw new Problem("saveNone");
                string active = Files.Full(data);
                if (Files.Within(root,active) || Files.Within(active,root)) throw new Problem("saveSameFolder");
                Files.NoLinks(root);
            } else {
                plan.Stage = Files.Unique(Path.GetTempPath()) + ".saves";
                Directory.CreateDirectory(plan.Stage);
                StageFiles(picked,plan.Stage);
                root = plan.Stage;
            }
            var roots = SavesRoots(root);
            var slots = new List<SaveSlot>();
            if (roots.Count > 0) foreach (var saves in roots) slots.AddRange(Scan(saves,true,false));
            else slots = Scan(root,true,true);
            if (slots.Count == 0) throw new Problem("saveNone");
            Target(plan,slots,data);
            return plan;
        } catch (InvalidDataException) {
            plan.Discard(); throw new Problem("badArchive");
        } catch {
            plan.Discard(); throw;
        }
    }
    static List<string> SavesRoots(string root) {
        var found = new List<string>();
        var pending = new Stack<KeyValuePair<string,int>>();
        pending.Push(new KeyValuePair<string,int>(root,0));
        while (pending.Count > 0) {
            var top = pending.Pop();
            string name = Path.GetFileName(top.Key), parent = Path.GetDirectoryName(top.Key), saves = Path.Combine(top.Key,"saves");
            if (Files.Names.Equals(name,"saves") && parent != null && Hex(Path.GetFileName(parent),8)) { found.Add(top.Key); continue; }
            if (Hex(name,8) && Directory.Exists(saves)) {
                if ((File.GetAttributes(saves) & FileAttributes.ReparsePoint) != 0) throw new Problem("saveLinked");
                found.Add(saves); continue;
            }
            if (top.Value >= 4) continue;
            foreach (var sub in Directory.GetDirectories(top.Key)) {
                if ((File.GetAttributes(sub) & FileAttributes.ReparsePoint) != 0) throw new Problem("saveLinked");
                pending.Push(new KeyValuePair<string,int>(sub,top.Value + 1));
            }
        }
        return found;
    }
    static void StageFiles(string[] picked,string stage) {
        long total = 0; int index = 0;
        foreach (string path in picked) {
            var info = new FileInfo(Files.Full(path));
            if (!info.Exists) throw new Problem("saveNone");
            if ((info.Attributes & FileAttributes.ReparsePoint) != 0) throw new Problem("saveLinked");
            if (IsZip(info.FullName)) { Extract(info.FullName,Path.Combine(stage,"archive-" + (index++).ToString(CultureInfo.InvariantCulture)),ref total); continue; }
            string parent = info.DirectoryName, into = Path.Combine(stage,"files");
            long number;
            var up = Directory.GetParent(parent);
            if (VersionName(Path.GetFileName(parent),out number) && up != null && up.Parent != null) into = Path.Combine(into,up.Name);
            if (Directory.GetParent(parent) != null) into = Path.Combine(into,Path.GetFileName(parent));
            Directory.CreateDirectory(into);
            if ((total += info.Length) > ImportLimit) throw new Problem("saveTooLarge",Shown(info.Name));
            Copy(info.FullName,Path.Combine(into,info.Name),BlobLimit);
        }
    }
    static void Extract(string archive,string into,ref long total) {
        Directory.CreateDirectory(into);
        string full = Files.Full(into);
        using (var disk = File.OpenRead(archive))
        using (var zip = new ZipArchive(disk,ZipArchiveMode.Read)) {
            if (zip.Entries.Count > EntryLimit) throw new Problem("saveTooMany");
            var buffer = new byte[81920];
            foreach (var entry in zip.Entries) {
                string rel = entry.FullName.Replace('\\','/');
                bool directory = rel.EndsWith("/");
                var parts = rel.TrimEnd('/').Split('/');
                if (rel.StartsWith("/") || parts.Length > DepthLimit + 4) throw new Problem("badArchive");
                foreach (var part in parts) {
                    if (part == "." || part == "..") throw new Problem("badArchive");
                    try { Files.ValidPart(part); } catch (Problem) { throw new Problem("badArchive"); }
                }
                string dest = Path.Combine(new[]{full}.Concat(parts).ToArray());
                if (!Files.Within(Path.GetFullPath(dest),full)) throw new Problem("badArchive");
                if (directory) { Directory.CreateDirectory(dest); continue; }
                Directory.CreateDirectory(Path.GetDirectoryName(dest));
                using (var input = entry.Open())
                using (var output = new FileStream(dest,FileMode.CreateNew,FileAccess.Write)) {
                    int n;
                    while ((n = input.Read(buffer,0,buffer.Length)) > 0) {
                        if ((total += n) > ImportLimit) throw new Problem("saveTooLarge",Shown(parts.Last()));
                        output.Write(buffer,0,n);
                    }
                }
            }
        }
    }
    static void Copy(string from,string to,long limit) {
        var buffer = new byte[81920]; long written = 0;
        using (var input = new FileStream(from,FileMode.Open,FileAccess.Read,FileShare.Read))
        using (var output = new FileStream(to,FileMode.CreateNew,FileAccess.Write)) {
            int n;
            while ((n = input.Read(buffer,0,buffer.Length)) > 0) {
                if ((written += n) > limit) throw new Problem("saveTooLarge",Shown(Path.GetFileName(from)));
                output.Write(buffer,0,n);
            }
            output.Flush(true);
        }
    }
    static bool SameFile(string a,string b) {
        var fa = new FileInfo(a); var fb = new FileInfo(b);
        if (!fa.Exists || !fb.Exists || fa.Length != fb.Length) return false;
        using (var x = File.OpenRead(a)) using (var y = File.OpenRead(b)) return Files.Hash(x) == Files.Hash(y);
    }
    static bool SameSlot(SaveSlot slot,string folder) {
        try {
            var there = Scan(folder,false,false).FirstOrDefault();
            if (there == null || there.Damaged || there.Name != slot.Name || there.Blobs.Count != slot.Blobs.Count) return false;
            for (int i = 0; i < slot.Blobs.Count; i++)
                if (there.Blobs[i].Key != slot.Blobs[i].Key || !SameFile(there.Blobs[i].Value,slot.Blobs[i].Value)) return false;
            return true;
        } catch (Exception e) { if (e is Problem || e is IOException || e is UnauthorizedAccessException) return false; throw; }
    }
    internal static List<string> Providers(string data) {
        var found = new List<KeyValuePair<DateTime,string>>();
        if (!Directory.Exists(data)) return new List<string>();
        foreach (var title in Directory.GetDirectories(data).Where(t => Hex(Path.GetFileName(t),8))) {
            string user = Path.Combine(title,"saves",User);
            if (!Directory.Exists(user)) continue;
            foreach (var config in Directory.GetDirectories(user).Where(c => Decode(Path.GetFileName(c)) != null)) {
                var newest = Directory.GetDirectories(config).Select(Directory.GetLastWriteTimeUtc).DefaultIfEmpty(DateTime.MinValue).Max();
                found.Add(new KeyValuePair<DateTime,string>(newest,config));
            }
        }
        return found.OrderByDescending(f => f.Key).Select(f => f.Value).ToList();
    }
    static void Target(SaveImport plan,List<SaveSlot> slots,string data) {
        string provider = null;
        var targets = new Dictionary<string,SaveSlot>(Files.Names);
        foreach (var slot in slots.OrderByDescending(s => s.Time)) {
            string root;
            if (slot.Title != null) root = Path.Combine(data,slot.Title,"saves",User,slot.Config);
            else {
                if (provider == null) provider = Providers(data).FirstOrDefault();
                if (provider == null) throw new Problem("saveNoTarget");
                root = provider;
            }
            string target = Path.Combine(root,Folder(slot.Name));
            if (targets.ContainsKey(target)) continue;
            targets[target] = slot;
            string older = Path.Combine(root,FileName(slot.Name));
            if (Directory.Exists(target) && SameSlot(slot,target) && !Directory.Exists(older)) { plan.Same++; continue; }
            if (Directory.Exists(target) || Directory.Exists(older)) plan.Replaced.Add(slot.Label);
            plan.Slots.Add(new KeyValuePair<SaveSlot,string>(slot,target));
        }
        long total = 0;
        var titles = slots.Where(s => s.TitleFolder != null).GroupBy(s => s.TitleFolder,Files.Names).Select(g => g.First());
        foreach (var title in titles) {
            string storage = Path.Combine(title.TitleFolder,"storage");
            if (!Directory.Exists(storage)) continue;
            foreach (var file in Files.Tree(storage).Where(File.Exists)) {
                string rel = file.Substring(storage.Length + 1);
                foreach (var part in rel.Split('\\')) Files.ValidPart(part);
                if ((total += new FileInfo(file).Length) > ImportLimit) throw new Problem("saveTooLarge",Shown(Path.GetFileName(file)));
                string dest = Path.Combine(data,title.Title,"storage",rel);
                if (File.Exists(dest)) {
                    if (SameFile(file,dest)) { plan.Same++; continue; }
                    plan.Replaced.Add(Path.GetFileName(file));
                }
                plan.Storage.Add(new KeyValuePair<string,string>(file,dest));
            }
        }
    }
    internal static void Apply(SaveImport plan,string data,string history,string build,Preferences prefs,Func<bool> held) {
        if (held()) throw new Problem("savesHeld");
        Files.SafeRoot(data);
        string active = Files.Full(data);
        foreach (var target in plan.Slots.Select(s => s.Value).Concat(plan.Storage.Select(s => s.Value)))
            if (!Files.Within(Files.Full(target),active) || Files.Names.Equals(Files.Full(target),active)) throw new Problem("unsafePath");
        if (Directory.Exists(data) && Directory.EnumerateFileSystemEntries(data).Any()) Archives.Write(data,history,build,"beforeImport",null);
        Directory.CreateDirectory(data);
        string stage = Files.Unique(Path.GetDirectoryName(active)) + ".import", aside = Path.Combine(stage,"aside");
        var moves = new List<KeyValuePair<string,string>>();
        bool restored = true;
        Directory.CreateDirectory(aside);
        try {
            for (int i = 0; i < plan.Slots.Count; i++) {
                var slot = plan.Slots[i].Key;
                string container = Path.Combine(stage,i.ToString(CultureInfo.InvariantCulture)), version = Path.Combine(container,"v1");
                Directory.CreateDirectory(version);
                for (int b = 0; b < slot.Blobs.Count; b++) Copy(slot.Blobs[b].Value,Path.Combine(version,b.ToString(CultureInfo.InvariantCulture)),BlobLimit);
                File.WriteAllBytes(Path.Combine(version,ManifestFile),Manifest(slot.Name,slot.Display,slot.Blobs.Select(x => x.Key)));
                var copy = ReadVersion(container,version);
                Check(copy);
            }
            try {
                for (int i = 0; i < plan.Slots.Count; i++) {
                    var slot = plan.Slots[i].Key; string target = plan.Slots[i].Value, root = Path.GetDirectoryName(target);
                    if (FolderPath.Enabled) Files.NoLinks(root,true);
                    Directory.CreateDirectory(root); Files.NoLinks(root,true);
                    foreach (var old in new[]{target,Path.Combine(root,FileName(slot.Name))}) {
                        if (!Directory.Exists(old)) continue;
                        string away = Path.Combine(aside,moves.Count.ToString(CultureInfo.InvariantCulture));
                        Directory.Move(old,away); moves.Add(new KeyValuePair<string,string>(old,away));
                    }
                    Directory.Move(Path.Combine(stage,i.ToString(CultureInfo.InvariantCulture)),target);
                    moves.Add(new KeyValuePair<string,string>(Path.Combine(stage,i.ToString(CultureInfo.InvariantCulture)),target));
                }
            } catch {
                for (int k = moves.Count - 1; k >= 0; k--) {
                    try { Directory.Move(moves[k].Value,moves[k].Key); }
                    catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; restored = false; }
                }
                throw;
            }
            foreach (var file in plan.Storage) {
                string folder = Path.GetDirectoryName(file.Value);
                if (FolderPath.Enabled) Files.NoLinks(folder,true);
                Directory.CreateDirectory(folder); Files.NoLinks(folder,true);
                string temp = Files.Unique(folder);
                try { Copy(file.Key,temp,ImportLimit); Files.Publish(temp,file.Value); }
                finally { if (File.Exists(temp)) File.Delete(temp); }
            }
        } finally {
            if (restored) try { Files.RemoveTree(stage); } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; }
        }
        Archives.Prune(history,prefs);
    }

    internal static void Delete(IList<SaveSlot> slots,string data,string history,string build,Preferences prefs,Func<bool> held) {
        if (held()) throw new Problem("savesHeld");
        string active = Files.Full(data);
        foreach (var slot in slots) {
            string folder = Files.Full(slot.Folder);
            if (!Files.Within(folder,active) || Files.Names.Equals(folder,active) || Files.Names.Equals(Path.GetFileName(folder),"saves")) throw new Problem("unsafePath");
            Files.NoLinks(folder,true);
        }
        Archives.Write(data,history,build,"beforeDelete",null);
        foreach (var slot in slots) Files.RemoveTree(slot.Folder);
        Archives.Prune(history,prefs);
    }
}
}
