using System;
using System.Threading.Tasks;

namespace Kelvaroq {
internal sealed partial class Shell {
    readonly object settingsOrder = new object();
    Task settingsTail = Task.FromResult(0);
    internal Action BeforeSettingsWrite;
    internal Task SettingsSaved { get { lock (settingsOrder) return settingsTail; } }

    void Persist() {
        if (!demo) WriteSettings(prefs);
    }
    Task WriteSettings(Preferences selected) {
        string snapshot = selected.Snapshot();
        Action write = delegate {
            if (BeforeSettingsWrite != null) BeforeSettingsWrite();
            Files.Json.Deserialize<Preferences>(snapshot).Write(home);
        };
        lock (settingsOrder) {
            if (!Product.Enabled("KELVAROQ_SETTINGS_ASYNC") && settingsTail.IsCompleted) {
                write();
                return settingsTail = Task.FromResult(0);
            }
            return QueueSettings(write);
        }
    }
    Task QueueSettings(Action work) {
        lock (settingsOrder) {
            settingsTail = settingsTail.ContinueWith(prior => {
                if (prior.IsFaulted) GC.KeepAlive(prior.Exception);
                work();
            },TaskScheduler.Default);
            var tracking = checkWrites;
            if (tracking != null) lock (tracking) tracking.Add(settingsTail);
            return settingsTail;
        }
    }
    internal void FinishSettings() {
        SettingsSaved.GetAwaiter().GetResult();
    }
}
}
