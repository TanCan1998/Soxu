// Soxu #252 · Windows ConPTY 可取消读 —— 真实 ConPTY 最小对照夹具
//
// 隔离实验代码：不进入 crates/**，不改变 workspace 依赖或产品 unsafe_code=forbid。
// 运行入口：run-experiment.ps1 -Phase conpty；每组在独立 PowerShell worker 进程运行。
//
// legacy-sync-read       终止子进程、关闭输入 writer，观察同步输出读是否自行返回。
// release-endpoints-only 终止子进程并释放 HPCON/输入端，不发 CancelSynchronousIo。
// explicit-cancel        设置持久 stop flag、取消在途 ReadFile、join 后终止子进程并关闭 HPCON。
//
// 在途读由线程存活和 ReadFile 未返回推断，未使用 ETW/栈回溯。marker 未出现时，
// 该组不能作为有效 ConPTY 负载通过证据。绝对 PowerShell 路径只用于 CreateProcess，
// 绝不写入结果；结果仅记录版本与可执行程序类型。

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using Microsoft.Win32.SafeHandles;

namespace Soxu252
{
    internal sealed class SafePseudoConsoleHandle : SafeHandleZeroOrMinusOneIsInvalid
    {
        public SafePseudoConsoleHandle(IntPtr handle) : base(true) => SetHandle(handle);
        protected override bool ReleaseHandle()
        {
            ConPtyCancelLab.ClosePseudoConsoleNative(handle);
            return true;
        }
    }

    internal sealed class SafeAttributeList : SafeHandleZeroOrMinusOneIsInvalid
    {
        public SafeAttributeList(IntPtr pointer) : base(true) => SetHandle(pointer);
        protected override bool ReleaseHandle()
        {
            ConPtyCancelLab.DeleteAttributeListNative(handle);
            Marshal.FreeHGlobal(handle);
            return true;
        }
    }

    public sealed class ConPtyCaseResult
    {
        public string Case { get; set; } = "";
        public string Outcome { get; set; } = "";
        public string Group { get; set; } = "";
        public int ChildPid { get; set; }
        public string ChildImage { get; set; } = "pwsh.exe (absolute path used; redacted)";
        public int ChildExitCode { get; set; } = -1;
        public string ChildExitCodeName { get; set; } = "not-observed";
        public bool ChildExitConfirmed { get; set; }
        public uint ReadThreadTid { get; set; }
        public int ReadCalls { get; set; }
        public long TotalBytes { get; set; }
        public string TailHex { get; set; } = "";
        public bool MarkerSeen { get; set; }
        public int ReadReturned { get; set; } = -1;
        public int ReadError { get; set; }
        public string ReadErrorName { get; set; } = "";
        public double ReadEnterMs { get; set; } = -1;
        public double ReadReturnMs { get; set; } = -1;
        public double CancelEnterMs { get; set; } = -1;
        public double CancelReturnMs { get; set; } = -1;
        public int CancelAttempts { get; set; }
        public int CancelSucceededCount { get; set; }
        public bool ReadAborted { get; set; }
        public string ReadAbortVerdict { get; set; } = "not-evaluated";
        public int CancelLastError { get; set; }
        public string CancelLastErrorName { get; set; } = "";
        public int ClosePseudoConsoleResult { get; set; } = -1;
        public double ClosePseudoConsoleEnterMs { get; set; } = -1;
        public double ClosePseudoConsoleReturnMs { get; set; } = -1;
        public double ClosePseudoConsoleMs { get; set; } = -1;
        public bool ClosePseudoConsoleReturned { get; set; }
        public double InputCloseEnterMs { get; set; } = -1;
        public double InputCloseReturnMs { get; set; } = -1;
        public double TerminateEnterMs { get; set; } = -1;
        public double TerminateReturnMs { get; set; } = -1;
        public int TerminateError { get; set; }
        public bool TerminateIssued { get; set; }
        public double JoinEnterMs { get; set; } = -1;
        public double JoinReturnMs { get; set; } = -1;
        public bool Joined { get; set; }
        public bool Alive { get; set; }
        public double WaitMs { get; set; }
        public int HandleCountBefore { get; set; }
        public int HandleCountAfterClose { get; set; }
        public int HandleCountAfterGc { get; set; }
        public int HandleCountRecheck { get; set; }
        public int HandleCountRecheck2 { get; set; }
        public int HandleCountRecheck3 { get; set; }
        public int HandleDeltaAfterGc { get; set; }
        public int HandleDeltaRecheck { get; set; }
        public int HandleDeltaRecheck2 { get; set; }
        public int HandleDeltaRecheck3 { get; set; }
        public int ThreadCountBefore { get; set; }
        public int ThreadCountAfterClose { get; set; }
        public int ThreadCountAfterGc { get; set; }
        public int ThreadDeltaAfterGc { get; set; }
        public bool HarnessTimedOut { get; set; }
        public string Notes { get; set; } = "";
        public List<string> Timeline { get; set; } = new();
    }

