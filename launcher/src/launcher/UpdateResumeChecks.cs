using System;
using System.IO;
using System.Linq;
using System.Windows.Automation;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void UpdateResumeChecks(string root) {
        const string feature = "KELVAROQ_UPDATE_RESUME";
        const string before = "0.3.1-test.40", after = "0.3.1-test.41", tag = "v" + after;
        Action<bool,string> need = (ok,why) => {
            if (!ok) throw new InvalidOperationException("updateResume: " + why);
        };
        var store = new UpdateStore(Path.Combine(root,"queue"),Path.Combine(root,"first"));
        string saved = Environment.GetEnvironmentVariable(feature);
        try {
            Environment.SetEnvironmentVariable(feature,null);
            string queue = Path.Combine(root,"queue"), shared = Path.Combine(queue,"update.json");
            var plan = UpdateStoreChecks.Plan(store,queue);
            foreach (string state in new[]{"staged","rolledback","reported"}) {
                plan.state = state;
                string snapshot = Files.Json.Serialize(plan);
                File.WriteAllText(shared,snapshot);
                need(store.Ready(tag) == null && store.Pending() == null && File.ReadAllText(shared) == snapshot,"shared replay");
            }
            plan.state = "applied";
            File.WriteAllText(shared,Files.Json.Serialize(plan));
            need(!Updater.RecoverIfInterrupted(store,after) && store.Pending().state == "applied","wait for the window");
            Updater.Confirm(store,after);
            need(Files.Json.Deserialize<UpdateRecord>(File.ReadAllText(shared)).state == "confirmed","legacy confirmation");

            var local = UpdateStoreChecks.Plan(store,store.Root);
            store.Publish(local);
            need(!Updater.RecoverIfInterrupted(store,before) && store.Ready(tag) != null,"staged restart");
            string file = Path.Combine(store.Install,"sample.txt");
            File.WriteAllText(file,"original");
            Updater.Apply(local,store);
            local.state = "applying";
            store.Save(local);
            need(Updater.RecoverIfInterrupted(store,after) && File.ReadAllText(file) == "original","partial copy");
            need(store.Load().reason == "interrupted" && store.Ready(tag) == null,"rollback");
            Environment.SetEnvironmentVariable(feature,"0");
            store.Publish(UpdateStoreChecks.Plan(store,store.Root));
            Updater.Apply(store.Ready(tag),store);
            need(Updater.RecoverIfInterrupted(store,after),"legacy behaviour");
        } finally { Environment.SetEnvironmentVariable(feature,saved); }
        Console.WriteLine("updateResume: staged, interrupted, confirmed");
    }
}
}
