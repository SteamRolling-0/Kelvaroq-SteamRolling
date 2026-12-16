// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;

namespace Kelvaroq {
internal sealed class BenchEnv {
    internal int? IdleCore, IdleMemory;
    internal int? CoreMin, CoreMedian, CoreMax, MemoryMin, MemoryMedian, MemoryMax;
    internal int Samples;
    internal string Plan;
    internal int? Processes;
    internal bool Empty {
        get { return !IdleCore.HasValue && !IdleMemory.HasValue && !CoreMedian.HasValue && !MemoryMedian.HasValue && Plan == null && !Processes.HasValue; }
    }
    internal Dictionary<string,object> ToJson() {
        var d = new Dictionary<string,object>();
        if (IdleCore.HasValue) d["gpu_idle_core_mhz"] = IdleCore.Value;
        if (IdleMemory.HasValue) d["gpu_idle_memory_mhz"] = IdleMemory.Value;
        if (CoreMedian.HasValue) d["gpu_load_core_mhz"] = Spread(CoreMin,CoreMedian,CoreMax);
        if (MemoryMedian.HasValue) d["gpu_load_memory_mhz"] = Spread(MemoryMin,MemoryMedian,MemoryMax);
        if (CoreMedian.HasValue || MemoryMedian.HasValue) d["gpu_load_samples"] = Samples;
        if (Plan != null) d["power_plan"] = Plan;
        if (Processes.HasValue) d["processes"] = Processes.Value;
        return d;
    }
    static Dictionary<string,object> Spread(int? min,int? median,int? max) {
        return new Dictionary<string,object> { {"min",min ?? median.Value}, {"median",median.Value}, {"max",max ?? median.Value} };
    }
    internal static BenchEnv FromJson(Dictionary<string,object> d) {
        if (d == null) return null;
        var e = new BenchEnv { IdleCore = BenchEnvironment.Mhz(d.Get("gpu_idle_core_mhz")), IdleMemory = BenchEnvironment.Mhz(d.Get("gpu_idle_memory_mhz")),
            Plan = BenchEnvironment.Kind(d.Get("power_plan") as string),
            Processes = BenchEnvironment.Count(d.Get("processes")) };
        var core = d.Get("gpu_load_core_mhz") as Dictionary<string,object>;
        var memory = d.Get("gpu_load_memory_mhz") as Dictionary<string,object>;
        if (core != null && BenchEnvironment.Mhz(core.Get("median")).HasValue) {
            e.CoreMedian = BenchEnvironment.Mhz(core.Get("median")); e.CoreMin = BenchEnvironment.Mhz(core.Get("min")) ?? e.CoreMedian; e.CoreMax = BenchEnvironment.Mhz(core.Get("max")) ?? e.CoreMedian;
        }
        if (memory != null && BenchEnvironment.Mhz(memory.Get("median")).HasValue) {
            e.MemoryMedian = BenchEnvironment.Mhz(memory.Get("median")); e.MemoryMin = BenchEnvironment.Mhz(memory.Get("min")) ?? e.MemoryMedian;
            e.MemoryMax = BenchEnvironment.Mhz(memory.Get("max")) ?? e.MemoryMedian;
        }
        if (e.CoreMedian.HasValue || e.MemoryMedian.HasValue) e.Samples = BenchEnvironment.Count(d.Get("gpu_load_samples")) ?? 0;
        return e.Empty ? null : e;
    }
}

internal abstract class GpuClocks : IDisposable {
    internal abstract bool Read(out int core,out int memory);
    public virtual void Dispose() {}
}

internal sealed class NvmlClocks : GpuClocks {
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int Plain();
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int CountFn(out uint count);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int HandleFn(uint index,out IntPtr device);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int ClockFn(IntPtr device,int type,out uint mhz);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int NameFn(IntPtr device,IntPtr name,uint length);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int PciFn(IntPtr device,IntPtr info);
    const int GraphicsClock = 0, MemoryClock = 2, PciDeviceIdAt = 28, Buffer = 256;
    readonly IntPtr library, device;
    readonly Plain shutdown;
    readonly ClockFn clock;
    readonly object gate = new object();
    bool closed;
    NvmlClocks(IntPtr library,Plain shutdown,ClockFn clock,IntPtr device) { this.library = library; this.shutdown = shutdown; this.clock = clock; this.device = device; }

