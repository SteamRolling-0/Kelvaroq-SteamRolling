// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void ShaderHeapChecks(string root,string home) {
        const string S = "shaderHeap";
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException(S + ": " + what); };
        const ulong One = NvProfileTable.HeapOne, Two = NvProfileTable.HeapTwo;
        string saved = Environment.GetEnvironmentVariable(NvHeap.Switch);
        string switches = EngineSwitches.PathIn(Engine.Folder);
        string earlier = File.Exists(switches) ? File.ReadAllText(switches) : null;
        ulong heapBefore = NvProfile.Heap;
        Environment.SetEnvironmentVariable(NvHeap.Switch,null);
        try {
            if (File.Exists(switches)) File.Delete(switches);
            Func<ulong,string> hex = v => "0x" + v.ToString("X8");
            Action<string,long?,ulong> memory = (name,vram,want) => {
                ulong got = NvProfileTable.HeapBytes(vram);
                need(got == want,name + " keeps " + (want == One ? "1" : "2") + " GiB (" + hex(got) + ")");
            };
            memory("an unknown memory",null,One);
            memory("a memory of 0",0L,One);
            memory("8 GiB",8L << 30,One);
            memory("12 GiB",12L << 30,One);
            memory("15.4 GiB",(long)(15.4 * (1L << 30)),One);
            memory("15.9 GiB (a card sold as 16 GB)",(long)(15.9 * (1L << 30)),Two);
            memory("16 GiB",16L << 30,Two);
            memory("24 GiB",24L << 30,Two);
            need(One == 0x40000000 && Two == 0x80000000 && One % 65536 == 0 && Two % 65536 == 0 && NvProfileTable.HeapValid(One) && NvProfileTable.HeapValid(Two)
                && !NvProfileTable.HeapValid(0x20000000) && !NvProfileTable.HeapValid(0x100000000),"the two values, multiples of 64 KiB");
            long big = 24L << 30, small = 8L << 30;
            need(NvHeap.Value("auto",big) == Two && NvHeap.Value("auto",small) == One && NvHeap.Value("auto",null) == One,"Automatic follows the memory");
            need(NvHeap.Value("1",big) == One && NvHeap.Value("1",small) == One && NvHeap.Value("1",null) == One,"1 GiB is 1 GiB");
            need(NvHeap.Value("2",big) == Two && NvHeap.Value("2",small) == Two && NvHeap.Value("2",null) == Two,"2 GiB is 2 GiB");
            need(NvHeap.Value(null,big) == Two && NvHeap.Value("3",small) == One && NvHeap.Valid("9") == "auto" && NvHeap.Valid("2") == "2","an unknown choice is Automatic");
            Environment.SetEnvironmentVariable(NvHeap.Switch,"0");
            need(!NvHeap.Enabled && NvHeap.Value("auto",big) == One && NvHeap.Value("2",big) == One,"the environment's 0 gives 1 GiB");
            Environment.SetEnvironmentVariable(NvHeap.Switch,null);
            Directory.CreateDirectory(Engine.Folder);
            File.WriteAllText(switches,NvHeap.Switch + "=0\n");
            need(!NvHeap.Enabled && NvHeap.Value("auto",big) == One && NvHeap.Value("2",big) == One,"the package's file gives 1 GiB");
            Environment.SetEnvironmentVariable(NvHeap.Switch,"1");
            need(NvHeap.Enabled && NvHeap.Value("2",big) == Two,"the environment first");
            Environment.SetEnvironmentVariable(NvHeap.Switch,null);
            File.Delete(switches);
            need(NvHeap.Enabled,"on by default");
            var games = new List<GameEntry> { new GameEntry { path = @"D:\A\Game.exe" } };
            NvProfile.Heap = One;
            string fingerprintOne = Shell.NvFingerprint(games);
            need(Shell.NvArguments("apply",games) == "apply --exe \"Game.exe\" --elevate","1 GiB: the tool's line as before");
            NvProfile.Heap = Two;
            need(NvProfile.Recommended.Any(s => s.Key == "shader-heap" && s.Value == Two) && NvProfileTable.Find("shader-heap").Value == One,"the profile's value, the table's row left");
            need(Shell.NvFingerprint(games) != fingerprintOne && Shell.NvFingerprint(games).Contains("0x001ABC0F = 0x80000000"),"the fingerprint follows");
            need(Shell.NvArguments("apply",games) == "apply --exe \"Game.exe\" --heap 0x80000000 --elevate" && Shell.NvArguments("show",games) == "show","2 GiB: --heap, for apply only");
            var drs = new FakeDrs();
            var written = NvProfile.Apply(drs,new[]{"Game.exe"},NvProfile.Recommended,false);
            need(written.Changed && written.Settings[0x001ABC0F] == Two && written.Settings[0x00AC8497] == 0x2800 && written.Settings.Count == 2,"2 GiB written to the heap, the cache as before");
            need(written.Text().Contains("setting: 0x001ABC0F = 0x80000000 (shader-heap)"),"the report says 2 GiB");
            need(!NvProfile.Apply(drs,new[]{"Game.exe"},NvProfile.Recommended,false).Changed && drs.Saves == 1,"applied again: nothing saved");
            var read = NvRead.Parse(NvProfile.Show(drs,new[]{"Game.exe"}).Text());
            need(read != null && read.Verdict(NvProfile.Recommended) == "ok","the profile read back holds 2 GiB");
            NvProfile.Heap = One;
            need(read.Verdict(NvProfile.Recommended) != "ok","the choice back to 1 GiB: the check before a game applies again");
            var back = NvProfile.Apply(drs,new[]{"Game.exe"},NvProfile.Recommended,false);
            need(back.Changed && back.Settings[0x001ABC0F] == One && drs.Saves == 2,"1 GiB written back, saved once");
            var shell = new Shell(home,new Preferences { onboarded = true, language = "en" },true);
            shell.hardware = Hardware.Sample();
            Func<Shell,StackPanel> card = sh => { var panel = new StackPanel(); sh.NvCard(panel); return panel; };
            Func<Shell,string,RadioButton> choice = (sh,label) => Logical(card(sh)).OfType<RadioButton>().First(b => (b.Content as string) == label);
            need(shell.prefs.nvHeap == "auto" && Logical(card(shell)).OfType<RadioButton>().Count() == 3,"three choices, Automatic first");
            need(choice(shell,shell.T("automatic")).IsChecked == true,"Automatic by default");
            shell.NvHeapSettle();
            need(NvProfile.Heap == Two,"Automatic on a 16 GiB card gives 2 GiB");
            choice(shell,shell.T("nvHeapGiB","1")).IsChecked = true;
            need(shell.prefs.nvHeap == "1" && NvProfile.Heap == One,"1 GiB taken");
            choice(shell,shell.T("nvHeapGiB","2")).IsChecked = true;
            need(shell.prefs.nvHeap == "2" && NvProfile.Heap == Two,"2 GiB taken");
            shell.hardware.gpus[0].vram = small;
            choice(shell,shell.T("automatic")).IsChecked = true;
            need(shell.prefs.nvHeap == "auto" && NvProfile.Heap == One,"Automatic on an 8 GiB card gives 1 GiB");
            shell.hardware.gpus[0].vram = big;
            shell.NvHeapSettle();
            need(NvProfile.Heap == Two,"Automatic on a 24 GiB card gives 2 GiB");
            Environment.SetEnvironmentVariable(NvHeap.Switch,"0");
            shell.NvHeapSettle();
            need(NvProfile.Heap == One,"the switch off: 1 GiB whatever the choice");
            Environment.SetEnvironmentVariable(NvHeap.Switch,null);
            shell.hardware.gpus[0].vendor = 0x1002;
            shell.NvHeapSettle();
            need(NvProfile.Heap == One,"a card of another make: 1 GiB");
            shell.hardware.gpus[0].vendor = 0x10de;
            foreach (string code in Locale.Codes) {
                var p = new Preferences { onboarded = true, language = code };
                var sh = new Shell(Path.Combine(root,"shader-heap-" + code),p,true);
                sh.hardware = Hardware.Sample();
                string label = sh.T("nvHeap"), hint = sh.T("nvHeapHint"), one = sh.T("nvHeapGiB","1"), two = sh.T("nvHeapGiB","2"), line = sh.T("nvset_shader_heap","2");
                need(label != "nvHeap" && hint != "nvHeapHint" && one != "nvHeapGiB" && label.Length > 0 && hint.Length > 0,code + ": the words");
                need(one.Contains("1") && two.Contains("2") && one != two && !line.Contains("{0}") && line.Contains("2"),code + ": the sizes (" + one + ", " + two + ", " + line + ")");
                var texts = Logical(card(sh)).OfType<TextBlock>().Select(t => t.Text).ToList();
                need(texts.Count(t => t == label) == 1 && texts.Count(t => t == hint) == 1,code + ": the row and its one line of help");
                need(Logical(card(sh)).OfType<RadioButton>().Select(b => b.Content as string).SequenceEqual(new[]{ sh.T("automatic"),one,two }),code + ": the three choices");
            }
        } finally {
            NvProfile.Heap = heapBefore;
            Environment.SetEnvironmentVariable(NvHeap.Switch,saved);
            if (earlier == null) { try { File.Delete(switches); } catch (IOException) {} } else File.WriteAllText(switches,earlier);
        }
        Console.WriteLine("shaderHeap: the NVIDIA profile's shader heap, 2 GiB from 16 GiB of card memory and 1 GiB below, chosen Automatic, 1 or 2 GiB, written through the usual application, off with KELVAROQ_NV_SHADER_HEAP=0, nine languages");
    }
}
}
