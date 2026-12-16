// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

namespace Kelvaroq {
internal sealed class BenchProbe : IDisposable {
    readonly string engineName, file, log, clocksFile;
    readonly GpuClocks clocks;
    readonly Dictionary<int,string> names = new Dictionary<int,string>();
    readonly Dictionary<int,long> driverLast = new Dictionary<int,long>();
    readonly ManualResetEvent stop = new ManualResetEvent(false);
    Thread thread;
    long lastWall, lastIdle, lastKernel, lastUser, lastEngine, lastSelf, logOffset = -1;
    readonly Dictionary<int,long> othersLast = new Dictionary<int,long>();
    int lastPid;
    internal volatile string SaveFailed;
    internal const int Seconds = 5;

    internal BenchProbe(string engineName,string file,string log,GpuClocks clocks = null,string clocksFile = null) {
        this.engineName = engineName; this.file = file; this.log = log; this.clocks = clocks; this.clocksFile = clocksFile;
        if (!File.Exists(file)) File.WriteAllText(file,"qpc_ns,driver_cores,background_cpu\n");
    }
    internal void Start() {
        thread = new Thread(Run) { IsBackground = true, Name = "benchmark probe", Priority = ThreadPriority.BelowNormal };
        thread.Start();
    }
    void Run() {
        logOffset = LogLength();
        while (!stop.WaitOne(Seconds * 1000)) {
            SampleClocks();
            try { Sample(); Watch(); }
            catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is InvalidOperationException || e is System.ComponentModel.Win32Exception)) throw; }
        }
    }
    void SampleClocks() {
        if (clocks == null || clocksFile == null) return;
        try { BenchEnvironment.Sample(clocksFile,clocks,Benchmark.NowNs()); }
        catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; }
    }
    public void Dispose() {
        stop.Set();
        if (thread != null && thread != Thread.CurrentThread) thread.Join(2000);
    }

    internal void Sample() {
        Process engine = null;
        var found = Process.GetProcessesByName(engineName);
        foreach (var p in found) { if (engine == null) engine = p; else p.Dispose(); }
        if (engine == null) { lastPid = 0; return; }
        using (engine) {
            if (engine.Id != lastPid) { names.Clear(); driverLast.Clear(); lastWall = 0; lastPid = engine.Id; }
            long now = Stopwatch.GetTimestamp();
            long driver = 0;
            var seen = new HashSet<int>();
            foreach (ProcessThread t in engine.Threads) {
                int id = t.Id; seen.Add(id);
                string name;
                if (!names.TryGetValue(id,out name)) names[id] = name = Describe(id);
                if (name == null || !name.StartsWith("D3D Background Thread",StringComparison.Ordinal)) continue;
                long cpu;
                try { cpu = t.TotalProcessorTime.Ticks; } catch (InvalidOperationException) { continue; } catch (System.ComponentModel.Win32Exception) { continue; }
                long prev;
                if (driverLast.TryGetValue(id,out prev)) driver += Math.Max(0,cpu - prev);
                driverLast[id] = cpu;
            }
            foreach (var gone in new List<int>(driverLast.Keys)) if (!seen.Contains(gone)) driverLast.Remove(gone);
            long idle, kernel, user;
            if (!GetSystemTimes(out idle,out kernel,out user)) return;
            long mine = engine.TotalProcessorTime.Ticks, self;
            using (var me = Process.GetCurrentProcess()) self = me.TotalProcessorTime.Ticks;
            long othersNow = OthersTicks(othersLast,Ours());
            if (lastWall != 0) {
                double wall = (now - lastWall) / (double)Stopwatch.Frequency;
                double total = (kernel - lastKernel) + (user - lastUser);
                double others = othersNow;
                double cores = wall > 0 ? driver / 1e7 / wall : 0, background = total > 0 ? Math.Max(0,Math.Min(100,100.0 * others / total)) : 0;
                File.AppendAllText(file,Benchmark.NowNs().ToString(CultureInfo.InvariantCulture) + "," + cores.ToString("0.000",CultureInfo.InvariantCulture) + "," +
                    background.ToString("0.0",CultureInfo.InvariantCulture) + "\n");
            }
            lastWall = now; lastIdle = idle; lastKernel = kernel; lastUser = user; lastEngine = mine; lastSelf = self;
        }
    }
    void Watch() {
        if (log == null || SaveFailed != null) return;
        long length = LogLength();
        if (length < 0) return;
        if (logOffset < 0 || length < logOffset) logOffset = 0;
        if (length == logOffset) return;
        using (var s = new FileStream(log,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete)) {
            s.Seek(logOffset,SeekOrigin.Begin);
            var bytes = new byte[Math.Min(length - logOffset,8L << 20)];
            int read = s.Read(bytes,0,bytes.Length);
            logOffset += read;
            string text = Encoding.UTF8.GetString(bytes,0,read);
            int at = text.IndexOf("game save: failed",StringComparison.Ordinal);
            if (at >= 0) {
                int end = text.IndexOf('\n',at);
                SaveFailed = text.Substring(at,(end < 0 ? text.Length : end) - at).Trim();
            }
        }
    }
    long LogLength() {
        try { return log != null && File.Exists(log) ? new FileInfo(log).Length : -1; } catch (IOException) { return -1; } catch (UnauthorizedAccessException) { return -1; }
    }

    internal static double? BusyNow(int ms) {
        long i0, k0, u0, i1, k1, u1;
        var last = new Dictionary<int,long>();
        var ours = Ours();
        OthersTicks(last,ours);
        if (!GetSystemTimes(out i0,out k0,out u0)) return null;
        Thread.Sleep(ms);
        if (!GetSystemTimes(out i1,out k1,out u1)) return null;
        double others = OthersTicks(last,ours);
        double total = (k1 - k0) + (u1 - u0);
        return total > 0 ? (double?)Math.Max(0,Math.Min(100,100.0 * others / total)) : null;
    }
    static readonly HashSet<string> SystemNames = new HashSet<string>(StringComparer.OrdinalIgnoreCase) {
        "Idle", "System", "Registry", "Memory Compression", "Secure System", "smss", "csrss", "wininit", "winlogon", "services", "lsass",
        "dwm", "audiodg", "fontdrvhost", "NVDisplay.Container", "nvcontainer", "amdfendrsr", "atiesrxx", "atieclxx", "AMDRSServ", "RadeonSoftware",
        "igfxEM", "igfxCUIService", "IntelCpHDCPSvc", "IntelCpHeciSvc" };
    internal static bool CountsAsOther(string name,int pid,ICollection<int> ours) {
        if (pid == 0 || pid == 4 || ours.Contains(pid) || String.IsNullOrEmpty(name)) return false;
        if (name.StartsWith("kelvaroq",StringComparison.OrdinalIgnoreCase)) return false;
        return !SystemNames.Contains(name);
    }
    static HashSet<int> Ours() {
        var ours = new HashSet<int>();
        using (var me = Process.GetCurrentProcess()) {
            ours.Add(me.Id);
            try { foreach (int id in ProcessTree.Of(me)) ours.Add(id); }
            catch (Exception e) { if (!(e is InvalidOperationException || e is System.ComponentModel.Win32Exception)) throw; }
        }
        return ours;
    }
    internal static long OthersTicks(Dictionary<int,long> last,ICollection<int> ours) {
        long sum = 0;
        var seen = new HashSet<int>();
        foreach (var p in Process.GetProcesses()) {
            using (p) {
                try {
                    if (!CountsAsOther(p.ProcessName,p.Id,ours)) continue;
                    long cpu = p.TotalProcessorTime.Ticks, before;
                    seen.Add(p.Id);
                    if (last.TryGetValue(p.Id,out before)) sum += Math.Max(0,cpu - before);
                    last[p.Id] = cpu;
                } catch (Exception e) { if (!(e is InvalidOperationException || e is System.ComponentModel.Win32Exception || e is NotSupportedException)) throw; }
            }
        }
        foreach (int gone in new List<int>(last.Keys)) if (!seen.Contains(gone)) last.Remove(gone);
        return sum;
    }
    static string Describe(int id) {
        IntPtr h = OpenThread(ThreadQueryLimitedInformation,false,(uint)id);
        if (h == IntPtr.Zero) return "";
        try {
            IntPtr text;
            if (GetThreadDescription(h,out text) < 0 || text == IntPtr.Zero) return "";
            try { return Marshal.PtrToStringUni(text) ?? ""; } finally { LocalFree(text); }
        } catch (EntryPointNotFoundException) { return ""; }
        finally { CloseHandle(h); }
    }
    const uint ThreadQueryLimitedInformation = 0x0800;
    [DllImport("kernel32.dll",SetLastError = true)] static extern IntPtr OpenThread(uint access,bool inherit,uint id);
    [DllImport("kernel32.dll")] static extern int GetThreadDescription(IntPtr thread,out IntPtr description);
    [DllImport("kernel32.dll")] static extern IntPtr LocalFree(IntPtr memory);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll")] static extern bool GetSystemTimes(out long idle,out long kernel,out long user);
}
}