    internal static string[] Paths() {
        return new[]{ Path.Combine(Environment.SystemDirectory,"nvml.dll"),
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),"NVIDIA Corporation","NVSMI","nvml.dll") };
    }
    internal static NvmlClocks Open(string[] paths,int? deviceId,string name) {
        IntPtr lib = IntPtr.Zero;
        bool kept = false;
        try {
            foreach (string path in paths ?? new string[0]) {
                if (String.IsNullOrEmpty(path) || !Path.IsPathRooted(path) || !File.Exists(path)) continue;
                lib = LoadLibraryEx(path,IntPtr.Zero,LoadWithAlteredSearchPath);
                if (lib != IntPtr.Zero) break;
            }
            if (lib == IntPtr.Zero) return null;
            var init = Fn<Plain>(lib,"nvmlInit_v2"); var shutdown = Fn<Plain>(lib,"nvmlShutdown");
            var count = Fn<CountFn>(lib,"nvmlDeviceGetCount_v2"); var handle = Fn<HandleFn>(lib,"nvmlDeviceGetHandleByIndex_v2");
            var clock = Fn<ClockFn>(lib,"nvmlDeviceGetClockInfo");
            if (init == null || shutdown == null || count == null || handle == null || clock == null || init() != 0) return null;
            try {
                uint n;
                if (count(out n) != 0 || n == 0 || n > 64) return null;
                IntPtr found = Match(lib,handle,n,deviceId,name);
                if (found == IntPtr.Zero) return null;
                kept = true;
                return new NvmlClocks(lib,shutdown,clock,found);
            } finally { if (!kept) shutdown(); }
        } catch (Exception e) {
            if (!Unreadable(e)) throw;
            return null;
        } finally { if (!kept && lib != IntPtr.Zero) FreeLibrary(lib); }
    }
    static IntPtr Match(IntPtr lib,HandleFn handle,uint n,int? deviceId,string name) {
        var pci = Fn<PciFn>(lib,"nvmlDeviceGetPciInfo_v3");
        var named = Fn<NameFn>(lib,"nvmlDeviceGetName");
        IntPtr byName = IntPtr.Zero, buffer = Marshal.AllocHGlobal(Buffer);
        try {
            for (uint i = 0; i < n; i++) {
                IntPtr d;
                if (handle(i,out d) != 0 || d == IntPtr.Zero) continue;
                if (deviceId.HasValue && pci != null) {
                    Clear(buffer);
                    if (pci(d,buffer) == 0) {
                        uint id = unchecked((uint)Marshal.ReadInt32(buffer,PciDeviceIdAt));
                        if ((id & 0xFFFF) == 0x10DE && (int)(id >> 16) == deviceId.Value) return d;
                        continue;
                    }
                }
                if (byName == IntPtr.Zero && named != null && !String.IsNullOrWhiteSpace(name)) {
                    Clear(buffer);
                    if (named(d,buffer,96) == 0 && SameName(Marshal.PtrToStringAnsi(buffer),name)) byName = d;
                }
            }
        } finally { Marshal.FreeHGlobal(buffer); }
        return byName;
    }
    static void Clear(IntPtr buffer) { for (int i = 0; i < Buffer; i += 4) Marshal.WriteInt32(buffer,i,0); }
    internal static bool SameName(string a,string b) {
        Func<string,string> plain = s => System.Text.RegularExpressions.Regex.Replace((s ?? "").Trim(),@"\s+"," ");
        return plain(a).Length > 0 && String.Equals(plain(a),plain(b),StringComparison.OrdinalIgnoreCase);
    }
    internal override bool Read(out int core,out int memory) {
        core = memory = 0;
        lock (gate) {
            if (closed) return false;
            try {
                uint c, m;
                if (clock(device,GraphicsClock,out c) == 0) core = BenchEnvironment.Mhz(c) ?? 0;
                if (clock(device,MemoryClock,out m) == 0) memory = BenchEnvironment.Mhz(m) ?? 0;
            } catch (Exception e) { if (!Unreadable(e)) throw; return false; }
        }
        return core > 0 || memory > 0;
    }
    public override void Dispose() {
        lock (gate) {
            if (closed) return;
            closed = true;
            try { shutdown(); } catch (Exception e) { if (!Unreadable(e)) throw; }
            FreeLibrary(library);
        }
    }
    static T Fn<T>(IntPtr lib,string name) where T : class {
        IntPtr at = GetProcAddress(lib,name);
        return at == IntPtr.Zero ? null : Marshal.GetDelegateForFunctionPointer(at,typeof(T)) as T;
    }
    static bool Unreadable(Exception e) {
        return e is DllNotFoundException || e is EntryPointNotFoundException || e is BadImageFormatException || e is SEHException
            || e is MarshalDirectiveException || e is System.ComponentModel.Win32Exception || e is IOException || e is UnauthorizedAccessException;
    }
    const uint LoadWithAlteredSearchPath = 0x00000008;
    [DllImport("kernel32.dll",CharSet = CharSet.Unicode,SetLastError = true)] static extern IntPtr LoadLibraryEx(string path,IntPtr file,uint flags);
    [DllImport("kernel32.dll",CharSet = CharSet.Ansi,BestFitMapping = false,ThrowOnUnmappableChar = true)] static extern IntPtr GetProcAddress(IntPtr module,string name);
    [DllImport("kernel32.dll")] static extern bool FreeLibrary(IntPtr module);
}

