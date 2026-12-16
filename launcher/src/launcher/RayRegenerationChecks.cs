// SPDX-License-Identifier: GPL-3.0-or-later

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    static Hardware RegenerationHardware() {
        var sample = Hardware.Sample();
        var gpu = sample.gpus[0];
        gpu.name = "AMD Radeon RX 9070 XT";
        gpu.vendor = 0x1002; gpu.device = 0x7550; gpu.sm66 = true; gpu.dxr = 11;
        gpu.vram = 16L << 30;
        return sample;
    }

    static Dictionary<string,object> RegenerationCapabilities() {
        var caps = Demo.GameCaps("amd",16384,"4.1.2");
        caps["measured_with"] = new Dictionary<string,object> {
            {"ray_regeneration",new Dictionary<string,object> {
                {"device_id",0x7550},{"version","1.2.1"},{"available",true},{"running",false}
            }}
        };
        return caps;
    }

    void RegenerationDemo(bool rt) {
        hardware = RegenerationHardware();
        current = prefs.library[0]; page = "details"; detailsTab = "settings"; gamePage = 1;
        demoGraphics = GraphicsSettings.Defaults();
        demoGraphics.Upscaler = "fsr"; demoGraphics.DlssMode = "quality";
        demoGraphics.RayTracingMode = rt ? "dxr" : "off";
        demoGraphics.RayRegeneration = rt;
        demoCapabilities = RegenerationCapabilities();
    }

    void SharedRegenerationChecks(string path,Action<bool,string> need) {
        hardware = RegenerationHardware();
        Files.WriteAtomic(Path.Combine(SettingsHome,"capabilities.json"),Files.Json.Serialize(RegenerationCapabilities()));
        gamePage = 1;
        RefreshSection();
        Func<CheckBox> toggle = () => Logical(stage).OfType<CheckBox>().SingleOrDefault(x => NameOf(x) == M("menu.fsr_rr"));
        need(toggle() == null,"Ray Regeneration hidden under XeSS");

        var fields = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path));
        fields["upscaler"] = "fsr"; fields["dlss_mode"] = "quality"; fields["ray_tracing_mode"] = "dxr";
        fields["fsr_rr"] = false; fields["dlss_rr"] = false; fields["updated_by"] = "overlay";
        Files.WriteAtomic(path,Files.Json.Serialize(fields));
        SharedChanged();
        var control = toggle();
        need(control != null && control.IsChecked == false && control.IsEnabled,"Ray Regeneration available under FSR");

        fields["fsr_rr"] = true;
        Files.WriteAtomic(path,Files.Json.Serialize(fields));
        string text = File.ReadAllText(path);
        DateTime at = File.GetLastWriteTimeUtc(path);
        SharedChanged();
        control = toggle();
        need(control != null && control.IsChecked == true && control.IsEnabled,"F10 enables Ray Regeneration");
        need(File.ReadAllText(path) == text && File.GetLastWriteTimeUtc(path) == at,"no write on Ray Regeneration refresh");

        foreach (bool on in new[]{false,true}) {
            control.IsChecked = on;
            control.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
            fields = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path));
            need(Object.Equals(fields.Get("fsr_rr"),on) && Object.Equals(fields.Get("dlss_rr"),false)
                && fields["updated_by"] as string == "launcher" && Convert.ToInt32(fields["frame_rate_cap"]) == 40,
                "launcher writes the shared fsr_rr choice");
            control = toggle();
            need(control != null && control.IsChecked == on && control.IsEnabled,"Ray Regeneration after save");
        }
        Console.WriteLine("sharedSync: fsr_rr from F10 and back through the launcher");
    }

    void RegenerationShot(bool rt) {
        RegenerationDemo(rt);
        Draw();
        var row = LogicalAll<OptRow>(stage).Single(r => NameOf(r) == M("menu.fsr_rr"));
        ScrollToShow(row);
        var control = Logical(row).OfType<CheckBox>().Single();
        if (control.IsEnabled != rt || control.IsChecked != rt)
            throw new InvalidOperationException("rayRegeneration: captured state");
    }

    internal static void RayRegenerationChecks(string root,string home) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("rayRegeneration: " + what); };
        need(When("fsr_rr") == "live","effect");
        need(ForcedRegeneration(null) == null && ForcedRegeneration("AUTO") == null &&
            ForcedRegeneration(" 1 ") == true && ForcedRegeneration("on") == false && ForcedRegeneration("0") == false,"override");
        string path = Path.Combine(root,"regeneration");
        var g = GraphicsSettings.Ensure(path,"en");
        need(!g.RayRegeneration,"default");
        g.RayReconstruction = false; g.RayRegeneration = true; g.Save(path,"launcher");
        g = GraphicsSettings.Load(path);
        need(g.RayRegeneration && !g.RayReconstruction,"saved choice");
        g.RayRegeneration = false; g.Save(path,"launcher");
        need(!GraphicsSettings.Load(path).RayRegeneration,"withdrawn");
        foreach (string code in Locale.Codes)
            need(GameMenu.Texts(code)["menu.fsr_rr.help"].Contains("FSR"),code);
        UiContext();
        Motion.Still = true;
        var shell = new Shell(home,new Preferences { onboarded = true, language = "fr" },true);
        shell.RegenerationDemo(true);
        var gpu = shell.hardware.gpus[0];
        var caps = shell.demoCapabilities;
        need(RegenerationOffered(gpu,caps,false,true),"provider");
        need(!RegenerationOffered(gpu,caps,true,true) && !RegenerationOffered(gpu,caps,false,false),"stale or absent");
        need(!RegenerationOffered(gpu,Demo.GameCaps("amd",16384,"4.1.2"),false,true),"FSR alone");
        Func<CheckBox> row = () => {
            shell.RenderPage(false);
            need(shell.lastPageFailure == null,"page");
            return Logical(shell.stage).OfType<CheckBox>().SingleOrDefault(x => NameOf(x) == shell.M("menu.fsr_rr"));
        };
        var enabled = row();
        need(enabled != null && enabled.IsChecked == true && enabled.IsEnabled,"supported");
        shell.demoGraphics.RayRegeneration = false; shell.demoGraphics.RayTracingMode = "off";
        var locked = row();
        need(locked != null && !locked.IsEnabled,"RT disabled");
        shell.demoGraphics.Upscaler = "xess";
        need(row() == null,"another upscaler");
        gpu.device = 0x7590;
        need(!RegenerationOffered(gpu,caps,false,true),"different adapter");
        gpu.device = 0x744c;
        need(!RegenerationOffered(gpu,caps,false,true),"RDNA 3");
        gpu.device = 0x7550; gpu.vendor = 0x10de;
        need(!RegenerationOffered(gpu,caps,false,true),"vendor");
        Console.WriteLine("rayRegeneration: shared choice and provider filtering");
    }
}
}
