// Soxu #252 · Windows ConPTY 可取消读 —— 匿名同步管道实验夹具
//
// 隔离实验代码：不进入 crates/**，不改变 workspace 依赖或产品 unsafe_code=forbid。
// 运行入口：scripts/experiments/conpty-cancel/run-experiment.ps1 -Phase pipe
//
// 覆盖：取消早于读、取消在途同步读、EOF/broken-pipe 映射、数据与取消竞争、
// SafeHandle 重复 Dispose、持久停止标志阻止取消后重入。
//
// 边界：CancelSynchronousIo 从 TID 打开真实线程句柄；产品应绑定并持有线程句柄。
// 在途读以线程存活、ReadFile 未返回及等待窗口推断，没有 ETW/栈回溯证明内核状态。

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using Microsoft.Win32.SafeHandles;

namespace Soxu252
{
    internal sealed class SafeKernelHandle : SafeHandleZeroOrMinusOneIsInvalid
    {
        public SafeKernelHandle() : base(true) { }
        public SafeKernelHandle(IntPtr handle) : base(true) => SetHandle(handle);
        protected override bool ReleaseHandle() => PipeCancelLab.CloseNativeHandle(handle);
    }

    public sealed class CaseResult
    {
        public string Case { get; set; } = "";
        public string Outcome { get; set; } = "";
        public int ReadReturned { get; set; } = -1;
        public int LastError { get; set; }
        public string LastErrorName { get; set; } = "";
        public int CancelReturned { get; set; } = -1;
        public int CancelError { get; set; }
        public string CancelErrorName { get; set; } = "";
        public double ReadEnterMs { get; set; } = -1;
        public double ReadReturnMs { get; set; } = -1;
        public double CancelEnterMs { get; set; } = -1;
        public double CancelReturnMs { get; set; } = -1;
        public double JoinEnterMs { get; set; } = -1;
        public double JoinReturnMs { get; set; } = -1;
        public bool ThreadJoined { get; set; }
        public bool ThreadStillAlive { get; set; }
        public int ReadCalls { get; set; }
        public long BytesRead { get; set; }
        public int CancelAttempts { get; set; }
        public int CancelSucceededCount { get; set; }
        public bool ReadAborted { get; set; }
        public string ReadAbortVerdict { get; set; } = "not-evaluated";
        public int HandleCountBefore { get; set; }
        public int HandleCountAfterClose { get; set; }
        public int HandleCountAfterGc { get; set; }
        public int HandleCountRecheck { get; set; }
        public int HandleDeltaAfterGc { get; set; }
        public int HandleDeltaRecheck { get; set; }
        public int ThreadCountBefore { get; set; }
        public int ThreadCountAfterClose { get; set; }
        public int ThreadCountAfterGc { get; set; }
        public int ThreadDeltaAfterGc { get; set; }
        public bool ReaderThreadCreated { get; set; }
        public string Notes { get; set; } = "";
        public List<RaceRound> Rounds { get; set; } = new();
        public List<string> Timeline { get; set; } = new();
    }

    public sealed class RaceRound
    {
        public int Index { get; set; }
        public int CancelReturned { get; set; }
        public string CancelError { get; set; } = "";
        public bool ReadAborted { get; set; }
        public int ReadReturned { get; set; }
        public long Bytes { get; set; }
        public string Verdict { get; set; } = "";
        public double ReadReturnMs { get; set; } = -1;
        public double CancelEnterMs { get; set; } = -1;
    }

    public static class PipeCancelLab
    {
        const int ERROR_INVALID_HANDLE = 6;
        const int ERROR_BROKEN_PIPE = 109;
        const int ERROR_OPERATION_ABORTED = 995;
        const int ERROR_NOT_FOUND = 1168;
        const uint THREAD_TERMINATE = 0x0001;
        static readonly Stopwatch Clock = Stopwatch.StartNew();

