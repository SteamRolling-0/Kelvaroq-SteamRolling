// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void Gi38Checks(string root) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("gi38: " + what); };
        string was = Environment.GetEnvironmentVariable(OutputShapes.TitleAaVariable);
        const string respect = "KELVAROQ_RESPECT_DLAA";
        string previous = Environment.GetEnvironmentVariable(respect);
        try {
            Environment.SetEnvironmentVariable(respect,null);
            Environment.SetEnvironmentVariable(OutputShapes.TitleAaVariable,null);
            Func<string,string,string,string,GraphicsSettings> make = (up,mode,fg,scale) => {
                var g = GraphicsSettings.Defaults(); g.Upscaler = up; g.DlssMode = mode; g.FrameGeneration = fg;
                if (scale != null) g.SetTitleChoice("scaling_mode",scale);
                return g;
            };
            var selected = make("dlss","dlaa","off",null);
            need(!OutputShapes.TitleAa(selected,"series-x",true),"DLAA stays selected by default");
            Environment.SetEnvironmentVariable(respect,"0");
            need(OutputShapes.TitleAa(selected,"series-x",true),"legacy automatic title AA");
            Environment.SetEnvironmentVariable(respect,null);
            Environment.SetEnvironmentVariable(OutputShapes.TitleAaVariable,"auto");
            need(OutputShapes.TitleAa(make("dlss","dlaa","off","1/1"),"series-x",true) && OutputShapes.TitleAa(make("dlss","dlaa","off",null),null,true),"scale 1/1 and an unknown console (Series X first)");
            need(!OutputShapes.TitleAa(make("dlss","dlaa","off",null),"series-s",true),"never on Series S");
            need(!OutputShapes.TitleAa(make("dlss","quality","off",null),"series-x",true) && !OutputShapes.TitleAa(make("dlss","performance","off",null),"series-x",true),"only the full-size mode");
            need(!OutputShapes.TitleAa(make("dlss","dlaa","2x",null),"series-x",true) && OutputShapes.TitleAa(make("dlss","dlaa",null,null),"series-x",true),"frame generation keeps DLAA");
            need(!OutputShapes.TitleAa(make("dlss","dlaa","off","2/3"),"series-x",true) && !OutputShapes.TitleAa(make("dlss","dlaa","off","5/6"),"series-x",true),"a lower scale of the player's keeps DLAA");
            need(OutputShapes.TitleAa(make(GraphicsSettings.Auto,"dlaa","off",null),"series-x",true) && !OutputShapes.TitleAa(make(GraphicsSettings.Auto,"dlaa","off",null),"series-x",false),"an upscaler left to the engine: DLSS where it is");
            need(!OutputShapes.TitleAa(make("off","dlaa","off",null),"series-x",true),"no upscaler");
            foreach (string value in new[]{"auto"," AUTO ","nonsense"}) {
                Environment.SetEnvironmentVariable(OutputShapes.TitleAaVariable,value);
                need(OutputShapes.TitleAa(make("dlss","dlaa","off",null),"series-x",true),"auto replaces DLAA");
                foreach (string up in new[]{"fsr","xess"})
                    need(!OutputShapes.TitleAa(make(up,"dlaa","off",null),"series-x",true),"auto keeps native AA for " + up);
            }
            Environment.SetEnvironmentVariable(OutputShapes.TitleAaVariable,"1");
            foreach (string up in new[]{"dlss","fsr","xess"}) {
                need(OutputShapes.TitleAa(make(up,"dlaa","off","1/1"),"series-x",true),"forced substitution for " + up);
                need(!OutputShapes.TitleAa(make(up,"quality","off",null),"series-x",true) && !OutputShapes.TitleAa(make(up,"dlaa","2x",null),"series-x",true)
                    && !OutputShapes.TitleAa(make(up,"dlaa","off","5/6"),"series-x",true) && !OutputShapes.TitleAa(make(up,"dlaa","off",null),"series-s",true),"forced substitution limits for " + up);
            }
            Environment.SetEnvironmentVariable(OutputShapes.TitleAaVariable,"0");
            need(!OutputShapes.TitleAa(make("dlss","dlaa","off",null),"series-x",true) && !OutputShapes.TitleAa(make("fsr","dlaa","off",null),"series-x",true) && !OutputShapes.TitleAa(make("xess","dlaa","off",null),"series-x",true),"=0: never");
            Environment.SetEnvironmentVariable(OutputShapes.TitleAaVariable,"auto");

            need(OutputShapes.TitleScaleFor("series-x") == "1/1" && OutputShapes.TitleScaleFor("series-s") == "2/3" && OutputShapes.TitleScaleFor(null) == "2/3","the default scale by console");
            var off = GraphicsSettings.Defaults(); off.Upscaler = "off";
            var big = new[]{3840,2160};
            Func<int[],string> text = s => s[0] + "x" + s[1];
            need(text(OutputShapes.RenderOf(big,off,"series-x")) == "3840x2160" && text(OutputShapes.RenderOf(big,off,"series-s")) == "2560x1440" && text(OutputShapes.RenderOf(big,off)) == "2560x1440","the render with no upscaler: 3840x2160 on Series X");
            off.SetTitleChoice("scaling_mode","5/6");
            need(text(OutputShapes.RenderOf(big,off,"series-x")) == "3200x1800","a scale the file names wins");

            foreach (string code in Locale.Codes) {
                var p = new Preferences { onboarded = true, language = code, console = "series-x" };
                var shell = new Shell(Path.Combine(root,"gi38-" + code),p,true);
                Demo.Fill(p);
                string said = GameMenu.Format(GameMenu.Text(code,"upscaler.status.title_aa"),GameMenu.Text(code,GraphicsSettings.FullSizeKey("dlss")));
                need(said.Length > 0 && !said.Contains("{0}") && (code == "en" || said != GameMenu.Format(GameMenu.Text("en","upscaler.status.title_aa"),GameMenu.Text("en",GraphicsSettings.FullSizeKey("dlss")))),code + ": the sentence translated");
                shell.hardware = Hardware.Sample();
                var g = make("dlss","dlaa","off",null); shell.demoGraphics = g;
                shell.current = p.library[0]; shell.current.console = "series-x"; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 1;
                shell.advancedOpen.Clear(); shell.lastPageFailure = null;
                shell.RenderPage(false);
                need(shell.lastPageFailure == null,code + ": the page built");
                need(shell.TitleAaWords(g) == said && shell.TaaReason(g) == said,code + ": the words and the TAA reason");
                need(Logical(shell.stage).OfType<TextBlock>().Any(t => t.Text == said),code + ": the sentence under the mode");
                string native = GameMenu.Text(code,"upscaler.status.title_aa_native");
                need(native.Length > 0 && native != "upscaler.status.title_aa_native" && !native.Contains("{0}") && (code == "en" || native != GameMenu.Text("en","upscaler.status.title_aa_native")),code + ": the native sentence translated");
                foreach (string up in new[]{"fsr","xess"}) {
                    var n = make(up,"dlaa","off",null); shell.demoGraphics = n;
                    shell.RenderPage(false);
                    need(shell.lastPageFailure == null && shell.TitleAaWords(n) == null && shell.TaaReason(n) == shell.M("menu.taa.required")
                        && !Logical(shell.stage).OfType<TextBlock>().Any(t => t.Text == native || t.Text == said),code + ": " + up + " keeps native AA in auto");
                    Environment.SetEnvironmentVariable(OutputShapes.TitleAaVariable,"1");
                    shell.RenderPage(false);
                    need(shell.lastPageFailure == null && shell.TitleAaWords(n) == native && shell.TaaReason(n) == native
                        && Logical(shell.stage).OfType<TextBlock>().Any(t => t.Text == native),code + ": " + up + " forced substitution");
                    n.DlssMode = "quality";
                    need(shell.TitleAaWords(n) == null && shell.TaaReason(n) == shell.M("menu.taa.required"),code + ": " + up + " upscaling: the usual reason");
                    Environment.SetEnvironmentVariable(OutputShapes.TitleAaVariable,"auto");
                }
                shell.demoGraphics = g;
                g.FrameGeneration = "2x";
                shell.RenderPage(false);
                need(shell.TitleAaWords(g) == null && shell.TaaReason(g) == shell.M("menu.taa.required") && !Logical(shell.stage).OfType<TextBlock>().Any(t => t.Text == said),code + ": generation: no sentence, the usual reason");
                var fast = make("off","dlaa","off",null);
                need(shell.TaaReason(fast) == null,code + ": no upscaler, no hold");
            }

            var a = SessionFacts.AppliedFromOutput("applied: output=3840x2160 render=3840x2160 upscaler=off mode=- rt=dxr frame_cap=30 fg=off console=series-x aa=title");
            need(a != null && a["aa"] == "title" && a["upscaler"] == "off","aa=title read");
            var other = SessionFacts.AppliedFromOutput("applied: upscaler=off aa=native");
            need(other != null && !other.ContainsKey("aa") && other["upscaler"] == "off","another word left out, the rest kept");
            need(SessionFacts.AppliedFromOutput("applied: aa=title") != null && SessionFacts.AppliedFromOutput("applied: aa=Title;DROP") == null,"the form is closed");
        } finally {
            Environment.SetEnvironmentVariable(OutputShapes.TitleAaVariable,was);
            Environment.SetEnvironmentVariable(respect,previous);
        }
        Console.WriteLine("gi38: auto replaces DLAA only, forced native FSR and XeSS, mode and TAA reason in 7 languages");
    }
}
}
