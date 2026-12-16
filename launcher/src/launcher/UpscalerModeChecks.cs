// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void UltraQualityChecks(string root,string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("scaleUltra: " + what); };
        string game = Directory.CreateDirectory(Path.Combine(root,"scale")).FullName;
        string path = GraphicsSettings.PathIn(game);
        var defaults = GraphicsSettings.Defaults();
        need(defaults.DlssMode == "performance" && !defaults.RenderScale.HasValue,"profile");
        need(!UpscalerModes.Fits(new[]{7680,4320}) && UpscalerModes.Fits(new[]{3840,2160}),"tile limit");
        need(!GraphicsSettings.DlssModes.Contains(UpscalerModes.Ultra),"wire vocabulary");
        foreach (string up in new[]{"dlss","xess","fsr"}) {
            var fields = new Dictionary<string,object> { {"format",GraphicsSettings.Format},{"version",1},
                {"upscaler",up},{"dlss_mode","quality"},{"updated_by","overlay"},{"future",42} };
            Action write = () => File.WriteAllText(path,Files.Json.Serialize(fields));
            write();
            var g = GraphicsSettings.Load(game);
            need(UpscalerModes.Selected(g) == "quality" && !g.RenderScale.HasValue,"legacy " + up);
            need(UpscalerModes.Choices(g).SequenceEqual(new[]{"dlaa","ultra_quality","quality","balanced",
                "performance","ultra_performance","custom"}),"order " + up);
            UpscalerModes.Choose(g,UpscalerModes.Ultra);
            g.Save(game,"launcher");
            var saved = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path));
            need((string)saved["dlss_mode"] == "custom" && (int)saved["render_scale"] == 77,"wire 77");
            need((int)saved["future"] == 42 && (string)saved["upscaler"] == up,"unrelated keys");
            Console.WriteLine("scale-file " + up + " " + Convert.ToBase64String(File.ReadAllBytes(path)));
            saved["updated_by"] = "overlay";
            string returned = Files.Json.Serialize(saved);
            need(UpscalerModes.Selected(GraphicsSettings.FromText(returned)) == UpscalerModes.Ultra,"F10 " + up);
            g = GraphicsSettings.Load(game);
            need(UpscalerModes.Selected(g) == UpscalerModes.Ultra,"reload " + up);
            foreach (string standard in GraphicsSettings.DlssModes.Where(m => m != "custom")) {
                UpscalerModes.Choose(g,standard);
                need(UpscalerModes.Selected(g) == standard && g.RenderScale == 77,"inactive scale " + standard);
            }
            fields["dlss_mode"] = "custom";
            foreach (int percent in Enumerable.Range(33,68)) {
                fields["render_scale"] = percent;
                write();
                g = GraphicsSettings.Load(game);
                need(g.RenderScale == percent && UpscalerModes.Selected(g) == (percent == 77 ? UpscalerModes.Ultra : "custom"),up + " " + percent);
            }
            foreach (object bad in new object[]{32,101,77.5,"77",null}) {
                fields["render_scale"] = bad;
                write();
                g = GraphicsSettings.Load(game);
                need(g.RenderScale == null && UpscalerModes.Selected(g) == "custom","invalid scale");
            }
        }

        string previous = Environment.GetEnvironmentVariable("KELVAROQ_SCALE_ULTRAQ");
        try {
            Environment.SetEnvironmentVariable("KELVAROQ_SCALE_ULTRAQ","0");
            var old = new GraphicsSettings { Upscaler = "dlss", DlssMode = "custom", RenderScale = 77 };
            need(UpscalerModes.Choices(old).SequenceEqual(GraphicsSettings.DlssModes) && UpscalerModes.Selected(old) == "custom","switch");
            UpscalerModes.Choose(old,"custom");
            need(old.RenderScale == 77,"retained stop");
            old.DlssMode = "quality";
            UpscalerModes.Choose(old,UpscalerModes.Ultra);
            need(old.DlssMode == "quality","hidden choice");
        } finally { Environment.SetEnvironmentVariable("KELVAROQ_SCALE_ULTRAQ",previous); }

        foreach (string code in Locale.Codes) {
            var p = new Preferences { onboarded = true, language = code };
            var shell = new Shell(home,p,true);
            shell.hardware = Hardware.Sample();
            shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 1;
            Func<string,OptRow> row = key => Logical(shell.stage).OfType<OptRow>().Single(r => NameOf(r) == GameMenu.Label(Setting(key),code,false));
            Func<List<RadioButton>> choices = () => Logical(row("upscaler_mode")).OfType<RadioButton>().ToList();
            string name = GameMenu.Texts(code)["choice.ultra_quality"];
            need(!String.IsNullOrWhiteSpace(name) && (code != "fr" || name == "Ultra qualité") && (code != "en" || name == "Ultra Quality"),code);
            foreach (string up in new[]{"dlss","xess","fsr"}) {
                shell.demoGraphics = new GraphicsSettings { Upscaler = up, DlssMode = "quality", Resolution = "2560x1440" };
                shell.RenderPage(false);
                var modes = choices();
                need(modes.Count == 7 && (string)modes[1].Content == name && modes[2].IsChecked == true,"quality " + code);
                modes[1].IsChecked = true;
                var scale = row("render_scale");
                var slider = Logical(scale).OfType<Slider>().Single();
                modes = choices();
                need(modes[1].IsChecked == true && slider.Value == 77 && Logical(scale).OfType<TextBlock>()
                    .Any(t => t.Text == "77% · 1971×1108 → 2560×1440"),"size " + code + " " + up);
                slider.Value = 76;
                need(modes.Last().IsChecked == true,"custom below");
                slider.Value = 77;
                need(modes[1].IsChecked == true,"slider 77");
                slider.Value = 78;
                need(modes.Last().IsChecked == true,"custom above");
                slider.Value = 77;
                modes.Last().IsChecked = true;
                need(choices().Last().IsChecked == true && Logical(row("render_scale")).OfType<Slider>().Single().Value == 75,"custom default");
            }
        }
        Console.WriteLine("scaleUltra OK");
    }
}
}