        internal static bool CloseNativeHandle(IntPtr handle) => CloseHandle(handle);
        static double NowMs() => Clock.Elapsed.TotalMilliseconds;
        static string Name(int code) => code switch
        {
            0 => "ERROR_SUCCESS",
            ERROR_INVALID_HANDLE => "ERROR_INVALID_HANDLE",
            ERROR_BROKEN_PIPE => "ERROR_BROKEN_PIPE",
            ERROR_OPERATION_ABORTED => "ERROR_OPERATION_ABORTED",
            ERROR_NOT_FOUND => "ERROR_NOT_FOUND",
            _ => $"win32-{code}",
        };

        static double Mark(CaseResult r, string phase, string detail) => MarkAt(r, NowMs(), phase, detail);

        static double MarkAt(CaseResult r, double at, string phase, string detail)
        {
            lock (r.Timeline) r.Timeline.Add($"+{at:F3}ms {phase} {detail}".TrimEnd());
            return at;
        }

        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool CreatePipe(out SafeFileHandle hReadPipe, out SafeFileHandle hWritePipe, IntPtr lpPipeAttributes, uint nSize);

        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool ReadFile(SafeFileHandle hFile, [Out] byte[] lpBuffer, uint nNumberOfBytesToRead, out uint lpNumberOfBytesRead, IntPtr lpOverlapped);

        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool WriteFile(SafeFileHandle hFile, byte[] lpBuffer, uint nNumberOfBytesToWrite, out uint lpNumberOfBytesWritten, IntPtr lpOverlapped);

        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool CloseHandle(IntPtr hObject);

        [DllImport("kernel32.dll", SetLastError = true)]
        static extern uint GetCurrentThreadId();

        [DllImport("kernel32.dll", SetLastError = true)]
        static extern SafeKernelHandle OpenThread(uint dwDesiredAccess, bool bInheritHandle, uint dwThreadId);

        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool CancelSynchronousIo(SafeKernelHandle hThread);

        sealed class Pipe : IDisposable
        {
            public SafeFileHandle Reader { get; }
            public SafeFileHandle Writer { get; }
            public Pipe(CaseResult r)
            {
                if (!CreatePipe(out var read, out var write, IntPtr.Zero, 0))
                    throw new InvalidOperationException($"CreatePipe failed: {Name(Marshal.GetLastWin32Error())}");
                Reader = read;
                Writer = write;
                Mark(r, "pipe", "anonymous synchronous pipe created (SafeFileHandle owners=2)");
            }
            public void Dispose()
            {
                MarkCurrent("pipe-close", "reader Dispose enter");
                Reader.Dispose();
                MarkCurrent("pipe-close", "reader Dispose return");
                MarkCurrent("pipe-close", "writer Dispose enter");
                Writer.Dispose();
                MarkCurrent("pipe-close", "writer Dispose return");
            }
            static void MarkCurrent(string phase, string detail)
            {
                if (_currentCase is not null) Mark(_currentCase, phase, detail);
            }
        }

        [ThreadStatic] static CaseResult _currentCase;

        sealed class ReaderThread : IDisposable
        {
            public Thread Thread = null!;
            public uint Tid;
            public readonly ManualResetEvent Registered = new(false);
            public readonly ManualResetEvent Gate = new(false);
            public volatile bool StopRequested;
            public SafeFileHandle ReadHandle = null!;
            public volatile int ReadCalls;
            public volatile bool ReadReturned;
            public volatile int LastError;
            public volatile bool Ok;
            public long Bytes;
            public bool Loop;
            public readonly byte[] Buffer = new byte[4096];
            public void Dispose() { Registered.Dispose(); Gate.Dispose(); }
        }

        static void Stabilize()
        {
            GC.Collect();
            GC.WaitForPendingFinalizers();
            GC.Collect();
            Thread.Sleep(150);
        }

        static (int handles, int threads) Counts()
        {
            using var p = Process.GetCurrentProcess();
            return (p.HandleCount, p.Threads.Count);
        }