    public static class ConPtyCancelLab
    {
        const int ERROR_BROKEN_PIPE = 109;
        const int ERROR_OPERATION_ABORTED = 995;
        const int ERROR_NOT_FOUND = 1168;
        const uint THREAD_TERMINATE = 0x0001;
        const uint EXTENDED_STARTUPINFO_PRESENT = 0x00080000;
        const int PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE = 0x00020016;
        const uint WAIT_OBJECT_0 = 0;
        const uint WAIT_TIMEOUT = 258;
        static readonly Stopwatch Clock = Stopwatch.StartNew();

        internal static void ClosePseudoConsoleNative(IntPtr handle) => ClosePseudoConsole(handle);
        internal static void DeleteAttributeListNative(IntPtr handle) => DeleteProcThreadAttributeList(handle);
        static double NowMs() => Clock.Elapsed.TotalMilliseconds;
        static string Name(int code) => code switch
        {
            0 => "ERROR_SUCCESS",
            ERROR_BROKEN_PIPE => "ERROR_BROKEN_PIPE",
            ERROR_OPERATION_ABORTED => "ERROR_OPERATION_ABORTED",
            ERROR_NOT_FOUND => "ERROR_NOT_FOUND",
            _ => $"win32-{code}",
        };

        static double Mark(ConPtyCaseResult r, string phase, string detail) => MarkAt(r, NowMs(), phase, detail);
        static double MarkAt(ConPtyCaseResult r, double at, string phase, string detail)
        {
            lock (r.Timeline) r.Timeline.Add($"+{at:F3}ms {phase} {detail}".TrimEnd());
            return at;
        }

