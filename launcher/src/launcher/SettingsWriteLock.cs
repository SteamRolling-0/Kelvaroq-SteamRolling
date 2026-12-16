// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Threading;

namespace Kelvaroq {
internal static class SettingsWriteLock {
    internal const string Name = @"Local\KelvaroqSettingsWrite";
    internal static readonly TimeSpan Wait = TimeSpan.FromSeconds(2);
    internal static Action<string> Said;
    static int late;
    internal static int Late { get { return late; } }

    internal static void Run(Action write,string what = null) {
        using (Hold(what)) write();
    }
    internal static T Run<T>(Func<T> write,string what = null) {
        using (Hold(what)) return write();
    }
    internal static IDisposable Hold(string what = null) { return new Holder(what); }

    sealed class Holder : IDisposable {
        Mutex mutex;
        bool held;
        internal Holder(string what) {
            mutex = new Mutex(false,Name);
            try { held = mutex.WaitOne(Wait); }
            catch (AbandonedMutexException) { held = true; }
            if (held) return;
            Interlocked.Increment(ref late);
            var say = Said;
            if (say != null) {
                try { say("Settings: " + (what ?? "a shared settings file") + " written without the write lock, another program held it for "
                    + (int)Wait.TotalSeconds + " s"); }
                catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
            }
        }
        public void Dispose() {
            if (mutex == null) return;
            try { if (held) mutex.ReleaseMutex(); }
            finally { mutex.Dispose(); mutex = null; }
        }
    }
}
}