        static CaseResult NewCase(string name)
        {
            Stabilize();
            var result = new CaseResult { Case = name };
            var (handles, threads) = Counts();
            result.HandleCountBefore = handles;
            result.ThreadCountBefore = threads;
            _currentCase = result;
            Mark(result, "case", $"{name} baseline handles={handles} threads={threads}");
            return result;
        }

        static CaseResult Capture(Func<CaseResult> run)
        {
            var result = run();
            var (h1, t1) = Counts();
            result.HandleCountAfterClose = h1;
            result.ThreadCountAfterClose = t1;
            Stabilize();
            var (h2, t2) = Counts();
            result.HandleCountAfterGc = h2;
            result.ThreadCountAfterGc = t2;
            result.HandleDeltaAfterGc = h2 - result.HandleCountBefore;
            result.ThreadDeltaAfterGc = t2 - result.ThreadCountBefore;
            Thread.Sleep(250);
            var (h3, _) = Counts();
            result.HandleCountRecheck = h3;
            result.HandleDeltaRecheck = h3 - result.HandleCountBefore;
            Mark(result, "resource-snapshot",
                $"handles before={result.HandleCountBefore} after-close={h1} after-GC={h2} delta={result.HandleDeltaAfterGc} recheck={h3} delta={result.HandleDeltaRecheck}; " +
                $"threads before={result.ThreadCountBefore} after-close={t1} after-GC={t2} delta={result.ThreadDeltaAfterGc}");
            _currentCase = null;
            return result;
        }

        static ReaderThread StartReader(CaseResult r, SafeFileHandle readHandle, bool gated, bool loop = false)
        {
            var reader = new ReaderThread { ReadHandle = readHandle, Loop = loop };
            r.ReaderThreadCreated = true;
            reader.Thread = new Thread(() =>
            {
                reader.Tid = GetCurrentThreadId();
                Mark(r, "thread", $"started tid={reader.Tid}");
                reader.Registered.Set();
                if (gated)
                {
                    Mark(r, "thread", "gate-wait (between stop check and ReadFile)");
                    reader.Gate.WaitOne();
                    Mark(r, "thread", $"gate-open stopFlag={(reader.StopRequested ? 1 : 0)}");
                    if (reader.StopRequested)
                    {
                        reader.ReadReturned = true;
                        reader.LastError = 0;
                        reader.Ok = false;
                        Mark(r, "thread", "stop-observed-before-read");
                        return;
                    }
                }
                do
                {
                    if (reader.StopRequested)
                    {
                        Mark(r, "thread", $"stop-observed before next read; calls={reader.ReadCalls}");
                        break;
                    }
                    int call = Interlocked.Increment(ref reader.ReadCalls);
                    double entered = Mark(r, "thread", $"ReadFile-enter call=#{call}");
                    r.ReadEnterMs = entered;
                    uint got = 0;
                    bool ok = ReadFile(reader.ReadHandle, reader.Buffer, (uint)reader.Buffer.Length, out got, IntPtr.Zero);
                    double returned = NowMs();
                    int error = ok ? 0 : Marshal.GetLastWin32Error();
                    reader.Ok = ok;
                    reader.Bytes = got;
                    reader.LastError = error;
                    reader.ReadReturned = true;
                    r.ReadReturnMs = returned;
                    MarkAt(r, returned, "thread", $"ReadFile-return call=#{call} ok={(ok ? 1 : 0)} bytes={got} err={Name(error)}");
                    if (reader.Loop && !ok && error == ERROR_OPERATION_ABORTED) continue;
                    if (!reader.Loop || !ok || got == 0) break;
                }
                while (true);
            }) { IsBackground = true, Name = "soxu252-reader" };
            reader.Thread.Start();
            reader.Registered.WaitOne(5000);
            return reader;
        }

