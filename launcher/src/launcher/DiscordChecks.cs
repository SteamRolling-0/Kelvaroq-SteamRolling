// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.IO.Pipes;
using System.Linq;
using System.Text;
using System.Windows;
using System.Windows.Controls;
using JsonMap = System.Collections.Generic.Dictionary<string,object>;

namespace Kelvaroq {
internal sealed partial class Shell {
    static void RequireDiscord(bool ok,string reason) {
        if (!ok) throw new InvalidOperationException("discordGame: " + reason);
    }

    internal static void DiscordGameChecks(string root,string home) {
        const string flag = "KELVAROQ_DISCORD_GAME";
        string saved = Environment.GetEnvironmentVariable(flag);
        UiContext();
        try {
            Environment.SetEnvironmentVariable(flag,null);
            RequireDiscord(PresenceConfig.GameEnabled,"feature default");
            var p = Files.Json.Deserialize<Preferences>("{\"language\":\"fr\",\"discordHidden\":false}");
            RequireDiscord(!p.discordHidden && !p.discordGameTitle,"old consent");
            var shell = new Shell(home,p,true);
            try {
                shell.CheckDiscordPipe(root);
                foreach (string code in Locale.Codes) {
                    var words = new Locale(code);
                    foreach (string key in new[]{"discordIdle","journalRunning","discordGameTitle","discordGameHint"})
                        RequireDiscord(!String.IsNullOrWhiteSpace(words.T(key)),key + " " + code);
                }
            } finally { shell.PresenceStop(); shell.Close(); }
            Console.WriteLine("discordGame: pipe, consent, session, privacy and rollback OK");
        } finally { Environment.SetEnvironmentVariable(flag,saved); }
    }

    void CheckDiscordPipe(string folder) {
        string config = Path.Combine(folder,"MicrosoftGame.Config");
        string path = Path.Combine(folder,"private-file.exe");
        const string manifest = "<Game><ShellVisuals DefaultDisplayName=\"{0}\"/><ExecutableList>"
            + "<Executable Name=\"private-file.exe\"/></ExecutableList></Game>";
        File.WriteAllBytes(path,new byte[0]);
        File.WriteAllText(config,String.Format(manifest,"  Essai   &amp; Éclat  "));
        var game = new GameEntry { path = path, title = GamePackage.Read(folder).Title };
        string declared = Installation.Select(path).DisplayName;
        RequireDiscord(game.Title == "Essai & Éclat" && declared == game.Title,"library title");
        current = new GameEntry { title = "Other selection" };
        var card = new StackPanel();
        PresenceCard(card);
        var switches = LogicalAll<CheckBox>(card).ToList();
        var master = switches.Single(c => NameOf(c) == T("discordPresence"));
        var title = switches.Single(c => NameOf(c) == T("discordGameTitle"));
        RequireDiscord(master.IsChecked == true && title.IsChecked == false && title.IsEnabled,"initial switches");
        Action<CheckBox,bool> select = (control,on) => {
            control.IsChecked = on;
            control.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
        };
        var start = new DateTime(2026,1,1,0,0,0,DateTimeKind.Utc);
        string prefix = "kelvaroq-test-" + Guid.NewGuid().ToString("N") + "-";
        using (var pipe = new NamedPipeServerStream(prefix + "0",PipeDirection.InOut,1,PipeTransmissionMode.Byte,PipeOptions.Asynchronous)) {
            var connected = pipe.WaitForConnectionAsync();
            select(master,false);
            ConnectPresence(prefix);
            PresencePlaying(declared);
            PresenceIdle();
            RequireDiscord(prefs.discordHidden && !title.IsEnabled && discord == null && !connected.IsCompleted,"disabled connection");
            select(master,true);
            RequireDiscord(title.IsEnabled && discord == null,"demo must stay offline");
            ConnectPresence(prefix);
            RequireDiscord(connected.Wait(5000),"local pipe");
            var hello = DiscordFrame(pipe,0);
            RequireDiscord(hello.Count == 2 && (int)hello["v"] == 1 && (string)hello["client_id"] == PresenceConfig.DiscordAppId,"handshake");
            CheckDiscordActivity(pipe,null,false);

            playing = true; playGame = game; playStarted = start;
            PresencePlaying(declared);
            CheckDiscordActivity(pipe,null,true);
            select(title,true);
            RequireDiscord(Files.Json.Deserialize<Preferences>(Files.Json.Serialize(prefs)).discordGameTitle,"saved choice");
            CheckDiscordActivity(pipe,game.Title,true);
            PresencePlaying(declared);
            CheckDiscordActivity(pipe,game.Title,true);
            select(title,false);
            CheckDiscordActivity(pipe,null,true);
            select(title,true);
            CheckDiscordActivity(pipe,game.Title,true);
            playing = false; playGame = null;
            PresenceIdle();
            CheckDiscordActivity(pipe,null,false);

            File.WriteAllText(config,String.Format(manifest,"ms-resource:label"));
            game.title = GamePackage.Read(folder).Title;
            playing = true; playGame = game;
            PresencePlaying(Installation.Select(path).DisplayName);
            CheckDiscordActivity(pipe,null,true);
            game.title = null;
            RequireDiscord(game.Title == (GameFolder.Enabled ? GameFolder.FallbackTitle(path) : "private-file") && (!GameFolder.Enabled || game.Title != "private-file"),"file fallback");
            PresencePlaying(null);
            CheckDiscordActivity(pipe,null,true);
            game.title = "Old name";
            RequireDiscord(SharedTitle(game,declared) == null,"stale title");
            foreach (string unsafeName in new[]{""," ","X",path,@"\\host\share","dir/file","D:local","private-file.exe",
                                               "a@b","a\nb","bad\uD800",new string('a',121)}) {
                game.title = unsafeName;
                RequireDiscord(SharedTitle(game,unsafeName) == null,"unsafe title");
            }
            foreach (string valid in new[]{"AB","Essai : édition",new string('a',120)}) {
                game.title = valid;
                RequireDiscord(SharedTitle(game,valid) == valid,"title bounds");
            }
            Environment.SetEnvironmentVariable("KELVAROQ_DISCORD_GAME","0");
            var legacy = new StackPanel();
            PresenceCard(legacy);
            RequireDiscord(LogicalAll<CheckBox>(legacy).Count() == 1 &&
                LogicalAll<TextBlock>(legacy).Any(t => t.Text == T("discordPresenceHint")),"legacy setting");
            game.title = declared;
            LegacyPresencePlaying("series-s",null,start);
            var prior = DiscordActivity(pipe);
            RequireDiscord((string)prior["details"] == T("discordPlaying") && (string)prior["state"] == "Series S" &&
                (string)((JsonMap)prior["assets"])["small_image"] == PresenceConfig.SeriesSAsset,"legacy activity");
            Environment.SetEnvironmentVariable("KELVAROQ_DISCORD_GAME","1");
            PresencePlaying(declared);
            CheckDiscordActivity(pipe,game.Title,true);
            select(master,false);
            playing = false; playGame = null;
            PresenceIdle();
            var end = pipe.ReadAsync(new byte[1],0,1);
            RequireDiscord(end.Wait(5000) && end.Result == 0 && discord == null && prefs.discordHidden,"frame after withdrawal");
        }
    }

