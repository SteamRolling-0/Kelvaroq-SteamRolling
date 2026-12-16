// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    DiscordPresence discord;
    string sessionDisplayName;
    void PresenceStart() {
        if (!demo && !Product.TestHeadless) ConnectPresence("discord-ipc-");
    }
    void ConnectPresence(string pipePrefix) {
        if (discord != null || !PresenceConfig.Configured || prefs.discordHidden) return;
        discord = new DiscordPresence(PresenceConfig.DiscordAppId,pipePrefix);
        if (PresenceConfig.GameEnabled) { UpdateDiscordActivity(); return; }
        if (current != null && working) return;
        PresenceIdle();
    }
    void PresenceStop() {
        var d = discord; discord = null;
        if (d != null) d.Stop(!prefs.discordHidden);
    }
    static string SharedTitle(GameEntry game,string declared) {
        if (String.IsNullOrWhiteSpace(declared) || declared != game.title || declared.Length < 2 || declared.Length > 120 ||
            declared.IndexOfAny(new[]{'\\','/','@'}) >= 0 || declared[1] == ':' ||
            declared.EndsWith(".exe",StringComparison.OrdinalIgnoreCase) || Char.IsHighSurrogate(declared[declared.Length - 1])) return null;
        foreach (char c in declared) if (Char.IsControl(c)) return null;
        return game.Title;
    }
    void UpdateDiscordActivity() {
        if (discord == null || prefs.discordHidden) return;
        var activity = new Dictionary<string,object> {
            {"state",T(playing ? "journalRunning" : "discordIdle")},
            {"assets",new Dictionary<string,object> { {"large_image",PresenceConfig.LogoAsset} }}
        };
        if (playing && playGame != null) {
            string title = prefs.discordGameTitle ? SharedTitle(playGame,sessionDisplayName) : null;
            if (title != null) activity["details"] = title;
            activity["timestamps"] = SessionTime(playStarted);
        }
        discord.Show(activity);
    }
    static Dictionary<string,object> SessionTime(DateTime since) {
        return new Dictionary<string,object> { {"start",new DateTimeOffset(since).ToUnixTimeSeconds()} };
    }
    static Dictionary<string,object> LegacyActivity(string details,string state,string console,DateTime? since) {
        var assets = new Dictionary<string,object> { {"large_image",PresenceConfig.LogoAsset}, {"large_text","Kelvaroq"} };
        if (console != null) {
            assets["small_image"] = console == "series-s" ? PresenceConfig.SeriesSAsset : PresenceConfig.SeriesXAsset;
            assets["small_text"] = console == "series-s" ? "Series S" : "Series X";
        }
        var a = new Dictionary<string,object> { {"details",details}, {"assets",assets},
            {"buttons",new object[]{ new Dictionary<string,object> { {"label","Kelvaroq"}, {"url",Brand.Site} } }} };
        if (state != null) a["state"] = state;
        if (since.HasValue) a["timestamps"] = SessionTime(since.Value);
        return a;
    }
    void PresenceIdle() {
        sessionDisplayName = null;
        if (PresenceConfig.GameEnabled) { UpdateDiscordActivity(); return; }
        if (discord != null && !prefs.discordHidden) discord.Show(LegacyActivity(T("discordLauncher"),null,null,null));
    }
    void PresencePlaying(string displayName) {
        sessionDisplayName = displayName;
        UpdateDiscordActivity();
    }
    void LegacyPresencePlaying(string console,GraphicsSettings g,DateTime started) {
        if (discord == null || prefs.discordHidden) return;
        string name = console == "series-s" ? "Series S" : "Series X";
        var parts = new List<string>();
        if (g != null) {
            if (g.Upscaler == "dlss") parts.Add("DLSS " + DlssName(g.DlssMode));
            else if (g.Upscaler == "fsr") parts.Add("FSR");
            string rate = g.MenuFrameRate;
            if (rate != null && rate != "0") parts.Add(T("discordTarget",rate));
        }
        string state = name + (parts.Count > 0 ? " · " + String.Join(" · ",parts) : "");
        if (state.Length > 64) state = name;
        discord.Show(LegacyActivity(T("discordPlaying"),state,console == "series-s" ? "series-s" : "series-x",started));
    }
    void PresenceCard(Panel panel) {
        var card = Card(panel,T("discordTitle"),null);
        bool ready = PresenceConfig.Configured;
        bool share = ready && PresenceConfig.GameEnabled;
        CheckBox title = null;
        string hint = !ready ? "discordSoon" : share ? "discordGameHint" : "discordPresenceHint";
        Opt(card,T("discordPresence"),null,T(hint),Switch(T("discordPresence"),ready && !prefs.discordHidden,ready,on => {
            prefs.discordHidden = !on;
            if (title != null) title.IsEnabled = on;
            if (!on) PresenceStop();
            Persist();
            if (on) PresenceStart();
        }),null,ready ? null : T("soon"));
        if (!share) return;
        title = Switch(T("discordGameTitle"),prefs.discordGameTitle,!prefs.discordHidden,on => {
            if (prefs.discordHidden) return;
            prefs.discordGameTitle = on;
            UpdateDiscordActivity();
            Persist();
        });
        Opt(card,T("discordGameTitle"),null,null,title);
    }
}
}
