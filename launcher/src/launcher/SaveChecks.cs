// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Text;

namespace Kelvaroq {
internal static class SaveChecks {
    const string TitleId = "4F1A22C0", Config = "00000000-0000-0000-0000-00004f1a22c0";
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("saves: " + what); }
    static string Refused(Action action) {
        try { action(); } catch (Problem p) { return p.Message; }
        return null;
    }
    static byte[] Data(string name,int length,byte fill) {
        var data = new byte[length];
        for (int i = 0x180; i < length; i++) data[i] = (byte)(fill + i);
        Encoding.ASCII.GetBytes("ASAV").CopyTo(data,0);
        BitConverter.GetBytes(2).CopyTo(data,4);
        Encoding.ASCII.GetBytes(name).CopyTo(data,0x128);
        return data;
    }
    static byte[] Header(int dataLength,string caption) {
        var header = new byte[296];
        BitConverter.GetBytes(6).CopyTo(header,0);
        BitConverter.GetBytes(dataLength).CopyTo(header,4);
        Encoding.Unicode.GetBytes(caption).CopyTo(header,0x24);
        return header;
    }
    internal static string Save(string provider,string name,string caption,int version,int length,byte fill) {
        string container = Path.Combine(provider,SaveFiles.Folder(name)), dir = Path.Combine(container,"v" + version);
        Directory.CreateDirectory(dir);
        File.WriteAllBytes(Path.Combine(dir,"0"),Data(name,length,fill));
        File.WriteAllBytes(Path.Combine(dir,"1"),Header(length,caption));
        File.WriteAllBytes(Path.Combine(dir,"manifest"),SaveFiles.Manifest(name,name,new[]{SaveFiles.DataBlob,SaveFiles.HeaderBlob}));
        return container;
    }
    static string Older(string provider,string name,string caption,int length,byte fill) {
        string dir = Path.Combine(provider,SaveFiles.FileName(name));
        Directory.CreateDirectory(dir);
        File.WriteAllBytes(Path.Combine(dir,SaveFiles.FileName(SaveFiles.DataBlob)),Data(name,length,fill));
        File.WriteAllBytes(Path.Combine(dir,SaveFiles.FileName(SaveFiles.HeaderBlob)),Header(length,caption));
        File.WriteAllText(Path.Combine(dir,".display"),name);
        return dir;
    }
    static string Provider(string data) { return Path.Combine(data,TitleId,"saves",SaveFiles.User,Config); }
    static byte[] Blob(string container,int index) {
        var version = Directory.GetDirectories(container,"v*").Single();
        return File.ReadAllBytes(Path.Combine(version,index.ToString()));
    }
    static SaveSlot Listed(Preferences p,string name) { return SaveFiles.List(p.ActiveData).SingleOrDefault(s => s.Name == name); }
    static Dictionary<string,byte[]> SnapshotFiles(string root,Snapshot snap) {
        string stage = Path.Combine(root,"inspect-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(stage);
        Archives.Inspect(snap.Path,stage);
        return Directory.GetFiles(stage,"*",SearchOption.AllDirectories).ToDictionary(f => f.Substring(stage.Length + 1),File.ReadAllBytes,StringComparer.OrdinalIgnoreCase);
    }
    static readonly Func<bool> Free = () => false, Held = () => true;

    internal static void Run(string suite,string root,string home,Preferences p) {
        string history = Path.Combine(home,"snapshots");
        Need(Files.Names.Equals(Files.Full(p.ActiveData),Files.Full(p.data)) && Files.Within(Files.Full(p.data),Files.Full(root)),"the test's own data folder");
        p.recent = 50;
        Need(SaveFiles.Folder("SARC0000") == "SARC0000~f3a9b4e1a0576c96" && SaveFiles.Folder("Player") == "Player~333dc56ddffd8ea0","folder names as the engine's");
        Need(SaveFiles.FileName("Save Game Data") == "Save%20Game%20Data" && SaveFiles.Decode("Save%20Game%20Data") == "Save Game Data" &&
            SaveFiles.Decode("a.b") == null && SaveFiles.Decode("%2") == null,"older names");
        Need(SaveFiles.ValidName("SARC0000") && SaveFiles.ValidName("dir/a.b-c") && !SaveFiles.ValidName("../x") && !SaveFiles.ValidName("a..b") &&
            !SaveFiles.ValidName("a.") && !SaveFiles.ValidName(""),"name rules");
        string active = Provider(p.ActiveData);
        switch (suite) {
            case "saveImportFiles": ImportFiles(root,p,history,active); break;
            case "saveImportFolder": ImportFolder(root,p,history,active); break;
            case "saveDelete": Delete(root,p,history,active); break;
            case "saveRefuse": Refuse(root,p,history,active); break;
            default: throw new ArgumentException(suite);
        }
    }
    static void ImportFiles(string root,Preferences p,string history,string active) {
        Save(active,"SARC0000","Harbor",3,4096,1);
        Need(Listed(p,"SARC0000") != null && Listed(p,"SARC0000").Caption == "Harbor" && Listed(p,"SARC0000").Size == 4096 + 296,"the list reads a save");
        var empty = new Preferences { data = Path.Combine(root,"empty-data"), cache = p.cache };
        string outside = Path.Combine(root,"export");
        string version = Path.Combine(Save(outside,"SARC0001","Night ferry",5,2048,2),"v5");
        var picked = new[]{"0","1","manifest"}.Select(f => Path.Combine(version,f)).ToArray();
        Need(Refused(() => SaveFiles.Plan(picked,false,empty.ActiveData)) == "saveNoTarget","no saves folder yet: said");
        var plan = SaveFiles.Plan(picked,false,p.ActiveData);
        Need(plan.Slots.Count == 1 && plan.Replaced.Count == 0 && plan.Slots[0].Key.Name == "SARC0001","a version's files planned");
        SaveFiles.Apply(plan,p.ActiveData,history,"abc",p,Free); plan.Discard();
        var one = Listed(p,"SARC0001");
        Need(one != null && one.Caption == "Night ferry" && Blob(one.Folder,0).SequenceEqual(Data("SARC0001",2048,2)),"a version's files imported");
        Need(Path.GetFileName(one.Folder) == SaveFiles.Folder("SARC0001") && Path.GetFileName(one.Version) == "v1","in the engine's layout");
        Need(Archives.History(history).Count(s => s.Info.reason == "beforeImport") == 1,"a snapshot before the import");
        string loose = Path.Combine(root,"loose"); Directory.CreateDirectory(loose);
        File.WriteAllBytes(Path.Combine(loose,"slot.dat"),Data("SARC0002",3000,3));
        File.WriteAllBytes(Path.Combine(loose,"slot.hdr"),Header(3000,"Coastal road"));
        plan = SaveFiles.Plan(new[]{Path.Combine(loose,"slot.dat"),Path.Combine(loose,"slot.hdr")},false,p.ActiveData);
        SaveFiles.Apply(plan,p.ActiveData,history,"abc",p,Free); plan.Discard();
        var two = Listed(p,"SARC0002");
        Need(two != null && two.Caption == "Coastal road" && two.Display == "SARC0002" &&
            two.Blobs.Select(b => b.Key).SequenceEqual(new[]{SaveFiles.DataBlob,SaveFiles.HeaderBlob}),"a manifest made again");
        var manifest = SaveFiles.ParseManifest(File.ReadAllBytes(Path.Combine(two.Version,"manifest")));
        Need(manifest.SequenceEqual(new[]{"SARC0002","SARC0002",SaveFiles.DataBlob,SaveFiles.HeaderBlob}),"the manifest written as the engine's");
        string zip = Path.Combine(root,"older.zip"), olderDir = Path.Combine(root,"older-src");
        string older = Older(olderDir,"SARC0000","Harbor (older)",5000,9);
        using (var disk = File.Create(zip))
        using (var archive = new ZipArchive(disk,ZipArchiveMode.Create))
            foreach (var file in Directory.GetFiles(older))
                using (var entry = archive.CreateEntry("SARC0000/" + Path.GetFileName(file)).Open()) { var bytes = File.ReadAllBytes(file); entry.Write(bytes,0,bytes.Length); }
        Need(!SaveFiles.IsSnapshot(zip),"an archive of saves is no snapshot");
        plan = SaveFiles.Plan(new[]{zip},false,p.ActiveData);
        Need(plan.Slots.Count == 1 && plan.Replaced.SequenceEqual(new[]{"Harbor (older)"}),"the replaced save said first");
        string stage = plan.Stage;
        Need(Directory.Exists(stage),"the archive extracted apart");
        int before = Archives.History(history).Count;
        SaveFiles.Apply(plan,p.ActiveData,history,"abc",p,Free); plan.Discard();
        Need(!Directory.Exists(stage),"the extracted copy deleted");
        var replaced = Listed(p,"SARC0000");
        Need(replaced.Caption == "Harbor (older)" && Blob(replaced.Folder,0).SequenceEqual(Data("SARC0000",5000,9)),"replaced");
        var snap = Archives.History(history).First();
        Need(Archives.History(history).Count == before + 1 && snap.Info.reason == "beforeImport","a snapshot first");
        var kept = SnapshotFiles(root,snap);
        Need(kept.Any(f => f.Key.Contains(SaveFiles.Folder("SARC0000")) && f.Key.EndsWith("\\0") && f.Value.SequenceEqual(Data("SARC0000",4096,1))),"the replaced save in the snapshot");
        plan = SaveFiles.Plan(new[]{Path.Combine(loose,"slot.dat"),Path.Combine(loose,"slot.hdr")},false,p.ActiveData);
        Need(plan.Count == 0 && plan.Same == 1,"the same save twice: nothing to do");
        plan.Discard();
        Need(SaveFiles.IsSnapshot(snap.Path),"a snapshot archive recognised");
        Console.WriteLine("saveImportFiles: a version's files, a data blob and its header (manifest made again), an archive of an older save replacing one (said first, snapshot), the same again: nothing");
    }
    static void ImportFolder(string root,Preferences p,string history,string active) {
        Save(active,"SARC0000","Mine",4,4096,1);
        string mine = Path.Combine(p.ActiveData,TitleId,"storage","settings","settings.xml");
        Directory.CreateDirectory(Path.GetDirectoryName(mine)); File.WriteAllText(mine,"<mine/>");
        string other = Path.Combine(root,"other","data"), title = Path.Combine(other,TitleId), provider = Provider(other);
        Save(provider,"SARC0000","Theirs",7,6000,4);
        Older(provider,"SARC0005","Old ferry",1500,5);
        Save(Path.Combine(title,"saves.backup-20261206",SaveFiles.User,Config),"SARC0009","Backup",1,1000,6);
        Directory.CreateDirectory(Path.Combine(title,"storage","settings"));
        File.WriteAllText(Path.Combine(title,"storage","settings","settings.xml"),"<theirs/>");
        File.WriteAllText(Path.Combine(title,"settings.ini"),"[theirs]");
        Directory.CreateDirectory(Path.Combine(title,"temp")); File.WriteAllText(Path.Combine(title,"temp","cache.dat"),"temp");
        foreach (var pick in new[]{other,title,Path.Combine(title,"saves"),Path.GetDirectoryName(other)}) {
            var look = SaveFiles.Plan(new[]{pick},true,p.ActiveData);
            Need(look.Slots.Count == 2 && look.Slots.All(s => s.Key.Title == TitleId && s.Key.Config == Config),"found from " + pick);
            look.Discard();
        }
        var plan = SaveFiles.Plan(new[]{other},true,p.ActiveData);
        Need(plan.Storage.Count == 1 && plan.Replaced.Count == 2 && plan.Replaced.Contains("Theirs") && plan.Replaced.Contains("settings.xml"),"what it replaces said");
        Need(plan.Stage == null,"a folder read where it is");
        Need(Refused(() => SaveFiles.Apply(plan,p.ActiveData,history,"abc",p,Held)) == "savesHeld" && File.ReadAllText(mine) == "<mine/>","held: nothing written");
        SaveFiles.Apply(plan,p.ActiveData,history,"abc",p,Free);
        var list = SaveFiles.List(p.ActiveData);
        Need(list.Count == 2 && list.Single(s => s.Name == "SARC0000").Caption == "Theirs" && list.Single(s => s.Name == "SARC0005").Caption == "Old ferry","the saves imported");
        Need(list.All(s => s.Version != null && Path.GetFileName(s.Folder) == SaveFiles.Folder(s.Name)),"the older save in the engine's layout");
        Need(File.ReadAllText(mine) == "<theirs/>" && !File.Exists(Path.Combine(p.ActiveData,TitleId,"settings.ini")) &&
            !Directory.Exists(Path.Combine(p.ActiveData,TitleId,"temp")) && !list.Any(s => s.Name == "SARC0009"),"storage taken; settings, temporary files, copies left");
        var snap = Archives.History(history).First();
        Need(snap.Info.reason == "beforeImport" && SnapshotFiles(root,snap).Any(f => f.Key.EndsWith("settings.xml") && Encoding.UTF8.GetString(f.Value) == "<mine/>"),"a snapshot first");
        Need(!Directory.GetDirectories(Path.GetDirectoryName(Files.Full(p.ActiveData))).Any(d => d.EndsWith(".import")),"no stage left");
        Need(Refused(() => SaveFiles.Plan(new[]{p.ActiveData},true,p.ActiveData)) == "saveSameFolder" &&
            Refused(() => SaveFiles.Plan(new[]{Path.Combine(p.ActiveData,TitleId)},true,p.ActiveData)) == "saveSameFolder","the active folder refused");
        Console.WriteLine("saveImportFolder: a data folder (versioned and older saves, storage; no settings, copies or temporary files) from 4 levels, what it replaces said, held refused, snapshot first, the active folder refused");
    }
    static void Delete(string root,Preferences p,string history,string active) {
        Save(active,"SARC0000","Harbor",2,4096,1);
        Save(active,"SARC0001","Night ferry",2,2048,2);
        var gone = Listed(p,"SARC0001");
        Need(Refused(() => SaveFiles.Delete(new[]{gone},p.ActiveData,history,"abc",p,Held)) == "savesHeld" && Directory.Exists(gone.Folder) &&
            Archives.History(history).Count == 0,"held: nothing deleted, no snapshot");
        var stranger = new SaveSlot { Folder = Path.Combine(root,"elsewhere",SaveFiles.Folder("X")), Name = "X" };
        Directory.CreateDirectory(stranger.Folder);
        Need(Refused(() => SaveFiles.Delete(new[]{stranger},p.ActiveData,history,"abc",p,Free)) == "unsafePath" && Directory.Exists(stranger.Folder),"outside the data folder: refused");
        SaveFiles.Delete(new[]{gone},p.ActiveData,history,"abc",p,Free);
        Need(!Directory.Exists(gone.Folder) && Listed(p,"SARC0001") == null && Listed(p,"SARC0000") != null,"deleted, the other kept");
        var snap = Archives.History(history).Single();
        Need(snap.Info.reason == "beforeDelete","a snapshot before");
        Need(SnapshotFiles(root,snap).Any(f => f.Key.Contains(SaveFiles.Folder("SARC0001")) && f.Value.SequenceEqual(Data("SARC0001",2048,2))),"the deleted save in it");
        Archives.Restore(snap.Path,p,history,"abc");
        Need(Listed(p,"SARC0001") != null && Listed(p,"SARC0001").Caption == "Night ferry","back from the snapshot");
        string broken = Path.Combine(active,SaveFiles.Folder("SARC0007"),"v1"); Directory.CreateDirectory(broken);
        File.WriteAllBytes(Path.Combine(broken,"manifest"),new byte[]{1,2});
        var damaged = SaveFiles.List(p.ActiveData).Single(s => s.Damaged);
        Need(damaged.Name == "SARC0007","a damaged save listed by its name");
        SaveFiles.Delete(new[]{damaged},p.ActiveData,history,"abc",p,Free);
        Need(!SaveFiles.List(p.ActiveData).Any(s => s.Damaged),"and deleted");
        Console.WriteLine("saveDelete: held and outside refused, a snapshot first holding the deleted save, restored from it; a damaged save listed and deleted");
    }
    static void Refuse(string root,Preferences p,string history,string active) {
        Save(active,"SARC0000","Harbor",2,4096,1);
        var before = SaveFiles.List(p.ActiveData).Single();
        string bad = Path.Combine(root,"bad"); Directory.CreateDirectory(bad);
        File.WriteAllText(Path.Combine(bad,"notes.txt"),"no save here");
        Need(Refused(() => SaveFiles.Plan(new[]{Path.Combine(bad,"notes.txt")},false,p.ActiveData)) == "saveNone","not a save");
        Func<string,Action<string>,string> broken = (name,spoil) => {
            string src = Path.Combine(root,"src-" + name);
            string container = Save(src,name,"x",1,2048,7);
            spoil(Path.Combine(container,"v1"));
            return Refused(() => SaveFiles.Plan(new[]{src},true,p.ActiveData));
        };
        Need(broken("SARC0011",v => { var d = File.ReadAllBytes(Path.Combine(v,"0")); d[0] = (byte)'X'; File.WriteAllBytes(Path.Combine(v,"0"),d); }) == "saveSignature","a wrong signature");
        Need(broken("SARC0012",v => File.WriteAllBytes(Path.Combine(v,"1"),Header(1000,"x"))) == "saveHeader","a header that disagrees");
        Need(broken("SARC0013",v => File.WriteAllBytes(Path.Combine(v,"manifest"),new byte[]{9,0,0,0,65})) == "saveManifest","an unreadable manifest");
        Need(broken("SARC0014",v => File.Delete(Path.Combine(v,"1"))) == "saveMissing","a missing blob");
        Need(broken("SARC0015",v => File.WriteAllBytes(Path.Combine(v,"manifest"),SaveFiles.Manifest("../escape","x",new[]{SaveFiles.DataBlob,SaveFiles.HeaderBlob}))) == "saveName","a bad name");
        File.WriteAllBytes(Path.Combine(bad,"lone.dat"),Data("SARC0016",2048,8));
        Need(Refused(() => SaveFiles.Plan(new[]{Path.Combine(bad,"lone.dat")},false,p.ActiveData)) == "saveHeader","a data blob alone");
        string zip = Path.Combine(root,"escape.zip");
        using (var disk = File.Create(zip))
        using (var archive = new ZipArchive(disk,ZipArchiveMode.Create))
        using (var w = new StreamWriter(archive.CreateEntry("../escaped.txt").Open())) w.Write("out");
        Need(Refused(() => SaveFiles.Plan(new[]{zip},false,p.ActiveData)) == "badArchive" && !File.Exists(Path.Combine(root,"escaped.txt")),"an archive escaping its folder");
        File.WriteAllText(Path.Combine(root,"corrupt.zip"),"PK\u0003\u0004 not an archive");
        Need(Refused(() => SaveFiles.Plan(new[]{Path.Combine(root,"corrupt.zip")},false,p.ActiveData)) == "badArchive","a broken archive");
        var after = SaveFiles.List(p.ActiveData).Single();
        Need(after.Time == before.Time && Blob(after.Folder,0).SequenceEqual(Data("SARC0000",4096,1)) && Archives.History(history).Count == 0,"nothing written");
        foreach (var code in Locale.Codes) {
            var locale = new Locale(code);
            foreach (var key in new[]{"saveNone","saveSignature","saveHeader","saveManifest","saveMissing","saveName","saveTooLarge","saveTooMany","saveLinked",
                    "saveNoTarget","saveSameFolder","savesHeld","badArchive"}) {
                string line = locale.Error(new Problem(key,"SARC0011"));
                Need(line.Length > 0 && line.IndexOf('\n') < 0 && line.Length <= 120,code + " " + key + ": one line");
            }
            foreach (var key in new[]{"saveFiles","saveFilesEmpty","saveRefresh","saveDelete","saveImportFolder","saveFilesFilter","saveDamaged","saveDeleteBody",
                    "saveReplaceBody","saveReplace","saveImportedData","saveImportedSame","saveRefused","beforeDelete","beforeImport"})
                Need(!String.IsNullOrEmpty(locale.T(key)),code + " " + key);
            foreach (var key in new[]{"saveDeleteOne","saveDeleteMany","saveDeletedOne","saveDeletedMany","saveReplaceOne","saveReplaceMany","saveImportedOne","saveImportedMany"})
                Need(locale.T(key,"7").Contains("7"),code + " " + key + " says its count or name");
        }
        Console.WriteLine("saveRefuse: not a save, wrong signature, header, manifest, missing blob, bad name, a lone data blob, an escaping or broken archive: each refused in one line in 7 languages, nothing written");
    }
}
}