    static void CheckDiscordActivity(Stream pipe,string title,bool inGame) {
        var activity = DiscordActivity(pipe);
        RequireDiscord((string)activity["state"] == (inGame ? "En jeu" : "Dans le lanceur"),"state");
        var assets = (JsonMap)activity["assets"];
        RequireDiscord(assets.Count == 1 && (string)assets["large_image"] == "kelvaroq_logo","logo only");
        RequireDiscord(title == null ? !activity.ContainsKey("details") : (string)activity["details"] == title,"library title in details");
        if (inGame) {
            var times = (JsonMap)activity["timestamps"];
            RequireDiscord(times.Count == 1 && Convert.ToInt64(times["start"]) == 1767225600L,"session clock");
        }
        RequireDiscord(activity.Count == 2 + (inGame ? 1 : 0) + (title == null ? 0 : 1),"extra fields");
    }

    static JsonMap DiscordActivity(Stream pipe) {
        var message = DiscordFrame(pipe,1);
        var args = (JsonMap)message["args"];
        Guid nonce;
        RequireDiscord(message.Count == 3 && (string)message["cmd"] == "SET_ACTIVITY" &&
            Guid.TryParse((string)message["nonce"],out nonce) && args.Count == 2 && (int)args["pid"] > 0,"activity envelope");
        return (JsonMap)args["activity"];
    }

    static JsonMap DiscordFrame(Stream pipe,int opcode) {
        var header = DiscordBytes(pipe,8);
        int size = BitConverter.ToInt32(header,4);
        RequireDiscord(BitConverter.ToInt32(header,0) == opcode && size > 0 && size < 4096,"frame header");
        var frame = Files.Json.Deserialize<JsonMap>(new UTF8Encoding(false,true).GetString(DiscordBytes(pipe,size)));
        byte[] response = Encoding.UTF8.GetBytes(opcode == 0 ? "{\"evt\":\"READY\"}" : "{}");
        byte[] bytes = BitConverter.GetBytes(1).Concat(BitConverter.GetBytes(response.Length)).Concat(response).ToArray();
        pipe.Write(bytes,0,bytes.Length);
        return frame;
    }

    static byte[] DiscordBytes(Stream pipe,int count) {
        var bytes = new byte[count];
        for (int n = 0; n < count;) {
            var read = pipe.ReadAsync(bytes,n,count - n);
            RequireDiscord(read.Wait(5000) && read.Result > 0,"incomplete frame");
            n += read.Result;
        }
        return bytes;
    }
}
}