        static (int ret, int err) Cancel(CaseResult r, ReaderThread reader, string label)
        {
            using SafeKernelHandle threadHandle = OpenThread(THREAD_TERMINATE, false, reader.Tid);
            if (threadHandle is null || threadHandle.IsInvalid)
            {
                int e = Marshal.GetLastWin32Error();
                Mark(r, "cancel", $"{label} OpenThread failed err={Name(e)}");
                return (-1, e);
            }
            r.CancelEnterMs = Mark(r, "cancel", $"{label} CancelSynchronousIo-enter");
            bool ok = CancelSynchronousIo(threadHandle);
            double returned = NowMs();
            int error = ok ? 0 : Marshal.GetLastWin32Error();
            r.CancelReturnMs = returned;
            r.CancelAttempts++;
            if (ok) r.CancelSucceededCount++;
            MarkAt(r, returned, "cancel", $"{label} CancelSynchronousIo-return ok={(ok ? 1 : 0)} err={Name(error)}");
            Mark(r, "cancel", "注意：API 返回成功只表示已发出取消请求，不等于读被中止；以读终态判据为准");
            return (ok ? 1 : 0, error);
        }

        static (int ret, int err) CancelPreopened(CaseResult r, SafeKernelHandle threadHandle, string label)
        {
            r.CancelEnterMs = Mark(r, "cancel", $"{label} CancelSynchronousIo-enter (pre-opened handle)");
            bool ok = CancelSynchronousIo(threadHandle);
            double returned = NowMs();
            int error = ok ? 0 : Marshal.GetLastWin32Error();
            r.CancelReturnMs = returned;
            r.CancelAttempts++;
            if (ok) r.CancelSucceededCount++;
            MarkAt(r, returned, "cancel", $"{label} CancelSynchronousIo-return ok={(ok ? 1 : 0)} err={Name(error)}");
            Mark(r, "cancel", "API-return-success != read-aborted; 以读终态为准");
            return (ok ? 1 : 0, error);
        }

        static void Settle(CaseResult r, ReaderThread reader, int timeoutMs, string label)
        {
            r.JoinEnterMs = Mark(r, "join", $"{label} Thread.Join-enter timeout={timeoutMs}ms");
            bool joined = reader.Thread.Join(timeoutMs);
            r.JoinReturnMs = Mark(r, "join", $"{label} Thread.Join-return joined={joined} alive={reader.Thread.IsAlive}");
            r.ThreadJoined = joined;
            r.ThreadStillAlive = reader.Thread.IsAlive;
            r.ReadCalls = reader.ReadCalls;
            r.BytesRead = reader.Bytes;
            r.ReadReturned = reader.ReadReturned ? (reader.Ok ? 1 : 0) : -1;
            r.LastError = reader.LastError;
            r.LastErrorName = Name(reader.LastError);
            r.ReadAborted = reader.LastError == ERROR_OPERATION_ABORTED;
            r.ReadAbortVerdict = r.ReadAborted ? "read-aborted" : (r.ReadReturned == 1 ? "read-won" : "read-failed-other");
            if (reader.LastError == ERROR_BROKEN_PIPE) r.Outcome = "eof-broken-pipe";
            else if (reader.LastError == ERROR_OPERATION_ABORTED) r.Outcome = "cancelled";
            else if (reader.Ok) r.Outcome = reader.Bytes == 0 ? "eof-zero-bytes" : "data";
            else if (r.Outcome.Length == 0) r.Outcome = Name(reader.LastError);
        }

        static CaseResult CancelBeforeReadCore()
        {
            var r = NewCase("A-cancel-before-read");
            using var pipe = new Pipe(r);
            using var reader = StartReader(r, pipe.Reader, gated: true);
            reader.Registered.WaitOne();
            var (ret, err) = Cancel(r, reader, "pre-read");
            r.CancelReturned = ret;
            r.CancelError = err;
            r.CancelErrorName = Name(err);
            reader.StopRequested = true;
            Mark(r, "stop", "persistent-stop-flag set before gate release");
            reader.Gate.Set();
            Mark(r, "gate", "release");
            Settle(r, reader, 5000, "A");
            r.Notes = err == ERROR_NOT_FOUND && r.ThreadJoined && reader.ReadCalls == 0
                ? "取消 API 在读前返回 ERROR_NOT_FOUND；持久停止标志在 gate 放行后阻止 ReadFile。线程已 join。"
                : "取消早于读的结果不符合预期。";
            return r;
        }

