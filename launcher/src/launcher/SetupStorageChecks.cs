using System;
using System.IO;
using System.Linq;
using System.Windows.Automation;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void SetupStorageChecks(string root,string home,Preferences initial) {
        const string feature = "KELVAROQ_SETUP_STORAGE";
        Action<bool,string> need = (ok,why) => {
            if (!ok) throw new InvalidOperationException("setupStorage: " + why);
        };
        string saved = Environment.GetEnvironmentVariable(feature);
        try {
            Environment.SetEnvironmentVariable(feature,null);
            UiContext();
            var shell = new Shell(home,new Preferences { language = "en" },true);
            shell.prefs.library.Clear();
            shell.page = "setup";
            shell.setupStep = SetupIndex("game");
            shell.RenderPage(false);
            var names = LogicalAll<Button>(shell.stage).Select(b => AutomationProperties.GetName(b)).ToList();
            foreach (string key in new[]{"data","cache"})
                need(names.Contains(shell.T(key) + " · " + shell.T("move")),"first step " + key);
            Environment.SetEnvironmentVariable(feature,"0");
            shell.RenderPage(false);
            need(!LogicalTexts(shell.stage).Contains(shell.T("setupStorageHint")),"switch");
            Environment.SetEnvironmentVariable(feature,null);

            Func<Action,string> refused = act => {
                try { act(); } catch (Problem e) { return e.Message; }
                return null;
            };
            need(refused(() => StorageChoice.Select(initial,home,Product.Base,false)) == "storageProgram","program folder");
            need(refused(() => StorageChoice.Select(initial,home,home,true)) == "overlap","settings");
            need(refused(() => StorageChoice.Select(initial,home,initial.data,true)) == "overlap","data");
            string parent = Path.Combine(root,"other"), game = Directory.CreateDirectory(Path.Combine(root,"sample")).FullName;
            string image = Path.Combine(game,"sample.exe");
            File.WriteAllBytes(image,new byte[0]);
            File.WriteAllText(Path.Combine(game,"MicrosoftGame.Config"),"<Game><ExecutableList><Executable Name='sample.exe'/></ExecutableList></Game>");
            initial.library.Add(new GameEntry { path = image });
            need(refused(() => StorageChoice.Select(initial,home,game,true)) == "storageGame","installation");
            initial.library.Clear();

            Directory.CreateDirectory(initial.data);
            File.WriteAllText(Path.Combine(initial.data,"save"),"original");
            var p = initial;
            foreach (bool cache in new[]{false,true}) {
                var next = StorageChoice.Select(p,home,parent,cache);
                string dest = cache ? next.cache : next.data;
                Relocation.Move(cache ? p.cache : p.data,dest,n => {},useNew => (useNew ? next : p).Write(home));
                p = Preferences.Load(home);
                need(Directory.Exists(dest) && (cache ? p.ActiveCache : p.ActiveData) == dest,"saved selection");
            }
            need(p.ActiveData == Path.Combine(parent,"Kelvaroq-data") && p.ActiveCache == Path.Combine(parent,"Kelvaroq-cache") &&
                File.ReadAllText(Path.Combine(p.ActiveData,"save")) == "original","separate subfolders");
            need(refused(() => StorageChoice.Select(initial,home,parent,true)) == "destinationExists","no overwrite");
            foreach (string code in Locale.Codes) {
                var l = new Locale(code);
                foreach (string key in new[]{"setupStorageHint","storageProgram","storageGame","storageBusy"})
                    need(!String.IsNullOrWhiteSpace(l.T(key)),key);
            }
        } finally { Environment.SetEnvironmentVariable(feature,saved); }
        Console.WriteLine("setupStorage: first step, refusal, relocation, reload");
    }
}
}
