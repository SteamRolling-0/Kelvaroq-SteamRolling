// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Text;

namespace Kelvaroq {
internal static class NoClaim46Checks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("noClaim46: " + what); }
    internal const string BoundVariable = "KELVAROQ_TEST_BOUND_EXE";
    const string FieldsVariable = "KELVAROQ_TEST_FIELD_DIR";
    static readonly string[] Fields = { "absent","blank","claim" };

    static int Child(string exe,string arguments,string profile,int seconds,Dictionary<string,string> extra,out string output) {
        var start = new ProcessStartInfo(exe,arguments) { UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardOutput = true, RedirectStandardError = true, WorkingDirectory = Path.GetDirectoryName(exe) };
        start.EnvironmentVariables["KELVAROQ_PROFILE_DIR"] = Directory.CreateDirectory(profile).FullName;
        start.EnvironmentVariables["KELVAROQ_TEST_HEADLESS"] = "1";
        start.EnvironmentVariables["KELVAROQ_LAUNCHER_HARDWARE"] = "0";
        start.EnvironmentVariables.Remove(BoundVariable);
        start.EnvironmentVariables.Remove("KELVAROQ_SETUP_MANIFEST");
        if (extra != null) foreach (var pair in extra) start.EnvironmentVariables[pair.Key] = pair.Value;
        using (var child = Process.Start(start)) {
            var error = child.StandardError.ReadToEndAsync();
            string said = child.StandardOutput.ReadToEnd();
            if (!child.WaitForExit(seconds * 1000)) { try { child.Kill(); } catch (InvalidOperationException) {} output = said; return 124; }
            child.WaitForExit();
            output = said + "\n" + error.Result;
            return child.ExitCode;
        }
    }
    static void Clean(string where,string output,string profile) {
        string log = Path.Combine(profile,"Roaming","Kelvaroq","launcher.log");
        string all = output + (File.Exists(log) ? File.ReadAllText(log) : "");
        Need(all.IndexOf("tester manifest",StringComparison.OrdinalIgnoreCase) < 0,where + ": a tester manifest's word");
        string thrown = all.Split('\n').FirstOrDefault(l => l.Contains("Exception:"));
        Need(thrown == null,where + ": an exception (" + thrown + ")");
    }

    internal static void Run(string root) {
#if KELVAROQ_PC_BIND
        Need(false,"run by the normal build (the bound one is its child)");
#else
        string bound = Environment.GetEnvironmentVariable(BoundVariable);
        Need(!String.IsNullOrEmpty(bound) && File.Exists(bound),BoundVariable + ": the bound tester build is missing (" + bound + ")");
        var own = typeof(NoClaim46Checks).Assembly;
        var tester = new[]{ "Kelvaroq.TesterField","Kelvaroq.TesterBuild","Kelvaroq.TesterSecrets" }.Where(t => own.GetType(t) != null).ToList();
        Need(!Product.Tester && tester.Count == 0,"the normal build holds " + String.Join(", ",tester));
        string top = Path.Combine(root,"noclaim"), variants = Path.Combine(top,"bound"), output;
        int rc = Child(bound,"--self-test noClaim46Field",Path.Combine(top,"field"),120,
            new Dictionary<string,string> { { FieldsVariable,Directory.CreateDirectory(variants).FullName } },out output);
        Need(rc == 0 && output.Contains("noClaim46Field: "),"the bound program's copies (" + rc + ") " + output.Trim());
        var programs = new List<KeyValuePair<string,string>> { new KeyValuePair<string,string>("normal",own.Location) };
        string pq = Path.Combine(Product.Base,"kelvaroq_pq.dll");
        Need(File.Exists(pq),"kelvaroq_pq.dll beside the launcher");
        foreach (string field in Fields) {
            programs.Add(new KeyValuePair<string,string>("bound-" + field,Path.Combine(variants,field,"kelvaroq-desktop.exe")));
            File.Copy(pq,Path.Combine(variants,field,"kelvaroq_pq.dll"),true);
        }
        int starts = 0, plays = 0, refused = 0;
        foreach (var program in programs) {
            string where = program.Key, folder = Path.Combine(top,where);
            string shots = Directory.CreateDirectory(Path.Combine(folder,"shots")).FullName, profile = Path.Combine(folder,"start");
            rc = Child(program.Value,"--ui-demo --capture \"" + shots + "\"",profile,300,new Dictionary<string,string> {
                {"KELVAROQ_CAPTURE_SHOTS","library"}, {"KELVAROQ_CAPTURE_LANGS","en"}, {"KELVAROQ_CAPTURE_THEMES","dark"},
                {"KELVAROQ_CAPTURE_SIZE","1280x800"}, {"KELVAROQ_CAPTURE_QUICK","1"} },out output);
            Need(rc == 0 && Directory.GetFiles(shots,"library.png",SearchOption.AllDirectories).Length == 1,where + ": its window (" + rc + ") " + output.Trim());
            Clean(where + ", its window",output,profile);
            starts++;
            Checks.PlayPackage(Path.Combine(folder,"play"),"noLicensePlay46Inside",program.Value);
            plays++;
            if (where == "normal") continue;
            profile = Path.Combine(folder,"verify");
            rc = Child(program.Value,"--verify-setup \"" + Directory.CreateDirectory(Path.Combine(folder,"payload")).FullName + "\"",profile,60,null,out output);
            Need(rc == 1,where + ": --verify-setup without a valid claim (" + rc + ") " + output.Trim());
            Clean(where + ", --verify-setup",output,profile);
            refused++;
        }
        string blank = programs.First(p => p.Key == "bound-blank").Value;
        foreach (var suite in new[]{ new[]{ "deliveryStage","deliveryStage: a staged image taken with its manifest and publisher, refused otherwise" },
                                     new[]{ "keptPub46","keptPub46: a kept launcher with a claim checked as published" } }) {
            string profile = Path.Combine(top,suite[0]);
            rc = Child(blank,"--self-test " + suite[0],profile,180,null,out output);
            Need(rc == 0 && output.Contains(suite[1]),"bound: " + suite[0] + " (" + rc + ") " + output.Trim());
            Clean("bound, " + suite[0],output,profile);
        }
        Console.WriteLine("noClaim46: the normal build without a tester field's reader, claim's check nor build key; the bound build with its field absent, blank " +
            "or holding a claim: " + starts + " windows started and " + plays + " games played, no tester manifest's word; --verify-setup refused cleanly " +
            refused + " times; in the bound build, deliveryStage and keptPub46 (a kept launcher with a claim checked as published)");
#endif
    }

    internal static void Field(string root) {
#if KELVAROQ_PC_BIND
        const string Prefix = "KELVAROQ-BUILD-PQ1[", Suffix = "]KV-END";
        string into = Environment.GetEnvironmentVariable(FieldsVariable);
        Need(!String.IsNullOrEmpty(into) && Path.IsPathRooted(into),FieldsVariable + ": where to write the copies (" + into + ")");
        Need(Product.Tester,"a tester build");
        byte[] program = File.ReadAllBytes(Assembly.GetExecutingAssembly().Location);
        byte[] blank = Encoding.ASCII.GetBytes(Prefix + new string(' ',TesterField.Size) + Suffix), prefix = Encoding.ASCII.GetBytes(Prefix);
        int at = -1;
        for (int i = program.Length - prefix.Length; i >= 0 && at < 0; i--) {
            int k = 0;
            while (k < prefix.Length && program[i + k] == prefix[k]) k++;
            if (k == prefix.Length) at = i;
        }
        Need(at < 0 || at + blank.Length == program.Length,"the bound program's field ends the file");
        byte[] bare = at < 0 ? program : program.Take(at).ToArray();
        string claim = Pub46Checks.Claim('c',Product.Version);
        foreach (string field in Fields) {
            string folder = Directory.CreateDirectory(Path.Combine(into,field)).FullName, exe = Path.Combine(folder,"kelvaroq-desktop.exe");
            File.WriteAllBytes(exe,field == "absent" ? bare : bare.Concat(blank).ToArray());
            if (field == "claim") TesterField.Install(exe,claim);
            string read;
            try { read = TesterField.Read(exe); } catch (InvalidDataException e) { read = e.Message; }
            Need(read == (field == "absent" ? "Missing tester manifest" : field == "blank" ? "Invalid tester manifest" : claim),field + ": the copy's field (" + read + ")");
        }
        Console.WriteLine("noClaim46Field: the bound program copied with its field absent, blank and holding a claim not signed by the publisher");
#else
        Need(false,"noClaim46Field: the bound tester build only");
#endif
    }
}
}