        [StructLayout(LayoutKind.Sequential)] struct COORD { public short X; public short Y; }
        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        struct STARTUPINFO
        {
            public int cb;
            public IntPtr lpReserved, lpDesktop, lpTitle;
            public int dwX, dwY, dwXSize, dwYSize, dwXCountChars, dwYCountChars, dwFillAttribute, dwFlags;
            public short wShowWindow, cbReserved2;
            public IntPtr lpReserved2, hStdInput, hStdOutput, hStdError;
        }
        [StructLayout(LayoutKind.Sequential)] struct STARTUPINFOEX { public STARTUPINFO StartupInfo; public IntPtr lpAttributeList; }
        [StructLayout(LayoutKind.Sequential)] struct PROCESS_INFORMATION { public IntPtr hProcess, hThread; public int dwProcessId, dwThreadId; }

        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool CreatePipe(out SafeFileHandle hReadPipe, out SafeFileHandle hWritePipe, IntPtr lpPipeAttributes, uint nSize);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool ReadFile(SafeFileHandle hFile, [Out] byte[] lpBuffer, uint nNumberOfBytesToRead, out uint lpNumberOfBytesRead, IntPtr lpOverlapped);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool CloseHandle(IntPtr hObject);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern uint GetCurrentThreadId();
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern SafeKernelHandle OpenThread(uint dwDesiredAccess, bool bInheritHandle, uint dwThreadId);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool CancelSynchronousIo(SafeKernelHandle hThread);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern int CreatePseudoConsole(COORD size, SafeFileHandle hInput, SafeFileHandle hOutput, uint dwFlags, out IntPtr phPC);
        [DllImport("kernel32.dll")]
        static extern void ClosePseudoConsole(IntPtr hPC);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool InitializeProcThreadAttributeList(IntPtr lpAttributeList, int dwAttributeCount, int dwFlags, ref IntPtr lpSize);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool UpdateProcThreadAttribute(IntPtr lpAttributeList, uint dwFlags, IntPtr attribute, IntPtr lpValue, IntPtr cbSize, IntPtr lpPreviousValue, IntPtr lpReturnSize);
        [DllImport("kernel32.dll")]
        static extern void DeleteProcThreadAttributeList(IntPtr lpAttributeList);
        [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
        static extern bool CreateProcessW(string lpApplicationName, StringBuilder lpCommandLine,
            IntPtr lpProcessAttributes, IntPtr lpThreadAttributes, bool bInheritHandles, uint dwCreationFlags,
            IntPtr lpEnvironment, IntPtr lpCurrentDirectory, ref STARTUPINFOEX lpStartupInfo, out PROCESS_INFORMATION lpProcessInformation);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool TerminateProcess(SafeKernelHandle hProcess, uint uExitCode);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern uint WaitForSingleObject(SafeKernelHandle hHandle, uint dwMilliseconds);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool GetExitCodeProcess(SafeKernelHandle hProcess, out uint lpExitCode);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool SetStdHandle(int nStdHandle, IntPtr hHandle);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern IntPtr GetStdHandle(int nStdHandle);
        const int STD_INPUT_HANDLE = -10;
        const int STD_OUTPUT_HANDLE = -11;
        const int STD_ERROR_HANDLE = -12;

        sealed class Reader : IDisposable
        {
            public Thread Thread = null!;
            public uint Tid;
            public readonly ManualResetEvent Registered = new(false);
            public volatile bool StopRequested;
            public SafeFileHandle Handle = null!;
            public volatile int ReadCalls;
            public volatile bool Returned;
            public volatile int Ok;
            public volatile int LastError;
            public long Bytes;
            public volatile bool MarkerSeen;
            public readonly StringBuilder Text = new();
            public readonly byte[] Buffer = new byte[8192];
            public void Dispose() => Registered.Dispose();
        }

        sealed class Handles : IDisposable
        {
            public SafeFileHandle InputRead = null!, InputWrite = null!, OutputRead = null!, OutputWrite = null!;
            public SafePseudoConsoleHandle HPCON = null!;
            public SafeKernelHandle Process = null!;
            public SafeKernelHandle InitialThread = null!;
            public SafeAttributeList Attributes = null!;
            public void Dispose()
            {
                InputRead?.Dispose(); InputWrite?.Dispose(); OutputRead?.Dispose(); OutputWrite?.Dispose();
                InitialThread?.Dispose(); Process?.Dispose(); Attributes?.Dispose(); HPCON?.Dispose();
            }
        }

        static void Stabilize()
        {
            GC.Collect(); GC.WaitForPendingFinalizers(); GC.Collect(); Thread.Sleep(150);
        }
        static (int handles, int threads) Counts()
        {
            using var p = Process.GetCurrentProcess();
            return (p.HandleCount, p.Threads.Count);
        }
        static ConPtyCaseResult NewCase(string group)
        {
            Stabilize();
            var r = new ConPtyCaseResult { Case = group, Group = group };
            var (h, t) = Counts();
            r.HandleCountBefore = h; r.ThreadCountBefore = t;
            Mark(r, "case", $"{group} baseline handles={h} threads={t}");
            return r;
        }
        static void MarkHandles(ConPtyCaseResult r, string label)
        {
            var (handles, threads) = Counts();
            Mark(r, "handles", $"{label}: handleCount={handles} threadCount={threads}");
        }

        static void FinishSnapshot(ConPtyCaseResult r)
        {
            var (h1, t1) = Counts();
            r.HandleCountAfterClose = h1; r.ThreadCountAfterClose = t1;
            Stabilize();
            var (h2, t2) = Counts();
            r.HandleCountAfterGc = h2; r.ThreadCountAfterGc = t2;
            r.HandleDeltaAfterGc = h2 - r.HandleCountBefore;
            r.ThreadDeltaAfterGc = t2 - r.ThreadCountBefore;
            Thread.Sleep(250);
            r.HandleCountRecheck = Counts().handles;
            r.HandleDeltaRecheck = r.HandleCountRecheck - r.HandleCountBefore;
            Thread.Sleep(750);
            r.HandleCountRecheck2 = Counts().handles;
            r.HandleDeltaRecheck2 = r.HandleCountRecheck2 - r.HandleCountBefore;
            Thread.Sleep(1000);
            r.HandleCountRecheck3 = Counts().handles;
            r.HandleDeltaRecheck3 = r.HandleCountRecheck3 - r.HandleCountBefore;
            Mark(r, "resource-snapshot", $"handles before={r.HandleCountBefore} after-close={h1} after-GC={h2} delta={r.HandleDeltaAfterGc} recheck250={r.HandleCountRecheck}({r.HandleDeltaRecheck}) recheck1000={r.HandleCountRecheck2}({r.HandleDeltaRecheck2}) recheck2000={r.HandleCountRecheck3}({r.HandleDeltaRecheck3}); threads before={r.ThreadCountBefore} after-close={t1} after-GC={t2} delta={r.ThreadDeltaAfterGc}");
        }

        static SafeAttributeList MakeAttributes(IntPtr hPC)
        {
            IntPtr size = IntPtr.Zero;
            InitializeProcThreadAttributeList(IntPtr.Zero, 1, 0, ref size);
            MarkAttrDiag($"attrSize={size}");
            IntPtr p = Marshal.AllocHGlobal(size);
            if (!InitializeProcThreadAttributeList(p, 1, 0, ref size))
            {
                int e = Marshal.GetLastWin32Error(); Marshal.FreeHGlobal(p);
                throw new InvalidOperationException($"InitializeProcThreadAttributeList failed: {Name(e)}");
            }
            var attrs = new SafeAttributeList(p);
            // ConPTY 属性值按官方示例传 HPCON 值本身；若失败再回退到值指针并记录诊断。
            bool ok = UpdateProcThreadAttribute(p, 0, (IntPtr)PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
                    hPC, (IntPtr)IntPtr.Size, IntPtr.Zero, IntPtr.Zero);
            int err = ok ? 0 : Marshal.GetLastWin32Error();
            MarkAttrDiag($"UpdateProcThreadAttribute(by-value) ok={ok} err={Name(err)}");
            if (!ok)
            {
                IntPtr boxed = Marshal.AllocHGlobal(IntPtr.Size);
                Marshal.WriteIntPtr(boxed, hPC);
                bool ok2 = UpdateProcThreadAttribute(p, 0, (IntPtr)PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
                        boxed, (IntPtr)IntPtr.Size, IntPtr.Zero, IntPtr.Zero);
                int err2 = ok2 ? 0 : Marshal.GetLastWin32Error();
                MarkAttrDiag($"UpdateProcThreadAttribute(by-pointer) ok={ok2} err={Name(err2)}");
                Marshal.FreeHGlobal(boxed);
                if (!ok2)
                {
                    attrs.Dispose();
                    throw new InvalidOperationException($"UpdateProcThreadAttribute failed: {Name(err2)}");
                }
            }
            return attrs;
        }

        [ThreadStatic] static string _attrDiag;
        static void MarkAttrDiag(string text) => _attrDiag = text;

        static Reader StartReader(ConPtyCaseResult r, SafeFileHandle output)
        {
            var reader = new Reader { Handle = output };
            reader.Thread = new Thread(() =>
            {
                reader.Tid = GetCurrentThreadId(); r.ReadThreadTid = reader.Tid;
                Mark(r, "reader", $"thread-start tid={reader.Tid}");
                reader.Registered.Set();
                while (true)
                {
                    if (reader.StopRequested) { Mark(r, "reader", $"stop-observed before read #{reader.ReadCalls + 1}"); break; }
                    int call = Interlocked.Increment(ref reader.ReadCalls);
                    double enter = Mark(r, "reader", $"ReadFile-enter call=#{call}");
                    r.ReadEnterMs = enter;
                    uint got;
                    bool ok = ReadFile(reader.Handle, reader.Buffer, (uint)reader.Buffer.Length, out got, IntPtr.Zero);
                    double returned = NowMs();
                    int error = ok ? 0 : Marshal.GetLastWin32Error();
                    r.ReadReturnMs = returned;
                    MarkAt(r, returned, "reader", $"ReadFile-return call=#{call} ok={(ok ? 1 : 0)} bytes={got} err={Name(error)}");
                    if (ok && got > 0)
                    {
                        reader.Bytes += got;
                        lock (reader.Text)
                        {
                            reader.Text.Append(Encoding.UTF8.GetString(reader.Buffer, 0, (int)got));
                            if (!reader.MarkerSeen && reader.Text.ToString().Contains("SOXU252-CONPTY-READY"))
                            { reader.MarkerSeen = true; r.MarkerSeen = true; Mark(r, "reader", "marker-seen"); }
                        }
                        continue;
                    }
                    reader.Ok = ok ? 1 : 0;
                    reader.LastError = error;
                    if (!ok && error == ERROR_OPERATION_ABORTED && reader.StopRequested) continue;
                    break;
                }
                reader.Returned = true;
                r.ReadCalls = reader.ReadCalls; r.TotalBytes = reader.Bytes;
                r.ReadError = reader.LastError; r.ReadErrorName = Name(reader.LastError);
                r.ReadReturned = reader.Ok == 1 ? 1 : 0;
                lock (reader.Text)
                {
                    byte[] bytes = Encoding.UTF8.GetBytes(reader.Text.ToString());
                    int count = Math.Min(32, bytes.Length);
                    r.TailHex = count == 0 ? "" : Convert.ToHexString(bytes, bytes.Length - count, count);
                }
                Mark(r, "reader", $"thread-exit calls={reader.ReadCalls} bytes={reader.Bytes} err={Name(reader.LastError)}");
            }) { IsBackground = true, Name = "soxu252-conpty-reader" };
            reader.Thread.Start();
            reader.Registered.WaitOne(5000);
            return reader;
        }

        static (int ret, int err) CancelOnce(ConPtyCaseResult r, uint tid)
        {
            using SafeKernelHandle threadHandle = OpenThread(THREAD_TERMINATE, false, tid);
            if (threadHandle is null || threadHandle.IsInvalid)
            {
                int e = Marshal.GetLastWin32Error(); Mark(r, "cancel", $"OpenThread failed err={Name(e)}"); return (-1, e);
            }
            r.CancelEnterMs = Mark(r, "cancel", $"CancelSynchronousIo-enter attempt=#{r.CancelAttempts + 1}");
            bool ok = CancelSynchronousIo(threadHandle);
            double returned = NowMs();
            int error = ok ? 0 : Marshal.GetLastWin32Error();
            r.CancelReturnMs = returned; r.CancelAttempts++;
            if (ok) r.CancelSucceededCount++;
            r.CancelLastError = error; r.CancelLastErrorName = Name(error);
            MarkAt(r, returned, "cancel", $"CancelSynchronousIo-return ok={(ok ? 1 : 0)} err={Name(error)}");
            Mark(r, "cancel", "API-return-success != read-aborted; 以读终态为准");
            return (ok ? 1 : 0, error);
        }

        static void CloseInput(ConPtyCaseResult r, Handles h)
        {
            if (h.InputWrite is null || h.InputWrite.IsClosed) return;
            r.InputCloseEnterMs = Mark(r, "input", "writer SafeFileHandle.Dispose-enter");
            h.InputWrite.Dispose();
            r.InputCloseReturnMs = Mark(r, "input", "writer SafeFileHandle.Dispose-return");
        }
        static void CloseHPCON(ConPtyCaseResult r, Handles h)
        {
            if (h.HPCON is null || h.HPCON.IsClosed) return;
            r.ClosePseudoConsoleEnterMs = Mark(r, "conpty", "ClosePseudoConsole-enter (SafeHandle.Dispose)");
            h.HPCON.Dispose();
            r.ClosePseudoConsoleReturnMs = Mark(r, "conpty", "ClosePseudoConsole-return");
            r.ClosePseudoConsoleMs = r.ClosePseudoConsoleReturnMs - r.ClosePseudoConsoleEnterMs;
            r.ClosePseudoConsoleReturned = true; r.ClosePseudoConsoleResult = 0;
        }
        static void TerminateChild(ConPtyCaseResult r, Handles h)
        {
            if (h.Process is null || h.Process.IsInvalid || h.Process.IsClosed) return;
            if (WaitForSingleObject(h.Process, 0) == WAIT_OBJECT_0)
            {
                r.ChildExitConfirmed = true;
                if (GetExitCodeProcess(h.Process, out uint exited))
                { r.ChildExitCode = unchecked((int)exited); r.ChildExitCodeName = $"exit-{exited}"; }
                Mark(r, "child", $"already-exited code={r.ChildExitCodeName}");
                return;
            }
            r.TerminateEnterMs = Mark(r, "child", $"TerminateProcess-enter pid={r.ChildPid}");
            bool ok = TerminateProcess(h.Process, 1);
            int error = ok ? 0 : Marshal.GetLastWin32Error();
            r.TerminateReturnMs = Mark(r, "child", $"TerminateProcess-return ok={ok} err={Name(error)}");
            r.TerminateError = error; r.TerminateIssued = ok;
            uint wait = WaitForSingleObject(h.Process, 5000);
            r.ChildExitConfirmed = wait == WAIT_OBJECT_0;
            if (GetExitCodeProcess(h.Process, out uint code))
            { r.ChildExitCode = unchecked((int)code); r.ChildExitCodeName = code == 259 ? "STILL_ACTIVE" : $"exit-{code}"; }
            Mark(r, "child", $"exit wait={(wait == WAIT_OBJECT_0 ? "signaled" : wait == WAIT_TIMEOUT ? "timeout" : $"win32-{wait}")} code={r.ChildExitCodeName}");
        }

        static bool StartChild(ConPtyCaseResult r, Handles h)
        {
            string executable = Environment.GetEnvironmentVariable("SOXU252_PWSH_EXE");
            if (string.IsNullOrWhiteSpace(executable) || !File.Exists(executable))
                throw new InvalidOperationException("缺少有效 SOXU252_PWSH_EXE；ConPTY shell 必须使用绝对 pwsh.exe 路径。");
            string script = "Write-Output 'SOXU252-CONPTY-READY'; [Console]::Out.Flush(); Start-Sleep -Seconds 120";
            string encoded = Convert.ToBase64String(Encoding.Unicode.GetBytes(script));
            string commandLine = $"\"{executable}\" -NoLogo -NoProfile -NonInteractive -EncodedCommand {encoded}";
            r.ChildImage = "pwsh.exe (absolute image path supplied; path redacted)";
            Mark(r, "child", "CreateProcess-enter image=pwsh.exe args=-NoLogo -NoProfile -NonInteractive -EncodedCommand <redacted>");
            var si = new STARTUPINFOEX();
            int cbSize = Marshal.SizeOf<STARTUPINFOEX>();
            si.StartupInfo.cb = cbSize;
            si.lpAttributeList = h.Attributes.DangerousGetHandle();
            Mark(r, "child", $"STARTUPINFOEX cb={cbSize} attrList=0x{si.lpAttributeList:X}");
            var cmd = new StringBuilder(commandLine);
            // 父进程 stdout/stderr 被重定向时，子进程会继承这些句柄而绕过 ConPTY。
            // 仅在 CreateProcess 期间把本进程 std 句柄置空，让子进程只能连到伪控制台。
            IntPtr oldIn = GetStdHandle(STD_INPUT_HANDLE);
            IntPtr oldOut = GetStdHandle(STD_OUTPUT_HANDLE);
            IntPtr oldErr = GetStdHandle(STD_ERROR_HANDLE);
            SetStdHandle(STD_INPUT_HANDLE, IntPtr.Zero);
            SetStdHandle(STD_OUTPUT_HANDLE, IntPtr.Zero);
            SetStdHandle(STD_ERROR_HANDLE, IntPtr.Zero);
            bool created;
            try
            {
                created = CreateProcessW(executable, cmd, IntPtr.Zero, IntPtr.Zero, false,
                    EXTENDED_STARTUPINFO_PRESENT, IntPtr.Zero, IntPtr.Zero, ref si, out var pi);
                if (created)
                {
                    h.Process = new SafeKernelHandle(pi.hProcess);
                    h.InitialThread = new SafeKernelHandle(pi.hThread);
                    r.ChildPid = pi.dwProcessId;
                    Mark(r, "child", $"CreateProcess-return pid={pi.dwProcessId} initialTid={pi.dwThreadId}");
                    h.InitialThread.Dispose();
                }
            }
            finally
            {
                SetStdHandle(STD_INPUT_HANDLE, oldIn);
                SetStdHandle(STD_OUTPUT_HANDLE, oldOut);
                SetStdHandle(STD_ERROR_HANDLE, oldErr);
            }
            if (!created)
                throw new InvalidOperationException($"CreateProcessW failed: {Name(Marshal.GetLastWin32Error())}");
            return true;
        }

        static ConPtyCaseResult RunBody(ConPtyCaseResult r, int joinTimeoutMs)
        {
            var h = new Handles();
            Reader reader = null;
            try
            {
                if (!CreatePipe(out h.InputRead, out h.InputWrite, IntPtr.Zero, 0)) throw new InvalidOperationException($"CreatePipe(input) failed: {Name(Marshal.GetLastWin32Error())}");
                if (!CreatePipe(out h.OutputRead, out h.OutputWrite, IntPtr.Zero, 0)) throw new InvalidOperationException($"CreatePipe(output) failed: {Name(Marshal.GetLastWin32Error())}");
                Mark(r, "pipe", "ConPTY anonymous pipe endpoints created (SafeFileHandle owners)");
                MarkHandles(r, "after-create-pipe");
                int hr = CreatePseudoConsole(new COORD { X = 120, Y = 30 }, h.InputRead, h.OutputWrite, 0, out IntPtr rawHPCON);
                Mark(r, "conpty", $"CreatePseudoConsole-return hr=0x{hr:X8}");
                if (hr != 0) throw new InvalidOperationException($"CreatePseudoConsole failed HRESULT=0x{hr:X8}");
                h.HPCON = new SafePseudoConsoleHandle(rawHPCON);
                MarkHandles(r, "after-create-pseudoconsole");
                h.Attributes = MakeAttributes(rawHPCON);
                Mark(r, "attr", _attrDiag ?? "n/a");
                MarkHandles(r, "after-attribute-list");
                StartChild(r, h);
                MarkHandles(r, "after-create-process");
                // 部分系统实现在 CreateProcess 期间需要原始端点仍有效；先进程后关，
                // 与官方示例的「立即关闭」不同，差异会记在时间线上。
                if (Environment.GetEnvironmentVariable("SOXU252_HOLD_PTY_ENDPOINTS") == "1")
                {
                    Mark(r, "pipe", "diagnostic mode: keep ConPTY input-read/output-write open until process exit");
                }
                else
                {
                    h.InputRead.Dispose(); h.OutputWrite.Dispose();
                    Mark(r, "pipe", "host duplicates for ConPTY input-read/output-write disposed (after CreateProcess)");
                }
                MarkHandles(r, "after-pty-endpoint-close");
                reader = StartReader(r, h.OutputRead);

                var ready = Stopwatch.StartNew();
                while (ready.ElapsedMilliseconds < 10000 && !reader.MarkerSeen && !reader.Returned) Thread.Sleep(20);
                Mark(r, "payload", $"marker-seen={reader.MarkerSeen} bytes={reader.Bytes} child-pid={r.ChildPid}");
                if (!reader.MarkerSeen)
                {
                    uint wait = WaitForSingleObject(h.Process, 0);
                    if (GetExitCodeProcess(h.Process, out uint exit))
                    { r.ChildExitCode = unchecked((int)exit); r.ChildExitCodeName = exit == 259 ? "STILL_ACTIVE" : $"exit-{exit}"; }
                    r.Notes = $"10 秒内未读到 SOXU252-CONPTY-READY；child state={(wait == WAIT_TIMEOUT ? "STILL_ACTIVE" : "signaled")}, exit={r.ChildExitCodeName}, " +
                              $"bytes={reader.Bytes}, tailHex={""}; 该轮负载未证实执行，不能作有效 ConPTY 取消证据。";
                    Mark(r, "payload", r.Notes);
                }

                switch (r.Group)
                {
                    case "legacy-sync-read":
                        TerminateChild(r, h);
                        CloseInput(r, h);
                        Mark(r, "observe", $"旧同步读路径，等待读线程 {joinTimeoutMs}ms，不发取消、不先关 HPCON");
                        break;
                    case "release-endpoints-only":
                        TerminateChild(r, h);
                        CloseInput(r, h);
                        CloseHPCON(r, h);
                        Mark(r, "observe", $"只释放端点，无 CancelSynchronousIo；等待 {joinTimeoutMs}ms");
                        break;
                    case "explicit-cancel":
                        reader.StopRequested = true;
                        Mark(r, "stop", "persistent stop flag set before cancellation");
                        CancelOnce(r, reader.Tid);
                        break;
                    default: throw new ArgumentException($"unknown group {r.Group}");
                }

                r.JoinEnterMs = Mark(r, "join", $"reader Thread.Join-enter timeout={joinTimeoutMs}ms");
                bool joined = reader.Thread.Join(joinTimeoutMs);
                r.JoinReturnMs = Mark(r, "join", $"reader Thread.Join-return joined={joined} alive={reader.Thread.IsAlive}");
                r.Joined = joined; r.Alive = reader.Thread.IsAlive;
                r.WaitMs = r.JoinReturnMs - r.JoinEnterMs;
                r.ReadCalls = reader.ReadCalls; r.TotalBytes = reader.Bytes; r.MarkerSeen = reader.MarkerSeen;
                r.ReadError = reader.LastError; r.ReadErrorName = Name(reader.LastError);
                r.ReadReturned = reader.Returned ? (reader.Ok == 1 ? 1 : 0) : -1;
                r.ReadAborted = reader.Returned && reader.LastError == ERROR_OPERATION_ABORTED;
                r.ReadAbortVerdict = r.ReadAborted ? "read-aborted"
                    : reader.Returned && reader.Ok == 1 ? "read-won"
                    : reader.Returned ? "read-failed-other" : "no-read-return";
                if (r.Group == "explicit-cancel" || r.Group == "legacy-sync-read")
                {
                    TerminateChild(r, h);
                    CloseInput(r, h);
                }
                if (r.Group != "release-endpoints-only") CloseHPCON(r, h);
                r.Outcome = reader.Returned
                    ? (reader.Ok == 1 ? (reader.Bytes == 0 ? "eof-zero-bytes" : "data") : Name(reader.LastError))
                    : "reader-not-returned";
                if (r.MarkerSeen)
                {
                    r.Notes += (r.Notes.Length > 0 ? " " : "") + "ConPTY payload marker was observed; shell command ran through the pseudo console.";
                }
                if (r.Group == "explicit-cancel")
                {
                    bool ordering = r.CancelEnterMs >= 0 && r.ReadReturnMs >= r.CancelEnterMs;
                    r.Notes += $" cancel-enter={r.CancelEnterMs:F3}ms cancel-return={r.CancelReturnMs:F3}ms read-return={r.ReadReturnMs:F3}ms;" +
                               $" cancelSucceeded={r.CancelSucceededCount} readAborted={r.ReadAborted}; " +
                               (r.Joined && r.ReadAborted && ordering
                                    ? "时间与终止错误码支持 CancelSynchronousIo 中止了在途读；仍为线程状态推断而非 ETW 因果证明。"
                                    : "未证明取消 API 中止了该读，按未证实处理。");
                }
            }
            catch (Exception ex)
            {
                r.Outcome = "harness-error";
                r.Notes = ex.Message;
                Mark(r, "error", ex.Message);
                if (h.Process != null && !h.Process.IsClosed) TerminateChild(r, h);
                CloseInput(r, h);
                CloseHPCON(r, h);
            }
            finally
            {
                if (reader != null)
                {
                    if (reader.Thread.IsAlive) Mark(r, "cleanup", "reader remains alive at worker cleanup; no join claim");
                    else reader.Dispose();
                }
                h.Dispose();
                MarkHandles(r, "after-handles-dispose");
            }
            return r;
        }

        public static ConPtyCaseResult RunCase(string group, int joinTimeoutMs = 5000, int harnessTimeoutMs = 30000)
        {
            var r = NewCase(group);
            var body = new Thread(() => RunBody(r, joinTimeoutMs)) { IsBackground = true, Name = "soxu252-conpty-body" };
            body.Start();
            if (!body.Join(harnessTimeoutMs))
            {
                r.HarnessTimedOut = true;
                r.Notes += $" worker watchdog {harnessTimeoutMs}ms: body blocked; reader/ClosePseudoConsole outcome is unconfirmed.";
                Mark(r, "watchdog", "body-timeout; worker will emit partial evidence then process-exit");
                r.Alive = true; r.Joined = false; r.Outcome = "harness-timeout-unconfirmed";
            }
            else FinishSnapshot(r);
            return r;
        }

        /// <summary>同一进程内重复同一组，用于区分一次性初始化与逐轮累积。</summary>
        public static List<ConPtyCaseResult> RunRepeated(string group, int count, int joinTimeoutMs = 5000)
        {
            var list = new List<ConPtyCaseResult>();
            for (int i = 0; i < count; i++) list.Add(RunCase(group, joinTimeoutMs));
            return list;
        }
    }
}
