// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;

namespace Kelvaroq {
internal static class NvHeap {
    internal const string Switch = "KELVAROQ_NV_SHADER_HEAP";
    internal static readonly string[] Choices = { "auto", "1", "2" };
    internal static bool Enabled {
        get { return Environment.GetEnvironmentVariable(Switch) != "0" && !EngineSwitches.OffForLauncher(Switch,Engine.Folder); }
    }
    internal static string Valid(string choice) { return Array.IndexOf(Choices,choice) >= 0 ? choice : "auto"; }
    internal static ulong Value(string choice,long? vram) { return NvProfileTable.HeapFor(Valid(choice),Enabled,vram); }
}
}
