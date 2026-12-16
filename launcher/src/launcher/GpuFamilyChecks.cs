// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;

namespace Kelvaroq {
internal static class GpuFamilyChecks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("rtx series: " + what); }
    static void Is(int got,int want,string what) { Need(got == want,what + ": " + got + ", not " + want); }
    internal static void Run() {
        var names = new object[] {
            "Quadro RTX 4000", 20, 0x1EB1,
            "Quadro RTX 5000 with Max-Q Design", 20, 0x1EB5,
            "Quadro RTX 8000", 20, 0x1E30,
            "NVIDIA RTX A4000", 30, 0x24B0,
            "NVIDIA RTX A2000 12GB", 30, 0x2571,
            "NVIDIA RTX 4000 Ada Generation", 40, 0x27B2,
            "NVIDIA RTX 2000 Ada Generation", 40, 0x28B0,
            "NVIDIA RTX 5000 Ada Generation", 40, 0x26B2,
            "NVIDIA RTX PRO 6000 Blackwell", 50, 0x2BB1,
            "NVIDIA RTX PRO 6000 Blackwell Workstation Edition", 50, 0x2BB1,
            "NVIDIA GeForce RTX 4070", 40, 0x2786,
            "NVIDIA GeForce RTX 2060", 20, 0x1F08,
            "NVIDIA GeForce RTX 2070", 20, 0x1F02,
            "NVIDIA GeForce RTX 3080 Ti Laptop GPU", 30, 0x2420,
            "NVIDIA GeForce RTX 5090", 50, 0x2B85,
            "NVIDIA GeForce RTX 5070 Ti", 50, 0x2C05,
        };
        for (int i = 0; i < names.Length; i += 3) {
            string name = (string)names[i]; int want = (int)names[i + 1], device = (int)names[i + 2];
            Is(GpuFamily.OfName(name),want,"the name " + name);
            Is(GpuFamily.OfDevice(device),want,"the PCI id " + device.ToString("X4") + " (" + name + ")");
            Is(GpuFamily.Series(0,null,name),want,name + " by its name alone");
            Is(GpuFamily.Series(0,device,name),want,name + " by its PCI id");
        }
        Is(GpuFamily.OfName("NVIDIA RTX PRO 4000"),0,"an RTX PRO without its generation");
        Is(GpuFamily.Series(0,null,"NVIDIA RTX PRO 4000"),20,"unknown: RTX 20");
        Is(GpuFamily.Series(0,0x3A00,"NVIDIA TITAN RTX"),20,"an id past the table and a name without a number: RTX 20");
        Is(GpuFamily.OfDevice(0x2330),0,"Hopper (no RTX)");
        Is(GpuFamily.OfDevice(0),0,"no id");
        Is(GpuFamily.Series(0,0x1EB1,"NVIDIA GeForce RTX 4070"),20,"the PCI id before the name");
        Is(GpuFamily.Series(20,0x2786,"NVIDIA GeForce RTX 4070"),20,"the engine's tier before the PCI id");
        Is(GpuFamily.Series(50,null,"NVIDIA RTX PRO 4000"),50,"the engine's tier for a name that says nothing");
        Is(GpuFamily.Series(0,0x2786,"NVIDIA RTX PRO 4000"),40,"an unknown name placed by its PCI id");
        Is(GpuFamily.OfTier("rtx20"),20,"rtx20"); Is(GpuFamily.OfTier("rtx50"),50,"rtx50");
        foreach (string other in new[] { "nvidia", "amd", "intel", "unknown", "rtx", "rtxa", null }) Is(GpuFamily.OfTier(other),0,"tier " + (other ?? "null"));
    }
}
}
