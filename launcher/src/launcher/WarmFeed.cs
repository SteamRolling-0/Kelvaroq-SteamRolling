// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Threading.Tasks;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed class WarmFeed<T> : IProgress<T>, IDisposable {
    readonly object gate = new object();
    readonly Action<T> show;
    readonly DispatcherTimer timer;
    T latest;
    bool pending, closed;

    internal WarmFeed(Action<T> show) {
        this.show = show;
        timer = new DispatcherTimer(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(200) };
        timer.Tick += Tick;
        timer.Start();
    }

    public void Report(T value) {
        lock (gate) {
            if (closed) return;
            latest = value;
            pending = true;
        }
    }

    void Tick(object sender,EventArgs args) { Drain(); }
    void Drain() {
        T value;
        lock (gate) {
            if (!pending) return;
            value = latest;
            pending = false;
        }
        show(value);
    }

    public void Dispose() {
        timer.Stop();
        timer.Tick -= Tick;
        lock (gate) closed = true;
        Drain();
    }
}

internal sealed partial class Shell {
    async Task<TResult> ObserveWarm<T,TResult>(Action<T> show,Func<IProgress<T>,TResult> run) {
        if (!WarmSnapshot.Live) {
            var report = new System.Progress<T>(show);
            return await Task.Run(() => run(report));
        }
        using (var feed = new WarmFeed<T>(value => Guard(() => show(value))))
            return await Task.Run(() => run(feed));
    }

    void ShowWarmProgress(WarmupProgress value) {
        warmValue = value;
        warmClock.Add((Now - warmStart).TotalSeconds,value.Done);
        UpdateWarm();
    }
}
}
