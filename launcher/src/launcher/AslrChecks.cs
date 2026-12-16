// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;

namespace Kelvaroq {
internal static class AslrChecks {
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern bool GetProcessMitigationPolicy(IntPtr process,int policy,out uint flags,IntPtr size);
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern bool IsProcessInJob(IntPtr process,IntPtr job,out bool member);

    static void Need(bool condition,string detail) {
        if (!condition) throw new InvalidOperationException("aslr: " + detail);
    }
    internal static int Probe(string[] args) {
        if (args.Length != 3 || args[2] != "two words") return 11;
        if (Environment.GetEnvironmentVariable("KELVAROQ_ASLR_TEXT") != "é = Ω") return 12;
        if (!String.Equals(Environment.CurrentDirectory,Path.GetDirectoryName(typeof(AslrChecks).Assembly.Location),StringComparison.OrdinalIgnoreCase)) return 13;
        if (Console.ReadLine() != "probe") return 14;
        using (var me = Process.GetCurrentProcess()) {
            uint flags;
            if (!GetProcessMitigationPolicy(me.Handle,1,out flags,(IntPtr)4)) return 15;
            if (AslrPolicy.Force && (flags & 5) != 5) return 16;
            if (me.PriorityClass != ProcessPriorityClass.BelowNormal) return 17;
        }
        Console.WriteLine("stdout");
        Console.Error.WriteLine("stderr");
        return 23;
    }

    static void Child(string exe,bool forced) {
        Environment.SetEnvironmentVariable(AslrPolicy.Switch,forced ? null : "0");
        var start = new ProcessStartInfo(exe,"--stand-in-engine aslr \"two words\"") {
            WorkingDirectory = Path.GetDirectoryName(exe), UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true,
            StandardOutputEncoding = new UTF8Encoding(false), StandardErrorEncoding = new UTF8Encoding(false)
        };
        start.EnvironmentVariables["KELVAROQ_ASLR_TEXT"] = "é = Ω";
        start.EnvironmentVariables["KELVAROQ_TEST_HEADLESS"] = "1";
        start.EnvironmentVariables["KELVAROQ_PROFILE_DIR"] = start.WorkingDirectory;
        using (var parent = Process.GetCurrentProcess())
        using (var child = EngineChild.Start(start)) {
            try {
                Need(child.Protected == forced,"switch");
                bool ours, theirs;
                Need(IsProcessInJob(parent.Handle,IntPtr.Zero,out ours),"parent job");
                Need(IsProcessInJob(child.Worker.Handle,IntPtr.Zero,out theirs) && ours == theirs,"child job");
                Precompile.Priority(child.Worker,true);
                var errors = new List<string>();
                child.ReadErrors(errors.Add);
                var output = child.StandardOutput.ReadToEndAsync();
                child.StandardInput.WriteLine("probe");
                child.StandardInput.Close();
                Need(child.WaitForExit(30000),"timeout");
                child.WaitForExit();
                Need(child.ExitCode == 23,"child exit " + child.ExitCode);
                Need(output.Result.Trim() == "stdout" && errors.Count == 1 && errors[0] == "stderr","pipes");
            } finally {
                if (!child.Worker.HasExited) { child.Kill(); child.WaitForExit(); }
            }
        }
    }

    internal static void Policy() {
        Need(AslrPolicy.Check,"PC check default");
        var off = new byte[24];
        off[2] = 0x12;
        Need(AslrPolicy.Disabled(off) && AslrPolicy.Disabled(0x220000L),"system off");
        foreach (object other in new object[]{null,new byte[]{0,0,2},"off",0L,0x10000L,0x30000L,0x200000L})
            Need(!AslrPolicy.Disabled(other),"not an explicit system override");
        var texts = new HashSet<string>();
        foreach (var code in Locale.Codes) {
            var locale = new Locale(code);
            var row = AslrPolicy.Warning(locale,true);
            Need(row.State == CheckState.Warn && row.Label.Contains("ASLR") && row.Value.Length > 0,"row " + code);
            Need(row.Advice.Contains("Kelvaroq") && texts.Add(row.Advice),"translation " + code);
            Need(AslrPolicy.Warning(locale,false).Advice != row.Advice,"opt-out " + code);
        }
        Console.WriteLine("aslrPolicy: system off, seven languages and opt-out OK");
    }

    internal static void Run(string root) {
        Need(AslrPolicy.Force,"creation default");
        Need(Convert.ToInt64(EngineChild.Policy) == 0x110000L,"creation policy");
        string folder = Directory.CreateDirectory(Path.Combine(root,"engine é")).FullName;
        string exe = Path.Combine(folder,"kelvaroq-engine.exe");
        File.Copy(typeof(AslrChecks).Assembly.Location,exe);
        string previous = Environment.GetEnvironmentVariable(AslrPolicy.Switch);
        try {
            Child(exe,true);
            Child(exe,false);
        } finally {
            Environment.SetEnvironmentVariable(AslrPolicy.Switch,previous);
        }
        Console.WriteLine("aslr: child policy, pipes, job, priority and opt-out OK");
    }
}
}
