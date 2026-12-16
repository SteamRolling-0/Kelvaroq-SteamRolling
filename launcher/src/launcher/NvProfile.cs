// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;

namespace Kelvaroq {
internal sealed class NvSetting {
    internal readonly string Key, Name, Why;
    internal readonly uint Id;
    internal readonly ulong Value;
    internal readonly bool Qword, Default;
    internal NvSetting(string key,uint id,ulong value,bool qword,bool recommended,string name,string why) {
        Key = key; Id = id; Value = value; Qword = qword; Default = recommended; Name = name; Why = why;
    }
    internal NvSetting WithValue(ulong value,string name) { return new NvSetting(Key,Id,value,Qword,Default,name,Why); }
    internal string Text { get { return "0x" + Id.ToString("X8",CultureInfo.InvariantCulture) + " = 0x" + Value.ToString(Qword ? "X16" : "X8",CultureInfo.InvariantCulture); } }
}

internal static class NvProfileTable {
    internal const string ProfileName = "Kelvaroq";
    internal static readonly string[] EngineExes = {"kelvaroq-engine.exe"};
    internal static readonly NvSetting[] Settings = {
        new NvSetting("shader-heap",0x001ABC0F,0x40000000,false,true,"Shader heap address space (1 GiB)",
            "Address space the driver reserves for the shader heap: 1 GiB instead of the DX12 default of 512 MiB."),
        new NvSetting("shader-cache",0x00AC8497,0x2800,false,true,"Driver shader cache limited to 10 GB",
            "The driver opens its whole shader cache at every start: 10 GB keeps that memory small, and the engine's own pipelines leave it little to compile."),
        new NvSetting("rebar",0x000F00BA,1,false,false,"Resizable BAR for this profile",
            "Lets the driver use Resizable BAR for the engine, as for the games NVIDIA lists."),
        new NvSetting("rebar-size",0x000F00FF,0x40000000,true,false,"Resizable BAR size limit (1 GiB)",
            "The size limit NVIDIA uses for most of the games it lists."),
    };
    internal static ulong CacheMiB(long? ram) { return ram.HasValue && ram.Value > 0 && ((ram.Value + (1L << 29)) >> 30) <= 16 ? 0x1000UL : 0x2800UL; }
    internal const ulong HeapOne = 0x40000000, HeapTwo = 0x80000000;
    internal static ulong HeapBytes(long? vram) { return vram.HasValue && vram.Value > 0 && ((vram.Value + (1L << 29)) >> 30) >= 16 ? HeapTwo : HeapOne; }
    internal static ulong HeapFor(string choice,bool enabled,long? vram) {
        if (!enabled || choice == "1") return HeapOne;
        return choice == "2" ? HeapTwo : HeapBytes(vram);
    }
    internal static bool HeapValid(ulong value) { return value == HeapOne || value == HeapTwo; }
    internal static NvSetting Find(string key) { return Settings.FirstOrDefault(s => String.Equals(s.Key,key,StringComparison.OrdinalIgnoreCase)); }
    internal static NvSetting FindId(uint id) { return Settings.FirstOrDefault(s => s.Id == id); }
    internal static NvSetting Parse(string text) {
        var parts = (text ?? "").Split('=');
        uint id; ulong value;
        if (parts.Length != 2 || !Hex(parts[0],out value) || value > UInt32.MaxValue) throw new FormatException(text);
        id = (uint)value;
        if (!Hex(parts[1],out value)) throw new FormatException(text);
        var known = FindId(id);
        bool qword = known != null ? known.Qword : value > UInt32.MaxValue;
        if (!qword && value > UInt32.MaxValue) throw new FormatException(text);
        return new NvSetting("0x" + id.ToString("X8",CultureInfo.InvariantCulture),id,value,qword,false,known == null ? "Driver setting" : known.Name,"Asked for on the command line.");
    }
    static bool Hex(string s,out ulong value) {
        s = (s ?? "").Trim();
        if (s.StartsWith("0x",StringComparison.OrdinalIgnoreCase)) s = s.Substring(2);
        return UInt64.TryParse(s,NumberStyles.AllowHexSpecifier,CultureInfo.InvariantCulture,out value) && s.Length > 0;
    }
    internal static string AppName(string exe) {
        if (String.IsNullOrWhiteSpace(exe)) return null;
        string name = exe.Trim().Replace('/','\\');
        int slash = name.LastIndexOf('\\');
        if (slash >= 0) name = name.Substring(slash + 1);
        return name.EndsWith(".exe",StringComparison.OrdinalIgnoreCase) && name.Length > 4 && name.IndexOfAny(System.IO.Path.GetInvalidFileNameChars()) < 0 ? name : null;
    }
}

internal interface IDrs : IDisposable {
    string Driver { get; }
    IntPtr FindProfile(string name);
    IntPtr CreateProfile(string name);
    void DeleteProfile(IntPtr profile);
    List<string> Applications(IntPtr profile);
    string OwnerOf(string app,out bool predefined,out IntPtr profile);
    void AddApplication(IntPtr profile,string app);
    void RemoveApplication(IntPtr profile,string app);
    Dictionary<uint,ulong> OwnSettings(IntPtr profile);
    void Set(IntPtr profile,uint id,ulong value,bool qword);
    void Unset(IntPtr profile,uint id);
    void Save();
    ulong? GlobalSetting(uint id);
    ulong? GlobalOwnSetting(uint id);
    void SetGlobal(uint id,ulong value,bool qword);
    void UnsetGlobal(uint id);
}

internal sealed class NvException : Exception {
    internal readonly int Status;
    internal NvException(string what,int status) : base(what + ": " + Describe(status)) { Status = status; }
    internal const int NotFound = -6, EndEnumeration = -7, LibraryNotFound = -2, SettingNotFound = -160, ProfileNotFound = -163,
        ExecutableNotFound = -166, ExecutableInUse = -167, UserPrivilege = -137;
    internal static string Describe(int status) {
        switch (status) {
            case LibraryNotFound: return "NVAPI library not found (" + status + ")";
            case NotFound: return "no NVIDIA graphics card (" + status + ")";
            case UserPrivilege: return "administrator rights are needed to change the driver settings (" + status + ")";
            case ProfileNotFound: return "profile not found (" + status + ")";
            case ExecutableInUse: return "executable already in another profile (" + status + ")";
            default: return "NVAPI status " + status;
        }
    }
    internal bool NeedsAdmin { get { return Status == UserPrivilege; } }
    internal bool Unavailable { get { return Status == LibraryNotFound || Status == NotFound || Status == -3 || Status == -4; } }
}

internal sealed class NvReport {
    internal string Driver;
    internal bool Exists;
    internal readonly List<string> Apps = new List<string>();
    internal readonly List<KeyValuePair<string,string>> Elsewhere = new List<KeyValuePair<string,string>>();
    internal readonly Dictionary<uint,ulong> Settings = new Dictionary<uint,ulong>();
    internal bool Changed;
    internal ulong? Global;
    internal bool GlobalRead;
    internal string GlobalAction;
    internal string GlobalPrevious;
    internal const string GlobalWord = "global-shader-cache: ", GlobalActionWord = "global-shader-cache-action: ", GlobalPreviousWord = "global-shader-cache-previous: ";
    internal static string GlobalOf(string output) { return LineOf(output,GlobalWord); }
    internal static string LineOf(string output,string word) {
        foreach (var line in (output ?? "").Split('\n')) if (line.StartsWith(word,StringComparison.Ordinal)) return line.Substring(word.Length).Trim();
        return null;
    }
    internal string Text() {
        var t = new StringBuilder();
        t.Append("driver: ").Append(Driver ?? "unknown").Append('\n');
        t.Append("profile: ").Append(Exists ? NvProfileTable.ProfileName : "none").Append('\n');
        foreach (var app in Apps) t.Append("app: ").Append(app).Append('\n');
        foreach (var pair in Elsewhere) t.Append("app-elsewhere: ").Append(pair.Key).Append(" in \"").Append(pair.Value).Append("\"\n");
        foreach (var pair in Settings.OrderBy(p => p.Key)) {
            var known = NvProfileTable.FindId(pair.Key);
            t.Append("setting: 0x").Append(pair.Key.ToString("X8",CultureInfo.InvariantCulture)).Append(" = 0x")
             .Append(pair.Value.ToString(known != null && known.Qword ? "X16" : "X8",CultureInfo.InvariantCulture));
            if (known != null) t.Append(" (").Append(known.Key).Append(')');
            t.Append('\n');
        }
        if (GlobalRead) t.Append(GlobalWord).Append(NvGlobalCache.Text(Global)).Append('\n');
        if (GlobalAction != null) t.Append(GlobalActionWord).Append(GlobalAction).Append('\n');
        if (GlobalPrevious != null) t.Append(GlobalPreviousWord).Append(GlobalPrevious).Append('\n');
        t.Append("changed: ").Append(Changed ? "yes" : "no").Append('\n');
        return t.ToString();
    }
    internal bool EngineElsewhere { get { return Elsewhere.Any(p => NvProfileTable.EngineExes.Contains(p.Key,StringComparer.OrdinalIgnoreCase)); } }
    internal int Code { get { return EngineElsewhere ? NvProfile.ElsewhereCode : 0; } }
}

internal sealed class NvRead {
    internal bool Present, Changed;
    internal DateTime At;
    internal string Engine = "missing";
    internal string Holder;
    internal readonly Dictionary<uint,ulong> Settings = new Dictionary<uint,ulong>();
    internal static NvRead Parse(string output) {
        NvRead r = null;
        var settings = new Dictionary<uint,ulong>();
        string engine = "missing", holder = null;
        bool present = false, changed = false;
        foreach (string raw in (output ?? "").Split('\n')) {
            string line = raw.Trim();
            if (line.StartsWith("profile: ",StringComparison.Ordinal)) { r = new NvRead(); present = line.Substring(9).Trim() != "none"; }
            else if (line.StartsWith("app: ",StringComparison.Ordinal)) { if (IsEngine(line.Substring(5))) engine = "in"; }
            else if (line.StartsWith("app-elsewhere: ",StringComparison.Ordinal)) {
                string rest = line.Substring(15);
                int cut = rest.IndexOf(" in \"",StringComparison.Ordinal);
                if (cut > 0 && IsEngine(rest.Substring(0,cut)) && engine != "in") { engine = "elsewhere"; holder = rest.Substring(cut + 5).TrimEnd('"'); }
            }
            else if (line.StartsWith("setting: ",StringComparison.Ordinal)) {
                var parts = line.Substring(9).Split(' ');
                ulong id, value;
                if (parts.Length >= 3 && parts[1] == "=" && Hex(parts[0],out id) && id <= UInt32.MaxValue && Hex(parts[2],out value)) settings[(uint)id] = value;
            }
            else if (line == "changed: yes") changed = true;
        }
        if (r == null) return null;
        r.Present = present; r.Engine = present || engine == "elsewhere" ? engine : "missing"; r.Holder = r.Engine == "elsewhere" ? holder : null; r.Changed = changed;
        foreach (var pair in settings) r.Settings[pair.Key] = pair.Value;
        return r;
    }
    static bool IsEngine(string name) { return NvProfileTable.EngineExes.Contains(name.Trim(),StringComparer.OrdinalIgnoreCase); }
    static bool Hex(string s,out ulong value) {
        s = (s ?? "").Trim();
        if (s.StartsWith("0x",StringComparison.OrdinalIgnoreCase)) s = s.Substring(2);
        return UInt64.TryParse(s,NumberStyles.AllowHexSpecifier,CultureInfo.InvariantCulture,out value) && s.Length > 0;
    }
    internal string Verdict(IEnumerable<NvSetting> wanted) {
        if (Engine == "elsewhere") return "elsewhere";
        if (!Present) return "missing";
        if (Engine != "in") return "engine";
        foreach (var s in wanted ?? new NvSetting[0]) { ulong v; if (!Settings.TryGetValue(s.Id,out v) || v != s.Value) return "stale"; }
        return "ok";
    }
    internal string Value(NvSetting s) { ulong v; return Settings.TryGetValue(s.Id,out v) ? Hexed(s,v) : "unset"; }
    internal static string Hexed(NvSetting s,ulong v) { return "0x" + v.ToString(s.Qword ? "X16" : "X8",CultureInfo.InvariantCulture); }
}

internal static class NvProfile {
    static List<string> Apps(IEnumerable<string> exes) {
        var all = new List<string>();
        foreach (var exe in NvProfileTable.EngineExes.Concat(exes ?? new string[0])) {
            var name = NvProfileTable.AppName(exe);
            if (name != null && !all.Contains(name,StringComparer.OrdinalIgnoreCase)) all.Add(name);
        }
        return all;
    }
    internal static NvReport Show(IDrs drs,IEnumerable<string> exes) {
        var r = new NvReport { Driver = drs.Driver };
        var profile = drs.FindProfile(NvProfileTable.ProfileName);
        r.Exists = profile != IntPtr.Zero;
        if (r.Exists) {
            r.Apps.AddRange(drs.Applications(profile));
            foreach (var pair in drs.OwnSettings(profile)) r.Settings[pair.Key] = pair.Value;
        }
        foreach (var app in Apps(exes)) {
            if (r.Apps.Contains(app,StringComparer.OrdinalIgnoreCase)) continue;
            bool predefined; IntPtr other;
            var owner = drs.OwnerOf(app,out predefined,out other);
            if (owner != null) r.Elsewhere.Add(new KeyValuePair<string,string>(app,owner));
        }
        NvGlobalCache.ReadBack(drs,r);
        return r;
    }
    internal static NvReport Apply(IDrs drs,IEnumerable<string> exes,IEnumerable<NvSetting> settings,bool take) { return Apply(drs,exes,settings,take,null); }
    internal static NvReport Apply(IDrs drs,IEnumerable<string> exes,IEnumerable<NvSetting> settings,bool take,NvGlobalOrder global) {
        var r = new NvReport { Driver = drs.Driver };
        var profile = drs.FindProfile(NvProfileTable.ProfileName);
        if (profile == IntPtr.Zero) { profile = drs.CreateProfile(NvProfileTable.ProfileName); r.Changed = true; }
        r.Exists = true;
        var have = drs.Applications(profile);
        foreach (var app in Apps(exes)) {
            if (have.Contains(app,StringComparer.OrdinalIgnoreCase)) continue;
            bool predefined; IntPtr other;
            var owner = drs.OwnerOf(app,out predefined,out other);
            if (owner != null && other != profile) {
                if (predefined || !take) { r.Elsewhere.Add(new KeyValuePair<string,string>(app,owner)); continue; }
                drs.RemoveApplication(other,app);
            }
            drs.AddApplication(profile,app); r.Changed = true;
        }
        var wanted = new Dictionary<uint,NvSetting>();
        foreach (var s in settings ?? new NvSetting[0]) wanted[s.Id] = s;
        var own = drs.OwnSettings(profile);
        foreach (var id in own.Keys.Where(id => !wanted.ContainsKey(id)).ToList()) { drs.Unset(profile,id); r.Changed = true; }
        foreach (var s in wanted.Values) {
            ulong current;
            if (own.TryGetValue(s.Id,out current) && current == s.Value) continue;
            drs.Set(profile,s.Id,s.Value,s.Qword); r.Changed = true;
        }
        if (global != null) NvGlobalCache.Run(drs,global,r);
        if (r.Changed) drs.Save();
        r.Apps.AddRange(drs.Applications(profile));
        foreach (var pair in drs.OwnSettings(profile)) r.Settings[pair.Key] = pair.Value;
        if (global != null) NvGlobalCache.ReadBack(drs,r);
        return r;
    }
    internal static NvReport Global(IDrs drs,NvGlobalOrder order) {
        var r = Show(drs,null);
        NvGlobalCache.Run(drs,order,r);
        if (r.Changed) drs.Save();
        NvGlobalCache.ReadBack(drs,r);
        return r;
    }
    internal static NvReport Remove(IDrs drs) {
        var r = new NvReport { Driver = drs.Driver };
        var profile = drs.FindProfile(NvProfileTable.ProfileName);
        if (profile != IntPtr.Zero) { drs.DeleteProfile(profile); drs.Save(); r.Changed = true; }
        return r;
    }
    internal static long? RamBytes;
    internal static ulong Heap = NvProfileTable.HeapOne;
    internal static IEnumerable<NvSetting> Recommended {
        get {
            return NvProfileTable.Settings.Where(s => s.Default).Select(s => s.Key == "shader-heap" && s.Value != Heap
                ? s.WithValue(Heap,"Shader heap address space (" + (Heap >> 30).ToString(CultureInfo.InvariantCulture) + " GiB)") : s);
        }
    }
    internal const int ElsewhereCode = 5;
}

internal sealed class NvGlobalOrder {
    internal bool Restore;
    internal ulong AtLeast;
    internal ulong? Previous;
    internal static NvGlobalOrder Parse(string text) {
        string t = (text ?? "").Trim();
        if (t.StartsWith("restore=",StringComparison.OrdinalIgnoreCase)) {
            ulong? previous;
            if (!NvGlobalCache.TryValue(t.Substring(8),out previous)) throw new FormatException(text);
            return new NvGlobalOrder { Restore = true, Previous = previous };
        }
        ulong mib;
        if (!UInt64.TryParse(t,NumberStyles.None,CultureInfo.InvariantCulture,out mib) || mib == 0 || mib >= NvGlobalCache.Unlimited) throw new FormatException(text);
        return new NvGlobalOrder { AtLeast = mib };
    }
}

internal static class NvGlobalCache {
    internal const uint Id = 0x00AC8497;
    internal const ulong Wanted = 0x2800;
    internal const ulong Unlimited = 0xFFFFFFFF;
    internal const string Option = "--global-cache";
    internal static string RaiseOrder { get { return Wanted.ToString(CultureInfo.InvariantCulture); } }
    internal static string RestoreOrder(string previous) { return "restore=" + previous; }
    internal static bool Enough(ulong? value,ulong wanted) { return value.HasValue && (value.Value == Unlimited || value.Value >= wanted); }
    internal static bool Below(string text) { ulong? v; return TryValue(text,out v) && !Enough(v,Wanted); }
    internal static string Text(ulong? value) { return value.HasValue ? "0x" + value.Value.ToString("X8",CultureInfo.InvariantCulture) : "none"; }
    internal static bool TryValue(string text,out ulong? value) {
        value = null;
        string t = (text ?? "").Trim();
        if (t == "none") return true;
        if (!t.StartsWith("0x",StringComparison.OrdinalIgnoreCase) || t.Length < 3 || t.Length > 10) return false;
        uint v;
        if (!UInt32.TryParse(t.Substring(2),NumberStyles.AllowHexSpecifier,CultureInfo.InvariantCulture,out v)) return false;
        value = v;
        return true;
    }
    internal static bool Valid(string text) { ulong? v; return TryValue(text,out v); }
    internal static void Run(IDrs drs,NvGlobalOrder order,NvReport r) {
        try {
            if (order.Restore) {
                if (drs.GlobalOwnSetting(Id) != Wanted) { r.GlobalAction = "kept"; return; }
                if (order.Previous.HasValue) drs.SetGlobal(Id,order.Previous.Value,false); else drs.UnsetGlobal(Id);
                r.GlobalAction = "restored"; r.Changed = true;
                return;
            }
            if (Enough(drs.GlobalSetting(Id),order.AtLeast)) { r.GlobalAction = "enough"; return; }
            string previous = Text(drs.GlobalOwnSetting(Id));
            drs.SetGlobal(Id,order.AtLeast,false);
            r.GlobalAction = "raised"; r.GlobalPrevious = previous; r.Changed = true;
        } catch (NvException e) {
            if (e.NeedsAdmin) throw;
            r.GlobalAction = "failed";
        }
    }
    internal static void ReadBack(IDrs drs,NvReport r) {
        try { r.Global = drs.GlobalSetting(Id); r.GlobalRead = true; } catch (NvException) {}
    }
}

internal sealed class NvApi : IDrs {
    const int Unicode = 2048 * 2, Union = 4100;
    const int SettingSize = 4 + Unicode + 5 * 4 + 2 * Union, AppSize = 8 + 3 * Unicode, ProfileSize = 4 + Unicode + 4 * 4;
    const int SettingId = 4 + Unicode, SettingType = SettingId + 4, SettingLocation = SettingType + 4, SettingCurrent = SettingLocation + 3 * 4 + Union;
    static uint Version(int size,int version) { return (uint)size | ((uint)version << 16); }

    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    [DllImport("nvapi64.dll",EntryPoint = "nvapi_QueryInterface",CallingConvention = CallingConvention.Cdecl)]
    static extern IntPtr QueryInterface(uint id);

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int Plain();
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int DriverVersion(out uint version,[MarshalAs(UnmanagedType.LPStr)] StringBuilder branch);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int OutHandle(out IntPtr handle);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int Session(IntPtr session);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int CreateProfileFn(IntPtr session,IntPtr info,out IntPtr profile);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int ProfileFn(IntPtr session,IntPtr profile);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int FindProfileFn(IntPtr session,[MarshalAs(UnmanagedType.LPWStr)] string name,out IntPtr profile);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int ProfileInfoFn(IntPtr session,IntPtr profile,IntPtr info);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int EnumFn(IntPtr session,IntPtr profile,uint start,ref uint count,IntPtr items);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int FindAppFn(IntPtr session,[MarshalAs(UnmanagedType.LPWStr)] string app,out IntPtr profile,IntPtr info);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int DeleteAppFn(IntPtr session,IntPtr profile,[MarshalAs(UnmanagedType.LPWStr)] string app);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int GetSettingFn(IntPtr session,IntPtr profile,uint id,IntPtr setting);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int DeleteSettingFn(IntPtr session,IntPtr profile,uint id);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int OutProfileFn(IntPtr session,out IntPtr profile);

