// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;

namespace Kelvaroq {

internal static class StartupRepairChecks {
    static void Require(bool ok,string detail) {
        if (!ok) throw new InvalidOperationException("startupRepair: " + detail);
    }
    internal static void Run(string root) {
        string install = Directory.CreateDirectory(Path.Combine(root,"repair-package")).FullName;
        string folder = Directory.CreateDirectory(Path.Combine(install,@"native\shader-replace")).FullName;
        string inventory = Path.Combine(install,UpdateManifest.FileList);
        string second = Path.Combine(folder,"second.dxil");
        File.WriteAllBytes(Path.Combine(folder,"first.dxil"),new byte[]{1});
        File.WriteAllBytes(Path.Combine(folder,"extra.dxil"),new byte[0]);
        Require(StartupRepair.Check(install) == null,"legacy package");
        File.WriteAllText(inventory,"{");
        Require(StartupRepair.Check(install) == null,"incomplete inventory");
        File.WriteAllText(inventory,Files.Json.Serialize(new { format = 1, files = new[] {
            "native/shader-replace/FIRST.DXIL","native/shader-replace/first.dxil",
            "native/shader-replace/../outside.dxil","native/shader-replace/diagnostics/debug.dxil",
            "native/shader-replace/metadata.views","optional/tool.dxil" } }));
        Require(StartupRepair.Check(install) == null,"scope and case");
        string contents = Files.Json.Serialize(new { format = 1, files = new[] {
            "native/shader-replace/first.dxil","native/shader-replace/second.dxil" } });
        File.WriteAllText(inventory,contents);
        var missing = StartupRepair.Check(install);
        Require(missing != null && missing.Message == "engineShadersMissing"
            && (string)missing.Args[0] == second,"missing declared shader");
        foreach (string lang in new[]{"fr","en"}) {
            string text = new Locale(lang).Error(missing);
            Require(text.Contains(second) && !text.Contains("{0}"),lang + " filename");
        }
        Console.WriteLine("startupRepair: inventory, scope, missing file, fr and en");
        try {
            Environment.SetEnvironmentVariable(StartupRepair.Switch,"0");
            Require(StartupRepair.Check(install) == null,"disabled");
        } finally { Environment.SetEnvironmentVariable(StartupRepair.Switch,null); }
        File.WriteAllBytes(second,new byte[0]);
        Require(StartupRepair.Check(install) != null,"empty declared shader");
        File.WriteAllBytes(second,new byte[]{1});
        Require(StartupRepair.Check(install) == null,"repaired package");
        Require(File.ReadAllText(inventory) == contents,"inventory unchanged");
        using (var stream = File.OpenWrite(inventory)) stream.SetLength(2 * 1024 * 1024 + 1);
        File.Delete(second);
        Require(StartupRepair.Check(install) == null,"oversized inventory");
        Console.WriteLine("startupRepair: disabled, empty file, repaired, size limit");
    }
}
}
