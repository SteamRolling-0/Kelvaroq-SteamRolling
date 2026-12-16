// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading.Tasks;

namespace Kelvaroq {
internal static class NvidiaFiles {
    internal const string Switch = "KELVAROQ_NVIDIA_FILE_CHECK";
    internal const string Dlss = "nvngx_dlss.dll", RayReconstruction = "nvngx_dlssd.dll", FrameGeneration = "nvngx_dlssg.dll", FrameWarp = "nvngx_latewarp.dll";
    internal const string NgxSubject = "CN=NVIDIA Corporation, OU=1005bk6, O=NVIDIA Corporation, L=Santa Clara, S=California, C=US";
    internal const string NgxThumbprint = "7B7B0B6697AFB438CF6F65A155F00E86676FB186";
    internal const string StreamlineSubject = "CN=NVIDIA Corporation, OU=2008B9F, O=NVIDIA Corporation, L=Santa Clara, S=California, C=US";
    internal const string StreamlineThumbprint = "B66776FC8E70C58ED98199E8391264C827AAC534";

    internal enum State { Unknown, Verified, Missing, Modified, SignatureInvalid }

    internal sealed class Pin {
        internal readonly string Name, Sha256, Subject, Thumbprint;
        internal readonly long Size;
        internal Pin(string name,long size,string sha256,string subject,string thumbprint) {
            Name = name; Size = size; Sha256 = sha256; Subject = subject; Thumbprint = thumbprint;
        }
    }

    internal static readonly Pin[] Table = {
        new Pin(Dlss,58956912,"d00b5b0ab29c3ca101b70c3a5ecb3a01b7ef33766a3383a28a18623083e6123e",NgxSubject,NgxThumbprint),
        new Pin(RayReconstruction,48343664,"b49435ae346f227feafe7bbe937d88277ea0ee7323975ec06488f377fdb46cee",NgxSubject,NgxThumbprint),
        new Pin(FrameGeneration,7506544,"8d59d49b36410dd6b62fef2503a5871d347415bd85d943fa0848563a95dd50c7",NgxSubject,NgxThumbprint),
        new Pin(FrameWarp,931952,"4cd075c1602458f731480db39c8c84965fb15c36e77c5ecc3304a6c199a893d2",NgxSubject,NgxThumbprint),
        new Pin("sl.common.dll",843904,"38eea3b4209afc455636ea372b5933d65fcc13becec6c84d101dcfc4d8648f75",StreamlineSubject,StreamlineThumbprint),
        new Pin("sl.dlss_g.dll",637056,"3ed9538df724993bea8a050195a6a78b9c8c8a566d5b05ade477aab3c390e90f",StreamlineSubject,StreamlineThumbprint),
        new Pin("sl.interposer.dll",652928,"b1d7395aebd7b9722841d64dcf7433680020b6a8e421f851c16d5ba0c2182edf",StreamlineSubject,StreamlineThumbprint),
        new Pin("sl.pcl.dll",360064,"5698c38e722318681f215c9fe68e45b9bedd51378acc699d8eee26e961e57770",StreamlineSubject,StreamlineThumbprint),
        new Pin("sl.reflex.dll",388736,"443577e869352436ff7ec8f4d9c90418d3e95368436ce219261e0f4f07a38122",StreamlineSubject,StreamlineThumbprint),
    };

    internal static bool Enabled { get { return Product.Enabled(Switch); } }
    internal static string Folder(string engine) { return Path.Combine(engine,"streamline"); }
    internal static Pin Of(string name) { return Table.FirstOrDefault(p => String.Equals(p.Name,name,StringComparison.OrdinalIgnoreCase)); }

    internal static State Check(Pin pin,string path,Func<string,Authenticode.SignedBy> signer) {
        if (!File.Exists(path)) return State.Missing;
        var signed = signer(path);
        if (signed != null && signed.Subject != pin.Subject) return State.SignatureInvalid;
        if (new FileInfo(path).Length != pin.Size || !String.Equals(Updater.HashFile(path),pin.Sha256,StringComparison.OrdinalIgnoreCase)) return State.Modified;
        return signed == null || !String.Equals(signed.Thumbprint,pin.Thumbprint,StringComparison.OrdinalIgnoreCase) ? State.SignatureInvalid : State.Verified;
    }

    internal static string SentenceKey(State state) {
        switch (state) {
            case State.Missing: return "nvidiaFileMissing";
            case State.Modified: return "nvidiaFileChanged";
            case State.SignatureInvalid: return "nvidiaFileUnsigned";
            default: return null;
        }
    }

    sealed class Seen { internal long Size; internal DateTime Written; internal State State; }
    static readonly object Gate = new object();
    static readonly Dictionary<string,Seen> Memo = new Dictionary<string,Seen>(StringComparer.OrdinalIgnoreCase);
    static readonly HashSet<string> Pending = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
    internal static readonly Dictionary<string,State> Imposed = new Dictionary<string,State>(StringComparer.OrdinalIgnoreCase);
    internal static event Action Changed;

    internal static State Known(string folder,string name) {
        if (!Enabled) return State.Unknown;
        State imposed;
        lock (Gate) if (Imposed.TryGetValue(name,out imposed)) return imposed;
        var pin = Of(name);
        if (pin == null) return State.Unknown;
        string path = Path.Combine(folder,pin.Name);
        Seen seen;
        try {
            var file = new FileInfo(path);
            if (!file.Exists) return State.Missing;
            lock (Gate) {
                if (Memo.TryGetValue(path,out seen) && seen.Size == file.Length && seen.Written == file.LastWriteTimeUtc) return seen.State;
                if (!Pending.Add(path)) return State.Unknown;
            }
        } catch (Exception e) { if (!Diagnostics.Unavailable(e) && !(e is ArgumentException)) throw; return State.Unknown; }
        Task.Run(delegate {
            State before = seen == null ? State.Unknown : seen.State, now = State.Unknown;
            try { now = Verify(folder,pin.Name); }
            finally { lock (Gate) Pending.Remove(path); }
            var changed = Changed;
            if (changed != null && (now == State.Missing || now == State.Modified || now == State.SignatureInvalid || (before != State.Unknown && before != now))) changed();
        });
        return State.Unknown;
    }

    internal static State Verify(string folder,string name) {
        var pin = Of(name);
        if (pin == null) return State.Unknown;
        string path = Path.Combine(folder,pin.Name);
        try {
            var file = new FileInfo(path);
            if (!file.Exists) return State.Missing;
            long size = file.Length; DateTime written = file.LastWriteTimeUtc;
            State state = Check(pin,path,Authenticode.Certificate);
            lock (Gate) Memo[path] = new Seen { Size = size, Written = written, State = state };
            return state;
        } catch (Exception e) { if (!Diagnostics.Unavailable(e) && !(e is ArgumentException)) throw; return State.Unknown; }
    }

    internal static void Forget() { lock (Gate) { Memo.Clear(); Pending.Clear(); Imposed.Clear(); } }
}
}