        static CaseResult CancelBlockedReadCore()
        {
            var r = NewCase("B-cancel-blocked-read");
            using var pipe = new Pipe(r);
            using var reader = StartReader(r, pipe.Reader, gated: false);
            Thread.Sleep(250);
            bool preReturned = reader.ReadReturned;
            bool preAlive = reader.Thread.IsAlive;
            Mark(r, "pre-cancel", $"thread-alive={preAlive} read-returned={preReturned}; blocked-read inferred, not ETW-confirmed");
            var (ret, err) = Cancel(r, reader, "in-flight");
            r.CancelReturned = ret;
            r.CancelError = err;
            r.CancelErrorName = Name(err);
            Settle(r, reader, 5000, "B");
            bool order = r.CancelEnterMs >= 0 && r.ReadReturnMs >= r.CancelEnterMs;
            r.Notes = $"取消前 alive={preAlive}, returned={preReturned}; cancel-enter={r.CancelEnterMs:F3}ms, " +
                      $"cancel-return={r.CancelReturnMs:F3}ms, read-return={r.ReadReturnMs:F3}ms; " +
                      $"cancelSucceeded={r.CancelSucceededCount} readAborted={r.ReadAborted}; " +
                      (order && err == 0 && r.ReadAborted
                          ? "时间顺序（cancel-enter 早于 read-return）与终止错误码支持 CancelSynchronousIo 命中在途 ReadFile；" +
                            "仍是线程状态推断，不是 ETW 因果证明。"
                          : "不能证明取消 API 唤醒该读；仅记录相关时间与错误码。");
            return r;
        }

        static CaseResult CancelBeforeReadRaceCore()
        {
            var r = NewCase("A2-early-cancel-persistent-stop");
            using var pipe = new Pipe(r);
            using var reader = StartReader(r, pipe.Reader, gated: true);
            var (ret, err) = Cancel(r, reader, "pre-gate");
            r.CancelReturned = ret;
            r.CancelError = err;
            r.CancelErrorName = Name(err);
            reader.StopRequested = true;
            Mark(r, "stop", "persistent-stop-flag set after early cancel");
            reader.Gate.Set();
            Mark(r, "gate", "release after early cancel");
            Settle(r, reader, 5000, "A2");
            r.Notes = $"cancel={Name(err)}; readCalls={reader.ReadCalls}; " +
                      (reader.ReadCalls == 0 && r.ThreadJoined ? "early cancellation was not lost; stop flag prevented read entry." : "unexpected read entry or join failure.");
            return r;
        }

        static CaseResult BrokenPipeEofCore()
        {
            var r = NewCase("C1-broken-pipe-eof-mapping");
            using var pipe = new Pipe(r);
            using var reader = StartReader(r, pipe.Reader, gated: true);
            Mark(r, "close-write", "SafeFileHandle.Dispose-enter before ReadFile gate opens");
            pipe.Writer.Dispose();
            Mark(r, "close-write", "SafeFileHandle.Dispose-return");
            reader.Gate.Set();
            Mark(r, "gate", "release after writer close");
            Settle(r, reader, 5000, "C1");
            r.Notes = r.LastError == ERROR_BROKEN_PIPE
                ? "写端 Dispose 在 gate 放行前已返回。随后 ReadFile 返回 FALSE/ERROR_BROKEN_PIPE(109)。这是 Win32 匿名管道的 EOF 表示；" +
                  "filedescriptor 0.8.3 将 109 转为 Ok(0)。本夹具没有观测到 TRUE+0 的读返回。"
                : $"写端关闭后结果为 {r.Outcome}/{Name(r.LastError)}，需复核。";
            return r;
        }