    static T Fn<T>(uint id) where T : class {
        IntPtr p = QueryInterface(id);
        if (p == IntPtr.Zero) throw new NvException("nvapi_QueryInterface 0x" + id.ToString("X8",CultureInfo.InvariantCulture),-3);
        return Marshal.GetDelegateForFunctionPointer(p,typeof(T)) as T;
    }
    static void Check(int status,string what) { if (status != 0) throw new NvException(what,status); }

    IntPtr session;
    readonly string driver;
    public string Driver { get { return driver; } }

    internal NvApi() {
        try { Check(Fn<Plain>(0x0150E828)(),"NvAPI_Initialize"); }
        catch (DllNotFoundException) { throw new NvException("nvapi64.dll",NvException.LibraryNotFound); }
        catch (EntryPointNotFoundException) { throw new NvException("nvapi64.dll",NvException.LibraryNotFound); }
        catch (BadImageFormatException) { throw new NvException("nvapi64.dll",NvException.LibraryNotFound); }
        try {
            uint version; var branch = new StringBuilder(64);
            if (Fn<DriverVersion>(0x2926AAAD)(out version,branch) == 0)
                driver = (version / 100).ToString(CultureInfo.InvariantCulture) + "." + (version % 100).ToString("00",CultureInfo.InvariantCulture) + " " + branch;
        } catch (NvException) {}
        Check(Fn<OutHandle>(0x0694D52E)(out session),"NvAPI_DRS_CreateSession");
        Check(Fn<Session>(0x375DBD6B)(session),"NvAPI_DRS_LoadSettings");
    }
    public void Dispose() {
        if (session != IntPtr.Zero) { try { Fn<Session>(0xDAD9CFF8)(session); } catch (NvException) {} session = IntPtr.Zero; }
    }
    static IntPtr Buffer(int size,uint version) {
        IntPtr p = Marshal.AllocHGlobal(size);
        for (int i = 0; i < size; i += 4) Marshal.WriteInt32(p,i,0);
        Marshal.WriteInt32(p,0,(int)version);
        return p;
    }
    static void WriteText(IntPtr p,int offset,string text) {
        var chars = (text ?? "").ToCharArray();
        int n = Math.Min(chars.Length,2047);
        Marshal.Copy(chars,0,p + offset,n);
        Marshal.WriteInt16(p,offset + 2 * n,0);
    }
    static string ReadText(IntPtr p,int offset) { return Marshal.PtrToStringUni(p + offset); }

