// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Security.Principal;
using System.Text;

namespace Kelvaroq {
internal static class NvProfileTool {
    static int Main(string[] args) {
        string report = null;
        try { Console.OutputEncoding = new UTF8Encoding(false); } catch (IOException) {}
        try {
            if (args.Length == 0) return Usage();
            string command = args[0];
            var exes = new List<string>();
            var settings = new List<NvSetting>();
            bool take = false, elevate = false, only = false;
            NvGlobalOrder global = null;
            for (int i = 1; i < args.Length; i++) {
                string a = args[i];
                Func<string> next = () => { if (i + 1 >= args.Length) throw new FormatException(a); return args[++i]; };
                if (a == "--exe") { string name = next(); if (NvProfileTable.AppName(name) == null) throw new FormatException(name); exes.Add(name); }
                else if (a == "--only") { only = true; foreach (var key in next().Split(',').Where(k => k.Trim().Length > 0)) settings.Add(Known(key)); }
                else if (a == "--with") settings.Add(Known(next()));
                else if (a == "--set") settings.Add(NvProfileTable.Parse(next()));
                else if (a == "--take") take = true;
                else if (a == "--heap") { var heap = NvProfileTable.Parse("0x001ABC0F=" + next()); if (!NvProfileTable.HeapValid(heap.Value)) throw new FormatException(a); NvProfile.Heap = heap.Value; }
                else if (a == "--global-cache") global = NvGlobalOrder.Parse(next());
                else if (a == "--elevate") elevate = true;
                else if (a == "--report") report = next();
                else throw new FormatException(a);
            }
            if (global != null ? command != "apply" && command != "global" : command == "global") throw new FormatException(NvGlobalCache.Option);
            if (command == "table") {
                foreach (var s in NvProfileTable.Settings)
                    Console.WriteLine((s.Default ? "recommended " : "optional    ") + s.Key.PadRight(13) + s.Text + "  " + s.Name + ". " + s.Why);
                return 0;
            }
            if (command != "show" && command != "apply" && command != "remove" && command != "global") return Usage();
            if (command == "apply" && !only) settings.InsertRange(0,NvProfile.Recommended.Where(r => !settings.Any(s => s.Id == r.Id)));
            NvReport result;
            try {
                using (var drs = new NvApi()) {
                    if (command == "show") result = NvProfile.Show(drs,exes);
                    else if (command == "apply") result = NvProfile.Apply(drs,exes,settings,take,global);
                    else if (command == "global") result = NvProfile.Global(drs,global);
                    else result = NvProfile.Remove(drs);
                }
            } catch (NvException e) {
                if (e.NeedsAdmin && elevate && !Elevated()) return Elevate(args);
                Write(report,"error: " + e.Message + "\n");
                return e.Unavailable ? 2 : e.NeedsAdmin ? 3 : 1;
            }
            Write(report,result.Text());
            return command == "apply" ? result.Code : 0;
        } catch (FormatException e) {
            Write(report,"error: not understood: " + e.Message + "\n");
            return 64;
        } catch (Exception e) {
            Write(report,"error: " + e.Message + "\n");
            return 1;
        }
    }
    static NvSetting Known(string key) {
        var s = NvProfileTable.Find(key.Trim());
        if (s == null) throw new FormatException(key);
        return s;
    }
    static int Usage() {
        Console.Error.WriteLine("kelvaroq-nvprofile show|apply|global|remove|table [--exe NAME]... [--only KEY,...] [--with KEY]... [--set 0xID=0xVALUE]... [--take] [--global-cache MIB|restore=0xVALUE|restore=none] [--heap 0x40000000|0x80000000] [--elevate]");
        return 64;
    }
    static void Write(string report,string text) {
        if (report != null) File.WriteAllText(report,text,new UTF8Encoding(false));
        else Console.Write(text);
    }
    static bool Elevated() {
        using (var identity = WindowsIdentity.GetCurrent()) return new WindowsPrincipal(identity).IsInRole(WindowsBuiltInRole.Administrator);
    }
    static int Elevate(string[] args) {
        string report = Path.Combine(Path.GetTempPath(),"kelvaroq-nvprofile-" + Guid.NewGuid().ToString("N") + ".txt");
        var line = new StringBuilder();
        foreach (var a in args.Where(a => a != "--elevate")) line.Append('"').Append(a.Replace("\"","")).Append("\" ");
        line.Append("--report \"").Append(report).Append('"');
        var start = new ProcessStartInfo(Process.GetCurrentProcess().MainModule.FileName,line.ToString()) { UseShellExecute = true, Verb = "runas", WindowStyle = ProcessWindowStyle.Hidden };
        try {
            using (var child = Process.Start(start)) {
                child.WaitForExit();
                if (File.Exists(report)) Console.Write(File.ReadAllText(report,Encoding.UTF8));
                return child.ExitCode;
            }
        } catch (Win32Exception) {
            Console.WriteLine("error: administrator rights were not given");
            return 3;
        } finally { try { File.Delete(report); } catch (IOException) {} catch (UnauthorizedAccessException) {} }
    }
}
}