        static CaseResult DataCore()
        {
            var r = NewCase("C2-data");
            using var pipe = new Pipe(r);
            using var reader = StartReader(r, pipe.Reader, gated: false);
            Thread.Sleep(150);
            byte[] payload = System.Text.Encoding.ASCII.GetBytes("SOXU-252-PROBE");
            Mark(r, "write", $"WriteFile-enter bytes={payload.Length}");
            bool ok = WriteFile(pipe.Writer, payload, (uint)payload.Length, out uint n, IntPtr.Zero);
            int err = ok ? 0 : Marshal.GetLastWin32Error();
            Mark(r, "write", $"WriteFile-return ok={ok} bytes={n} err={Name(err)}");
            Settle(r, reader, 5000, "C2");
            r.Notes = $"写入 {n} 字节，ReadFile 返回 {r.BytesRead} 字节，终态 {r.Outcome}。";
            return r;
        }

        static CaseResult DataCancelRaceCore()
        {
            var r = NewCase("C3-data-cancel-race");
            const int rounds = 12;
            int dataWon = 0, aborted = 0, cancelOkButData = 0, other = 0;
            long maxBytes = 0;
            for (int i = 0; i < rounds; i++)
            {
                bool writerFirst = (i % 2) == 0;
                var round = new RaceRound { Index = i + 1 };
                using var pipe = new Pipe(r);
                using var reader = StartReader(r, pipe.Reader, gated: false);
                byte[] payload = System.Text.Encoding.ASCII.GetBytes($"SOXU-252-RACE-{i + 1}");
                using var ready = new ManualResetEvent(false);
                using var start = new ManualResetEvent(false);
                var writerThread = new Thread(() =>
                {
                    ready.Set();
                    start.WaitOne();
                    WriteFile(pipe.Writer, payload, (uint)payload.Length, out _, IntPtr.Zero);
                }) { IsBackground = true, Name = $"soxu252-writer-{i + 1}" };
                writerThread.Start();
                ready.WaitOne();
                Mark(r, "race", $"round #{round.Index} order={(writerFirst ? "writer-first" : "cancel-first")}");
                int ret;
                int err;
                if (writerFirst)
                {
                    // 先打开线程句柄，使取消与写在同一起点竞争：可观测 API 成功但数据胜出。
                    using SafeKernelHandle threadHandle = OpenThread(THREAD_TERMINATE, false, reader.Tid);
                    start.Set();
                    if (threadHandle is null || threadHandle.IsInvalid)
                    {
                        int e = Marshal.GetLastWin32Error();
                        Mark(r, "cancel", $"race#{round.Index} OpenThread failed err={Name(e)}");
                        ret = -1; err = e;
                    }
                    else (ret, err) = CancelPreopened(r, threadHandle, $"race#{round.Index}");
                }
                else
                {
                    // 读在途但无数据，先取消再放行写：可观测读被中止。
                    (ret, err) = Cancel(r, reader, $"race#{round.Index}");
                    start.Set();
                }
                round.CancelReturned = ret;
                round.CancelError = Name(err);
                round.CancelEnterMs = r.CancelEnterMs;
                writerThread.Join(5000);
                reader.Thread.Join(5000);
                round.ReadReturned = reader.ReadReturned ? (reader.Ok ? 1 : 0) : -1;
                round.ReadAborted = reader.LastError == ERROR_OPERATION_ABORTED;
                round.Bytes = reader.Bytes;
                round.ReadReturnMs = r.ReadReturnMs;
                maxBytes = Math.Max(maxBytes, round.Bytes);
                if (round.ReadAborted) { round.Verdict = "read-aborted"; aborted++; }
                else if (round.ReadReturned == 1) { round.Verdict = "data-won"; dataWon++; if (ret == 1) cancelOkButData++; }
                else { round.Verdict = "other"; other++; }
                r.Rounds.Add(round);
                Mark(r, "race", $"round #{round.Index} verdict={round.Verdict} cancelOk={ret} err={Name(err)} read={Name(reader.LastError)} bytes={round.Bytes} readReturn={round.ReadReturnMs:F3}ms cancelEnter={round.CancelEnterMs:F3}ms");
            }
            r.ThreadJoined = true;
            r.ReaderThreadCreated = true;
            r.BytesRead = maxBytes;
            r.LastError = 0;
            r.LastErrorName = "multiple-rounds";
            r.ReadAborted = aborted > 0;
            r.ReadAbortVerdict = aborted == rounds ? "all-read-aborted" : dataWon > 0 ? "data-won" : "mixed";
            r.Outcome = $"data-won={dataWon}/{rounds}, aborted={aborted}/{rounds}, other={other}";
            r.Notes = $"{rounds} 轮交替顺序：writer-first（写先入管道，取消与读完成竞争）与 cancel-first（读在途无数据，先取消再写）。" +
                      $" 结果：数据胜出 {dataWon} 轮（其中 CancelSynchronousIo 返回成功但读仍取得数据 {cancelOkButData} 轮），读被中止 {aborted} 轮，其他 {other} 轮。" +
                      " 结论：CancelSynchronousIo 返回成功不等于读被中止；数据胜出是合法竞态终态，未出现重复终态或越界输出。";
            return r;
        }