    public IntPtr FindProfile(string name) {
        IntPtr profile;
        int status = Fn<FindProfileFn>(0x7E4A9A0B)(session,name,out profile);
        if (status == NvException.ProfileNotFound) return IntPtr.Zero;
        Check(status,"NvAPI_DRS_FindProfileByName");
        return profile;
    }
    public IntPtr CreateProfile(string name) {
        IntPtr info = Buffer(ProfileSize,Version(ProfileSize,1)), profile;
        try {
            WriteText(info,4,name);
            Check(Fn<CreateProfileFn>(0xCC176068)(session,info,out profile),"NvAPI_DRS_CreateProfile");
            return profile;
        } finally { Marshal.FreeHGlobal(info); }
    }
    public void DeleteProfile(IntPtr profile) { Check(Fn<ProfileFn>(0x17093206)(session,profile),"NvAPI_DRS_DeleteProfile"); }
    public List<string> Applications(IntPtr profile) {
        var list = new List<string>();
        const int batch = 32;
        IntPtr items = Marshal.AllocHGlobal(AppSize * batch);
        try {
            for (uint start = 0; ; ) {
                for (int i = 0; i < batch; i++) {
                    for (int b = 0; b < AppSize; b += 4) Marshal.WriteInt32(items,i * AppSize + b,0);
                    Marshal.WriteInt32(items,i * AppSize,(int)Version(AppSize,1));
                }
                uint count = batch;
                int status = Fn<EnumFn>(0x7FA2173A)(session,profile,start,ref count,items);
                if (status == NvException.EndEnumeration) break;
                Check(status,"NvAPI_DRS_EnumApplications");
                for (int i = 0; i < count; i++) list.Add(ReadText(items,i * AppSize + 8));
                if (count < batch) break;
                start += count;
            }
        } finally { Marshal.FreeHGlobal(items); }
        return list;
    }
    public string OwnerOf(string app,out bool predefined,out IntPtr profile) {
        predefined = false;
        IntPtr info = Buffer(AppSize,Version(AppSize,1));
        try {
            int status = Fn<FindAppFn>(0xEEE566B2)(session,app,out profile,info);
            if (status == NvException.ExecutableNotFound) { profile = IntPtr.Zero; return null; }
            Check(status,"NvAPI_DRS_FindApplicationByName");
        } finally { Marshal.FreeHGlobal(info); }
        IntPtr details = Buffer(ProfileSize,Version(ProfileSize,1));
        try {
            Check(Fn<ProfileInfoFn>(0x61CD6FD6)(session,profile,details),"NvAPI_DRS_GetProfileInfo");
            predefined = Marshal.ReadInt32(details,4 + Unicode + 4) != 0;
            return ReadText(details,4);
        } finally { Marshal.FreeHGlobal(details); }
    }
    public void AddApplication(IntPtr profile,string app) {
        IntPtr info = Buffer(AppSize,Version(AppSize,1));
        try {
            WriteText(info,8,app);
            Check(Fn<ProfileInfoFn>(0x4347A9DE)(session,profile,info),"NvAPI_DRS_CreateApplication");
        } finally { Marshal.FreeHGlobal(info); }
    }
    public void RemoveApplication(IntPtr profile,string app) { Check(Fn<DeleteAppFn>(0x2C694BC6)(session,profile,app),"NvAPI_DRS_DeleteApplication"); }
    public Dictionary<uint,ulong> OwnSettings(IntPtr profile) {
        var found = new Dictionary<uint,ulong>();
        const int batch = 16;
        IntPtr items = Marshal.AllocHGlobal(SettingSize * batch);
        try {
            for (uint start = 0; ; ) {
                for (int i = 0; i < batch; i++) {
                    for (int b = 0; b < SettingSize; b += 4) Marshal.WriteInt32(items,i * SettingSize + b,0);
                    Marshal.WriteInt32(items,i * SettingSize,(int)Version(SettingSize,1));
                }
                uint count = batch;
                int status = Fn<EnumFn>(0xAE3039DA)(session,profile,start,ref count,items);
                if (status == NvException.EndEnumeration) break;
                Check(status,"NvAPI_DRS_EnumSettings");
                for (int i = 0; i < count; i++) {
                    IntPtr s = items + i * SettingSize;
                    if (Marshal.ReadInt32(s,SettingLocation) != 0) continue;
                    int type = Marshal.ReadInt32(s,SettingType);
                    if (type != 0 && type != 4) continue;
                    found[(uint)Marshal.ReadInt32(s,SettingId)] = type == 4 ? (ulong)Marshal.ReadInt64(s,SettingCurrent) : (uint)Marshal.ReadInt32(s,SettingCurrent);
                }
                if (count < batch) break;
                start += count;
            }
        } finally { Marshal.FreeHGlobal(items); }
        return found;
    }
    public void Set(IntPtr profile,uint id,ulong value,bool qword) {
        IntPtr s = Buffer(SettingSize,Version(SettingSize,1));
        try {
            Marshal.WriteInt32(s,SettingId,(int)id);
            Marshal.WriteInt32(s,SettingType,qword ? 4 : 0);
            Marshal.WriteInt32(s,SettingLocation,0);
            if (qword) Marshal.WriteInt64(s,SettingCurrent,(long)value); else Marshal.WriteInt32(s,SettingCurrent,(int)(uint)value);
            Check(Fn<ProfileInfoFn>(0x577DD202)(session,profile,s),"NvAPI_DRS_SetSetting 0x" + id.ToString("X8",CultureInfo.InvariantCulture));
        } finally { Marshal.FreeHGlobal(s); }
    }
    public void Unset(IntPtr profile,uint id) {
        int status = Fn<DeleteSettingFn>(0xE4A26362)(session,profile,id);
        if (status != NvException.SettingNotFound) Check(status,"NvAPI_DRS_DeleteProfileSetting");
    }
    public void Save() { Check(Fn<Session>(0xFCBC7E14)(session),"NvAPI_DRS_SaveSettings"); }
    IntPtr GlobalProfile() {
        IntPtr profile;
        Check(Fn<OutProfileFn>(0x617BFF9F)(session,out profile),"NvAPI_DRS_GetCurrentGlobalProfile");
        return profile;
    }
    ulong? ReadGlobal(uint id,out bool own) {
        own = false;
        IntPtr profile = GlobalProfile();
        IntPtr s = Buffer(SettingSize,Version(SettingSize,1));
        try {
            int status = Fn<GetSettingFn>(0x73BF8338)(session,profile,id,s);
            if (status == NvException.SettingNotFound) return null;
            Check(status,"NvAPI_DRS_GetSetting 0x" + id.ToString("X8",CultureInfo.InvariantCulture));
            own = Marshal.ReadInt32(s,SettingLocation) == 0 && Marshal.ReadInt32(s,SettingLocation + 4) == 0;
            return Marshal.ReadInt32(s,SettingType) == 4 ? (ulong)Marshal.ReadInt64(s,SettingCurrent) : (uint)Marshal.ReadInt32(s,SettingCurrent);
        } finally { Marshal.FreeHGlobal(s); }
    }
    public ulong? GlobalSetting(uint id) { bool own; return ReadGlobal(id,out own); }
    public ulong? GlobalOwnSetting(uint id) { bool own; ulong? value = ReadGlobal(id,out own); return own ? value : null; }
    public void SetGlobal(uint id,ulong value,bool qword) { Set(GlobalProfile(),id,value,qword); }
    public void UnsetGlobal(uint id) { Unset(GlobalProfile(),id); }
}

internal sealed class FakeDrs : IDrs {
    internal sealed class Profile { internal string Name; internal bool Predefined = false; internal List<string> Apps = new List<string>(); internal Dictionary<uint,ulong> Settings = new Dictionary<uint,ulong>(); }
    internal readonly List<Profile> Profiles = new List<Profile>();
    internal int Saves;
    internal bool Admin = true;
    public string Driver { get { return "999.99 test"; } }
    IntPtr Handle(Profile p) { return p == null ? IntPtr.Zero : new IntPtr(Profiles.IndexOf(p) + 1); }
    Profile Of(IntPtr h) { int i = h.ToInt32() - 1; if (i < 0 || i >= Profiles.Count || Profiles[i] == null) throw new NvException("handle",-8); return Profiles[i]; }
    public IntPtr FindProfile(string name) { return Handle(Profiles.FirstOrDefault(p => p != null && String.Equals(p.Name,name,StringComparison.OrdinalIgnoreCase))); }
    public IntPtr CreateProfile(string name) {
        if (FindProfile(name) != IntPtr.Zero) throw new NvException("NvAPI_DRS_CreateProfile",-164);
        var p = new Profile { Name = name }; Profiles.Add(p); return Handle(p);
    }
    public void DeleteProfile(IntPtr profile) { var p = Of(profile); if (p.Predefined) throw new NvException("NvAPI_DRS_DeleteProfile",-5); Profiles[Profiles.IndexOf(p)] = null; }
    public List<string> Applications(IntPtr profile) { return new List<string>(Of(profile).Apps); }
    public string OwnerOf(string app,out bool predefined,out IntPtr profile) {
        var p = Profiles.FirstOrDefault(x => x != null && x.Apps.Contains(app,StringComparer.OrdinalIgnoreCase));
        predefined = p != null && p.Predefined; profile = Handle(p);
        return p == null ? null : p.Name;
    }
    public void AddApplication(IntPtr profile,string app) {
        bool predefined; IntPtr other;
        if (OwnerOf(app,out predefined,out other) != null) throw new NvException("NvAPI_DRS_CreateApplication",NvException.ExecutableInUse);
        Of(profile).Apps.Add(app);
    }
    public void RemoveApplication(IntPtr profile,string app) {
        if (Of(profile).Apps.RemoveAll(a => String.Equals(a,app,StringComparison.OrdinalIgnoreCase)) == 0) throw new NvException("NvAPI_DRS_DeleteApplication",NvException.ExecutableNotFound);
    }
    public Dictionary<uint,ulong> OwnSettings(IntPtr profile) { return new Dictionary<uint,ulong>(Of(profile).Settings); }
    public void Set(IntPtr profile,uint id,ulong value,bool qword) { if (!qword && value > UInt32.MaxValue) throw new NvException("set",-5); Of(profile).Settings[id] = value; }
    public void Unset(IntPtr profile,uint id) { Of(profile).Settings.Remove(id); }
    public void Save() { if (!Admin) throw new NvException("NvAPI_DRS_SaveSettings",NvException.UserPrivilege); Saves++; }
    internal readonly Dictionary<uint,ulong> Global = new Dictionary<uint,ulong>(), GlobalDefault = new Dictionary<uint,ulong>();
    public ulong? GlobalSetting(uint id) { ulong v; return Global.TryGetValue(id,out v) || GlobalDefault.TryGetValue(id,out v) ? v : (ulong?)null; }
    public ulong? GlobalOwnSetting(uint id) { ulong v; return Global.TryGetValue(id,out v) ? v : (ulong?)null; }
    public void SetGlobal(uint id,ulong value,bool qword) { if (!qword && value > UInt32.MaxValue) throw new NvException("set",-5); Global[id] = value; }
    public void UnsetGlobal(uint id) { Global.Remove(id); }
    public void Dispose() {}
}
}