internal static class BenchEnvironment {
    internal const string FileName = "bench-env.json", Format = "kelvaroq-bench-env", ClocksFile = "gpu-clocks.csv";
    internal const int SnapshotMs = 1500;
    internal const int Highest = 100000;
    internal static Func<Gpu,GpuClocks> ClocksForTests;
    internal static readonly KeyValuePair<string,Guid>[] Plans = {
        new KeyValuePair<string,Guid>("balanced",new Guid("381b4222-f694-41f0-9685-ff5bb260df2e")),
        new KeyValuePair<string,Guid>("high_performance",new Guid("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c")),
        new KeyValuePair<string,Guid>("ultimate",new Guid("e9a42b02-d5df-448d-aa00-03f14749eb61")),
        new KeyValuePair<string,Guid>("power_saver",new Guid("a1841308-3541-4fab-bc81-f71556f20b4a")) };
    internal static string Kind(string plan) { return plan == "other" || Plans.Any(p => p.Key == plan) ? plan : null; }

    internal static GpuClocks OpenClocks(Gpu gpu) {
        if (ClocksForTests != null) return ClocksForTests(gpu);
        if (gpu == null || gpu.vendor != 0x10DE) return null;
        return NvmlClocks.Open(NvmlClocks.Paths(),gpu.device,gpu.name);
    }
    internal static GpuClocks Snapshot(string folder,Gpu gpu) {
        GpuClocks clocks = null;
        int core = 0, memory = 0;
        try { clocks = OpenClocks(gpu); if (clocks != null) clocks.Read(out core,out memory); }
        catch (Exception e) { if (!Unread(e)) throw; clocks = null; }
        Guid? scheme = ActiveScheme();
        string name = scheme.HasValue ? FriendlyName(scheme.Value) : null;
        Save(folder,core,memory,scheme,PlanOf(scheme,name,FriendlyName),ProcessCount());
        return clocks;
    }
    internal static void Save(string folder,int core,int memory,Guid? scheme,string plan,int? processes) {
        var doc = new Dictionary<string,object> { {"format",Format}, {"version",1}, {"utc",DateTime.UtcNow.ToString("o",CultureInfo.InvariantCulture)} };
        if (Mhz(core).HasValue) doc["idle_core_mhz"] = core;
        if (Mhz(memory).HasValue) doc["idle_memory_mhz"] = memory;
        if (Kind(plan) != null) doc["power_plan"] = plan;
        if (scheme.HasValue && Plans.Any(p => p.Value == scheme.Value)) doc["power_plan_guid"] = scheme.Value.ToString("D");
        if (processes.HasValue && Count(processes.Value).HasValue) doc["processes"] = processes.Value;
        try { Files.WriteAtomic(Path.Combine(folder,FileName),Files.Json.Serialize(doc)); }
        catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is NotSupportedException)) throw; }
    }
    internal static bool Sample(string file,GpuClocks clocks,long ns) {
        int core, memory;
        if (clocks == null || !clocks.Read(out core,out memory)) return false;
        if (!File.Exists(file)) File.WriteAllText(file,"qpc_ns,core_mhz,memory_mhz\n");
        File.AppendAllText(file,ns.ToString(CultureInfo.InvariantCulture) + "," + (Mhz(core).HasValue ? core.ToString(CultureInfo.InvariantCulture) : "") + ","
            + (Mhz(memory).HasValue ? memory.ToString(CultureInfo.InvariantCulture) : "") + "\n");
        return true;
    }
    internal static BenchEnv Of(string folder,IEnumerable<KeyValuePair<long,long>> flights) {
        var env = new BenchEnv();
        var doc = Benchmark.ReadJson(Path.Combine(folder,FileName));
        if (doc != null && doc.Get("format") as string == Format) {
            env.IdleCore = Mhz(doc.Get("idle_core_mhz")); env.IdleMemory = Mhz(doc.Get("idle_memory_mhz"));
            env.Plan = Kind(doc.Get("power_plan") as string);
            env.Processes = Count(doc.Get("processes"));
        }
        var windows = (flights ?? new KeyValuePair<long,long>[0]).ToList();
        var core = new List<int>(); var memory = new List<int>();
        string file = Path.Combine(folder,ClocksFile);
        try {
            if (windows.Count > 0 && File.Exists(file))
                foreach (var line in Benchmark.ReadLines(file).Skip(1)) {
                    var p = line.Split(',');
                    long ns;
                    if (p.Length < 3 || !Int64.TryParse(p[0],NumberStyles.None,CultureInfo.InvariantCulture,out ns) || !windows.Any(w => ns >= w.Key && ns < w.Value)) continue;
                    int c, m;
                    if (Int32.TryParse(p[1],NumberStyles.None,CultureInfo.InvariantCulture,out c) && Mhz(c).HasValue) core.Add(c);
                    if (Int32.TryParse(p[2],NumberStyles.None,CultureInfo.InvariantCulture,out m) && Mhz(m).HasValue) memory.Add(m);
                }
        } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; }
        if (core.Count > 0) { core.Sort(); env.CoreMin = core[0]; env.CoreMedian = core[core.Count / 2]; env.CoreMax = core[core.Count - 1]; }
        if (memory.Count > 0) { memory.Sort(); env.MemoryMin = memory[0]; env.MemoryMedian = memory[memory.Count / 2]; env.MemoryMax = memory[memory.Count - 1]; }
        env.Samples = Math.Max(core.Count,memory.Count);
        return env.Empty ? null : env;
    }

    internal static int? Mhz(object v) {
        if (v == null || v is bool || v is string) return null;
        try { double d = Convert.ToDouble(v,CultureInfo.InvariantCulture); return d >= 1 && d < Highest && d == Math.Floor(d) ? (int?)(int)d : null; }
        catch (Exception e) { if (e is FormatException || e is InvalidCastException || e is OverflowException) return null; throw; }
    }
    internal static int? Count(object v) {
        if (v == null || v is bool || v is string) return null;
        try { double d = Convert.ToDouble(v,CultureInfo.InvariantCulture); return d >= 0 && d < Highest && d == Math.Floor(d) ? (int?)(int)d : null; }
        catch (Exception e) { if (e is FormatException || e is InvalidCastException || e is OverflowException) return null; throw; }
    }
    internal static string CleanName(string name) {
        if (name == null) return null;
        var s = new string(name.Select(c => Char.IsControl(c) || CharUnicodeInfo.GetUnicodeCategory(c) == UnicodeCategory.Format ? ' ' : c).ToArray()).Trim();
        if (s.Length > 64) s = s.Substring(0,Char.IsHighSurrogate(s[63]) ? 63 : 64).TrimEnd();
        return s.Length > 0 ? s : null;
    }
    internal static int? ProcessCount() {
        try {
            var all = Process.GetProcesses();
            foreach (var p in all) p.Dispose();
            return all.Length > 0 ? (int?)all.Length : null;
        } catch (Exception e) { if (e is InvalidOperationException || e is System.ComponentModel.Win32Exception || e is NotSupportedException) return null; throw; }
    }
    internal static string PlanOf(Guid? scheme,string name,Func<Guid,string> nameOf) {
        if (!scheme.HasValue) return null;
        foreach (var p in Plans) if (p.Value == scheme.Value) return p.Key;
        string mine = CleanName(name);
        if (mine != null && nameOf != null)
            foreach (var p in Plans) {
                string own = CleanName(nameOf(p.Value));
                if (own != null && String.Equals(own,mine,StringComparison.CurrentCultureIgnoreCase)) return p.Key;
            }
        return "other";
    }
    internal static Guid? ActiveScheme() {
        try {
            IntPtr p;
            if (PowerGetActiveScheme(IntPtr.Zero,out p) != 0 || p == IntPtr.Zero) return null;
            try { return (Guid)Marshal.PtrToStructure(p,typeof(Guid)); } finally { LocalFree(p); }
        } catch (Exception e) { if (Unread(e)) return null; throw; }
    }
    internal static string FriendlyName(Guid scheme) {
        try {
            uint size = 0;
            if (PowerReadFriendlyName(IntPtr.Zero,ref scheme,IntPtr.Zero,IntPtr.Zero,IntPtr.Zero,ref size) != 0 || size < 2 || size > 4096) return null;
            IntPtr buffer = Marshal.AllocHGlobal((int)size);
            try {
                if (PowerReadFriendlyName(IntPtr.Zero,ref scheme,IntPtr.Zero,IntPtr.Zero,buffer,ref size) != 0) return null;
                return CleanName(Marshal.PtrToStringUni(buffer,(int)(size / 2)).Split('\0')[0]);
            } finally { Marshal.FreeHGlobal(buffer); }
        } catch (Exception e) { if (Unread(e)) return null; throw; }
    }
    static bool Unread(Exception e) {
        return e is DllNotFoundException || e is EntryPointNotFoundException || e is BadImageFormatException || e is SEHException
            || e is MarshalDirectiveException || e is System.ComponentModel.Win32Exception || e is InvalidOperationException;
    }
    [DllImport("powrprof.dll")] static extern uint PowerGetActiveScheme(IntPtr root,out IntPtr scheme);
    [DllImport("powrprof.dll")] static extern uint PowerReadFriendlyName(IntPtr root,ref Guid scheme,IntPtr subGroup,IntPtr setting,IntPtr buffer,ref uint size);
    [DllImport("kernel32.dll")] static extern IntPtr LocalFree(IntPtr memory);
}
}
