// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void ScreenEffects39Checks(string root) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("screenEffects39: " + what); };
        string[] keys = ScreenEffects.Fields;
        need(keys.SequenceEqual(new[]{"vignette","depth_of_field","heat_haze","dark_edges","aim_vignette","speed_vignette"}),"screen effects in menu order");

        var blur = GameMenu.Find("motion_blur");
        need(blur != null && blur.When == "reset" && blur.Env == "KELVAROQ_MOTION_BLUR" && QualityEssentials.Contains(blur.Key),"motion blur on the title's quality page");
        need(GameMenu.Imposed(blur," 0 ") == "off" && GameMenu.Imposed(blur,"1") == "on" && GameMenu.Imposed(blur,"2") == null,"motion blur override");
        var settings = GraphicsSettings.Defaults();
        need(GameMenu.Chosen(settings,blur) == null,"the title controls motion blur by default");
        GameMenu.Choose(settings,blur,"off");
        ScreenEffects.Set(settings,"speed_vignette",false);
        need(GameMenu.Chosen(settings,blur) == "off" && GameMenu.Chosen(settings,GameMenu.Find("motion_blur_scale")) == null
            && GameMenu.Chosen(settings,GameMenu.Find("motion_blur_limit")) == null,"turning blur off preserves the title's scale and limit");
        GameMenu.Choose(settings,blur,null);
        need(GameMenu.Chosen(settings,blur) == null && !ScreenEffects.Kept(settings,"speed_vignette"),"restoring blur leaves the camera choice alone");

        string game = Path.Combine(root,"effects39-game"), file = GraphicsSettings.PathIn(game);
        Func<Dictionary<string,object>> json = () => Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(file));
        Action<Dictionary<string,object>> write = fields => File.WriteAllText(file,Files.Json.Serialize(fields));
        Directory.CreateDirectory(game);
        var fresh = GraphicsSettings.Ensure(game,"en");
        foreach (string key in keys) {
            need(ScreenEffects.Kept(fresh,key) && ScreenEffects.Kept(GraphicsSettings.Defaults(),key) && !json().ContainsKey(key),key + ": kept, no key in a new file");
            var raw = json();
            foreach (var value in new object[]{null,true}) {
                raw[key] = value; write(raw);
                var read = GraphicsSettings.LoadFile(file);
                need(ScreenEffects.Kept(read,key) && !read.Refused.Contains(key),key + " " + (value ?? "null") + ": kept, not refused");
            }
            foreach (var value in new object[]{"false",0,"off"}) {
                raw[key] = value; write(raw);
                var read = GraphicsSettings.LoadFile(file);
                need(ScreenEffects.Kept(read,key) && read.Refused.Contains(key),key + " " + value + ": kept, as the engine reads it, and refused");
            }
            raw[key] = false; write(raw);
            var off = GraphicsSettings.LoadFile(file);
            need(!ScreenEffects.Kept(off,key) && !off.Refused.Contains(key),key + " false: off, not refused");
            raw.Remove(key); write(raw);
        }

        var full = json();
        full["vram_limit_mb"] = 8192; full["alias_share"] = "off"; full[XefgMfg.Field] = false; full["a_newer_field"] = "kept";
        full["depth_of_field"] = false; full["heat_haze"] = true; full["aim_vignette"] = false; full["speed_vignette"] = true;
        write(full);
        Action<string,bool,Func<GraphicsSettings,GraphicsSettings>> writesOnly = (key,kept,change) => {
            var before = json();
            var g = change(GraphicsSettings.Load(game));
            g.Save(game,"launcher");
            var after = json();
            var others = before.Keys.Union(after.Keys).Where(k => k != key && k != "updated_by" && k != "updated_at").ToList();
            var moved = others.Where(k => !before.ContainsKey(k) || !after.ContainsKey(k) || Files.Json.Serialize(before[k]) != Files.Json.Serialize(after[k])).ToList();
            need(moved.Count == 0,key + (kept ? " kept" : " off") + ": other keys changed (" + String.Join(",",moved) + ")");
            need(kept ? !after.ContainsKey(key) : Equals(after.Get(key),false),key + (kept ? " kept: the key removed" : " off: false written"));
        };
        foreach (string key in keys)
            foreach (bool kept in new[]{false,true}) {
                string k = key; bool v = kept;
                writesOnly(k,v,g => { ScreenEffects.Set(g,k,v); return g; });
            }

        var contract = SettingsContractChecks.Contract().Get("keys") as Dictionary<string,object>;
        foreach (string key in keys) {
            var spec = contract == null ? null : contract.Get(key) as Dictionary<string,object>;
            need(spec != null && spec.Get("type") as string == "bool" && Equals(spec.Get("nullable"),true) && Equals(spec.Get("default"),true)
                && spec.Get("effect") as string == "live" && spec.Get("label") as string == ScreenEffects.MenuKey(key),key + ": the embedded contract's key");
            need(GraphicsSettings.Effects[key] == "live" && When(key) == "live",key + ": live");
            need(Presets.Refused(new Dictionary<string,object> { {key,false} }) == null && Presets.Refused(new Dictionary<string,object> { {key,null} }) == null
                && Presets.Refused(new Dictionary<string,object> { {key,"no"} }).HasValue,key + ": a preset shares it, a word refused");
            need(!SettingsChanged.Names.Contains(key),key + ": out of the service's closed list");
            var picture = GraphicsSettings.Defaults();
            ScreenEffects.Set(picture,key,false);
            int departures = picture.Departures().Count;
            picture.ConsoleImage();
            need(!ScreenEffects.Kept(picture,key) && keys.Where(x => x != key).All(x => ScreenEffects.Kept(picture,x)),key + " off: left off by the console's picture");
            ScreenEffects.Set(picture,key,true);
            int none = picture.Departures().Count;
            ScreenEffects.Set(picture,key,false);
            need(picture.Departures().Count == none && departures == GraphicsSettings.Defaults().Departures().Count,key + " off: no departure from the console's picture");
        }

        var beforeRestore = json();
        var restored = GraphicsSettings.Load(game);
        foreach (string field in keys) ScreenEffects.Set(restored,field,false);
        restored.ConsoleImage();
        restored.Save(game,"launcher");
        var persisted = json();
        need(keys.All(k => Equals(persisted.Get(k),false)),"console image preserves all six explicit choices");
        write(beforeRestore);

        foreach (string code in Locale.Codes) {
            var menu = GameMenu.Texts(code);
            var en = GameMenu.Texts("en");
            var l = new Locale(code,code);
            string console;
            need(l.Strings.TryGetValue("asOnConsole",out console) && console.Length > 0 && (code == "en" || console != new Locale("en","en").Strings["asOnConsole"]),code + ": asOnConsole");
            foreach (string key in keys)
                foreach (string text in new[]{ScreenEffects.MenuKey(key),ScreenEffects.MenuKey(key) + ".help"}) {
                    string said;
                    need(menu.TryGetValue(text,out said) && !String.IsNullOrWhiteSpace(said) && (code == "en" || said != en[text]),code + ": " + text + " in menu-" + code + ".json");
                }
            var p = new Preferences { onboarded = true, language = code };
            var shell = new Shell(Path.Combine(root,"effects39-" + code),p,true);
            shell.hardware = Hardware.Sample();
            shell.demoGraphics = code == "en" ? GraphicsSettings.Load(game) : GraphicsSettings.Defaults();
            if (code == "en") foreach (string key in keys) ScreenEffects.Set(shell.demoGraphics,key,true);
            shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 0;
            shell.advancedOpen.Clear(); shell.lastPageFailure = null;
            Action build = () => {
                shell.RenderPage(false);
                need(shell.lastPageFailure == null,code + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
            };
            Func<string,FrameworkElement> row = key => { FrameworkElement r; return shell.effectRows.TryGetValue(key,out r) && Logical(shell.stage).Contains(r) ? r : null; };
            Func<string,List<RadioButton>> options = key => row(key) == null ? new List<RadioButton>() : Logical(row(key)).OfType<RadioButton>().ToList();
            build();
            var rows = keys.Select(row).ToList();
            need(rows.All(r => r != null),code + ": all effects on Image");
            var holder = rows[0].Parent as Panel;
            var fold = holder == null ? null : holder.Parent as Border;
            need(holder != null && rows.All(r => r.Parent == holder) && !(fold != null && fold.Margin.Left < 0),code + ": on the card, not in Advanced");
            var tagged = holder.Children.OfType<FrameworkElement>().Where(e => (e.Tag as string) == RowTag || (e.Tag as string) == KickerTag).ToList();
            string intertitle = shell.M("menu.group.effects").ToUpper(shell.locale.Culture);
            int at = tagged.FindIndex(e => (e.Tag as string) == KickerTag && (e as TextBlock) != null && ((TextBlock)e).Text == intertitle);
            need(at >= 0 && tagged.Skip(at + 1).Take(keys.Length).SequenceEqual(rows),code + ": together under their intertitle, in order");
            for (int i = 0; i < keys.Length; i++) {
                string key = keys[i];
                var texts = Logical(rows[i]).OfType<TextBlock>().ToList();
                need(texts.Any(t => t.Text == menu[ScreenEffects.MenuKey(key)]) && texts.Any(t => t.Text == menu[ScreenEffects.MenuKey(key) + ".help"]),code + " " + key + ": F10's name and line");
                need(!texts.Any(t => (t.ToolTip as string) == shell.T("whenNext")),code + " " + key + ": live, no clock");
                var choices = options(key);
                need(choices.Count == 2 && choices[0].Content as string == console && choices[1].Content as string == shell.T("off"),code + " " + key + ": As on the console, Off");
                need(choices[0].IsChecked == true && choices[1].IsChecked != true,code + " " + key + ": kept by default");
            }
            foreach (string key in keys) {
                options(key)[1].IsChecked = true;
                need(Equals(shell.demoGraphics.Field(key),false) && keys.Where(x => x != key).All(x => shell.demoGraphics.Field(x) == null),code + " " + key + ": off writes false, its key alone");
                build();
                need(options(key)[1].IsChecked == true && options(key)[0].IsChecked != true,code + " " + key + ": drawn again, off");
                if (code == "en") {
                    string k = key;
                    writesOnly(k,false,g => shell.demoGraphics);
                    shell.demoGraphics = GraphicsSettings.Load(game); build();
                }
                options(key)[0].IsChecked = true;
                need(shell.demoGraphics.Field(key) == null && ScreenEffects.Kept(shell.demoGraphics,key) && keys.All(x => shell.demoGraphics.Field(x) == null),code + " " + key + ": kept again, the key removed");
                if (code == "en") {
                    string k = key;
                    writesOnly(k,true,g => shell.demoGraphics);
                    shell.demoGraphics = GraphicsSettings.Load(game); build();
                }
            }
            shell.demoGraphics = GraphicsSettings.Defaults(); ScreenEffects.Set(shell.demoGraphics,"aim_vignette",false);
            build();
            need(keys.All(k => options(k)[k == "aim_vignette" ? 1 : 0].IsChecked == true),code + ": the file's values shown");
        }
        Console.WriteLine("screenEffects39: six independent effects, all live, title motion blur, shared settings and controls in " + Locale.Codes.Length + " languages");
    }
}
}
