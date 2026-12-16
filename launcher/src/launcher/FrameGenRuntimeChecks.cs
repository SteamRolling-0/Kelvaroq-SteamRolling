// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;

namespace Kelvaroq {
internal static class FrameGenRuntimeChecks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("fgRuntime: " + what); }
    static Gpu Card(string name) { return new Gpu { name = name, vendor = 0x10de, vram = 16L << 30, fl12 = true }; }
    static FrameGen Engine(string dlss) {
        return FrameGen.From(Files.Json.Deserialize<Dictionary<string,object>>("{\"format\":\"kelvaroq-capabilities\",\"version\":1,"
            + "\"card\":{\"tier\":\"rtx50\",\"video_memory_mb\":16384},\"frame_generation\":{\"generators\":{\"dlss\":{" + dlss + "},"
            + "\"fsr\":{\"available\":true,\"reason\":null,\"reason_id\":null,\"multipliers\":{\"2x\":{\"accepted\":true}}}}}}"));
    }
    internal static void Run() {
        var rtx50 = Card("NVIDIA GeForce RTX 5080");
        var rtx40 = Card("NVIDIA GeForce RTX 4080");
        Need(rtx50.RtxSeries == 50 && rtx40.RtxSeries == 40,"the cards' series");

        var f = FrameGen.For(rtx50,true,"high",5);
        Need(f.Locked("5x","dlss") == null && f.Locked("6x","dlss") == null,"x5 and x6 offered where the runtime generates five");
        f = FrameGen.For(rtx50,true,"high",4);
        Need(f.Locked("5x","dlss") == null && f.Locked("6x","dlss") == "fgNotOffered","x5 offered and x6 refused where it generates four");
        f = FrameGen.For(rtx50,true,"high",3);
        Need(f.Locked("5x","dlss") == "fgNotOffered" && f.Locked("6x","dlss") == "fgNotOffered","both refused where it generates three");
        f = FrameGen.For(rtx50,true,"high");
        Need(f.Locked("5x","dlss") == "fgAfterGame" && f.Locked("6x","dlss") == "fgAfterGame","both known after a first game where nothing told it");
        Need(f.Accepts["dlss"].SetEquals(new[]{"2x","3x","4x"}),"x2 to x4 as before on an RTX 50");
        Need(FrameGen.For(rtx40,true,"high",5).Locked("5x","dlss") == null,"an RTX 40 whose runtime generates five offers x5");
        Need(FrameGen.For(rtx40,true,"high",1).Locked("5x","dlss") != null,"an RTX 40 whose runtime generates one refuses x5");

        f = Engine("\"available\":true,\"reason\":null,\"reason_id\":null,\"runtime_max_generated\":5,\"multipliers\":{"
            + "\"2x\":{\"accepted\":true},\"5x\":{\"accepted\":true},\"6x\":{\"accepted\":true}}");
        Need(f != null && f.RuntimeMost == 5 && f.Locked("5x","dlss") == null && f.Locked("6x","dlss") == null,"the engine's x5 and x6 offered");
        f = Engine("\"available\":true,\"reason\":null,\"reason_id\":null,\"runtime_max_generated\":3,\"multipliers\":{"
            + "\"2x\":{\"accepted\":true},\"5x\":{\"accepted\":false,\"reason\":\"NGX generates 3\"},\"6x\":{\"accepted\":false}}");
        Need(f != null && f.Locked("5x","dlss") == "fgNotOffered" && f.Locked("6x","dlss") == "fgNotOffered","the engine's refusal of x5 and x6 kept");
        f = Engine("\"available\":false,\"reason\":\"hardware-accelerated GPU scheduling is off\",\"reason_id\":\"hags_off\","
            + "\"runtime_max_generated\":5,\"multipliers\":{}");
        Need(f != null && f.Accepts["dlss"].Contains("5x") && f.Locked("5x","dlss") == "fgNeedsHags","x5 waits for the scheduler where the runtime generates five");
        f = Engine("\"available\":false,\"reason\":\"hardware-accelerated GPU scheduling is off\",\"reason_id\":\"hags_off\","
            + "\"runtime_max_generated\":1,\"multipliers\":{}");
        Need(f != null && !f.Accepts["dlss"].Contains("5x") && f.Locked("5x","dlss") == "fgNotOffered","x5 refused where the runtime generates one");
        Console.WriteLine("fgRuntime: x5 and x6 by DLSS where the official runtime generates four and five pictures, refused where it says fewer,"
            + " known after a first game otherwise, on any card; the engine's word after a game");
    }
}
}