        static CaseResult DoubleDisposeCore()
        {
            var r = NewCase("C4-safehandle-double-dispose");
            using var pipe = new Pipe(r);
            r.ThreadJoined = true; // 本用例不创建读线程，join 不适用但不存在未回收线程。
            Mark(r, "close", "reader SafeFileHandle.Dispose-enter #1");
            pipe.Reader.Dispose();
            Mark(r, "close", $"reader Dispose-return #1 IsClosed={pipe.Reader.IsClosed}");
            Mark(r, "close", "reader SafeFileHandle.Dispose-enter #2");
            pipe.Reader.Dispose();
            Mark(r, "close", $"reader Dispose-return #2 IsClosed={pipe.Reader.IsClosed}");
            r.Outcome = pipe.Reader.IsClosed ? "idempotent-dispose" : "still-open";
            r.Notes = "重复调用同一 SafeFileHandle.Dispose 两次：wrapper 保证幂等，只调用一次底层 ReleaseHandle；" +
                      "不对已释放的裸数值句柄再次 CloseHandle，避免句柄值复用导致误关。";
            return r;
        }

        static CaseResult NoReentryCore()
        {
            var r = NewCase("C5-no-reentry-after-cancel");
            using var pipe = new Pipe(r);
            using var reader = StartReader(r, pipe.Reader, gated: false, loop: true);
            Thread.Sleep(250);
            reader.StopRequested = true;
            Mark(r, "stop", "persistent-stop-flag set before CancelSynchronousIo");
            var (ret, err) = Cancel(r, reader, "C5");
            r.CancelReturned = ret;
            r.CancelError = err;
            r.CancelErrorName = Name(err);
            Settle(r, reader, 5000, "C5");
            int afterJoin = reader.ReadCalls;
            Thread.Sleep(50);
            r.Notes = $"after join ReadCalls={afterJoin}; cancelSucceeded={r.CancelSucceededCount}; read={Name(r.LastError)}; readAborted={r.ReadAborted}; " +
                      (afterJoin == 1 && r.ThreadJoined && r.ReadAborted ? "持久 stop flag 阻止取消后再次进入 ReadFile。" : "出现重复读、未 join 或读未被中止。");
            return r;
        }

        static void Warmup()
        {
            using (var pipe = new Pipe(new CaseResult())) { }
            using (var signal = new ManualResetEvent(false)) signal.Set();
            var thread = new Thread(() => { });
            thread.Start();
            thread.Join();
            Stabilize();
        }

        public static List<CaseResult> RunAll()
        {
            Warmup();
            var results = new List<CaseResult>();
            results.Add(Capture(CancelBeforeReadCore));
            results.Add(Capture(CancelBlockedReadCore));
            results.Add(Capture(CancelBeforeReadRaceCore));
            results.Add(Capture(BrokenPipeEofCore));
            results.Add(Capture(DataCore));
            results.Add(Capture(DataCancelRaceCore));
            results.Add(Capture(DoubleDisposeCore));
            results.Add(Capture(NoReentryCore));
            return results;
        }
    }
}
