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
    internal static void SharedSyncPackage(string folder) {
        foreach (var name in new[]{"streamline","xess","fsr"})
            Directory.CreateDirectory(Path.Combine(folder,name));
        File.WriteAllText(Path.Combine(folder,"streamline","nvngx_dlss.dll"),"");
        File.WriteAllText(Path.Combine(folder,"fsr",DenoiserFile),"");
    }

    internal static void SharedSyncWindowChecks(string root,string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("sharedSync (window): " + what); };
        string title = Path.Combine(root,"sync-title"); Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),
            "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
        var p = new Preferences { onboarded = true, language = "en" };
        var shell = ShellIn(home,p);
        var game = shell.AddGame(Path.Combine(title,"title.exe"));
        string path = GraphicsSettings.PathIn(shell.TitleHome(game));
        need(File.Exists(path),"the game's own graphics.json");
        Func<Shell,string,OptRow> row = (s,name) => Logical(s.stage).OfType<OptRow>().FirstOrDefault(r => NameOf(r) == name || NameOf(r).StartsWith(name + ", ",StringComparison.Ordinal));
        Func<RadioButton,string> words = b => b.Content as string ?? NameOf(b).Split(',')[0];
        Func<Shell,string,string,bool> chosen = (s,name,label) => { var r = row(s,name); return r != null && Logical(r).OfType<RadioButton>().Any(b => words(b) == label && b.IsChecked == true); };
        Action<Shell,string> built = (s,what) => need(s.lastPageFailure == null,what + ": the page built" + (s.lastPageFailure == null ? "" : " (" + s.lastPageFailure.Message + ")"));
        string upscaler = GameMenu.Label(Setting("upscaler"),"en",false), frameRate = GameMenu.Label(Setting("frame_rate"),"en",false);

        shell.current = game; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 1;
        string original = File.ReadAllText(path);
        need(GraphicsSettings.LoadFile(path).Upscaler == "dlss","initial DLSS preference");
        shell.lastPageFailure = null;
        shell.RenderPage(false);
        built(shell,"Upscaling");
        var options = Logical(row(shell,upscaler)).OfType<RadioButton>().ToList();
        var dlss = options.Single(b => words(b) == "DLSS");
        if (AdapterSettings.Enabled)
            need(!dlss.IsEnabled && (dlss.ToolTip as string) == shell.M("panel.nvidia_only") &&
                options.All(b => b.IsChecked != true),"unavailable DLSS stays disabled without selecting a substitute");
        else need(dlss.IsChecked == true,"stored DLSS without adapter filtering");
        need(File.ReadAllText(path) == original,"opening the page preserves DLSS");
        var off = options.Single(b => words(b) == "Off");
        need(off.IsEnabled,"Off available");
        off.IsChecked = true;
        built(shell,"Upscaling off");
        var mine = shell.CurrentGraphics();
        need(mine.Upscaler == "off" && chosen(shell,upscaler,"Off"),"Off selected and saved");

        var fields = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path));
        fields["upscaler"] = "xess"; fields["frame_rate_cap"] = 40; fields["updated_by"] = "overlay";
        ((Dictionary<string,object>)fields["title_settings"])["motion_blur"] = "off";
        Files.WriteAtomic(path,Files.Json.Serialize(fields));
        string text = File.ReadAllText(path);
        DateTime at = File.GetLastWriteTimeUtc(path);
        shell.SharedChanged();
        built(shell,"Upscaling read again");
        need(chosen(shell,upscaler,"XeSS"),"F10's XeSS on the page, without a launch");
        need(File.ReadAllText(path) == text && File.GetLastWriteTimeUtc(path) == at,"read again, nothing written");
        shell.gamePage = 0; shell.RefreshSection();
        built(shell,"Image");
        need(chosen(shell,frameRate,"40"),"F10's cap of 40 on the frame rate's row");
        shell.SharedChanged(); shell.SharedChanged();
        need(File.ReadAllText(path) == text && File.GetLastWriteTimeUtc(path) == at,"no loop: still nothing written");

        mine.Reflex = "boost";
        shell.SaveGraphics(mine);
        var saved = GraphicsSettings.LoadFile(path);
        need(saved.Upscaler == "xess" && saved.Cap == 40 && saved.TitleSettings.Get("motion_blur") as string == "off"
            && saved.Reflex == "boost" && saved.UpdatedBy == "launcher","window save preserves F10 changes");

        shell.SharedRegenerationChecks(path,need);

        var dp = new Preferences { onboarded = true, language = "en" };
        var view = new Shell(home,dp,true);
        view.hardware = Hardware.Sample(); view.demoCapabilities = null;
        var g = GraphicsSettings.Defaults(); g.FrameGeneration = "2x"; view.demoGraphics = g;
        view.current = dp.library[0]; view.page = "details"; view.detailsTab = "settings"; view.gamePage = 1;
        view.playing = true;
        view.lastPageFailure = null;
        view.RenderPage(false);
        built(view,"Upscaling during a game");
        string next = view.T("whenNext").ToUpper(view.locale.Culture);
        Func<string,bool> tagged = name => {
            var r = row(view,name);
            return r != null && ((Panel)r.Head).Children.OfType<Border>().Any(b => b.Child is TextBlock && ((TextBlock)b.Child).Text == next && b.Visibility == Visibility.Visible);
        };
        Func<string,string,RadioButton> choice = (name,label) => { var r = row(view,name); return r == null ? null : Logical(r).OfType<RadioButton>().FirstOrDefault(b => words(b) == label); };
        Func<string,string,bool> says = (name,sentence) => { var r = row(view,name); return r != null && Logical(r).OfType<TextBlock>().Any(t => (t.Text ?? "").Contains(sentence)); };
        string model = view.M("panel.dlss_preset"), reflex = GameMenu.Label(Setting("reflex"),"en",false), generator = GameMenu.Label(Setting("frame_generator"),"en",false);
        need(!tagged(model) && !tagged(reflex) && !tagged(generator),"nothing changed yet: no tag");
        choice(model,"K").IsChecked = true;
        need(view.demoGraphics.DlssPreset == "k" && tagged(model),"the DLSS model changed during a game: its tag on the page drawn again");
        choice(reflex,GameMenu.Choice("boost","en")).IsChecked = true;
        need(view.demoGraphics.Reflex == "boost" && !tagged(reflex) && tagged(model),"Reflex changed: live, no tag; the model's stays");
        var xess = choice(generator,"XeSS");
        need(xess != null && xess.IsEnabled,"XeSS offered as the generator");
        xess.IsChecked = true;
        need(view.demoGraphics.FrameGenerator == "xess" && tagged(generator),"the generator moved to XeSS: its tag, at the next start");
        view.playing = false; view.ClearPendingNext(); view.RefreshSection();
        need(!tagged(model) && !tagged(generator),"the game over: no tag");
        need(Logical(row(view,generator)).OfType<TextBlock>().Any(t => (t.ToolTip as string) == view.T("whenNext")),"XeSS chosen: the generator's clock");

        try {
            Environment.SetEnvironmentVariable("KELVAROQ_UPSCALER","xess");
            Environment.SetEnvironmentVariable("KELVAROQ_FRAME_GENERATOR","XeSS");
            view.lastPageFailure = null; view.RefreshSection();
            built(view,"Upscaling with the variables");
            need(says(upscaler,"KELVAROQ_UPSCALER = XeSS") && says(generator,"KELVAROQ_FRAME_GENERATOR = XeSS"),"the variables' XeSS named on their rows");
            need(Logical(row(view,upscaler)).OfType<Border>().Any(b => NameOf(b) == upscaler && !b.IsEnabled)
                && Logical(row(view,generator)).OfType<Border>().Any(b => NameOf(b) == generator && !b.IsEnabled),"both rows locked");
        } finally {
            Environment.SetEnvironmentVariable("KELVAROQ_UPSCALER",null);
            Environment.SetEnvironmentVariable("KELVAROQ_FRAME_GENERATOR",null);
        }

        view.demoCapabilities = Files.Json.Deserialize<Dictionary<string,object>>("{\"format\":\"kelvaroq-capabilities\",\"version\":1,\"upscalers\":{"
            + "\"dlss\":{\"available\":false,\"reason\":\"no RTX card\",\"reason_id\":null,\"version\":null},"
            + "\"fsr\":{\"available\":null,\"reason\":null,\"reason_id\":\"not_asked\",\"version\":null},"
            + "\"xess\":{\"available\":true,\"reason\":null,\"reason_id\":null,\"version\":\"3.0.2\"}},"
            + "\"anti_lag\":{\"available\":true,\"reason\":null,\"reason_id\":null,\"version\":null}}");
        var after = GraphicsSettings.Defaults(); after.ChooseUpscaler("xess"); view.demoGraphics = after;
        view.lastPageFailure = null; view.RefreshSection();
        built(view,"Upscaling after a game");
        need(Logical(row(view,upscaler)).OfType<TextBlock>().Any(t => t.Text == "XeSS 3.0.2 · " + view.T("loadedLastSession")),"XeSS's version, loaded at the last game, under the row");
        var dlssChoice = choice(upscaler,"DLSS"); var fsrChoice = choice(upscaler,"FSR");
        need(dlssChoice != null && !dlssChoice.IsEnabled && (dlssChoice.ToolTip as string ?? "").Contains("no RTX card") && fsrChoice != null && fsrChoice.IsEnabled,
            "DLSS refused with the engine's reason, FSR never asked: offered");
        view.demoGraphics.Upscaler = GraphicsSettings.Auto;
        view.RefreshSection();
        need(chosen(view,upscaler,view.M("menu.hint.default") + " · FSR"),"Auto respects a DLSS refusal even on RTX");
        string oneRowBefore = Environment.GetEnvironmentVariable(LowLatency.OneRowSwitch);
        Environment.SetEnvironmentVariable(LowLatency.OneRowSwitch,"0");
        string antiLag = view.M("menu.antilag");
        if (AdapterSettings.Enabled)
            need(row(view,antiLag) == null,"stale AMD report on NVIDIA");
        view.hardware.Preferred.vendor = 0x1002;
        view.hardware.Preferred.name = "AMD Radeon RX 7800 XT";
        view.RefreshSection();
        built(view,"Anti-Lag on AMD");
        var lag = row(view,antiLag) == null ? null : Logical(row(view,antiLag)).OfType<CheckBox>().FirstOrDefault();
        need(lag != null && lag.IsChecked == true,"Anti-Lag 2 where the engine says the card takes it, on by default");
        var advice = Logical(row(view,antiLag)).OfType<TextBlock>().Single(t => t.Text == view.T("antiLagAdvice"));
        need(advice.Visibility == Visibility.Visible,"enabled Anti-Lag 2 shows the recovery step");
        lag.IsChecked = false; lag.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
        need(!view.demoGraphics.AntiLag && Equals(view.demoGraphics.Field("anti_lag"),false),"Anti-Lag 2 turned off: false in the file");
        need(advice.Visibility == Visibility.Collapsed,"disabled Anti-Lag 2 clears the notice");
        var sample = (Dictionary<string,object>)view.demoCapabilities["anti_lag"];
        need(EngineOffer.AntiLagState(view.demoCapabilities,false) == null,"no SDK state in an older file");
        sample["state"] = "on";
        need(EngineOffer.AntiLagState(view.demoCapabilities,true) == null,"ignore a stale SDK sample");
        sample["available"] = false;
        need(EngineOffer.AntiLagState(view.demoCapabilities,false) == null,"a refused SDK cannot be on");
        sample["available"] = true;
        sample["state"] = "invalid";
        need(EngineOffer.AntiLagState(view.demoCapabilities,false) == null,"unknown SDK state");
        string previous = Environment.GetEnvironmentVariable("KELVAROQ_ANTILAG2_STATUS");
        try {
            Environment.SetEnvironmentVariable("KELVAROQ_ANTILAG2_STATUS",null);
            string prefix = view.M("menu.antilag.sample") + " · ";
            sample["state"] = "on";
            view.RefreshSection();
            need(says(antiLag,prefix + view.M("on")) && !view.demoGraphics.AntiLag,"last SDK sample separate from preference");
            view.demoGraphics.AntiLag = true;
            foreach (string state in new[]{"off","paused","pending","failed","unavailable","bypassed"}) {
                sample["state"] = state;
                sample["available"] = state != "unavailable";
                if (state == "bypassed") { sample["available"] = null; sample["reason_id"] = "not_asked"; }
                view.RefreshSection();
                string key = state == "off" ? "off" : state == "unavailable" ? "unknown" : "menu.antilag." + state;
                need(says(antiLag,prefix + view.M(key)),"SDK sample " + state);
                var toggle = Logical(row(view,antiLag)).OfType<CheckBox>().First();
                bool locked = state == "failed" || state == "unavailable" || state == "bypassed";
                need(toggle.IsEnabled == !locked && toggle.IsChecked == !locked && view.demoGraphics.AntiLag,"SDK control " + state);
            }
            Environment.SetEnvironmentVariable("KELVAROQ_ANTILAG2_STATUS","0");
            sample["available"] = true; sample["state"] = "on"; sample["reason_id"] = null;
            view.RefreshSection();
            need(row(view,antiLag) != null && !says(antiLag,prefix),"SDK status hidden");
            Console.WriteLine("Anti-Lag 2 SDK samples checked");
        } finally {
            Environment.SetEnvironmentVariable("KELVAROQ_ANTILAG2_STATUS",previous);
        }
        sample.Remove("state");
        view.hardware = Hardware.Sample();
        view.RefreshSection();
        if (AdapterSettings.Enabled)
            need(row(view,antiLag) == null,"return to NVIDIA clears the AMD row");
        view.demoGraphics.Upscaler = GraphicsSettings.Auto;
        view.demoCapabilities["anti_lag"] = new Dictionary<string,object> { {"available",false}, {"reason","the card is not AMD's"}, {"reason_id",null} };
        view.RefreshSection();
        need(chosen(view,upscaler,view.M("menu.hint.default") + " · FSR"),"Auto: the engine's choice first, FSR where DLSS is refused");
        need(row(view,antiLag) == null,"Anti-Lag 2 hidden where the engine says the card has none");
        Environment.SetEnvironmentVariable(LowLatency.OneRowSwitch,oneRowBefore);
        shell.SharedPromptChecks(need);
        Console.WriteLine("sharedSync (window): F10's XeSS and cap of 40 drawn at once by the window's reading again, nothing written, no loop; during a game the DLSS model's"
            + " and XeSS generator's tags at once, none on Reflex, none once the game is over; a variable's XeSS named on the upscaler's and the generator's rows;"
            + " the last game's XeSS version, DLSS refused with its reason, Auto's choice, Anti-Lag 2 shown and hidden by the engine's word");
    }
}
}
